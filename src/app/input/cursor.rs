//! Cursor feedback analysis and software cursor frame selection.
//!
//! Determines what cursor state to show based on hover target, selection,
//! and game mode. Split from `presentation::ui_overlays` for file-size limits.

use crate::util::time::Instant;

use crate::app::PlatformState;
use crate::app::input::camera::CameraWorld;
use crate::app::input::commands::{PickWorld, preferred_local_owner_name};
use crate::app::input::context_order::bridge_picker::BridgeTarget;
use crate::app::input::entity_pick::HoverObject;
use crate::app::input::radar::RadarCursorSnapshot;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::beacons::BeaconManager;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::tactical_queries::{
    CellVisibilityState, cell_visibility_for_local_owner,
};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::types::{
    CursorFeedbackKind, CursorId, HoverTargetKind, PaintedAnchors, ScrollDir,
    SoftwareCursorSequence,
};
use crate::render::cursor_atlas::CURSOR_TIMER_UNIT_MS;
use crate::sim::combat;
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarChromeLayoutSpec;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

/// WWMouse's display depth, separate from Scenario's authoritative input
/// lock. Lock684240 hides only at depth0; Unlock684290 unwinds negative
/// depth only when the previous Scenario byte is1. Software presentation
/// uses the same visible/hidden result without Win32 ShowCursor counting.
/// Executed controls: trigger_action_values.json input_history (eight
/// histories, including repeated calls and initial depths-2/-3/+1). The
/// in-game menus' `State_Machine` (`0x0048C8B0`) shows it on entry and hides
/// it once on exit while the Scenario lock is set.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CursorVisibility {
    level: i32,
}

impl CursorVisibility {
    pub fn level(self) -> i32 {
        self.level
    }

    /// Supply a native WWMouse prior in tests. LoadMission559D60 restores the
    /// pre-load depth; production keeps this client's existing counter across
    /// the view transition. Every i32 is a valid stored WWMouse depth.
    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_level(&mut self, level: i32) {
        self.level = level;
    }

    pub fn reset(&mut self) {
        self.level = 0;
    }

    pub fn is_visible(self) -> bool {
        self.level >= 0
    }

    /// `State_Machine` entry shows the mouse until `GetShowLevel` (`+0x28`)
    /// reads 0 (`ShowCursor` `+0x10`, `0x0048C928..0x0048C94F`).
    pub fn show_for_menus(&mut self) {
        self.level = 0;
    }

    /// `State_Machine` exit (`0x0048CC4B..0x0048CC5D`) calls `HideCursor`
    /// (`+0xC`) once when the Scenario's input lock (`+0x35A2`) is set, read
    /// after any load the menus made: `LoadOptionsClass::LoadMission`
    /// (`0x00559D60`) restores the depth it was called at.
    pub fn leave_menus(&mut self, locked: bool) {
        if locked {
            self.level -= 1;
        }
    }

    pub fn apply_input_lock(&mut self, locked: bool, was_locked: bool) {
        if locked {
            if self.level == 0 {
                self.level = -1;
            }
        } else if was_locked {
            // Original repeatedly calls Show7B9750 until depth reaches0.
            // That owner also clamps positive retained levels to0; only
            // terminal visibility has a software-cursor effect here.
            self.level = 0;
        }
    }

    /// Main-menu loads have no in-game `State_Machine` exit to reconcile a
    /// depth left by the previous scenario. Start from the visible menu depth
    /// and apply the restored Scenario lock.
    pub fn reconcile_for_loaded_scenario(&mut self, locked: bool) {
        self.reset();
        self.apply_input_lock(locked, false);
    }
}

/// What the cursor's action reads, once per draw: the selection in order
/// ([`crate::app::input::dispatch::selected_in_order`]) and the object under
/// the cursor ([`crate::app::input::entity_pick::cursor_hover_object`]). Both
/// walk every object, so a draw reads them once and also hands them to the
/// hover health bar, the target lines and the placement rings.
/// Read with the world home and kept for the draws beside a lent tick
/// (`sim_host::home_answer`).
#[derive(Clone, Debug, Default)]
pub struct CursorTargets {
    pub selected: Vec<u64>,
    pub hover: Option<HoverObject>,
}

impl CursorTargets {
    pub fn read(
        input: &MatchInputState,
        sim_runtime: &SimHost,
        rules: Option<&crate::rules::ruleset::RuleSet>,
        hover: impl FnOnce() -> Option<HoverObject>,
    ) -> Self {
        input.answer_cursor_targets(sim_runtime, || Self {
            selected: crate::app::input::dispatch::selected_in_order(input, sim_runtime, rules),
            hover: hover(),
        })
    }
}

/// Read-only presentation facts captured at the `Entry`/`Presentation`
/// boundary for [`current_cursor_feedback_kind`] (`Layer::Input`).
#[derive(Clone, Copy)]
pub struct CursorPresentationFacts<'a> {
    pub in_game_menu_open: bool,
    pub over_radar_top_button: bool,
    pub radar_snapshot: RadarCursorSnapshot,
    pub over_sidebar_view: bool,
    pub over_left_sw_bar: bool,
    pub over_super_timer_toggle: bool,
    pub pointer_over_chrome: bool,
    pub pointer_over_panel: bool,
    pub gadgets: &'a SidebarGadgetState,
    pub beacons: &'a BeaconManager,
    pub painted_anchors: &'a PaintedAnchors,
    pub camera_world: CameraWorld<'a>,
}

/// The cursor feedback for this frame's `targets`. Its action asks the live
/// objects, so it is answered with the world home and kept for the draws
/// beside a lent tick (`sim_host::home_answer`).
#[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for cursor feedback")]
pub fn current_cursor_feedback_kind<'a>(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    sandbox_full_visibility: bool,
    make_facts: impl FnOnce() -> CursorPresentationFacts<'a>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    settings: &RetailOptionsProfile,
    targets: &CursorTargets,
) -> Option<CursorFeedbackKind> {
    input.answer_cursor_feedback(sim_runtime, || {
        let facts = make_facts();
        find_cursor_feedback_kind(
            platform,
            config,
            renderer,
            screen,
            input,
            sim_runtime,
            sandbox_full_visibility,
            facts,
            rules,
            overlay_registry,
            settings,
            targets,
        )
    })
}

#[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for cursor feedback")]
fn find_cursor_feedback_kind(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    sandbox_full_visibility: bool,
    facts: CursorPresentationFacts<'_>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    settings: &RetailOptionsProfile,
    targets: &CursorTargets,
) -> Option<CursorFeedbackKind> {
    // State_Machine entry (`StateMachine__EnterPause` 0x00683EB0) sets the
    // normal arrow (`SetCursor(0)`) for the whole modal.
    if facts.in_game_menu_open {
        return None;
    }
    if facts.pointer_over_panel {
        return Some(CursorFeedbackKind::Default);
    }
    let (x, y) = (input.cursor_x(), input.cursor_y());
    if let Some(kind) = scroll_or_arrow_cursor(
        facts.over_radar_top_button
            || command_bar_arrow_hit(
                crate::app::presentation::sidebar_surface::sidebar_frame(
                    platform,
                    settings,
                    renderer,
                    screen,
                    facts.camera_world.sidebar_layout_spec,
                ),
                x,
                y,
            ),
        crate::app::input::camera::right_drag_pan_cursor_state(
            platform,
            renderer,
            screen,
            input,
            facts.camera_world,
            settings,
        ),
        input.captured_cursor(),
        crate::app::input::camera::edge_scroll_cursor_state(
            platform,
            renderer,
            screen,
            input,
            facts.camera_world,
            settings,
        ),
    ) {
        return kind;
    }
    if let Some(radar) = crate::app::input::radar::cursor(
        input,
        sim_runtime,
        sandbox_full_visibility,
        facts.gadgets,
        rules,
        overlay_registry,
        settings,
        facts.radar_snapshot,
    ) {
        use crate::app::input::radar::RadarCursor;
        return match radar {
            RadarCursor::Kept => input.shown_cursor(),
            RadarCursor::Arrow => None,
            RadarCursor::Mini(id) => Some(CursorFeedbackKind::Minimap(id)),
        };
    }
    if facts.over_sidebar_view {
        return input.sidebar_cursor();
    }
    if facts.over_left_sw_bar {
        return Some(CursorFeedbackKind::Default);
    }
    if facts.over_super_timer_toggle || super::camera::cursor_outside_map(input, sim_runtime) {
        return Some(CursorFeedbackKind::Default);
    }
    if input.skirmish_spawn().is_some()
        && super::camera::spawn_pointer_world_point(
            platform,
            renderer,
            screen,
            input,
            facts.camera_world.sidebar_layout_spec,
            settings,
            facts.pointer_over_chrome,
            sim_runtime,
        )
        .is_some()
    {
        return Some(CursorFeedbackKind::Deploy);
    }
    let runtime = sim_runtime.runtime();
    let selected = runtime.map_or(
        std::borrow::Cow::Borrowed(targets.selected.as_slice()),
        |rt| {
            super::context_order::projected_order_selection(
                &rt.simulation,
                rules,
                &targets.selected,
                targets
                    .hover
                    .and_then(HoverObject::techno)
                    .map(|target| target.stable_id),
            )
        },
    );
    let selected = selected.as_ref();
    let pick = PickWorld {
        config,
        sim_runtime,
        painted_anchors: facts.painted_anchors,
        sandbox_full_visibility,
    };
    // Superweapon targeting cursor takes precedence over building placement.
    // Sidebar/minimap hits are already short-circuited above, so the SW reticle
    // only renders on the tactical map. DetermineAction answers the armed
    // superweapon only with nothing selected (`0x00692610..0x00692673`); with
    // a selection the best object's What_Action answers below.
    let pointer_mode = input.tactical_pointer_mode(facts.gadgets, selected.is_empty());
    if let super::state::TacticalPointerMode::SuperWeapon(section) = pointer_mode {
        let mut shrouded = false;
        if let Some(runtime) = sim_runtime.runtime()
            && let Some(owner) = preferred_local_owner_name(sim_runtime)
                .and_then(|name| runtime.simulation.interner().get(&name))
        {
            let cell = crate::app::input::camera::screen_point_to_world_cell(
                input,
                sim_runtime,
                input.cursor_x(),
                input.cursor_y(),
            );
            shrouded = !sandbox_full_visibility
                && runtime.simulation.clicked_cell_is_shrouded(owner, cell) == Ok(true);
            if let Some(sw_type) = runtime.simulation.interner().get(section) {
                let allowed = runtime
                    .simulation
                    .super_weapon_target_check(
                        &runtime.resources.rules,
                        owner,
                        sw_type,
                        cell,
                        false,
                    )
                    .is_ok();
                // Ares SWTypeExt::ExtData::WhatAction 10033EB0 (hook 0x6CEF84):
                // a handled type shows its Cursor or NoCursor.
                if let Some(cursor) = super::ares_cursor::super_weapon_cursor(
                    &runtime.resources.rules,
                    section,
                    allowed,
                ) {
                    return Some(CursorFeedbackKind::SuperWeaponTarget(
                        super::ares_cursor::cursor_id(cursor, false),
                    ));
                }
                if !allowed {
                    return Some(CursorFeedbackKind::SuperWeaponTarget(CursorId::Default));
                }
            }
        }
        if !crate::app::input::commands::super_weapon_pointer_target_at_cursor_is_valid(
            input, pick, rules, section,
        ) {
            return Some(CursorFeedbackKind::SuperWeaponTarget(
                CursorId::NoForceShield,
            ));
        }
        let cursor_id = rules
            .and_then(|r| r.super_weapon(section))
            .and_then(|sw| sw.action.as_deref())
            .and_then(|action| super_weapon_cursor_id_for_cell(action, shrouded))
            .unwrap_or(CursorId::Default);
        return Some(CursorFeedbackKind::SuperWeaponTarget(cursor_id));
    }
    if let Some(preview) = input.building_placement_preview() {
        return Some(if preview.valid {
            CursorFeedbackKind::PlaceValid
        } else {
            CursorFeedbackKind::PlaceInvalid
        });
    }
    if input.armed_building_type().is_some() {
        return Some(CursorFeedbackKind::Invalid);
    }
    let runtime = runtime?;
    let sim = &runtime.simulation;
    // DetermineAction's no-selection path keeps Repair/Sell only when no
    // armed Super overrides it. Use the same priority as the release owner;
    // its target admission still supplies wrench/dollar or refusal feedback.
    if matches!(pointer_mode, super::state::TacticalPointerMode::RepairSell) {
        let repair = facts.gadgets.repair_mode_on;
        let (wx, wy) =
            crate::app::input::camera::screen_point_to_world(input, input.cursor_x(), input.cursor_y());
        // Ares 3.0 10057E70 (hook 0x6929FC): an own sellable Unit or
        // Aircraft answers SellUnit.
        if !repair
            && crate::app::input::commands::own_sellable_unit_under_point(pick, rules, wx, wy)
                .is_some()
        {
            return Some(CursorFeedbackKind::SellUnit);
        }
        let valid = if repair {
            crate::app::input::commands::own_repairable_building_under_point(pick, rules, wx, wy)
                .is_some()
        } else {
            crate::app::input::commands::own_sellable_building_under_point(pick, rules, wx, wy)
                .is_some()
                || crate::app::input::commands::sell_wall_under_cursor_is_eligible(
                    input,
                    pick,
                    overlay_registry,
                    rules,
                )
        };
        return Some(if repair {
            CursorFeedbackKind::RepairMode(valid)
        } else {
            CursorFeedbackKind::SellMode(valid)
        });
    }
    // DetermineAction's power arm (`0x00692815`, Ares `1005C790`): the
    // Ares cursor table (10057F10) draws its TogglePower/NoTogglePower
    // entries.
    if matches!(pointer_mode, super::state::TacticalPointerMode::Power) {
        let kind = CursorFeedbackKind::TogglePower(
            super::power_mode::building_under_cursor(input, pick, rules).is_some(),
        );
        return Some(super::ares_cursor::tactical(
            kind,
            &super::ares_cursor::CursorOverrides::default(),
            0,
            rules,
        ));
    }
    // No early return for an empty selection here. `242c79ad0` carried
    // `if selected.is_empty() { return None; }` (no comment, no native
    // backing), which made the no-selection arm below unreachable and showed
    // the plain arrow over every hovered object. gamemd resolves the object
    // under the cursor for an empty selection too — DetermineAction's
    // `0x00692673` arm answers action 7, row 17 (Select) — so the arm below
    // answers instead. See `no_selection_cursor`.
    // VERA ferry: the armed drop click shows the unload cursor, or its
    // refusal where the click would give no transport a route. With the
    // waypoint key held the click is a waypoint: the Move cursor, or its
    // refusal on a cell no selected transport can move to.
    if input.ferry().armed() {
        let refused = crate::app::input::ferry::armed_click_accepted(input, sim_runtime)
            == Some(false);
        let waypoint = input.ferry().waypoint_click();
        return Some(match (waypoint, refused) {
            (true, false) => CursorFeedbackKind::Move,
            (true, true) => CursorFeedbackKind::Invalid,
            (false, false) => CursorFeedbackKind::Deploy,
            (false, true) => CursorFeedbackKind::NoDeploy,
        });
    }
    // VERA guard zone: the armed area click shows the guard-area cursor, or
    // its refusal outside the playfield.
    if input.guard_zone().armed() {
        let refused = crate::app::input::guard_zone::armed_click_accepted(input, sim_runtime)
            == Some(false);
        return Some(if refused {
            CursorFeedbackKind::Invalid
        } else {
            CursorFeedbackKind::GuardArea
        });
    }
    if let Some((_, available)) = input.bridge_preview(
        sim,
        &runtime.resources.rules,
        sandbox_full_visibility,
        targets,
    ) {
        return Some(if available {
            CursorFeedbackKind::Move
        } else {
            CursorFeedbackKind::Invalid
        });
    }
    // PlanMgr63AC41 selects native action0 over a planning node.
    if crate::app::input::planning_mode::node_at_cursor(
        platform,
        renderer,
        screen,
        input,
        sim_runtime,
        facts.camera_world.sidebar_layout_spec,
        rules,
        settings,
    )
    .is_some()
    {
        return Some(CursorFeedbackKind::Default);
    }
    // DetermineAction's no-selection arm, reached once the node hover
    // (0x00692F76) passes: beacon mode answers 0x3C over any Cell
    // (0x006929AF), else a beacon's Cell answers 0x3D, row 0x11 like Select
    // (0x006927BC..0x006927C5). The planning byte +0x11B3 whose arm
    // (0x006928A9) would replace 0x3D is never set in YR: its only write of
    // 1, SetWaypointMode 0x004AC7A7, is only ever called with 0.
    if selected.is_empty() {
        if crate::app::input::beacon::mode_active(facts.gadgets) {
            return Some(CursorFeedbackKind::PlaceBeacon);
        }
        let cell = crate::app::input::camera::screen_point_to_world_cell(
            input,
            sim_runtime,
            input.cursor_x(),
            input.cursor_y(),
        );
        if crate::app::input::beacon::beacon_at_cell(facts.beacons, sim_runtime, cell).is_some() {
            return Some(CursorFeedbackKind::Select);
        }
    }
    let cell = crate::app::input::camera::screen_point_to_world_cell(
        input,
        sim_runtime,
        input.cursor_x(),
        input.cursor_y(),
    );
    // The cursor update asks the Cell's What_Action with mouse-over set
    // (`0x0069300B`).
    let query = ActionQuery::new(
        input,
        sim_runtime,
        sandbox_full_visibility,
        rules,
        overlay_registry,
        sim,
        selected,
        true,
    );
    // Ares DisplayClass_SetAction_CustomCursor 10057F10 (hook 0x4AB35A)
    // draws the What_Action answer with the cursor its hooks chose.
    let ares = |kind: CursorFeedbackKind, overrides: &super::ares_cursor::CursorOverrides| {
        super::ares_cursor::tactical(kind, overrides, selected.len(), query.rules)
    };
    // Over a shrouded or fogged Cell no object is offered, and the Cell's
    // What_Action answers, drawn through the shrouded switch over shroud.
    // VERA's radar contacts are offered there too.
    let deck = if targets.hover.is_none()
        && sim
            .resolved_terrain()
            .and_then(|t| t.bridge_spans())
            .is_some()
        && sim.clamped_click_cell(cell) == cell
    {
        BridgeTarget::direct(
            sim,
            cell,
            crate::app::input::camera::screen_point_to_world(input, x, y),
        )
    } else {
        None
    };
    let contact = matches!(targets.hover, Some(HoverObject::Contact(_)));
    if !contact && !query.cell_visible(cell) {
        let shrouded = query.cell_shrouded(cell);
        let (kind, overrides) = query.selection_action_at_deck(cell, None, deck);
        return kind.map(|kind| {
            let kind = if shrouded {
                shrouded_cell_feedback(kind, query.lead_moves_to_shroud())
            } else {
                kind
            };
            ares(kind, &overrides)
        });
    }
    let owner = preferred_local_owner_name(sim_runtime)?;
    let hover_object = targets.hover;
    if selected.is_empty() {
        if contact {
            return None;
        }
        let fog = (!sandbox_full_visibility).then(|| sim.fog());
        let player = sim.interner().get(&owner);
        let hover = hover_object.and_then(HoverObject::techno).filter(|hover| {
            sim.entities().get(hover.stable_id).is_some_and(|entity| {
                !crate::app::input::entity_pick::no_selection_refuses_select(
                    entity,
                    fog,
                    player,
                    !sim.viewer_is_defeated(player),
                )
            }) && rules.is_none_or(|rules| sim.object_is_selectable(hover.stable_id, rules))
        });
        return no_selection_cursor(hover.as_ref());
    }
    let (kind, overrides) = query.selection_action_at_deck(cell, hover_object, deck);
    kind.map(|kind| ares(kind, &overrides))
}

/// What the selection's best object is asked with besides the Cell and the
/// object: DetermineAction's (`0x00692610`) for the tactical cursor, and
/// RadarClass::Action's (`0x006539D0`) for the radar. Both resolve one object
/// for the whole selection (`SelectBestObjectForAction @ 0x005353D0`) and
/// answer its What_Action, which reads the modifier keys itself.
pub struct ActionQuery<'a> {
    pub sim: &'a crate::sim::world::Simulation,
    pub rules: Option<&'a crate::rules::ruleset::RuleSet>,
    pub overlays: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,
    pub viewer: Option<crate::sim::intern::InternedId>,
    pub selected: &'a [u64],
    pub modifier: super::context_order::OrderModifier,
    pub force_move_key: bool,
    /// The force-fire key's own state, which Ares' Ivan rung reads
    /// ([`super::context_order::ares_ivan_grinds`]); [`Self::modifier`]
    /// drops it from a Ctrl+Shift chord the selection cannot attack-move.
    pub force_fire_key: bool,
    pub order_mode: crate::app::types::OrderMode,
    pub planning: bool,
    /// The Cell What_Action's mouse-over argument
    /// ([`crate::sim::world::CellActionQuery::mouse_over`]): 1 from the
    /// cursor update (`0x0069300B`), 0 from the radar (`0x00653C9A`).
    pub mouse_over: bool,
    /// The sandbox's full-visibility switch, under which no Cell is hidden.
    pub full_visibility: bool,
}

impl<'a> ActionQuery<'a> {
    #[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for action query")]
    pub fn new(
        input: &MatchInputState,
        sim_runtime: &SimHost,
        sandbox_full_visibility: bool,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        overlay_registry: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,
        sim: &'a crate::sim::world::Simulation,
        selected: &'a [u64],
        mouse_over: bool,
    ) -> Self {
        let mut modifier = crate::app::input::context_order::resolve_order_modifiers(
            crate::app::input::dispatch::is_ctrl_held(input),
            crate::app::input::dispatch::is_shift_held(input),
            crate::app::input::dispatch::is_alt_held(input),
        );
        let force_move_key = crate::app::input::dispatch::is_alt_held(input);
        if modifier == super::context_order::OrderModifier::AttackMove
            && !super::context_order::selection_can_attack_move(sim, rules, selected)
        {
            modifier = if force_move_key {
                super::context_order::OrderModifier::ForceMove
            } else {
                super::context_order::OrderModifier::Normal
            };
        }
        Self {
            sim,
            rules,
            overlays: overlay_registry,
            viewer: preferred_local_owner_name(sim_runtime)
                .and_then(|owner| sim.interner().get(&owner)),
            selected,
            modifier,
            force_move_key,
            force_fire_key: crate::app::input::dispatch::is_ctrl_held(input),
            order_mode: input.queued_order_mode(),
            planning: input.planning().active(),
            mouse_over,
            full_visibility: sandbox_full_visibility,
        }
    }

    /// Whether the local player sees `cell`. Over a shrouded or fogged Cell
    /// no object is offered and the Cell's What_Action answers.
    pub fn cell_visible(&self, (rx, ry): (u16, u16)) -> bool {
        cell_visibility_for_local_owner(
            self.viewer,
            Some(self.sim.fog()),
            rx,
            ry,
            self.full_visibility,
            self.sim.resolved_terrain(),
        ) == CellVisibilityState::Visible
    }

    /// Whether the local player's map shrouds `cell`
    /// (`MapClass::IsShrouded @ 0x00586360`), which the tactical cursor
    /// (`0x00692480`) and the radar (`0x00653B1E`) hand SetCursorFromAction.
    /// Nothing is shrouded under the sandbox's full visibility.
    pub fn cell_shrouded(&self, cell: (u16, u16)) -> bool {
        !self.full_visibility
            && self
                .viewer
                .is_some_and(|viewer| self.sim.clicked_cell_is_shrouded(viewer, cell) == Ok(true))
    }

    /// Whether the first selected object's type has MoveToShroud, which the
    /// shrouded switch reads for NoMove (`0x004AB3EC..0x004AB42B`).
    pub fn lead_moves_to_shroud(&self) -> bool {
        self.selected.first().is_some_and(|&id| {
            self.sim.entities().get(id).is_some_and(|entity| {
                self.rules
                    .and_then(|rules| self.sim.interner().object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.move_to_shroud)
            })
        })
    }

    /// Foot's Cell wrapper (`FootClass::What_Action_OnCell @ 0x004DDDE0`,
    /// [`Simulation::foot_cell_shroud_action`]) for object `id`'s Cell Attack
    /// rung answer, as the cursor shows it: Move or NoMove over a Cell its
    /// player's map shrouds. `None` keeps the answer, as a Building's wrapper
    /// (`0x00447540`) does, and under the sandbox's full visibility.
    ///
    /// [`Simulation::foot_cell_shroud_action`]: crate::sim::world::Simulation::foot_cell_shroud_action
    fn foot_cell_shroud_feedback(&self, id: u64, cell: (u16, u16)) -> Option<CursorFeedbackKind> {
        if self.full_visibility {
            return None;
        }
        let action = self
            .sim
            .foot_cell_shroud_action(self.viewer?, id, cell, self.rules?)?;
        Some(move_action_feedback(action, self.modifier, self.order_mode))
    }

    /// The best selected object's What_Action on `hover_object`, or on the
    /// Cell `(cell_rx, cell_ry)` when nothing is picked, as the cursor shows
    /// it: Move and Attack become AttackMove while the attack-move chord or
    /// mode is active (`0x0070F0B0`, which `SetCursorFromAction` calls for
    /// the tactical map and the radar alike). `None` is Action0, the arrow.
    /// The selection is not empty. Beside the answer, the Ares cursor
    /// overrides this query wrote, which only the Ares cursor readers take.
    pub fn selection_action(
        &self,
        cell: (u16, u16),
        hover_object: Option<HoverObject>,
    ) -> (
        Option<CursorFeedbackKind>,
        super::ares_cursor::CursorOverrides,
    ) {
        self.selection_action_at_deck(cell, hover_object, None)
    }

    fn selection_action_at_deck(
        &self,
        cell: (u16, u16),
        hover_object: Option<HoverObject>,
        deck: Option<BridgeTarget>,
    ) -> (
        Option<CursorFeedbackKind>,
        super::ares_cursor::CursorOverrides,
    ) {
        if let Some(HoverObject::Contact(contact)) = hover_object {
            let ground = Self {
                modifier: self.modifier.at_contact(self.order_mode),
                ..*self
            };
            return ground.selection_action(contact.cell, None);
        }
        // Ares writes its cursor overrides while the best object answers
        // ([`super::ares_cursor`]): the Techno entry's (hooks 0x6FFEC0,
        // 0x700600, 0x7000CD, 0x7400F0) before, the Attack ones (0x70055D,
        // 0x700AA8, 10057F10's range test) after, while Ares plays.
        if !self.rules.is_some_and(|rules| rules.ares()) {
            let mut overrides = super::ares_cursor::CursorOverrides::default();
            let kind = self.best_object_action(cell, hover_object, deck, &mut overrides);
            return (kind, overrides);
        }
        let best_id = select_best_for_action(
            self.sim,
            self.selected,
            hover_object.map_or(ActionDistanceTarget::CellCentre(cell.0, cell.1), |object| {
                ActionDistanceTarget::Object(object.id())
            }),
            self.rules,
        );
        let mut overrides = super::ares_cursor::what_action_entry(self, best_id, hover_object);
        let kind = self.best_object_action(cell, hover_object, deck, &mut overrides);
        if let Some(kind) = kind {
            let target = hover_object.map_or(combat::TargetKind::Cell(cell.0, cell.1), |object| {
                combat::TargetKind::Entity(object.id())
            });
            super::ares_cursor::what_action_attack(self, best_id, target, kind, &mut overrides);
        }
        (kind, overrides)
    }

    fn best_object_action(
        &self,
        (cell_rx, cell_ry): (u16, u16),
        hover_object: Option<HoverObject>,
        deck: Option<BridgeTarget>,
        overrides: &mut super::ares_cursor::CursorOverrides,
    ) -> Option<CursorFeedbackKind> {
        let sim = self.sim;
        let selected = self.selected;
        let modifier = self.modifier;
        let force_move_key = self.force_move_key;
        let hover = hover_object.and_then(HoverObject::techno);
        // gamemd's DetermineAction resolves ONE object for the whole selection and
        // shows that object's action, for the cell branch as well as the object
        // branch. Resolve it before the split so every branch below reads the same
        // object instead of taking `.any()` over the selection.
        let action_target = hover_object.map_or(
            ActionDistanceTarget::CellCentre(cell_rx, cell_ry),
            |object| ActionDistanceTarget::Object(object.id()),
        );
        let best_id = select_best_for_action(sim, selected, action_target, self.rules);
        let attack_move = modifier == super::context_order::OrderModifier::AttackMove
            || self.order_mode == crate::app::types::OrderMode::AttackMove;

        if let Some(hover) = hover.as_ref() {
            let kind = capability_cursor_for_hover(
                sim,
                selected,
                best_id,
                hover,
                self.rules,
                self.overlays,
                modifier,
                force_move_key,
                self.planning,
                overrides,
            );
            // Ares `100254B0` (hook `0x0051EB48`) answers at the head of the
            // Ivan arm, the only row that answers IvanBomb or NoIvanBomb.
            let kind = if matches!(
                kind,
                CursorFeedbackKind::IvanBomb | CursorFeedbackKind::NoIvanBomb
            ) && let (Some(id), Some(rules)) = (best_id, self.rules)
                && super::context_order::ares_ivan_grinds(
                    sim,
                    rules,
                    id,
                    hover.stable_id,
                    self.force_fire_key,
                ) {
                CursorFeedbackKind::Grind
            } else {
                kind
            };
            return Some(promote_attack_move_feedback(kind, attack_move));
        }

        // Shift, Alt and Ctrl+Alt over a Terrain object take the object's key
        // rungs ([`super::context_order::object_key_action`]).
        if let Some(HoverObject::Terrain(terrain_id)) = hover_object
            && let (Some(id), Some(rules)) = (best_id, self.rules)
            && let Some(action) = super::context_order::object_key_action(
                sim,
                rules,
                id,
                terrain_id,
                None,
                modifier,
                force_move_key,
            )
        {
            let kind = match action {
                super::context_order::ObjectKeyAction::ToggleSelect => CursorFeedbackKind::Select,
                // A healer's AttackSupport, the arrow, replaces the other key
                // answers ([`super::context_order::healer_supports_over_terrain`]).
                _ if super::context_order::healer_supports_over_terrain(
                    sim,
                    &sim.control_projection(),
                    rules,
                    id,
                    terrain_id,
                ) =>
                {
                    CursorFeedbackKind::Default
                }
                super::context_order::ObjectKeyAction::GuardArea => CursorFeedbackKind::GuardArea,
                super::context_order::ObjectKeyAction::Move => {
                    key_move_feedback(sim, rules, id, terrain_id)
                }
                super::context_order::ObjectKeyAction::NoMove => CursorFeedbackKind::Invalid,
            };
            return Some(promote_attack_move_feedback(kind, attack_move));
        }
        // When they refuse, as under a plain, Ctrl or Ctrl+Shift hover, the
        // object's later rungs answer.
        let forced = modifier == crate::app::input::context_order::OrderModifier::ForceFire;
        let terrain_forced = super::context_order::terrain_forced(modifier);
        if let Some(HoverObject::Terrain(terrain_id)) = hover_object
            && let Some(feedback) = best_id.and_then(|id| {
                terrain_object_feedback(
                    sim,
                    id,
                    terrain_id,
                    terrain_forced,
                    selected.len(),
                    self.rules,
                    self.overlays,
                )
            })
        {
            return Some(promote_attack_move_feedback(feedback, attack_move));
        }
        // Force-fire override: with Ctrl held the cell path takes the attack branch
        // over allies, own units and empty ground. Ctrl+Shift is attack-move and
        // Ctrl+Alt is guard area — neither force-fires — so this reads the resolved
        // modifier verb rather than raw Ctrl. The armed test runs on the one
        // resolved object, matching gamemd's single-object dispatch.
        //
        // The armed predicate is the native one: `TechnoClass::What_Action_OnCell
        // @ 0x00700600` inlines `TechnoClass::Is_Armed` at `0x007008BD` and skips
        // every ACTION_ATTACK arm when it fails. It consults ONE weapon slot, so
        // `Primary=`/`Secondary=` is the wrong test for a `TurretCount>0` type —
        // it hid the force-fire cursor for the Prism Tank and the Gattling Cannon.
        // Over a shrouded Cell a Foot's wrapper turns either rung's nonzero
        // answer into Move or NoMove; a Building keeps it.
        let cell = (cell_rx, cell_ry);
        if forced {
            let target = combat::TargetKind::Cell(cell_rx, cell_ry);
            if let Some((id, feedback)) = best_id.and_then(|id| {
                force_fire_feedback(sim, id, &target, selected.len(), self.rules, self.overlays)
                    .map(|feedback| (id, feedback))
            }) {
                return feedback.map(|kind| {
                    let ivan = self
                        .rules
                        .is_some_and(|rules| sim.ivan_ice_target(id, cell, rules));
                    self.foot_cell_shroud_feedback(id, cell).unwrap_or_else(|| {
                        ivan_attack_feedback(kind, ivan, || sim.sees_ice_charge(cell))
                    })
                });
            }
        }
        if let Some((id, feedback)) = best_id.and_then(|id| {
            unforced_cell_attack_feedback(self, id, cell).map(|feedback| (id, feedback))
        }) {
            return Some(self.foot_cell_shroud_feedback(id, cell).unwrap_or(feedback));
        }
        let deck_level = deck.and_then(|target| {
            let mode = if attack_move {
                crate::app::types::OrderMode::AttackMove
            } else {
                crate::app::types::OrderMode::Move
            };
            target.move_level(sim, self.rules?, best_id?, mode)
        });
        Some(empty_cell_cursor(
            self.sim,
            self.rules,
            self.viewer,
            best_id,
            cell,
            deck_level,
            self.modifier,
            self.order_mode,
            self.mouse_over,
        ))
    }
}

/// A hover over a Terrain object that no key rung answered: the resolved object's
/// What_Action on it ([`attack_action`](super::context_order::attack_action)),
/// then Infantry's weapon cursors and Crazy Ivan arm (`0x0051EA59..`).
/// Unforced, the Techno rung refuses a Terrain object that is not a legal
/// target, and every class's tail turns that 0 into its own answer: NoMove
/// for a player's Unit (`0x0073FD50`) or Infantryman (`0x0051F05E`), an
/// Aircraft's Cell action under the object (`0x00417D7C`), and 0 for a
/// Building (`0x00447210`), which shows no rally. With Ctrl an armed object
/// answers Attack, which an `Immune=` type turns into NoMove.
///
/// Shift, Alt and Ctrl+Alt answer before it
/// ([`super::context_order::object_key_action`]).
///
/// A player's Crazy Ivan with Ctrl answers IvanBomb (`0x0051EB48..0x0051EB66`)
/// over every retail Terrain object
/// ([`super::context_order::ivan_bomb_object_refused`]).
///
/// Ctrl+Shift and the sticky attack-move mode take the unforced answer,
/// whose Move ClickedMission promotes to attack-move (`0x006FFC09..0x006FFC1E`).
pub fn terrain_object_feedback(
    sim: &crate::sim::world::Simulation,
    actor_id: u64,
    terrain_id: u64,
    forced: bool,
    selected_count: usize,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<CursorFeedbackKind> {
    // Phobos `TechnoClass_WhatAction_PassableTerrain` (0x7002E9): a
    // controllable current-player Techno over a passable Terrain object
    // answers Move unless this is a force-fire query. The stock attack
    // action and Infantry weapon answers never run before that.
    if !forced
        && let Some(rules) = rules
        && rules.phobos()
        && let Some(terrain) = sim.terrain_objects().get(terrain_id)
        && let Some(ty) =
            rules.terrain_object_type_case_insensitive(sim.interner().resolve(terrain.type_ref()))
        && ty.is_passable(
            rules.general.tibtree_is_passable,
            rules.general.terrain_is_passable,
        )
    {
        return Some(CursorFeedbackKind::Move);
    }
    let target = combat::TargetKind::Entity(terrain_id);
    let action = super::context_order::attack_action(
        sim,
        rules?,
        actor_id,
        &target,
        forced,
        overlay_registry,
    );
    let kind = action_feedback(
        sim,
        actor_id,
        &target,
        action,
        selected_count,
        rules,
        overlay_registry,
    )
    .unwrap_or(CursorFeedbackKind::Default);
    let is_ivan = sim
        .entities()
        .get(actor_id)
        .and_then(|actor| rules.and_then(|r| sim.interner().object_type(actor.type_ref(), r)))
        .is_some_and(|object| object.ivan);
    Some(
        infantry_weapon_feedback(sim, rules, actor_id, terrain_id, kind).unwrap_or_else(|| {
            ivan_attack_feedback(kind, is_ivan, || {
                rules.is_none_or(|rules| {
                    super::context_order::ivan_bomb_object_refused(sim, rules, terrain_id)
                })
            })
        }),
    )
}

/// Techno What_Action on a Cell's unforced Attack rung
/// ([`Simulation::cell_attack_rung_admits`]) precedes its Shift and Move
/// rungs, so it answers under every chord but Ctrl (the forced rung above)
/// and Ctrl+Alt. Its tail is the forced shot's; an answer other than Attack
/// or a healing Unit's AttackSupport (the arrow, `0x007404FD`) falls through
/// to the Move rungs. Foot's shroud wrapper comes after it
/// ([`ActionQuery::foot_cell_shroud_feedback`]).
///
/// [`Simulation::cell_attack_rung_admits`]: crate::sim::world::Simulation::cell_attack_rung_admits
fn unforced_cell_attack_feedback(
    query: &ActionQuery<'_>,
    id: u64,
    cell: (u16, u16),
) -> Option<CursorFeedbackKind> {
    use crate::app::input::context_order::OrderModifier;
    let fog_viewer = query
        .viewer
        .filter(|_| query.mouse_over && !query.full_visibility);
    if matches!(
        query.modifier,
        OrderModifier::ForceFire | OrderModifier::GuardArea
    ) || !query
        .sim
        .cell_attack_rung_admits(fog_viewer, id, cell, query.rules?, query.overlays)
    {
        return None;
    }
    let target = combat::TargetKind::Cell(cell.0, cell.1);
    // The arrow here is a healing Unit's AttackSupport, which stops the rungs.
    match force_fire_feedback(
        query.sim,
        id,
        &target,
        query.selected.len(),
        query.rules,
        query.overlays,
    )? {
        Some(
            feedback @ (CursorFeedbackKind::EnemyUnit
            | CursorFeedbackKind::EnemyOutOfRange
            | CursorFeedbackKind::GuardArea
            | CursorFeedbackKind::Default),
        ) => Some(feedback),
        _ => None,
    }
}

fn empty_cell_cursor(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    viewer: Option<crate::sim::intern::InternedId>,
    best_id: Option<u64>,
    cell: (u16, u16),
    deck_level: Option<i16>,
    modifier: crate::app::input::context_order::OrderModifier,
    order_mode: crate::app::types::OrderMode,
    mouse_over: bool,
) -> CursorFeedbackKind {
    use crate::sim::world::MoveAction;
    if modifier == super::context_order::OrderModifier::GuardArea
        && let (Some(rules), Some(id)) = (rules, best_id)
        && super::context_order::cell_guard_area_action(sim, rules, id, viewer, cell)
    {
        return CursorFeedbackKind::GuardArea;
    }
    let action = what_action_on_cell(
        sim, viewer, best_id, cell, deck_level, modifier, rules, mouse_over,
    );
    match action {
        MoveAction::None => return CursorFeedbackKind::Default,
        MoveAction::NoMove => return CursorFeedbackKind::Invalid,
        MoveAction::EnterTunnel => return CursorFeedbackKind::EnterTunnel,
        MoveAction::Move | MoveAction::Harvest => {}
    }
    // The one resolved object's harvest rungs, not the whole selection's.
    if action == MoveAction::Harvest {
        return CursorFeedbackKind::Harvest;
    }
    let shrouded =
        viewer.is_some_and(|viewer| sim.clicked_cell_is_shrouded(viewer, cell) == Ok(true));
    // Building447563..4475EE: an UndeploysInto resource gatherer/destination
    //shows Harvest over mapped Tiberium land; its click still archives + sells.
    let refinery_harvest = !shrouded
        && best_id.is_some_and(|id| {
            sim.entities().get(id).is_some_and(|entity| {
                entity.category().is_structure()
                    && rules
                        .and_then(|rules| sim.interner().object_type(entity.type_ref(), rules))
                        .is_some_and(|object| {
                            object.undeploys_into.is_some()
                                && object.resource_gatherer
                                && object.resource_destination
                        })
                    && sim.resolved_terrain().is_some_and(|terrain| {
                        let cells =
                            crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                        cells.land_type(cells.lookup((cell.0 as i16, cell.1 as i16))) == 5
                    })
            })
        });
    if refinery_harvest {
        return CursorFeedbackKind::Harvest;
    }
    move_action_feedback(MoveAction::Move, modifier, order_mode)
}

/// A Move rung's answer as the cursor shows it: 0 the arrow, NoMove its row,
/// and Move attack-move while the attack-move chord or mode is active.
fn move_action_feedback(
    action: crate::sim::world::MoveAction,
    modifier: crate::app::input::context_order::OrderModifier,
    order_mode: crate::app::types::OrderMode,
) -> CursorFeedbackKind {
    use crate::app::types::OrderMode;
    use crate::sim::world::MoveAction;
    match (action, order_mode) {
        (MoveAction::None, _) => CursorFeedbackKind::Default,
        (MoveAction::NoMove, _) => CursorFeedbackKind::Invalid,
        (MoveAction::Harvest, _) => CursorFeedbackKind::Harvest,
        (MoveAction::EnterTunnel, _) => CursorFeedbackKind::EnterTunnel,
        (MoveAction::Move, OrderMode::Move)
            if modifier == super::context_order::OrderModifier::AttackMove =>
        {
            CursorFeedbackKind::AttackMove
        }
        (MoveAction::Move, OrderMode::Move) => CursorFeedbackKind::Move,
        (MoveAction::Move, OrderMode::AttackMove) => CursorFeedbackKind::AttackMove,
    }
}

/// The resolved object's What_Action on an empty Cell. The cursor update
/// asks it with `mouse_over`: DetermineAction (`0x00692610`) from
/// `0x0069300B` sets the mouse-over argument, so the sim's
/// [`Simulation::cell_move_action`] never asks Can_Enter_Cell there and a
/// Cell the click will redirect shows Move. The radar asks without it
/// (`0x00653C9A`). A selected UndeploysInto building drops that argument and
/// asks Can_Enter_Cell even here (`0x004475A0`).
/// Without a local House, a resolved object or rules, or for a query the sim
/// cannot answer (no map cells), the cursor keeps Move: VERA-internal, as a
/// live gamemd session always has a map and a selection here.
///
/// [`Simulation::cell_move_action`]: crate::sim::world::Simulation::cell_move_action
fn what_action_on_cell(
    sim: &crate::sim::world::Simulation,
    viewer: Option<crate::sim::intern::InternedId>,
    best_id: Option<u64>,
    cell: (u16, u16),
    deck_level: Option<i16>,
    modifier: crate::app::input::context_order::OrderModifier,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    mouse_over: bool,
) -> crate::sim::world::MoveAction {
    use crate::sim::world::{CellActionQuery, MoveAction};
    // gamemd only asks the selected object's What_Action when a selection exists:
    // `DisplayClass__DetermineAction @ 0x00692610` returns the vtable `+0x70` answer
    // from inside `if (g_CurrentObjects_Count != 0)`, so hovering a bare Cell with an
    // empty selection yields no action and keeps the plain arrow.
    let Some(id) = best_id else {
        return MoveAction::None;
    };
    let (Some(viewer), Some(rules)) = (viewer, rules) else {
        return MoveAction::Move;
    };
    let query = CellActionQuery {
        mouse_over,
        shift: modifier == crate::app::input::context_order::OrderModifier::Shift,
    };
    sim.cell_move_action_at_level_with(
        &sim.control_projection(),
        viewer,
        id,
        cell,
        deck_level,
        query,
        rules,
    )
    .unwrap_or(MoveAction::Move)
}

/// Determine the cursor feedback kind for a hover target, checking ObjectType
/// capability flags from rules.ini before falling back to the generic attack/select logic.
///
/// The original engine picks a single "best" selected object
/// ([`select_best_for_action`], `SelectBestObjectForAction`) and uses that
/// object's `What_Action_OnObject` to determine the cursor for the entire
/// group.
///
/// Priority (highest first):
/// 1. Self-hover: deploy/unload capabilities or an own factory's primary action.
/// 2. Infantry class capabilities, then admitted weapon cursor overrides.
/// 3. Engineer capturing: selected Engineer hovering capturable enemy building.
/// 4. Engineer repairing: selected Engineer hovering damaged friendly building.
/// 5. Entry (Enter/NoEnter): a Unit's Select over a friendly building whose
///    CAN_LOAD admits it, an Infantryman's over a Grinder, either's over a
///    friendly passenger carrier, and an Aircraft's NoEnter over a
///    `UnitRepair=` building.
/// 6. Infantry garrisoning: selected Occupier infantry hovering friendly CanBeOccupied building.
/// 7. Admitted friendly Attack: consume the shared Techno grant and class action.
/// 9. Generic friendly/enemy/in-range/out-of-range fallback.
///
/// The Ares hooks on these rungs write their cursors into `overrides`, the
/// query's table ([`super::ares_cursor::CursorOverrides`]).
pub(super) fn capability_cursor_for_hover(
    sim: &crate::sim::world::Simulation,
    selected: &[u64],
    best_id: Option<u64>,
    hover: &crate::app::input::entity_pick::HoverTargetKindWithId,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    modifier: super::context_order::OrderModifier,
    force_move_key: bool,
    planning: bool,
    overrides: &mut super::ares_cursor::CursorOverrides,
) -> CursorFeedbackKind {
    use super::context_order::OrderModifier;
    // Ares hooks at the head of each class What_Action over an object: an
    // EMP'd deployer answers NoDeploy over himself, and a Deactivated cursor
    // owner answers GetDeactivatedAction alone.
    if let (Some(actor), Some(rules)) = (best_id, rules)
        && super::context_order::ares_emp_deployer_refuses_itself(
            sim,
            rules,
            actor,
            hover.stable_id,
        )
    {
        return CursorFeedbackKind::NoDeploy;
    }
    if let (Some(actor), Some(rules)) = (best_id, rules)
        && let Some(action) = super::context_order::ares_deactivated_action(
            sim,
            rules,
            selected,
            actor,
            hover.stable_id,
        )
    {
        use super::context_order::AresDeactivatedAction;
        return match action {
            AresDeactivatedAction::Detonate => CursorFeedbackKind::Detonate,
            AresDeactivatedAction::Select => CursorFeedbackKind::Select,
            AresDeactivatedAction::None => CursorFeedbackKind::Default,
        };
    }
    // Ares 3.0 100171B0 (hook 0x44725F): Building What_Action answers Enter
    // before Techno What_Action when the building's occupants may traverse
    // into the hovered one (canTraverseTo 10011690).
    if let (Some(best_id), Some(rules)) = (best_id, rules)
        && super::context_order::ares_trench_enter(sim, rules, best_id, hover.stable_id)
    {
        return CursorFeedbackKind::Enter;
    }
    // Attached-bomb self-detonation precedes Shift toggle-select across all
    // unit, infantry, aircraft, and structure categories; Engineer disarm,
    // healer infantry self-guard, and healer vehicle self-select override it.
    let detonates = rules.is_some_and(|rules| {
        super::context_order::self_detonates(sim, rules, selected, hover.stable_id)
    });
    let key_action = rules.and_then(|rules| {
        super::context_order::object_key_action(
            sim,
            rules,
            best_id?,
            hover.stable_id,
            Some(hover.stable_id),
            modifier,
            force_move_key,
        )
    });
    if key_action == Some(super::context_order::ObjectKeyAction::ToggleSelect) && !detonates {
        return CursorFeedbackKind::Select;
    }

    let viewer = sim.session().current_house();
    let control = sim.control_projection();
    if let Some(kind) = unit_repair_feedback(
        sim,
        selected,
        best_id,
        hover,
        rules,
        viewer,
        modifier,
        force_move_key,
        detonates,
        overrides,
    ) {
        return kind;
    }

    let hovered_entity = sim.entities().get(hover.stable_id);
    let hovered_obj = rules
        .and_then(|r| hovered_entity.and_then(|e| sim.interner().object_type(e.type_ref(), r)));

    // Infantry51E462's disarm prefix precedes self post-processing too.
    if let Some(actor) = best_id.and_then(|id| sim.entities().get(id))
        && actor.category().is_infantry()
        && control.can_order(actor.owner())
        && rules
            .and_then(|rules| sim.interner().object_type(actor.type_ref(), rules))
            .is_some_and(|object| object.engineer)
        && hovered_entity.is_some_and(|_| sim.has_bomb(hover.stable_id))
        // Ares hook 0x51E488 (10056C00): an undetachable bomb is skipped.
        && rules.is_some_and(|rules| sim.bomb_detachable(hover.stable_id, rules))
        && sim.bomb_seen_by(hover.stable_id, actor.owner())
    {
        return CursorFeedbackKind::DisarmBomb;
    }

    // Infantry's healer self arm (`0x0051E748`) follows the Engineer's
    // DisarmBomb and replaces Foot's Detonate and self answers. Over itself
    // the lone selected object answers Self (`0x007000B9`) before Ctrl can
    // force the Attack a healing Engineer refuses.
    if best_id == Some(hover.stable_id)
        && let Some(rules) = rules
        && super::context_order::healer_guards_itself(
            sim,
            &control,
            rules,
            hover.stable_id,
            selected != [hover.stable_id]
                && super::context_order::ctrl_forces_attack_rung(modifier, key_action),
        )
    {
        return CursorFeedbackKind::GuardArea;
    }

    if detonates {
        return CursorFeedbackKind::Detonate;
    }

    // Techno7000B9's self action precedes Ctrl/Alt. All self consumers share
    // admission with click/deploy-key, including loaded mobile transports.
    if selected == [hover.stable_id]
        && let (Some(rules), Some(entity), Some(viewer)) = (rules, hovered_entity, viewer)
        && super::transport_orders::can_order_self(&control, entity, viewer)
        && !sim.entities().berserk_is_active(hover.stable_id)
        && !sim.entities().is_warped_out(hover.stable_id)
    {
        if super::context_order::self_click_command(
            sim,
            rules,
            overlay_registry,
            viewer,
            selected,
            Some(hover),
            planning,
        )
        .is_some()
        {
            return CursorFeedbackKind::Deploy;
        }
        if super::context_order::self_answers_no_deploy(
            sim,
            rules,
            overlay_registry,
            viewer,
            selected,
            hover,
            planning,
        ) {
            return CursorFeedbackKind::NoDeploy;
        }

        // Aircraft417DCD..417DF4: the Self (4) of an Aircraft carrying no
        // passengers (+0x114) is 0, the arrow.
        let empty_aircraft = entity.category().is_aircraft()
            && entity
                .passenger_role()
                .cargo()
                .is_none_or(|cargo| cargo.count() == 0);
        return if entity.category().is_structure() || empty_aircraft {
            CursorFeedbackKind::Default
        } else {
            CursorFeedbackKind::Invalid
        };
    }

    // The caller already resolved the single object whose action drives the
    // cursor for the whole selection, matching gamemd's DetermineAction. A
    // single selected object over itself takes the self action (4,
    // `TechnoClass::What_Action_OnObject`), never IvanBomb.
    let single_self = selected.len() == 1 && selected[0] == hover.stable_id;
    let best_is_ivan = !single_self
        && best_id
            .and_then(|id| sim.entities().get(id))
            .and_then(|e| rules.and_then(|r| sim.interner().object_type(e.type_ref(), r)))
            .is_some_and(|obj| obj.ivan);
    if let Some(best_id) = best_id
        && let (Some(sel_entity), Some(_)) = (
            sim.entities().get(best_id),
            sim.entities()
                .get(best_id)
                .and_then(|e| rules.and_then(|r| sim.interner().object_type(e.type_ref(), r))),
        )
    {
        // Object51E3B0 hut arm returns action29/32 unconditionally;
        // Display4AAE90 selects Repair/NoRepair, independently of owner.
        if matches!(
            hover.kind,
            HoverTargetKind::FriendlyStructure | HoverTargetKind::EnemyStructure
        ) && let Some(action) = rules.and_then(|rules| {
            sim.engineer_building_action(sel_entity.stable_id(), hover.stable_id, rules)
        }) {
            return match action {
                crate::sim::world::EngineerBuildingAction::Repair(valid) => {
                    // Ares 10025420 (hook 0x51E635): a rubble's GRepair
                    // shows RepairTrench (0x5E).
                    if valid
                        && rules.is_some_and(|rules| {
                            rules.ares()
                                && sim.ares_engineer_repairs_rubble(
                                    sel_entity.stable_id(),
                                    hover.stable_id,
                                    rules,
                                )
                        })
                    {
                        overrides.set_cursor(
                            crate::rules::ares_mouse_cursor::index::REPAIR_TRENCH,
                            super::ares_cursor::action::GREPAIR,
                        );
                    }
                    CursorFeedbackKind::RepairAction(valid)
                }
                crate::sim::world::EngineerBuildingAction::Damage => {
                    // Ares 10025550 (hook 0x51E5E1): EngineerDamage (0x57).
                    overrides.set_cursor(
                        crate::rules::ares_mouse_cursor::index::ENGINEER_DAMAGE,
                        super::ares_cursor::action::DAMAGE,
                    );
                    CursorFeedbackKind::EngineerDamage
                }
                crate::sim::world::EngineerBuildingAction::Capture => {
                    overrides.note_capture();
                    CursorFeedbackKind::Enter
                }
                crate::sim::world::EngineerBuildingAction::EnterHospital => {
                    CursorFeedbackKind::Enter
                }
                crate::sim::world::EngineerBuildingAction::EnterGrinder => {
                    CursorFeedbackKind::Grind
                }
                crate::sim::world::EngineerBuildingAction::NoEnter => CursorFeedbackKind::NoEnter,
            };
        }

        let is_infantry = sel_entity.category().is_infantry();

        // 4b. Infantry garrison precedes vehicle theft, hospital, armory,
        //     transport, and grinder entry actions.
        if is_infantry
            && rules.is_some_and(|rules| {
                super::context_order::infantry_garrisons(
                    sim,
                    rules,
                    best_id,
                    hover.stable_id,
                    modifier,
                    force_move_key,
                )
            })
        {
            overrides.note_capture();
            return CursorFeedbackKind::Enter;
        }

        if rules.is_some_and(|rules| {
            super::context_order::vehicle_capture_action(
                sim,
                &control,
                rules,
                best_id,
                hover.stable_id,
                modifier,
                force_move_key,
            )
        }) {
            if rules.is_some_and(|rules| rules.ares()) {
                overrides.set_cursor(
                    crate::rules::ares_mouse_cursor::index::TAKE_VEHICLE,
                    super::ares_cursor::action::CAPTURE,
                );
            }
            overrides.note_capture();
            return CursorFeedbackKind::Enter;
        }

        if rules.is_some_and(|rules| {
            super::context_order::stock_vehicle_thief_selects(
                sim,
                &control,
                rules,
                best_id,
                hover.stable_id,
                modifier,
                force_move_key,
            )
        }) {
            return CursorFeedbackKind::Select;
        }

        // 5. Entry: a Unit's Select over a friendly building it may enter
        //    (refinery, Service Depot, Tank Bunker, Grinder; in RA2 mode
        //    any base action that reaches it, Alt's Move included), an Infantryman's
        //    over a Grinding= building, either's over a friendly passenger
        //    carrier, Alt's Move included, an Aircraft's NoEnter over a
        //    UnitRepair= building and a Carryall's Tote over a Unit
        //    (`context_order::entry_action`).
        if let Some(action) = rules.and_then(|rules| {
            super::context_order::hovered_entry_action(
                sim,
                &control,
                rules,
                best_id,
                hover,
                modifier,
                force_move_key,
                overlay_registry,
            )
        }) {
            return match action {
                crate::sim::world::EntryClickAction::NoEnter => CursorFeedbackKind::NoEnter,
                crate::sim::world::EntryClickAction::Grind => CursorFeedbackKind::Grind,
                crate::sim::world::EntryClickAction::Enter
                | crate::sim::world::EntryClickAction::FuelDock { .. } => CursorFeedbackKind::Enter,
                crate::sim::world::EntryClickAction::Tote => CursorFeedbackKind::Tote,
                crate::sim::world::EntryClickAction::Nothing => CursorFeedbackKind::Default,
            };
        }

        if key_action == Some(super::context_order::ObjectKeyAction::GuardArea) {
            return CursorFeedbackKind::GuardArea;
        }
        if key_action == Some(super::context_order::ObjectKeyAction::Move)
            && let Some(rules) = rules
        {
            return key_move_feedback(sim, rules, best_id, hover.stable_id);
        }
        if key_action == Some(super::context_order::ObjectKeyAction::NoMove) {
            return CursorFeedbackKind::Invalid;
        }
        // Ctrl+Alt's refused key rungs leave Ctrl forcing the attack rung
        // (`0x00700191..0x0070021A`).
        if modifier == OrderModifier::ForceFire
            || (modifier == OrderModifier::GuardArea && key_action.is_none())
        {
            if let Some(kind) = force_fire_feedback(
                sim,
                best_id,
                &combat::TargetKind::Entity(hover.stable_id),
                selected.len(),
                rules,
                overlay_registry,
            ) {
                let kind = kind.unwrap_or(CursorFeedbackKind::Default);
                return infantry_weapon_feedback(sim, rules, best_id, hover.stable_id, kind)
                    .unwrap_or_else(|| {
                        ivan_attack_feedback(kind, best_is_ivan, || {
                            !hovered_entity.is_some_and(|target| {
                                !super::context_order::ivan_bomb_refused(
                                    target,
                                    hovered_obj,
                                    sim.has_bomb(target.stable_id()),
                                )
                            })
                        })
                    });
            }
        }

        // Native garrison precedes C4, which precedes the late infiltration
        // arm. C4 can terminate with ordinary Attack, not just Sabotage.
        // Both need the Attack the click's arms need too.
        let arm_attacks = rules.is_some_and(|rules| {
            super::context_order::infantry_arm_attacks(
                sim,
                rules,
                best_id,
                hover.stable_id,
                modifier,
                force_move_key,
                overlay_registry,
            )
        });
        let c4_action = rules.and_then(|rules| {
            super::context_order::infantry_c4_action(sim, rules, best_id, hover, arm_attacks)
        });
        if c4_action == Some(super::context_order::InfantryC4Action::Sabotage) {
            return CursorFeedbackKind::Demolish;
        }
        if c4_action.is_none()
            && arm_attacks
            && matches!(
                hover.kind,
                HoverTargetKind::FriendlyStructure | HoverTargetKind::EnemyStructure
            )
            && rules.is_some_and(|rules| {
                sim.infiltrator_building_action(best_id, hover.stable_id, rules)
            })
        {
            // Ares 10025FC0 (hook 0x51EE6B): Cursor.Spy or Sabotage.
            if let Some(rules) = rules {
                super::ares_cursor::infiltration(sim, rules, best_id, hover.stable_id, overrides);
            }
            return CursorFeedbackKind::Enter;
        }

        // 7. Consume the admitted action, including AttackFriendlies and the
        //    qualified weapon grants. Infantry51EB24..7E's Ivan consumer does
        //    not require AttackCursorOnFriendlies a second time. A lone
        //    selected object over itself takes its self action first.
        if !single_self
            && matches!(
                hover.kind,
                HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
            )
            && let Some(rules) = rules
            && super::context_order::attack_action(
                sim,
                rules,
                best_id,
                &combat::TargetKind::Entity(hover.stable_id),
                false,
                overlay_registry,
            ) == super::context_order::AttackAction::Attack
        {
            let in_range = attack_cursor_is_in_range(
                sim,
                best_id,
                &combat::TargetKind::Entity(hover.stable_id),
                selected.len(),
                Some(rules),
                overlay_registry,
            );
            let kind = if in_range {
                if hover.kind == HoverTargetKind::FriendlyUnit {
                    CursorFeedbackKind::EnemyUnit
                } else {
                    CursorFeedbackKind::EnemyStructure
                }
            } else {
                CursorFeedbackKind::EnemyOutOfRange
            };
            return infantry_weapon_feedback(sim, Some(rules), best_id, hover.stable_id, kind)
                .unwrap_or_else(|| {
                    ivan_attack_feedback(kind, best_is_ivan, || {
                        !hovered_entity.is_some_and(|target| {
                            !super::context_order::ivan_bomb_refused(
                                target,
                                hovered_obj,
                                sim.has_bomb(target.stable_id()),
                            )
                        })
                    })
                });
        }
    }

    // 9. Generic fallback.
    //
    // A selected object under the cursor of a larger selection takes
    // Techno's tail, whose 0 over a selected object (`0x007005BF`) the class
    // tails answer: NoMove for a player's Unit or Infantryman it may control
    // (`0x007403EB`, `0x0051F05E`), an Aircraft's Cell action (`0x00417D7C`)
    // and a Building's 0 (`0x0044750D`). The click dispatches the same
    // answer ([`super::context_order::attack_action`]).
    match hover.kind {
        HoverTargetKind::FriendlyUnit
        | HoverTargetKind::FriendlyStructure
        | HoverTargetKind::EnemyUnit
        | HoverTargetKind::EnemyStructure => {
            // The cursor owner's class tail is shared with click dispatch
            // ([`super::context_order::object_action_answers_friendly`]).
            // Another allied House is not an own-object Select: Techno70059B
            // answers 0, which Unit7403EB and Infantry51F05E turn into
            // NoMove and a Building keeps. Ivan's admitted Attack was handled
            // above; its refused attack still follows the shared
            // Select/NoMove tail instead of inventing one.
            let friendly = matches!(
                hover.kind,
                HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
            );
            if friendly
                && !best_is_ivan
                && !best_id.is_some_and(|id| {
                    super::context_order::object_action_answers_friendly(
                        sim,
                        selected,
                        id,
                        hover.stable_id,
                    )
                })
            {
                return if hover.kind == HoverTargetKind::FriendlyUnit {
                    CursorFeedbackKind::FriendlyUnit
                } else {
                    CursorFeedbackKind::FriendlyStructure
                };
            }
            if let (Some(rules), Some(id)) = (rules, best_id) {
                use super::context_order::AttackAction;
                match super::context_order::attack_action(
                    sim,
                    rules,
                    id,
                    &combat::TargetKind::Entity(hover.stable_id),
                    false,
                    overlay_registry,
                ) {
                    AttackAction::None | AttackAction::AttackSupport => {
                        return CursorFeedbackKind::Default;
                    }
                    AttackAction::NoMove => return CursorFeedbackKind::Invalid,
                    AttackAction::Select => return CursorFeedbackKind::FriendlyUnit,
                    AttackAction::GuardArea => return CursorFeedbackKind::GuardArea,
                    AttackAction::Rally | AttackAction::Move => return CursorFeedbackKind::Move,
                    AttackAction::Attack => {}
                }
            } else if friendly {
                return if hover.kind == HoverTargetKind::FriendlyUnit {
                    CursorFeedbackKind::FriendlyUnit
                } else {
                    CursorFeedbackKind::FriendlyStructure
                };
            }
            let in_range = best_id.is_some_and(|id| {
                attack_cursor_is_in_range(
                    sim,
                    id,
                    &combat::TargetKind::Entity(hover.stable_id),
                    selected.len(),
                    rules,
                    overlay_registry,
                )
            });
            let kind = if in_range {
                if matches!(
                    hover.kind,
                    HoverTargetKind::FriendlyUnit | HoverTargetKind::EnemyUnit
                ) {
                    CursorFeedbackKind::EnemyUnit
                } else {
                    CursorFeedbackKind::EnemyStructure
                }
            } else {
                CursorFeedbackKind::EnemyOutOfRange
            };
            best_id
                .and_then(|id| infantry_weapon_feedback(sim, rules, id, hover.stable_id, kind))
                .unwrap_or_else(|| {
                    ivan_attack_feedback(kind, best_is_ivan, || {
                        !hovered_entity.is_some_and(|target| {
                            !super::context_order::ivan_bomb_refused(
                                target,
                                hovered_obj,
                                sim.has_bomb(target.stable_id()),
                            )
                        })
                    })
                })
        }
        HoverTargetKind::HiddenEnemy => CursorFeedbackKind::Invalid,
    }
}

/// Alt's Move over the object `target` ([`super::context_order::ObjectKeyAction::Move`]),
/// which a building's factory rungs (`0x0044744E..0x0044750B`) can turn
/// into NoMove.
fn key_move_feedback(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    actor_id: u64,
    target: u64,
) -> CursorFeedbackKind {
    let factory_refuses =
        sim.entities().get(actor_id).is_some_and(|actor| {
            actor.category().is_structure()
        }) && sim
            .building_object_move_action(actor_id, target, rules)
            .is_ok_and(|action| action == crate::sim::world::MoveAction::NoMove);
    if factory_refuses {
        CursorFeedbackKind::Invalid
    } else {
        CursorFeedbackKind::Move
    }
}

/// Techno70F0B0 promotes only Move1/Attack5, never Enter/C4/Select.
fn promote_attack_move_feedback(kind: CursorFeedbackKind, enabled: bool) -> CursorFeedbackKind {
    if enabled
        && matches!(
            kind,
            CursorFeedbackKind::Move
                | CursorFeedbackKind::EnemyUnit
                | CursorFeedbackKind::EnemyStructure
                | CursorFeedbackKind::EnemyOutOfRange
        )
    {
        CursorFeedbackKind::AttackMove
    } else {
        kind
    }
}

/// Infantry51EA59..51EB21, before Ivan. Select the actual weapon for this
/// target (including rank/IFV/naval choice); distance does not bar these rows.
fn infantry_weapon_feedback(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    actor_id: u64,
    target_id: u64,
    base: CursorFeedbackKind,
) -> Option<CursorFeedbackKind> {
    use super::context_order::InfantryAttackAction;
    if !matches!(
        base,
        CursorFeedbackKind::EnemyUnit
            | CursorFeedbackKind::EnemyStructure
            | CursorFeedbackKind::EnemyOutOfRange
    ) {
        return None;
    }
    Some(
        match super::context_order::infantry_attack_action(sim, rules?, actor_id, target_id)? {
            InfantryAttackAction::Attack => base,
            InfantryAttackAction::Sabotage => CursorFeedbackKind::Demolish,
            InfantryAttackAction::WeaponDemolish => CursorFeedbackKind::WeaponDemolish,
            InfantryAttackAction::AirStrike => CursorFeedbackKind::AirStrike,
            InfantryAttackAction::Select => CursorFeedbackKind::Select,
            InfantryAttackAction::Infiltrate => CursorFeedbackKind::Enter,
            InfantryAttackAction::NoMove => CursorFeedbackKind::Invalid,
        },
    )
}

/// The cursor for an empty selection: DetermineAction's no-selection arm
/// (`0x00692673`, entered when the selection count at `[0xA8ECC8]` is 0)
/// resolves the object under the cursor and, once it passes the gate chain —
/// the state byte at `+0x41A`, the type test at `+0x220`, the selectable
/// virtual (vtable `+0x138`) and the state bytes at `+0x6E7`/`+0x3D4` —
/// answers action 7: row 17, the Select cursor (frames 18-30). A hovered own
/// or enemy unit takes that answer in retail, shown side by side; with no
/// object under the cursor the arm falls through to the default arrow, which
/// is what `None` renders.
fn no_selection_cursor(
    hover: Option<&crate::app::input::entity_pick::HoverTargetKindWithId>,
) -> Option<CursorFeedbackKind> {
    match hover.map(|h| h.kind) {
        Some(
            HoverTargetKind::FriendlyUnit
            | HoverTargetKind::EnemyUnit
            | HoverTargetKind::FriendlyStructure
            | HoverTargetKind::EnemyStructure,
        ) => Some(CursorFeedbackKind::Select),
        _ => None,
    }
}

/// The display mapping for a healer's object action
/// ([`super::context_order::healer_object_action`]). Unit's repair rows
/// (Display4AAE90 rows33/17/19) are saved in bunker_attack_action
/// repair_rows. An Infantryman's AttackSupport shows the arrow, and its Heal
/// SetCursorFromAction's row 0x3C (`0x004AB45A`).
///
/// With `ares` the healer arms (`1004E5A0` at `0x73FDBD`, `1004E2E0` at
/// `0x51E710`) set InfantryHeal (0x5A) over an Organic or Infantry target and
/// UnitRepair (0x5B) otherwise: a Unit's GRepair (0x1D) takes the override, an
/// Infantryman's Heal (0x1B) shows it.
#[allow(clippy::too_many_arguments)]
fn unit_repair_feedback(
    sim: &crate::sim::world::Simulation,
    selected: &[u64],
    best_id: Option<u64>,
    hover: &crate::app::input::entity_pick::HoverTargetKindWithId,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    issuing_house: Option<crate::sim::intern::InternedId>,
    modifier: super::context_order::OrderModifier,
    force_move_key: bool,
    detonates: bool,
    overrides: &mut super::ares_cursor::CursorOverrides,
) -> Option<CursorFeedbackKind> {
    use super::context_order::HealerAction;
    use crate::sim::world::{InfantryHealAction, UnitRepairAction};
    let self_unit_detonate = detonates
        && selected == [hover.stable_id]
        && best_id == Some(hover.stable_id)
        && sim
            .entities()
            .get(hover.stable_id)
            .is_some_and(|entity| entity.category().is_unit());
    if (selected == [hover.stable_id] && !self_unit_detonate)
        || hover.kind == HoverTargetKind::HiddenEnemy
    {
        return None;
    }
    let id = best_id?;
    let rules = rules?;
    let house = issuing_house?;
    let effective_modifier = if self_unit_detonate {
        super::context_order::OrderModifier::Normal
    } else {
        modifier
    };
    let heal_cursor = |organic: bool| {
        if organic {
            crate::rules::ares_mouse_cursor::index::INFANTRY_HEAL
        } else {
            crate::rules::ares_mouse_cursor::index::UNIT_REPAIR
        }
    };
    Some(
        match super::context_order::healer_object_action(
            sim,
            rules,
            id,
            hover.stable_id,
            house,
            effective_modifier,
            force_move_key,
        )? {
            HealerAction::Unit(UnitRepairAction::Repair) => {
                if rules.ares() {
                    let organic = sim.entities().get(hover.stable_id).is_some_and(|target| {
                        target.category().is_infantry()
                            || sim
                                .interner()
                                .object_type(target.type_ref(), rules)
                                .is_some_and(|object| object.organic)
                    });
                    overrides.set_cursor(heal_cursor(organic), super::ares_cursor::action::GREPAIR);
                }
                CursorFeedbackKind::RepairAction(true)
            }
            HealerAction::Unit(UnitRepairAction::Select)
            | HealerAction::Infantry(InfantryHealAction::Select) => {
                CursorFeedbackKind::FriendlyUnit
            }
            HealerAction::Unit(UnitRepairAction::Move) => CursorFeedbackKind::Invalid,
            HealerAction::Infantry(InfantryHealAction::AttackSupport) => {
                CursorFeedbackKind::Default
            }
            HealerAction::Infantry(InfantryHealAction::Heal { organic }) if rules.ares() => {
                CursorFeedbackKind::AresAction(u16::try_from(heal_cursor(organic)).ok()?)
            }
            HealerAction::Infantry(InfantryHealAction::Heal { .. }) => CursorFeedbackKind::Heal,
        },
    )
}

/// `InfantryClass::What_Action_OnObject` (`0x0051EB24..0x0051EB7E`) for a
/// Crazy Ivan (`Ivan=`) whose action is Attack: IvanBomb unless `refused`
/// ([`super::context_order::ivan_bomb_refused`]). A shot
/// ILLEGAL to him, such as one at a target that already carries a bomb
/// (`0x006FCBAD`), never reaches it unforced: [`super::context_order::attack_action`]
/// answers the Techno tail there.
fn ivan_attack_feedback(
    kind: CursorFeedbackKind,
    selector_is_ivan: bool,
    refused: impl FnOnce() -> bool,
) -> CursorFeedbackKind {
    let attack = matches!(
        kind,
        CursorFeedbackKind::EnemyUnit
            | CursorFeedbackKind::EnemyStructure
            | CursorFeedbackKind::EnemyOutOfRange
    );
    if !selector_is_ivan || !attack {
        return kind;
    }
    // The Crazy Ivan's arm itself (`0x0051EB24`,
    // [`super::context_order::ivan_bomb_refused`]): IvanBomb, or NoIvanBomb
    // (NoMove's row).
    if refused() {
        CursorFeedbackKind::NoIvanBomb
    } else {
        CursorFeedbackKind::IvanBomb
    }
}

/// Ordinary Display attack arm (`gamemd` 0x004AB4EE..0x004AB54B): row20
/// requires one selected Techno and its CanFireAtTarget verdict; otherwise row21.
/// Display4AAE90 resolves valid empty ground to CellClass* at4AAFF1, so both
/// Cell and Object targets participate. Native evidence:
/// tools/spatial_oracle/bunker_attack_action.json (full Display entry plus
/// selected-count controls; range verdict supplied, not range arithmetic).
fn attack_cursor_is_in_range(
    sim: &crate::sim::world::Simulation,
    actor_id: u64,
    target: &combat::TargetKind,
    selected_count: usize,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    selected_count == 1
        && super::context_order::resolved_unit_in_range(
            sim,
            actor_id,
            target,
            rules,
            sim.resolved_terrain(),
            overlay_registry,
            Some(target),
        )
}

/// Ctrl action feedback. Outer None retains an unarmed receiver's fallback,
/// and a rejected Cell attack rung's movement tail (`0x00700AB7`);
/// Some(None) is native Action0 and preserves the default arrow.
fn force_fire_feedback(
    sim: &crate::sim::world::Simulation,
    actor_id: u64,
    target: &combat::TargetKind,
    selected_count: usize,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<Option<CursorFeedbackKind>> {
    use super::context_order::{AttackAction, armed_action};
    let action = armed_action(sim, rules?, actor_id, target, true, overlay_registry)?;
    if action == AttackAction::None && matches!(target, combat::TargetKind::Cell(..)) {
        // The rejected attack rung still reaches the Cell movement owner.
        // Techno700AB7..700C08 returns Move for mouse_over=true; the
        // caller resolves that tail, separately from the clicked query.
        return None;
    }
    Some(action_feedback(
        sim,
        actor_id,
        target,
        action,
        selected_count,
        rules,
        overlay_registry,
    ))
}

/// The cursor row of an attack-rung answer; None is Action0, the arrow.
fn action_feedback(
    sim: &crate::sim::world::Simulation,
    actor_id: u64,
    target: &combat::TargetKind,
    action: super::context_order::AttackAction,
    selected_count: usize,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<CursorFeedbackKind> {
    use super::context_order::AttackAction;
    match action {
        AttackAction::None => None,
        AttackAction::NoMove => Some(CursorFeedbackKind::Invalid),
        AttackAction::Rally | AttackAction::Move => Some(CursorFeedbackKind::Move),
        AttackAction::Select => Some(CursorFeedbackKind::FriendlyUnit),
        AttackAction::AttackSupport => Some(CursorFeedbackKind::Default),
        AttackAction::GuardArea => Some(CursorFeedbackKind::GuardArea),
        AttackAction::Attack => Some(
            if attack_cursor_is_in_range(
                sim,
                actor_id,
                target,
                selected_count,
                rules,
                overlay_registry,
            ) {
                CursorFeedbackKind::EnemyUnit
            } else {
                CursorFeedbackKind::EnemyOutOfRange
            },
        ),
    }
}

/// What the object resolver measures its candidates' distance to.
///
/// gamemd's resolver takes a cell *or* an object: with a cell it measures to the
/// cell centre at ground level, with an object to that object's GetCoords.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ActionDistanceTarget {
    /// Cell centre, in cell coordinates.
    CellCentre(u16, u16),
    /// A specific object's GetCoords: a Techno's or a Terrain object's.
    Object(u64),
}

/// `SelectBestObjectForAction @ 0x005353D0`: the one selected object whose
/// action drives the cursor and the click for the whole selection
/// (DisplayClass::DetermineAction `0x00692634`, `0x00692655`). Each object
/// scores (`0x00535435..0x0053549C`):
///   0 — berserk (`+0x298`), so every calm object outranks it;
///   1 — disabled (`vt+0x37C`: EMP, or a Unit's death frames);
///   2 — unarmed (`Is_Armed`, `vt+0x2AC`);
///   3 — an armed building;
///   4 — any other armed object;
///   5 — one whose `GetWeaponDamageValue(-1)` is positive.
///
/// A higher score always wins; an equal one only when strictly nearer. The
/// distance is `Sqrt_Approx` of `(dx² + dz²) + dy²` through ftol
/// (`0x00535532..0x00535557`), from the object's GetCoords (`vt+0x48`) to the
/// cell centre at height 0 when a cell was supplied, else to the target
/// object's GetCoords.
pub fn select_best_for_action(
    sim: &crate::sim::world::Simulation,
    selected: &[u64],
    target: ActionDistanceTarget,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Option<u64> {
    use crate::sim::combat::combat_weapon::{is_armed, weapon_damage_value};
    use crate::sim::movement::ground_pose::object_get_coords;

    let terrain = sim.resolved_terrain();
    let target_point = match target {
        ActionDistanceTarget::CellCentre(cx, cy) => {
            let centre = |cell: u16| i32::from(cell) * 256 + 128;
            [centre(cx), centre(cy), 0]
        }
        ActionDistanceTarget::Object(id) => {
            let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
            let coords = crate::sim::movement::ground_pose::target_get_coords(
                combat::TargetKind::Entity(id),
                sim.entities(),
                sim.voxel_anims(),
                sim.terrain_objects(),
                cells.as_ref(),
            )?;
            [coords.x, coords.y, coords.z]
        }
    };

    let mut best_id: Option<u64> = None;
    let mut best_priority: i32 = -1;
    let mut best_dist = i32::MAX;

    for &sid in selected {
        let Some((entity, status)) = sim.entities().get_with_status(sid) else {
            continue;
        };
        let obj = rules.and_then(|r| sim.interner().object_type(entity.type_ref(), r));
        let priority = if sim.entities().berserk_is_active(sid) {
            0
        } else if sim
            .entities()
            .is_immobilized(sid, sim.session().binary_frame() as i32)
        {
            // Firestorm 2.0's ranker `0x004E86F0` asks Is_Immobilized, which
            // also ranks a webbed infantryman 1 (`0x004D5B10`).
            1
        } else if !obj.zip(rules).is_some_and(|(obj, rules)| {
            is_armed(entity, obj, sim.entities(), rules, sim.interner())
        }) {
            2
        } else if entity.category().is_structure() {
            3
        } else if obj.zip(rules).is_some_and(|(obj, rules)| {
            weapon_damage_value(entity, obj, sim.entities(), rules, sim.interner()) > 0
        }) {
            5
        } else {
            4
        };

        let coords = object_get_coords(entity, status.on_bridge(), terrain);
        let dist = crate::util::native_x87::sqrt_approx_length([
            coords.x.wrapping_sub(target_point[0]),
            coords.z.wrapping_sub(target_point[2]),
            coords.y.wrapping_sub(target_point[1]),
        ]);

        if priority > best_priority || (priority == best_priority && dist < best_dist) {
            best_priority = priority;
            best_dist = dist;
            best_id = Some(sid);
        }
    }
    best_id
}

/// `DisplayClass::SetCursorFromAction @ 0x004AAE90`'s shrouded switch (byte
/// table `0x004AB838`, jump table `0x004AB7D0`, entered at `0x004AB35A`) for
/// the tactical cursor over a Cell its player's map shrouds, as the answer
/// whose main row it draws: Attack (5) takes Move's row 18, Enter, Harvest
/// and Sabotage row 0, and NoMove row 18 when the first selected object's
/// type has MoveToShroud (`0x004AB3EC..0x004AB42B`). Move, GuardArea and
/// attack-move keep their rows. The radar draws the same switch with its
/// mini set ([`crate::app::input::radar::RadarAction::cursor`]).
pub fn shrouded_cell_feedback(
    kind: CursorFeedbackKind,
    lead_moves_to_shroud: bool,
) -> CursorFeedbackKind {
    use CursorFeedbackKind as Kind;
    match kind {
        Kind::EnemyUnit | Kind::EnemyStructure | Kind::EnemyOutOfRange => Kind::Move,
        Kind::Invalid if lead_moves_to_shroud => Kind::Move,
        Kind::Enter | Kind::EnterTunnel | Kind::Harvest | Kind::Demolish => Kind::Default,
        other => other,
    }
}

/// Map a game-state cursor intent to the visual CursorId to display.
/// Returns None for feedback kinds that use procedural visuals instead of a software cursor
/// (e.g. building placement preview).
/// Alias mappings live here: FriendlyUnit→Select, etc.
pub fn cursor_id_for_feedback(kind: CursorFeedbackKind) -> Option<CursorId> {
    match kind {
        CursorFeedbackKind::Default => Some(CursorId::Default),
        // Row 17 — the empty-selection select answer of DetermineAction's
        // no-selection arm (action 7, 0x00692670).
        CursorFeedbackKind::Select => Some(CursorId::Select),
        CursorFeedbackKind::FriendlyUnit | CursorFeedbackKind::FriendlyStructure => {
            Some(CursorId::Select)
        }
        CursorFeedbackKind::Move => Some(CursorId::Move),
        CursorFeedbackKind::AttackMove => Some(CursorId::AttackMove),
        CursorFeedbackKind::GuardArea => Some(CursorId::GuardArea),
        CursorFeedbackKind::EnemyUnit | CursorFeedbackKind::EnemyStructure => {
            Some(CursorId::Attack)
        }
        // Harvest and out-of-range attack share cursor row 21 — the action
        // switch falls through from the attack case straight into the harvest
        // case, so both land on the same row.
        CursorFeedbackKind::EnemyOutOfRange | CursorFeedbackKind::Harvest => {
            Some(CursorId::AttackOutOfRange)
        }
        CursorFeedbackKind::Invalid | CursorFeedbackKind::NoIvanBomb => Some(CursorId::NoMove),
        CursorFeedbackKind::PlaceValid | CursorFeedbackKind::PlaceInvalid => None,
        CursorFeedbackKind::Scroll(dir) => Some(scroll_dir_to_cursor_id(dir)),
        CursorFeedbackKind::ScrollBlocked(dir) => Some(blocked_scroll_dir_to_cursor_id(dir)),
        // Cursor-table row 61, mouse.sha frame 385.
        CursorFeedbackKind::Pan => Some(CursorId::Pan),
        // Rows 62..69, frames 386..393 — a set of their own, NOT the barred
        // edge-scroll rows, which are rows 9..16 / frames 10..17 and carry
        // edge-anchored hotspots instead of centre/centre.
        CursorFeedbackKind::PanBlocked(dir) => Some(pan_dir_to_cursor_id(dir)),
        // The radar's own mini set travels in the payload: its action's row
        // ([`crate::app::input::radar::cursor`]), or the plain arrow mini.
        CursorFeedbackKind::Minimap(id) => Some(id),
        CursorFeedbackKind::Enter | CursorFeedbackKind::EnterTunnel | CursorFeedbackKind::Grind => {
            Some(CursorId::Enter)
        }
        CursorFeedbackKind::NoEnter => Some(CursorId::NoEnter),
        // RESIDUAL (dormant, retail rules set `Carryall=` only on HIND):
        // `SetCursorFromAction @ 0x004AAE90` sends action 0x11 to row 0x3C
        // (`0x004AB45A`, frame 384); VERA draws row 0x36 (frame 329).
        CursorFeedbackKind::Tote => Some(CursorId::Tote),
        // `SetCursorFromAction @ 0x004AAE90` sends Heal (0x1B) to row 0x3C
        // (`0x004AB45A`), the row NoTogglePower draws.
        CursorFeedbackKind::Heal => Some(CursorId::NoTogglePower),
        CursorFeedbackKind::EngineerDamage => Some(CursorId::EngineerRepair),
        CursorFeedbackKind::RepairAction(valid) => Some(if valid {
            CursorId::Repair
        } else {
            CursorId::NoRepair
        }),
        CursorFeedbackKind::Demolish | CursorFeedbackKind::WeaponDemolish => {
            Some(CursorId::Demolish)
        }
        CursorFeedbackKind::AirStrike => Some(CursorId::AirStrike),
        // `DisplayClass::SetCursorFromAction @ 0x004AAE90`: action 0x35 ->
        // row 0x26, action 0x39 -> row 0x3B. NoIvanBomb (0x36) shares
        // NoMove's row 0x13 but retains its distinct input action.
        CursorFeedbackKind::IvanBomb => Some(CursorId::IvanBomb),
        CursorFeedbackKind::DisarmBomb => Some(CursorId::Disarm),
        CursorFeedbackKind::Detonate => Some(CursorId::Demolish),
        CursorFeedbackKind::Deploy => Some(CursorId::Deploy),
        CursorFeedbackKind::NoDeploy => Some(CursorId::NoDeploy),
        // Sidebar repair mode: gamemd's repair-mode arm (DetermineAction
        // 0x006927CD..0x0069280D, the flag at MouseClass+0x11B0) answers
        // action 10 for an own repairable object — row 34, frames 170-189 —
        // and action 15 (NoRepair) otherwise. Row 33 (frames 150-169) is the
        // engineer's hover-repair cursor, RepairAction's row — not this
        // mode's.
        CursorFeedbackKind::RepairMode(valid) => Some(if valid {
            CursorId::EngineerRepair
        } else {
            CursorId::NoRepair
        }),
        CursorFeedbackKind::SellMode(valid) => Some(if valid {
            CursorId::Sell
        } else {
            CursorId::NoSell
        }),
        // Action 0xD, the SellUnit row.
        CursorFeedbackKind::SellUnit => Some(CursorId::SellUnit),
        // Actions 0x21/0x22: rows 0x37 and 0x3C (`0x004AB884` switch).
        CursorFeedbackKind::TogglePower(valid) => Some(if valid {
            CursorId::TogglePower
        } else {
            CursorId::NoTogglePower
        }),
        CursorFeedbackKind::SuperWeaponTarget(id) => Some(id),
        // Row 0x4E: mouse.sha frames 435..449 at rate 4.
        CursorFeedbackKind::PlaceBeacon => Some(CursorId::Beacon),
        CursorFeedbackKind::AresAction(index) => Some(CursorId::Ares { index, mini: false }),
    }
}

fn scroll_dir_to_cursor_id(dir: ScrollDir) -> CursorId {
    match dir {
        ScrollDir::N => CursorId::ScrollN,
        ScrollDir::NE => CursorId::ScrollNE,
        ScrollDir::E => CursorId::ScrollE,
        ScrollDir::SE => CursorId::ScrollSE,
        ScrollDir::S => CursorId::ScrollS,
        ScrollDir::SW => CursorId::ScrollSW,
        ScrollDir::W => CursorId::ScrollW,
        ScrollDir::NW => CursorId::ScrollNW,
    }
}

/// Cursor-table rows 62..69, the right-drag pan's directional variants.
fn pan_dir_to_cursor_id(dir: ScrollDir) -> CursorId {
    match dir {
        ScrollDir::N => CursorId::PanN,
        ScrollDir::NE => CursorId::PanNE,
        ScrollDir::E => CursorId::PanE,
        ScrollDir::SE => CursorId::PanSE,
        ScrollDir::S => CursorId::PanS,
        ScrollDir::SW => CursorId::PanSW,
        ScrollDir::W => CursorId::PanW,
        ScrollDir::NW => CursorId::PanNW,
    }
}

fn blocked_scroll_dir_to_cursor_id(dir: ScrollDir) -> CursorId {
    match dir {
        ScrollDir::N => CursorId::NoMoveN,
        ScrollDir::NE => CursorId::NoMoveNE,
        ScrollDir::E => CursorId::NoMoveE,
        ScrollDir::SE => CursorId::NoMoveSE,
        ScrollDir::S => CursorId::NoMoveS,
        ScrollDir::SW => CursorId::NoMoveSW,
        ScrollDir::W => CursorId::NoMoveW,
        ScrollDir::NW => CursorId::NoMoveNW,
    }
}

/// Phase of the animated software cursor: MouseClass's `CurrentCursor` /
/// `CursorFrame` (+0x5560/+0x5568) and the cursor timer at `0x00ABF2A0`.
///
/// `MouseClass::SetCursor` (`0x005BDC80`) does nothing when the shape and its
/// small flag are unchanged; otherwise it zeroes `CursorFrame` and restarts the
/// timer with the row's rate, so a cursor change restarts its sequence at
/// frame 0. `MouseClass::Action` (`0x005BDDC0`), on every input pass, skips a
/// rate-0 row; once the timer has run out it advances exactly **one** frame
/// (`(CursorFrame + 1) % count`) and restarts the timer from now, so a stall
/// makes the animation lag instead of skipping frames. The timer counts
/// `WallClock__Get16msBucket` (`0x006C8C40`, `timeGetTime() >> 4`) buckets:
/// it starts at the current bucket and runs out when `bucket - start >= rate`,
/// so the first step after a change comes 1..16 ms early against plain
/// milliseconds. In skirmish and campaign gamemd runs that input pass once per
/// `Main_Tick` (`Main__ThrottleFrame` `0x0055E160` polls `GScreenClass::Input`
/// only in network modes), so at slow game speeds a step waits for the next
/// tick; VERA steps on the next drawn frame instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CursorAnimation {
    shape: Option<CursorId>,
    frame: usize,
    /// The 16 ms bucket the cursor timer last started in.
    anchor_bucket: u64,
    /// When the next draw steps the frame; `None` for a still shape.
    next_step_ms: Option<u64>,
}

impl CursorAnimation {
    pub const fn new() -> Self {
        Self {
            shape: None,
            frame: 0,
            anchor_bucket: 0,
            next_step_ms: None,
        }
    }

    /// Resolve the frame index to draw for `id` at `now_ms`, updating the phase.
    pub fn advance(
        &mut self,
        id: CursorId,
        frame_count: usize,
        interval_ms: u64,
        now_ms: u64,
    ) -> usize {
        let now = now_ms / CURSOR_TIMER_UNIT_MS;
        let rate = interval_ms / CURSOR_TIMER_UNIT_MS;
        let animated = frame_count > 1 && rate > 0;
        if self.shape != Some(id) {
            self.shape = Some(id);
            self.frame = 0;
            self.anchor_bucket = now;
            self.next_step_ms = animated.then(|| (now + rate) * CURSOR_TIMER_UNIT_MS);
            return 0;
        }
        if !animated {
            self.next_step_ms = None;
            return 0;
        }
        if now.saturating_sub(self.anchor_bucket) >= rate {
            self.frame = (self.frame + 1) % frame_count;
            self.anchor_bucket = now;
        }
        self.next_step_ms = Some((self.anchor_bucket + rate) * CURSOR_TIMER_UNIT_MS);
        self.frame
    }

    /// The index of the frame of `sequence` to draw for cursor `id` right
    /// now, updating the phase.
    ///
    /// The id is part of the query because the phase is keyed on it: asking
    /// for a different cursor than last frame restarts that cursor's
    /// animation.
    pub fn frame_index(
        &mut self,
        id: CursorId,
        sequence: &SoftwareCursorSequence,
    ) -> Option<usize> {
        if sequence.frames.is_empty() {
            return None;
        }
        let now_ms = cursor_animation_now_ms();
        Some(self.advance(id, sequence.frames.len(), sequence.interval_ms, now_ms))
    }

    /// Whether the drawn cursor's next frame is due: the next draw would
    /// step it.
    pub fn step_due(&self) -> bool {
        self.next_step_ms
            .is_some_and(|next| cursor_animation_now_ms() >= next)
    }
}

fn cursor_animation_now_ms() -> u64 {
    static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    START
        .get_or_init(Instant::now)
        .elapsed()
        .as_millis()
        .try_into()
        .unwrap_or(u64::MAX)
}

/// The cursor `ScrollClass::Action @ 0x006922E0` leaves before the later
/// checks: it runs UpdateMouseScrolling (`0x00692F30`) first, then
/// `TabClass::Action`, whose arrow over the command bar (`0x006D06FD`) and
/// whose path to `RadarClass::AI` through `SidebarClass::Action`
/// (`0x006A7780`) and `PowerClass::AnimationTick` (`0x00640391`) write after
/// it. UpdateMouseScrolling writes the action cursor and the edge arrow only
/// inside its `capture == 0` else-arm: with the capture held, a right-drag pan
/// owns the cursor for as long as it owns the camera, and any other gesture
/// keeps the band's arrow or the last cursor. The edge band follows the
/// whole window, sidebar included. `None` leaves the cursor to later checks.
fn scroll_or_arrow_cursor(
    over_arrow_controls: bool,
    pan: Option<Option<ScrollDir>>,
    captured: Option<Option<CursorFeedbackKind>>,
    edge: Option<(ScrollDir, bool)>,
) -> Option<Option<CursorFeedbackKind>> {
    if over_arrow_controls {
        return Some(Some(CursorFeedbackKind::Default));
    }
    if let Some(blocked) = pan {
        return Some(Some(match blocked {
            Some(dir) => CursorFeedbackKind::PanBlocked(dir),
            None => CursorFeedbackKind::Pan,
        }));
    }
    if let Some(kind) = captured {
        return Some(kind);
    }
    edge.map(|(dir, blocked)| {
        Some(if blocked {
            CursorFeedbackKind::ScrollBlocked(dir)
        } else {
            CursorFeedbackKind::Scroll(dir)
        })
    })
}

/// `TabClass::Action @ 0x006D0680` sets the arrow (`0x006D06FD`) while the
/// mouse is on the command bar, whatever button is held: from the bar's
/// origin (`0xB0FC58`), the tactical view wide and 0x1E of its 32 rows high
/// (`0x006D06BD`).
pub(super) fn command_bar_arrow_hit(
    frame: crate::ui::sidebar::SidebarFrame,
    x: f32,
    y: f32,
) -> bool {
    let (left, top, width, _) = frame.strip();
    crate::ui::sidebar::Rect {
        x: left as f32,
        y: top as f32,
        w: width as f32,
        h: (frame.strip_height_in_frame() * 0x1E / 32) as f32,
    }
    .contains(x, y)
}

/// `RadarClass::AI @ 0x00653850` sets the normal arrow (`SetCursor(0)`)
/// whenever the mouse is over the Diplomacy or Options button
/// (`0x00653865..0x006538F3`), on every pass and with any button held, after
/// the radar's own press drew its row: a radar press dragged onto them shows
/// Whether (`x`, `y`) lies in one of `rects`, placed by `frame`: left and
/// top inclusive, right and bottom exclusive (`0x0065388E..0x006538A9`).
pub fn top_button_hit(
    frame: crate::ui::sidebar::SidebarFrame,
    rects: impl IntoIterator<Item = crate::ui::sidebar::Rect>,
    x: f32,
    y: f32,
) -> bool {
    rects
        .into_iter()
        .any(|rect| frame.rect_to_frame(rect).contains(x, y))
}

#[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for sidebar view hit")]
pub fn current_sidebar_view_hit(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    radar_aperture: impl FnOnce(crate::ui::sidebar::SidebarFrame) -> Option<crate::ui::sidebar::Rect>,
    settings: &RetailOptionsProfile,
) -> bool {
    let frame = crate::app::presentation::sidebar_surface::sidebar_frame(
        platform,
        settings,
        renderer,
        screen,
        sidebar_layout_spec,
    );
    let (cursor_x, cursor_y) = (input.cursor_x(), input.cursor_y());
    // While the touch HUD is active, its floating left column shows only the
    // radar aperture (`column_copy_area`); the rest of the column is live
    // battlefield and must not swallow tactical cursors or superweapon fires.
    #[cfg(any(
        target_os = "android",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    ))]
    if crate::touch_hud::active() {
        return touch_hud_sidebar_view_hit(radar_aperture(frame), cursor_x, cursor_y);
    }
    let _ = radar_aperture;
    sidebar_view_hit(frame, cursor_x, cursor_y)
}

#[cfg(any(
    test,
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
fn touch_hud_sidebar_view_hit(
    radar_area: Option<crate::ui::sidebar::Rect>,
    cursor_x: f32,
    cursor_y: f32,
) -> bool {
    radar_area.is_some_and(|rect| rect.contains(cursor_x, cursor_y))
}

fn sidebar_view_hit(frame: crate::ui::sidebar::SidebarFrame, cursor_x: f32, cursor_y: f32) -> bool {
    // The bottom command-bar surface owns its spacer and unused slots too,
    // even when the bar is closed (#2627). Reuse its frame-space bounds so
    // world cursor queries stop at the same boundary as drawing and clicks.
    let (x, y, w, h) = frame.strip();
    let strip_rect = crate::ui::sidebar::Rect {
        x: x as f32,
        y: y as f32,
        w: w as f32,
        h: h as f32,
    };
    // The sidebar's zone is shifted 10 pixels toward the battlefield (left
    // for the original's column on the right) and stops 10 pixels short of
    // both its ends.
    use crate::ui::sidebar::{Edge, Rect};
    let (x, y, w, h) = frame.column();
    let (x, y, w, h) = (x as f32, y as f32, w as f32, h as f32);
    let (x, y, w, h) = match frame.places().side {
        Edge::Left => (x + 10.0, y + 10.0, w, h - 20.0),
        Edge::Right => (x - 10.0, y + 10.0, w, h - 20.0),
        Edge::Top => (x + 10.0, y + 10.0, w - 20.0, h),
        Edge::Bottom => (x + 10.0, y - 10.0, w - 20.0, h),
    };
    let panel_rect = Rect { x, y, w, h };
    strip_rect.contains(cursor_x, cursor_y) || panel_rect.contains(cursor_x, cursor_y)
}

/// Map a SuperWeaponType `Action=` INI string to its targeting cursor over a
/// revealed cell.
///
/// Action strings come from `[SWType] Action=` in rulesmd.ini. Cursor
/// frame ranges are pre-loaded in `render/cursor_atlas.rs`.
///
/// Returns `None` for `"None"`, actions that map to the default arrow, or any
/// unrecognized string. Caller should fall back to `CursorId::Default`.
pub fn super_weapon_cursor_id(action: &str) -> Option<CursorId> {
    super_weapon_cursor_id_for_cell(action, false)
}

/// Map a SuperWeaponType `Action=` INI string to its targeting cursor, taking
/// shrouded-cell cursor remapping into account.
///
/// Matches case-insensitively so non-canonical action names from custom
/// extension readers also resolve cleanly.
pub fn super_weapon_cursor_id_for_cell(action: &str, shrouded: bool) -> Option<CursorId> {
    let mut buf = [0u8; 32];
    if action.len() > buf.len() {
        return None;
    }
    for (dst, &src) in buf.iter_mut().zip(action.as_bytes()) {
        *dst = src.to_ascii_lowercase();
    }
    let key = std::str::from_utf8(&buf[..action.len()]).ok()?;
    if shrouded {
        return match key {
            "nuke" => Some(CursorId::Nuke),
            "chronosphere" | "chronowarp" | "newchronosphere" | "newchronowarp" => {
                Some(CursorId::Chronosphere)
            }
            "ironcurtain" | "newironcurtain" => Some(CursorId::IronCurtain),
            "lightningstorm" => Some(CursorId::LightningStorm),
            "paradrop" | "amerparadrop" => Some(CursorId::Paradrop),
            "psychicdominator" => Some(CursorId::PsychicDominator),
            "spyplane" => Some(CursorId::SpyPlane),
            "geneticconverter" => Some(CursorId::GeneticMutator),
            "forceshield" => Some(CursorId::ForceShield),
            "noforceshield" => Some(CursorId::NoForceShield),
            "psychicreveal" => Some(CursorId::PsychicReveal),
            "ioncannon" => Some(CursorId::Attack),
            // Shrouded-cell remapping for reused stock non-superweapon actions:
            // Attack shares the Move cursor over shroud; EnterWaypoint falls
            // through to the Beacon cursor; Sell/SellUnit show NoSell; Eaten
            // (the sidebar-repair action) shows NoRepair; NoEnterTunnel shows
            // NoEnter; and actions without a shrouded row return to Default.
            "move" | "attack" => Some(CursorId::Move),
            "nomove" => Some(CursorId::NoMove),
            "noenter" | "noentertunnel" => Some(CursorId::NoEnter),
            "nodeploy" => Some(CursorId::NoDeploy),
            "sell" | "sellunit" | "nosell" => Some(CursorId::NoSell),
            "eaten" | "norepair" | "nogrepair" => Some(CursorId::NoRepair),
            "disarmbomb" => Some(CursorId::Disarm),
            "selectbeacon" => Some(CursorId::Select),
            "guardarea" => Some(CursorId::GuardArea),
            "attackmovenav" | "attackmovetar" => Some(CursorId::AttackMove),
            "placebeacon" | "enterwaypoint" => Some(CursorId::Beacon),
            "tote" | "heal" | "togglepower" | "notogglepower" | "placewaypoint" | "tibsunbug"
            | "enterwaypointmode" | "followwaypoint" | "selectwaypoint" | "loopwaypointpath"
            | "attackwaypoint" | "patrolwaypoint" => Some(CursorId::NoTogglePower),
            _ => None,
        };
    }
    match key {
        "attack" => Some(CursorId::Attack),
        "nuke" => Some(CursorId::Nuke),
        "chronosphere" | "chronowarp" => Some(CursorId::Chronosphere),
        "ironcurtain" => Some(CursorId::IronCurtain),
        // NPatch's patched ReadAction accepts these names for its own animated
        // superweapon cursors. VERA has YR's stock frames only, so it aims with
        // the stock cursor the action replaces.
        // RESIDUAL: NPatch's animated frames need a cursor atlas owner.
        "newironcurtain" => Some(CursorId::IronCurtain),
        "newchronosphere" | "newchronowarp" => Some(CursorId::Chronosphere),
        "lightningstorm" => Some(CursorId::LightningStorm),
        "paradrop" | "amerparadrop" => Some(CursorId::Paradrop),
        "psychicdominator" => Some(CursorId::PsychicDominator),
        "spyplane" => Some(CursorId::SpyPlane),
        "geneticconverter" => Some(CursorId::GeneticMutator),
        "forceshield" => Some(CursorId::ForceShield),
        "noforceshield" => Some(CursorId::NoForceShield),
        "psychicreveal" => Some(CursorId::PsychicReveal),
        // VERA's Tiberian Sun Ion Cannon action (Firestorm 2.0 action 37).
        // RESIDUAL: Firestorm's own ion cursor art is not in YR's mouse
        // shapes, so it aims with the Attack cursor.
        "ioncannon" => Some(CursorId::Attack),
        // Stock action names that vanilla mods borrow for additional
        // superweapons (e.g. a second Iron Curtain using `Action=Tote`) so
        // their action IDs stay unique. Each maps to its exact retail cursor
        // row (including row 60 / NoTogglePower for Tote, Heal, TogglePower,
        // and the waypoint actions, and retail's swapped INI names where
        // `Eaten` selects sidebar repair and `Repair` selects enter/eaten).
        "move" => Some(CursorId::Move),
        "nomove" | "noivanbomb" => Some(CursorId::NoMove),
        "enter" | "capture" | "repair" | "entertunnel" => Some(CursorId::Enter),
        "eaten" => Some(CursorId::EngineerRepair),
        "noenter" => Some(CursorId::NoEnter),
        "self" | "areaattack" => Some(CursorId::Deploy),
        "nodeploy" => Some(CursorId::NoDeploy),
        "harvest" => Some(CursorId::AttackOutOfRange),
        "select" | "toggleselect" | "selectbeacon" => Some(CursorId::Select),
        "grepair" => Some(CursorId::Repair),
        "norepair" | "nogrepair" => Some(CursorId::NoRepair),
        "sell" => Some(CursorId::Sell),
        "sellunit" => Some(CursorId::SellUnit),
        "nosell" => Some(CursorId::NoSell),
        "sabotage" | "detonate" | "detonateall" | "demolish" => Some(CursorId::Demolish),
        "disarmbomb" => Some(CursorId::Disarm),
        "ivanbomb" => Some(CursorId::IvanBomb),
        "tote" | "heal" | "togglepower" | "notogglepower" | "placewaypoint" | "tibsunbug"
        | "enterwaypointmode" | "followwaypoint" | "selectwaypoint" | "loopwaypointpath"
        | "attackwaypoint" | "enterwaypoint" | "patrolwaypoint" => Some(CursorId::NoTogglePower),
        "guardarea" => Some(CursorId::GuardArea),
        "attackmovenav" | "attackmovetar" => Some(CursorId::AttackMove),
        "placebeacon" => Some(CursorId::Beacon),
        "airstrike" => Some(CursorId::AirStrike),
        _ => None,
    }
}

/// The macOS half of the cursor lock, for a pointer that just left the client
/// area: put it back on the nearest point inside and move the game's cursor
/// there, so edge scrolling keeps reading the edge. An active full-screen
/// window below a camera housing does the same for the strip beside the
/// housing, lock or no lock: the pointer would otherwise pass the one row that
/// scrolls north and stand on black, out of the game's sight. True when it
/// did; false when nothing holds the pointer (the lock is off and it left
/// another way, the window is not active, or the platform clips the pointer
/// itself). Presentation-only.
pub fn hold_pointer_in_window(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
) -> bool {
    #[cfg(target_os = "macos")]
    {
        let Some(pointer) = super::mac_pointer::pointer_in_view(&platform.window) else {
            return false;
        };
        let beside_housing = platform.focus.window_active()
            && pointer.in_strip_above(super::mac_pointer::strip_above_full_screen(
                &platform.window,
            ));
        if !platform.pointer.held() && !beside_housing {
            return false;
        }
        let (x, y) = pointer.nearest_inside();
        let position = winit::dpi::LogicalPosition::new(x, y);
        if platform.window.set_cursor_position(position).is_err() {
            return false;
        }
        let physical = position.to_physical::<f64>(platform.window.scale_factor());
        input.set_cursor_from_window_in_screen(
            platform,
            renderer,
            screen,
            physical.x as f32,
            physical.y as f32,
        );
        true
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (platform, renderer, screen, input);
        false
    }
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::ActionDistanceTarget;
    use super::select_best_for_action;
    use super::{
        capability_cursor_for_hover, empty_cell_cursor, force_fire_feedback, super_weapon_cursor_id,
    };
    use crate::app::input::entity_pick::HoverTargetKindWithId;
    use crate::app::types::{CursorFeedbackKind, CursorId, HoverTargetKind};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::world::Simulation;

    #[test]
    fn command_bar_blocks_world_cursor_across_the_whole_strip() {
        let frame = crate::ui::sidebar::SidebarFrame::native(800, 600);
        // Both open and closed bars retain the bottom surface, including the
        // spacer and unused command slots, not just the live button gadgets.
        assert!(super::sidebar_view_hit(frame, 1.0, 568.0));
        assert!(super::sidebar_view_hit(frame, 300.0, 580.0));
        assert!(super::sidebar_view_hit(frame, 580.0, 599.0));
        assert!(!super::sidebar_view_hit(frame, 300.0, 567.0));
        assert!(!super::sidebar_view_hit(frame, 300.0, 600.0));
    }

    #[test]
    fn command_bar_cursor_boundary_tracks_sidebar_scale() {
        let frame = crate::ui::sidebar::SidebarFrame::new(1280, 720, 150);
        assert!(super::sidebar_view_hit(frame, 300.0, 672.0));
        assert!(!super::sidebar_view_hit(frame, 300.0, 671.0));
        assert!(super::sidebar_view_hit(frame, 300.0, 719.0));
        assert!(!super::sidebar_view_hit(frame, 300.0, 720.0));
    }

    #[test]
    fn touch_hud_sidebar_view_hit_blocks_only_radar_not_battlefield_below_it() {
        let radar_area = Some(crate::ui::sidebar::Rect {
            x: 33.0,
            y: 10.5,
            w: 210.0,
            h: 162.0,
        });
        // Inside the visible radar aperture still hits the sidebar.
        assert!(super::touch_hud_sidebar_view_hit(radar_area, 120.0, 90.0));
        // The battlefield directly below the minimap in the floating left
        // column must not hit the sidebar (superweapon cursor & launch stay live).
        assert!(!super::touch_hud_sidebar_view_hit(radar_area, 120.0, 300.0));
        assert!(!super::touch_hud_sidebar_view_hit(radar_area, 120.0, 900.0));
        // Live battlefield margins around the radar box do not hit either.
        assert!(!super::touch_hud_sidebar_view_hit(radar_area, 15.0, 90.0));
        assert!(!super::touch_hud_sidebar_view_hit(radar_area, 250.0, 90.0));
        assert!(!super::touch_hud_sidebar_view_hit(None, 120.0, 90.0));
    }

    /// NoIvanBomb (0x36) draws NoMove's row 19 but stays its own action,
    /// which the radar's keep table drops ([`crate::app::input::radar`]).
    #[test]
    fn a_refused_ivan_bomb_draws_the_no_move_row() {
        let refused_ivan =
            super::ivan_attack_feedback(CursorFeedbackKind::EnemyUnit, true, || true);
        assert_eq!(refused_ivan, CursorFeedbackKind::NoIvanBomb);
        assert_eq!(
            super::cursor_id_for_feedback(refused_ivan),
            Some(CursorId::NoMove)
        );
    }

    #[test]
    fn unit_delivery_superweapon_custom_action_uses_existing_paradrop_cursor() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &crate::rules::ini_parser::IniFile::from_str(
                "[SuperWeaponTypes]\n0=Delivery\n[Delivery]\nType=UnitDelivery\nAction=Custom\n",
            ),
            &crate::rules::ini_parser::IniFile::empty(),
        )
        .unwrap();
        let action = rules
            .super_weapon("Delivery")
            .unwrap()
            .action
            .as_deref()
            .unwrap();
        assert_eq!(super_weapon_cursor_id(action), Some(CursorId::Paradrop));
    }

    #[test]
    fn npatch_superweapon_action_names_use_the_stock_cursor_they_replace() {
        assert_eq!(
            super_weapon_cursor_id("NewIronCurtain"),
            Some(CursorId::IronCurtain)
        );
        for action in ["NewChronoSphere", "NewChronoWarp"] {
            assert_eq!(super_weapon_cursor_id(action), Some(CursorId::Chronosphere));
        }
    }

    #[test]
    fn stock_superweapon_actions_match_cursor_table_oracle() {
        use super::super_weapon_cursor_id_for_cell;

        // Every canonical retail ActionType name in INI index order (0..=72).
        const STOCK_ACTIONS: [&str; 73] = [
            "None",
            "Move",
            "NoMove",
            "Enter",
            "Self",
            "Attack",
            "Harvest",
            "Select",
            "ToggleSelect",
            "Capture",
            "Eaten",
            "Repair",
            "Sell",
            "SellUnit",
            "NoSell",
            "NoRepair",
            "Sabotage",
            "Tote",
            "DontUse2",
            "DontUse3",
            "Nuke",
            "DontUse4",
            "DontUse5",
            "DontUse6",
            "DontUse7",
            "DontUse8",
            "GuardArea",
            "Heal",
            "Damage",
            "GRepair",
            "NoDeploy",
            "NoEnter",
            "NoGRepair",
            "TogglePower",
            "NoTogglePower",
            "EnterTunnel",
            "NoEnterTunnel",
            "IronCurtain",
            "LightningStorm",
            "ChronoSphere",
            "ChronoWarp",
            "ParaDrop",
            "PlaceWaypoint",
            "TibSunBug",
            "EnterWaypointMode",
            "FollowWaypoint",
            "SelectWaypoint",
            "LoopWaypointPath",
            "DragWaypoint",
            "AttackWaypoint",
            "EnterWaypoint",
            "PatrolWaypoint",
            "AreaAttack",
            "IvanBomb",
            "NoIvanBomb",
            "Detonate",
            "DetonateAll",
            "DisarmBomb",
            "SelectNode",
            "AttackSupport",
            "PlaceBeacon",
            "SelectBeacon",
            "AttackMoveNav",
            "AttackMoveTar",
            "Demolish",
            "AmerParaDrop",
            "PsychicDominator",
            "SpyPlane",
            "GeneticConverter",
            "ForceShield",
            "NoForceShield",
            "Airstrike",
            "PsychicReveal",
        ];

        let table: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/mouse_oracle/cursor_table.json",
        ))
        .unwrap();
        assert_eq!(super_weapon_cursor_id("None"), None);
        assert_eq!(super_weapon_cursor_id("UnknownAction"), None);

        for entry in table["action_switch"]["entries"].as_array().unwrap() {
            let action_idx = entry["action"].as_u64().unwrap() as usize;
            let name = STOCK_ACTIONS[action_idx];
            let expected_row = match action_idx {
                26 => Some(22u16),      // GuardArea
                28 => None,             // Damage (does not change cursor)
                62 | 63 => Some(71u16), // AttackMoveNav / AttackMoveTar
                _ => entry["row"].as_u64().map(|r| r as u16).filter(|&r| r != 0),
            };
            let actual_row = super_weapon_cursor_id(name).map(|id| {
                let (row, mini) = crate::render::cursor_atlas::vanilla_row(id)
                    .expect("returned CursorId must have a vanilla row");
                assert!(!mini, "Action={name} must return a main cursor row");
                row
            });
            assert_eq!(actual_row, expected_row, "Action={name} (index {action_idx})");
            // Case-insensitive lookup must agree with canonical lookup on both
            // revealed and shrouded cells.
            assert_eq!(
                super_weapon_cursor_id(&name.to_ascii_lowercase()),
                super_weapon_cursor_id(name),
                "case-insensitive Action={name}"
            );
            assert_eq!(
                super_weapon_cursor_id_for_cell(&name.to_ascii_lowercase(), true),
                super_weapon_cursor_id_for_cell(name, true),
                "case-insensitive shrouded Action={name}"
            );
        }

        // Verify parsing a second Iron Curtain with borrowed `Action=Tote`.
        let rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &crate::rules::ini_parser::IniFile::from_str(
                "[SuperWeaponTypes]\n\
                 0=IronCurtainSpecial\n\
                 1=IronCurtainSpecialAlt\n\
                 [IronCurtainSpecial]\nType=IronCurtain\nAction=IronCurtain\n\
                 [IronCurtainSpecialAlt]\nType=IronCurtain\nAction=Tote\n",
            ),
            &crate::rules::ini_parser::IniFile::empty(),
        )
        .unwrap();
        let alt_action = rules
            .super_weapon("IronCurtainSpecialAlt")
            .unwrap()
            .action
            .as_deref()
            .unwrap();
        assert_eq!(alt_action, "Tote");
        assert_eq!(
            super_weapon_cursor_id(alt_action),
            Some(CursorId::NoTogglePower)
        );
        assert_eq!(
            super_weapon_cursor_id_for_cell(alt_action, true),
            Some(CursorId::NoTogglePower)
        );

        // Verify shrouded-cell remappings for borrowed and standard actions.
        for (action, expected_shrouded) in [
            ("IronCurtain", Some(CursorId::IronCurtain)),
            ("Nuke", Some(CursorId::Nuke)),
            ("Tote", Some(CursorId::NoTogglePower)),
            ("TogglePower", Some(CursorId::NoTogglePower)),
            ("NoEnterTunnel", Some(CursorId::NoEnter)),
            ("NoEnter", Some(CursorId::NoEnter)),
            ("Sell", Some(CursorId::NoSell)),
            ("SellUnit", Some(CursorId::NoSell)),
            ("Eaten", Some(CursorId::NoRepair)),
            ("Attack", Some(CursorId::Move)),
            ("Move", Some(CursorId::Move)),
            ("NoMove", Some(CursorId::NoMove)),
            ("EnterWaypoint", Some(CursorId::Beacon)),
            ("PlaceBeacon", Some(CursorId::Beacon)),
            ("SelectBeacon", Some(CursorId::Select)),
            ("DisarmBomb", Some(CursorId::Disarm)),
            ("Enter", None),
            ("Repair", None),
            ("GRepair", None),
            ("Demolish", None),
            ("IvanBomb", None),
            ("NoIvanBomb", None),
            ("Airstrike", None),
            ("Self", None),
            ("None", None),
        ] {
            assert_eq!(
                super_weapon_cursor_id_for_cell(action, true),
                expected_shrouded,
                "shrouded Action={action}"
            );
        }
    }

    /// Rules for the cell-action and best-object contracts: one plain armed
    /// tank, one unarmed truck, one unit armed only through `Secondary=`.
    fn cell_action_rules() -> RuleSet {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n\
             [VehicleTypes]\n\
             0=MTNK\n\
             1=TRUCKA\n\
             2=SREF\n\
             [AircraftTypes]\n\
             [BuildingTypes]\n\
             [MTNK]\n\
             Strength=300\n\
             Primary=105mm\n\
             [TRUCKA]\n\
             Strength=150\n\
             [SREF]\n\
             Strength=200\n\
             Secondary=105mm\n\
             [WeaponTypes]\n\
             0=105mm\n\
             [105mm]\n\
             Damage=60\n\
             Range=5\n",
        );
        RuleSet::from_ini(&ini).expect("cell action rules")
    }

    fn stationary_attack_fixture() -> (Simulation, RuleSet, u64) {
        stationary_attack_fixture_with_overrides("")
    }

    fn stationary_attack_fixture_with_overrides(extra: &str) -> (Simulation, RuleSet, u64) {
        // Keep overrides in the same physical body. Appending a second
        // [TANK] is not a rules layer and does not replace its first body.
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            &(r#"
[InfantryTypes]
0=GI
[VehicleTypes]
0=TANK
[BuildingTypes]
0=TOWER
1=HOUSE
[TANK]
Strength=300
Primary=GUN
Secondary=LONG
Speed=6
SpeedType=Track
MovementZone=Normal
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
[TOWER]
Strength=500
Primary=GUN
Foundation=1x1
[HOUSE]
Strength=500
CanBeOccupied=yes
CanOccupyFire=yes
MaxNumberOccupants=10
Foundation=2x2
[GI]
Strength=100
Speed=4
SpeedType=Foot
MovementZone=Normal
Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}
Primary=GUN
OccupyWeapon=GUN
Occupier=yes
[GUN]
Damage=60
Range=5
Projectile=SHOT
Warhead=AP
[LONG]
Damage=60
Range=30
Projectile=SHOT
Warhead=AP
[SHOT]
AG=yes
AA=no
Inviso=yes
SubjectToElevation=no
[Warheads]
0=AP
[AP]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
"#
            .replacen("[TANK]\n", &format!("[TANK]\n{extra}"), 1)),
        ))
        .unwrap();
        let mut sim = Simulation::new();
        sim.resolve_type_handles(&rules);
        let tank = sim
            .spawn_object("TANK", "Americans", 2, 2, 0, &rules)
            .unwrap();
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let house = Some(sim.entities().get(tank).unwrap().owner());
        sim.session_mut_for_test().set_current_house_for_test(house);
        // Later objects use ordinary Unlimbo: supply clear rules, playfield,
        // terrain and navigation through the shared component-arena owner.
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        (sim, rules, tank)
    }

    #[test]
    fn fogged_building_attack_cursor_is_for_tactical_hover_only() {
        let (mut sim, rules, tank) = stationary_attack_fixture();
        let viewer = sim.entities().get(tank).unwrap().owner();
        let enemy = sim.interner_mut_for_test().intern("Enemy");
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .fog_of_war = true;
        let cell = (4, 2);
        sim.fog_mut_for_test().insert_frozen_building(
            viewer,
            42,
            vec![cell],
            crate::sim::vision::FrozenBuilding {
                owner: enemy,
                location: crate::sim::components::DriveCoord {
                    x: 1152,
                    y: 640,
                    z: 0,
                },
                level: 0,
                visible: true,
                records: Vec::new(),
            },
        );
        let mut query = super::ActionQuery {
            sim: &sim,
            rules: Some(&rules),
            overlays: None,
            viewer: Some(viewer),
            selected: &[tank],
            modifier: crate::app::input::context_order::OrderModifier::Normal,
            force_move_key: false,
            force_fire_key: false,
            order_mode: crate::app::types::OrderMode::Move,
            planning: false,
            mouse_over: true,
            full_visibility: false,
        };
        assert!(matches!(
            super::unforced_cell_attack_feedback(&query, tank, cell),
            Some(CursorFeedbackKind::EnemyUnit | CursorFeedbackKind::EnemyOutOfRange)
        ));
        query.mouse_over = false;
        assert!(super::unforced_cell_attack_feedback(&query, tank, cell).is_none());
        query.mouse_over = true;
        query.full_visibility = true;
        assert!(super::unforced_cell_attack_feedback(&query, tank, cell).is_none());
    }

    #[test]
    fn bunker_attack_actions_follow_native_entry_and_display_corpus() {
        use crate::app::input::context_order::{AttackAction, armed_action, attack_action};
        use crate::sim::combat::TargetKind;
        use crate::sim::docking::bunker_link::BunkerLink;
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/bunker_attack_action.json",
        ))
        .unwrap();
        for row in corpus["rows"]
            .as_array()
            .unwrap()
            .iter()
            .chain(corpus["display_controls"].as_array().unwrap())
        {
            let case = &row["input"];
            let (mut sim, rules, actor) = stationary_attack_fixture();
            if case["installed"].as_bool().unwrap() {
                sim.entity_mut_for_test(actor)
                    .unwrap()
                    .bunker
                    .set_bunker_link_for_test(BunkerLink::Installed(99));
            }
            // Active rearm never belongs to WhatAction's control/range gate.
            sim.entities_mut_for_test()
                .rearm_timer_mut_for_test(actor)
                .unwrap()
                .set_for_test(crate::sim::timer::CdTimer::started(0, 999));
            let x = if case["in_range"].as_bool().unwrap() {
                4
            } else {
                20
            };
            let target = if case["route"] == "cell" {
                TargetKind::Cell(x, 2)
            } else {
                let owner = if case["relation"] == "own" {
                    "Americans"
                } else {
                    "Soviets"
                };
                TargetKind::Entity(sim.spawn_object("TANK", owner, x, 2, 0, &rules).unwrap())
            };
            let expected = match row["action"].as_u64().unwrap() {
                0 => AttackAction::None,
                5 => AttackAction::Attack,
                7 => AttackAction::Select,
                other => panic!("unsupported original action {other}"),
            };
            let action = if case["ctrl"] == false {
                attack_action(&sim, &rules, actor, &target, false, None)
            } else {
                armed_action(&sim, &rules, actor, &target, true, None).unwrap()
            };
            assert_eq!(action, expected, "native input {case}");
            if case["ctrl"] != false {
                let selected_count =
                    usize::try_from(row["cursor"]["output"]["selected_count"].as_u64().unwrap())
                        .unwrap();
                let feedback =
                    force_fire_feedback(&sim, actor, &target, selected_count, Some(&rules), None)
                        .unwrap_or_else(|| {
                            Some(empty_cell_cursor(
                                &sim,
                                Some(&rules),
                                sim.session().current_house(),
                                Some(actor),
                                (x, 2),
                                None,
                                super::super::context_order::OrderModifier::ForceFire,
                                crate::app::types::OrderMode::Move,
                                true,
                            ))
                        });
                let cursor = feedback
                    .and_then(super::cursor_id_for_feedback)
                    .unwrap_or(CursorId::Default);
                let expected_cursor = match row["cursor"]["output"]["cursor_row"].as_u64().unwrap()
                {
                    0 => CursorId::Default,
                    17 => CursorId::Select,
                    20 => CursorId::Attack,
                    21 => CursorId::AttackOutOfRange,
                    other => panic!("unsupported native cursor {other}"),
                };
                assert_eq!(cursor, expected_cursor, "native input {case}");
            }
        }
    }

    #[test]
    fn bunker_attack_unit_postprocessing_matches_native_caller_controls() {
        use crate::app::input::context_order::{AttackAction, armed_action};
        use crate::sim::combat::TargetKind;
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/bunker_attack_action.json",
        ))
        .unwrap();
        let rows = corpus["postprocess_rows"].as_array().unwrap();
        assert_eq!(rows.len(), 24);
        for row in rows {
            let case = &row["input"];
            // Native wrapper fixture supplies slot0. Weapon selection itself
            // has its own corpus; this makes that seam explicit in Rust.
            let extra = format!(
                "Harvester={}\nIsSimpleDeployer={}\nDeployFire={}\nDeployFireWeapon=0\n",
                case["harvester"].as_bool().unwrap_or(false),
                case["simple_deployer"].as_bool().unwrap_or(false),
                case["deploy_fire"].as_bool().unwrap_or(false)
            );
            let (mut sim, rules, actor) = stationary_attack_fixture_with_overrides(&extra);
            let kind = rules.object("TANK").unwrap();
            assert_eq!(kind.harvester, case["harvester"].as_bool().unwrap_or(false));
            assert_eq!(
                kind.is_simple_deployer,
                case["simple_deployer"].as_bool().unwrap_or(false)
            );
            assert_eq!(
                kind.deploy_fire,
                case["deploy_fire"].as_bool().unwrap_or(false)
            );
            sim.entity_mut_for_test(actor)
                .unwrap()
                .set_unit_simple_deploy_for_test(
                    case["deployed"].as_bool().unwrap_or(false),
                    false,
                    false,
                );
            assert_eq!(
                sim.entities().get(actor).unwrap().is_fully_deployed(),
                case["deployed"].as_bool().unwrap_or(false)
            );
            let x = if case["in_range"].as_bool().unwrap() {
                4
            } else {
                20
            };
            if let Some(land_type) = case["land_type"].as_u64() {
                // Native Cell+EC is retained as 0 (clear) or 5 (ore).
                sim.resolved_terrain_mut_for_test()
                    .as_mut()
                    .unwrap()
                    .cell_mut_for_test(x, 2)
                    .unwrap()
                    .land_type = u8::try_from(land_type).unwrap();
            }
            let target = if case["route"] == "cell" {
                TargetKind::Cell(x, 2)
            } else {
                TargetKind::Entity(
                    sim.spawn_object("TANK", "Soviets", x, 2, 0, &rules)
                        .unwrap(),
                )
            };
            let expected = match row["action"].as_u64().unwrap() {
                2 => AttackAction::NoMove,
                5 => AttackAction::Attack,
                other => panic!("native action {other}"),
            };
            assert_eq!(
                armed_action(&sim, &rules, actor, &target, true, None),
                Some(expected),
                "{case}"
            );
            let feedback =
                force_fire_feedback(&sim, actor, &target, 1, Some(&rules), None).unwrap();
            let cursor = feedback
                .and_then(super::cursor_id_for_feedback)
                .unwrap_or(CursorId::Default);
            let expected_cursor = match row["cursor"]["output"]["cursor_row"].as_u64().unwrap() {
                19 => super::cursor_id_for_feedback(CursorFeedbackKind::Invalid).unwrap(),
                20 => CursorId::Attack,
                21 => CursorId::AttackOutOfRange,
                other => panic!("native cursor {other}"),
            };
            assert_eq!(cursor, expected_cursor, "{case}");
        }
    }

    #[test]
    fn attack_cursor_missing_cell_queries_preserve_simulation_dummy_and_hash() {
        use crate::map::resolved_terrain::ResolvedTerrainGrid;
        use crate::sim::combat::{TargetKind, in_range, line_of_fire::LineOfFireInputs};

        // An AA projectile: at this height a ground-only shot is ILLEGAL
        // (T38, `0x006FC705`), and the cursor then asks no range. With it,
        // What_Action's GetFireError and the cursor's range query both read
        // the missing cells.
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n[MTNK]\nStrength=300\nPrimary=105mm\n\
             [105mm]\nDamage=60\nRange=5\nProjectile=Flak\n[Flak]\nAA=yes\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        sim.resolve_type_handles(&rules);
        let actor_id = sim
            .spawn_object("MTNK", "Americans", 2, 2, 0, &rules)
            .expect("tank spawned");
        // The attack rung is a human player's (`0x007003ED`).
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        let house = Some(sim.entities().get(actor_id).unwrap().owner());
        sim.session_mut_for_test().set_current_house_for_test(house);
        let target_id = sim
            .spawn_object("MTNK", "Soviets", 3, 2, 0, &rules)
            .expect("enemy target");
        // Both live objects deliberately miss this allocated map. Their exact
        // Z and marked state force source +54 and target +50/+54 to read the
        // native fallback Cell rather than bypassing the query as limbo objects.
        for id in [actor_id, target_id] {
            let (entity, status) = sim
                .entities_mut_for_test()
                .get_mut_with_status_for_test(id)
                .unwrap();
            entity.position.set_exact_z_leptons_for_test(Some(900));
            status
                .lifecycle_mut_for_test()
                .set_cell_marked_for_test(true);
        }
        let mut retained_cell = crate::map::resolved_terrain::test_flat_cell(0, 0);
        // A bridge anchor retaining Dummy makes its requested coordinate a
        // deterministic future input. World hashing intentionally omits that
        // transient coordinate when no Bullet or bridge anchor retains it.
        retained_cell.bridge_facts.native_anchor =
            Some(crate::map::cell_index::NativeCellIdentity::Dummy);
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
            1,
            1,
            vec![retained_cell],
        ));
        let dummy = sim.effective_shared_cell_dummy();
        dummy.stamp_coord(111, -222);
        dummy.set_level_slope(2, 1);
        dummy.test_set_land_type(4);
        dummy.test_set_retained_bridge_flags(0x1180);
        let initial = dummy.snapshot();
        let initial_hash = sim.state_hash();
        let hover = HoverTargetKindWithId {
            kind: HoverTargetKind::EnemyUnit,
            stable_id: target_id,
        };
        for _ in 0..3 {
            assert_eq!(
                capability_cursor_for_hover(
                    &sim,
                    &[actor_id],
                    Some(actor_id),
                    &hover,
                    Some(&rules),
                    None,
                    crate::app::input::context_order::OrderModifier::Normal,
                    false,
                    false,
                    &mut Default::default(),
                ),
                CursorFeedbackKind::EnemyUnit,
            );
            assert_eq!(
                dummy.snapshot(),
                initial,
                "cursor must not stamp canonical Dummy"
            );
            assert_eq!(dummy.land_type(), 4);
            assert_eq!(
                sim.state_hash(),
                initial_hash,
                "input probing must not change simulation"
            );
        }

        // The ordinary simulation wrappers must still perform these same
        // lookups canonically. This also proves the fixture really reaches
        // missing-cell source and target reads instead of an early return.
        let terrain = sim.resolved_terrain().unwrap();
        let actor = sim.entities().get(actor_id).unwrap();
        let target = TargetKind::Entity(target_id);
        let weapon = rules.weapon("105mm").unwrap();
        let source = in_range::fire_source_coords(
            actor,
            &target,
            weapon,
            sim.entities(),
            sim.terrain_objects(),
            terrain,
            (&rules, sim.interner()),
        )
        .unwrap();
        assert_eq!(dummy.snapshot().coord, (2, 2));
        assert!(in_range::compute_in_range(
            actor,
            source,
            &target,
            weapon,
            &rules,
            sim.interner(),
            sim.entities(),
            sim.terrain_objects(),
            terrain,
            &LineOfFireInputs::terrain_only(),
        ));
        // InRange's final source-cell bridge query6F7601 follows the
        // target height/ground queries, restoring the source's Dummy XY.
        assert_eq!(dummy.snapshot().coord, (2, 2));
        assert_ne!(sim.state_hash(), initial_hash);
    }

    /// A berserk object scores 0 (`0x00535435`), below even an unarmed one,
    /// however near it is.
    #[test]
    fn a_berserk_unit_ranks_below_every_calm_one() {
        let rules = cell_action_rules();
        let mut sim = Simulation::new();
        sim.resolve_type_handles(&rules);

        let tank = sim
            .spawn_object("MTNK", "Americans", 9, 10, 0, &rules)
            .expect("near tank");
        let truck = sim
            .spawn_object("TRUCKA", "Americans", 2, 2, 0, &rules)
            .expect("far unarmed truck");
        let best = |sim: &Simulation| {
            select_best_for_action(
                sim,
                &[tank, truck],
                ActionDistanceTarget::CellCentre(10, 10),
                Some(&rules),
            )
        };
        assert_eq!(best(&sim), Some(tank));
        sim.entities_mut_for_test()
            .set_berserk_for_test(tank, crate::sim::combat::BerserkState::for_test(true, 0));
        assert_eq!(best(&sim), Some(truck));
    }

    /// Only a positive `GetWeaponDamageValue(-1)` reaches score 5
    /// (`0x00535493`); an armed unit whose weapon heals stays at 4.
    #[test]
    fn a_healing_weapon_stays_below_a_damaging_one() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MTNK\n1=MEND\n\
             [MTNK]\nStrength=300\nPrimary=105mm\n\
             [MEND]\nStrength=300\nPrimary=Fix\n\
             [WeaponTypes]\n0=105mm\n1=Fix\n\
             [105mm]\nDamage=60\nRange=5\n\
             [Fix]\nDamage=-30\nRange=5\n",
        ))
        .expect("healer rules");
        let mut sim = Simulation::new();
        sim.resolve_type_handles(&rules);

        let mender = sim
            .spawn_object("MEND", "Americans", 9, 10, 0, &rules)
            .expect("near mender");
        let tank = sim
            .spawn_object("MTNK", "Americans", 2, 2, 0, &rules)
            .expect("far tank");
        let best = select_best_for_action(
            &sim,
            &[mender, tank],
            ActionDistanceTarget::CellCentre(10, 10),
            Some(&rules),
        );
        assert_eq!(best, Some(tank));
    }

    /// Native51E551/51FA75: friendship does not gate the terminal hut arm.
    /// Display4AAE90 maps action29 to Repair row33 and action32 to NoRepair
    /// row35. The complete query and caller goldens live in spatial_oracle.
    #[test]
    fn engineer_hut_cursor_uses_native_repair_rows_for_all_relations() {
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[InfantryTypes]\n0=ENGINEER\n[BuildingTypes]\n0=CABHUT\n\
             [ENGINEER]\nStrength=75\nEngineer=yes\nC4=yes\n\
             [CABHUT]\nStrength=200\nFoundation=1x1\nBridgeRepairHut=yes\nCanC4=yes\nRepairable=yes\nCapturable=yes\n",
        )).unwrap();
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/engineer_bridge_cursor_caller.json",
        ))
        .unwrap();
        for relation in ["hostile", "allied", "self"] {
            for collapsed in [false, true] {
                let mut sim = Simulation::with_seed(0x587410);
                sim.resolve_type_handles(&rules);
                sim.session_mut_for_test().set_game_mode(
                    crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
                );
                let house = Some(sim.intern("Americans"));
                sim.session_mut_for_test().set_current_house_for_test(house);
                // The ordinary Infantry Unlimbo query reads the native
                // Clear/Foot speed row before this cursor-only observation.
                let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(20);
                terrain.test_set_high_bridge_set_starts(Some(100), Some(200));
                sim.install_resolved_terrain_for_new_map(terrain);
                for y in 9..=11 {
                    sim.overlay_cell_mut_for_test(12, y).overlay_id =
                        Some(if collapsed { 0xE7 } else { 0xD4 });
                }
                *sim.bridge_state_mut_for_test() =
                    Some(crate::sim::bridge_state::BridgeRuntimeState::default());
                crate::sim::arena_fixture::supply_native_map(&mut sim);
                let owner = if relation == "self" {
                    "Americans"
                } else {
                    "Soviets"
                };
                let engineer = sim
                    .spawn_object("ENGINEER", "Americans", 8, 10, 0, &rules)
                    .unwrap();
                let hut = sim
                    .spawn_object("CABHUT", owner, 10, 10, 0, &rules)
                    .unwrap();
                // A damaged friendly hut and a capturable hostile hut must
                // still terminate this branch instead of taking those fallbacks.
                sim.entities_mut_for_test()
                    .health_mut_for_test(hut)
                    .unwrap()
                    .set_for_test(150);
                if relation == "allied" {
                    sim.house_alliances_mut_for_test()
                        .entry("AMERICANS".into())
                        .or_default()
                        .insert("SOVIETS".into());
                }
                let kind = if relation == "hostile" {
                    HoverTargetKind::EnemyStructure
                } else {
                    HoverTargetKind::FriendlyStructure
                };
                let before = sim.state_hash();
                let rng = (
                    sim.scenario_rng().logical_state(),
                    sim.main_rng().logical_state(),
                    sim.mapgen_rng().logical_state(),
                );
                let actual = capability_cursor_for_hover(
                    &sim,
                    &[engineer],
                    Some(engineer),
                    &HoverTargetKindWithId {
                        kind,
                        stable_id: hut,
                    },
                    Some(&rules),
                    None,
                    crate::app::input::context_order::OrderModifier::Normal,
                    false,
                    false,
                    &mut Default::default(),
                );
                let row = native["actions"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|row| {
                        row["input"]["route"] == "object"
                            && row["input"]["name"]
                                == format!(
                                    "{relation}_{}",
                                    if collapsed { "True" } else { "False" }
                                )
                    })
                    .unwrap();
                assert_eq!(row["output"]["action"], if collapsed { 29 } else { 32 });
                assert_eq!(
                    actual,
                    CursorFeedbackKind::RepairAction(collapsed),
                    "{relation} collapsed={collapsed}"
                );
                assert_eq!(
                    super::cursor_id_for_feedback(actual),
                    Some(if collapsed {
                        CursorId::Repair
                    } else {
                        CursorId::NoRepair
                    })
                );
                assert_eq!(
                    sim.state_hash(),
                    before,
                    "hover must leave gameplay state untouched"
                );
                assert_eq!(
                    (
                        sim.scenario_rng().logical_state(),
                        sim.main_rng().logical_state(),
                        sim.mapgen_rng().logical_state()
                    ),
                    rng
                );
            }
        }
    }
}

#[cfg(all(test, tests_app_input_a_c))]
mod cursor_attack_support_tests {
    use super::force_fire_feedback;
    use crate::app::types::CursorFeedbackKind;

    /// SetCursorFromAction (`0x004AAE90`) has no case for a healing Unit's
    /// AttackSupport (0x3B): Ctrl over the ground shows the arrow.
    #[test]
    fn retail_engineer_ifv_ctrl_over_the_ground_shows_the_arrow() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = &retail.rules;
        let (sim, ifv, _) =
            crate::app::input::context_order::retail_ifv_repair_tests::repair_ifv(rules);
        assert_eq!(
            force_fire_feedback(
                &sim,
                ifv,
                &crate::sim::combat::TargetKind::Cell(16, 19),
                1,
                Some(rules),
                None,
            ),
            Some(Some(CursorFeedbackKind::Default))
        );
    }
}

#[cfg(all(test, tests_app_input_a_c))]
mod cursor_animation_tests {
    use super::CursorAnimation;
    use crate::app::input::entity_pick::HoverTargetKindWithId;
    use crate::app::types::{CursorFeedbackKind, CursorId, HoverTargetKind};

    /// Retail interval for every animated cursor row: rate 4 x 16 ms.
    const INTERVAL_MS: u64 = 64;

    /// One frame per elapsed interval, and exactly one — a long stall does not
    /// skip ahead.
    #[test]
    fn animation_advances_one_frame_per_interval_and_never_skips() {
        let mut anim = CursorAnimation::new();
        anim.advance(CursorId::Move, 10, INTERVAL_MS, 0);
        assert_eq!(anim.advance(CursorId::Move, 10, INTERVAL_MS, 63), 0);
        // The redraw gate's deadline: the draw that steps the frame.
        assert_eq!(anim.next_step_ms, Some(64));
        assert_eq!(anim.advance(CursorId::Move, 10, INTERVAL_MS, 64), 1);
        assert_eq!(anim.next_step_ms, Some(128));
        // A 1-second stall still yields a single step; the timer restarts in
        // the bucket of the stalled draw (1_064 ms is bucket 66).
        assert_eq!(anim.advance(CursorId::Move, 10, INTERVAL_MS, 1_064), 2);
        assert_eq!(anim.next_step_ms, Some(1_120));
    }

    /// The cursor timer counts `timeGetTime() >> 4` buckets
    /// (`WallClock__Get16msBucket` `0x006C8C40`): a shape set 15 ms into
    /// bucket 0 runs out at bucket 4, 49 ms later, not 64.
    #[test]
    fn animation_timer_counts_sixteen_millisecond_buckets() {
        let mut anim = CursorAnimation::new();
        anim.advance(CursorId::Move, 10, INTERVAL_MS, 15);
        assert_eq!(anim.next_step_ms, Some(64));
        assert_eq!(anim.advance(CursorId::Move, 10, INTERVAL_MS, 63), 0);
        assert_eq!(anim.advance(CursorId::Move, 10, INTERVAL_MS, 64), 1);
    }

    #[test]
    fn animation_wraps_at_the_end_of_the_sequence() {
        let mut anim = CursorAnimation::new();
        anim.advance(CursorId::Attack, 5, INTERVAL_MS, 0);
        for step in 1..=4 {
            assert_eq!(
                anim.advance(CursorId::Attack, 5, INTERVAL_MS, step * INTERVAL_MS),
                step as usize
            );
        }
        assert_eq!(
            anim.advance(CursorId::Attack, 5, INTERVAL_MS, 5 * INTERVAL_MS),
            0
        );
    }

    /// The clause a process-global phase cannot express: switching cursor
    /// restarts the new sequence at frame 0 rather than dropping into whatever
    /// phase the shared clock happened to be in.
    #[test]
    fn changing_cursor_restarts_the_sequence() {
        let mut anim = CursorAnimation::new();
        anim.advance(CursorId::Move, 10, INTERVAL_MS, 0);
        assert_eq!(
            anim.advance(CursorId::Move, 10, INTERVAL_MS, 3 * INTERVAL_MS),
            1
        );
        assert_eq!(
            anim.advance(CursorId::Attack, 5, INTERVAL_MS, 3 * INTERVAL_MS),
            0
        );
        // And going back restarts again rather than resuming.
        assert_eq!(
            anim.advance(CursorId::Move, 10, INTERVAL_MS, 3 * INTERVAL_MS),
            0
        );
    }

    /// A rate-0 row is static however much time passes.
    #[test]
    fn static_rows_never_advance() {
        let mut anim = CursorAnimation::new();
        anim.advance(CursorId::IronCurtain, 5, 0, 0);
        assert_eq!(anim.advance(CursorId::IronCurtain, 5, 0, 10_000), 0);
        assert_eq!(
            anim.next_step_ms, None,
            "nothing for the redraw gate to wait on"
        );
    }

    /// Harvest shares cursor row 21 with an out-of-range attack, and is not the
    /// attack-move reticle VERA used to show.
    #[test]
    fn harvest_feedback_maps_to_cursor_row_twenty_one() {
        assert_eq!(
            super::cursor_id_for_feedback(CursorFeedbackKind::Harvest),
            Some(CursorId::AttackOutOfRange)
        );
        assert_ne!(
            super::cursor_id_for_feedback(CursorFeedbackKind::Harvest),
            Some(CursorId::AttackMove)
        );
    }

    /// The empty-selection hover answer is row 17 (Select), the same row the
    /// with-selection friendly hover uses — DetermineAction's no-selection arm
    /// (`0x00692610`) answers action 7 with no ownership test, so it is its own
    /// feedback kind rather than FriendlyUnit's.
    #[test]
    fn empty_selection_hover_maps_to_the_select_row() {
        let hover = |kind| HoverTargetKindWithId { kind, stable_id: 1 };
        assert_eq!(
            super::no_selection_cursor(Some(&hover(HoverTargetKind::FriendlyUnit))),
            Some(CursorFeedbackKind::Select)
        );
        assert_eq!(
            super::no_selection_cursor(Some(&hover(HoverTargetKind::EnemyUnit))),
            Some(CursorFeedbackKind::Select),
            "the no-selection arm carries no ownership test"
        );
        assert_eq!(
            super::no_selection_cursor(Some(&hover(HoverTargetKind::FriendlyStructure))),
            Some(CursorFeedbackKind::Select)
        );
        assert_eq!(
            super::no_selection_cursor(Some(&hover(HoverTargetKind::EnemyStructure))),
            Some(CursorFeedbackKind::Select)
        );
        assert_eq!(
            super::no_selection_cursor(None),
            None,
            "no object under the cursor keeps the default arrow"
        );
        assert_eq!(
            super::cursor_id_for_feedback(CursorFeedbackKind::Select),
            Some(CursorId::Select)
        );
    }

    // Native query and object-route admission are now compared through the
    // shared587410 owner and engineer_bridge_cursor_caller corpus. Minimap
    // hover, full base WhatAction/modifiers and final SHP drawing remain
    // outside this tactical object-route comparison.
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "cursor_contract_tests.rs"]
mod contract_tests;
