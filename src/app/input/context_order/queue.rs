//! The context-order entry point: `try_queue_context_order` and the band-box
//! left-release decision (`LeftRelease`, berserk selections) it dispatches on.

use super::{
    AttackAction, AttackDispatch, BuildingClick, FriendlyIvanAction, InfantryC4Action,
    ObjectKeyAction, OrderModifier, ares_head_hook_selection_click, ares_trench_enter,
    armed_action_with, attack_branch_orders, building_click_orders, building_selection_click,
    cell_guard_area_action_with, cell_harvest_order, cursor_owner, disarm_bomb_engineers,
    engineer_capture_orders, entry_orders, finish_order, friendly_ivans, garrison_entry_orders,
    healer_terrain_key_order, infantry_arm_attacks_with, infantry_c4_action_with,
    infantry_garrisons_with, infiltrator_capture_orders, locked_move_cells,
    lone_self_foot_release, lone_self_healer_guard,
    move_click_command, object_action_answers_friendly, object_attack_click_command_with,
    object_click_release, object_key_action_with, object_key_target, projected_order_selection,
    push_move_flash, resolve_order_modifiers, selection_can_attack_move, self_answers_no_deploy,
    self_click_command, self_detonates, stock_vehicle_thief_selects, terrain_forced,
    unit_repair_branch_orders, vehicle_capture_action,
};
use crate::app::input::commands::{CommandBus, preferred_local_owner};
use crate::app::input::dispatch::{
    is_alt_held, is_ctrl_held, is_shift_held, selected_stable_ids_in_order,
};
use crate::app::input::entity_pick::{HoverObject, HoverTargetKindWithId, hover_object_at_point};
use crate::app::input::state::MatchInputState;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::tactical_queries::TargetLineState;
use crate::app::strings::Strings;
use crate::app::types::{HoverTargetKind, OrderMode, PaintedAnchors};
use crate::app::ui_sound::UiSounds;
use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;
use crate::sim::world::{ControlProjection, Simulation};

/// What `DisplayClass::BandBox_LeftUp @ 0x004AB9B0` does with the action
/// DetermineAction answered ([`left_release`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LeftRelease {
    /// Every selected object gets the action (`0x004ABE88`); one whose
    /// ClickedAction refuses sends nothing, and the action-line timer still
    /// starts (`0x004ABFA9`).
    Dispatch,
    /// Nothing (`0x004AC294`).
    Nothing,
    /// The ordinary selection click on the object under the cursor
    /// (`0x004ABE18`).
    Select,
}

/// The part of DetermineAction's action that [`left_release`] tells apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ReleaseAction {
    Select,
    Zero,
    Other,
}

impl From<AttackAction> for ReleaseAction {
    fn from(action: AttackAction) -> Self {
        match action {
            AttackAction::Select => Self::Select,
            AttackAction::None => Self::Zero,
            AttackAction::Attack
            | AttackAction::NoMove
            | AttackAction::Rally
            | AttackAction::Move
            | AttackAction::GuardArea
            | AttackAction::AttackSupport => Self::Other,
        }
    }
}

/// `DisplayClass::BandBox_LeftUp @ 0x004AB9B0` for `action`, with `target`
/// the object under the cursor: Select selects it (`0x004ABDD3..0x004ABDDA`),
/// and 0 selects an object the player may select (vt+0x138) and has not
/// (`+0x83`) (`0x004ABDE1..0x004ABE11`); otherwise both do nothing. Every
/// other action dispatches.
pub(super) fn left_release(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    action: ReleaseAction,
    target: Option<u64>,
) -> LeftRelease {
    let selects = match action {
        ReleaseAction::Other => return LeftRelease::Dispatch,
        ReleaseAction::Select => target.is_some(),
        ReleaseAction::Zero => target.is_some_and(|id| {
            sim.object_is_selectable(id, rules) && !sim.entities().is_selected(id)
        }),
    };
    if selects {
        LeftRelease::Select
    } else {
        LeftRelease::Nothing
    }
}

/// What a click answers before its orders, in What_Action's order: an Ares
/// hook at the head of the cursor owner's class What_Action
/// ([`ares_head_hook_selection_click`]) precedes Techno's Shift rung
/// (`shift`, [`super::object_key_action`]), whose ToggleSelect
/// (`0x00700107`) leaves the click to the selection's pick. So does a
/// building's trench Enter (Ares 3.0 `100171B0`, hook `0x0044725F`, before
/// Building What_Action calls Techno's at `0x00447267`), which the building
/// click sends ([`building_selection_click`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum HeadRelease {
    /// The hook's release, or the bombed object a Detonate sets off.
    Hook(Result<LeftRelease, u64>),
    ToggleSelect,
}

pub(super) fn head_release(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    hover: Option<&HoverTargetKindWithId>,
    cell: (u16, u16),
    shift: Option<ObjectKeyAction>,
) -> Option<HeadRelease> {
    if let Some(release) = ares_head_hook_selection_click(sim, rules, current_objects, hover, cell)
    {
        return Some(HeadRelease::Hook(release));
    }
    let detonates = hover
        .is_some_and(|target| self_detonates(sim, rules, current_objects, target.stable_id));
    let trench = || {
        hover.is_some_and(|target| {
            cursor_owner(sim, rules, current_objects, target.stable_id)
                .is_some_and(|best| ares_trench_enter(sim, rules, best, target.stable_id))
        })
    };
    (shift == Some(ObjectKeyAction::ToggleSelect) && !trench() && !detonates)
        .then_some(HeadRelease::ToggleSelect)
}

/// The left release for a selection whose every object is berserk.
/// DetermineAction's best object is then berserk too (rank 0, `0x00535435`),
/// and its What_Action base answers 0 whatever the modifiers (`0x006FFEC9`,
/// cell `0x00700609`). The class rungs decide the rest:
/// - Infantry: NoMove for a human owner (`0x0051F05E`), on the ground too
///   unless `JumpJet=` (`0x0051FAAB`). A healer's heal arm comes first
///   (`0x0051E6D8`), so a berserk healer infantryman may answer Select over
///   an ally.
/// - Unit: NoMove over an object (`0x007403EB`), 0 on the ground
///   (`0x007404B0`). A healer's repair arm still runs (`0x0073FD7C`), so a
///   berserk repair IFV may answer Select or Repair.
/// - Aircraft: 0, over an object through its cell action (`0x00417D7C`).
///
/// [`left_release`] then decides what the release does.
pub(super) fn berserk_selection_click(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    current_objects: &[u64],
    hover: Option<&HoverTargetKindWithId>,
    cell: (u16, u16),
    issuing_house: InternedId,
) -> LeftRelease {
    use crate::app::input::cursor::ActionDistanceTarget;
    let target = hover.map_or(ActionDistanceTarget::CellCentre(cell.0, cell.1), |target| {
        ActionDistanceTarget::Object(target.stable_id)
    });
    let Some((best_id, best)) = crate::app::input::cursor::select_best_for_action(
        sim,
        current_objects,
        target,
        Some(rules),
    )
    .and_then(|id| Some((id, sim.entities().get(id)?))) else {
        return LeftRelease::Dispatch;
    };
    let action_zero = match best.category() {
        EntityCategory::Aircraft => true,
        EntityCategory::Unit => hover.is_none(),
        EntityCategory::Infantry => {
            hover.is_none()
                && sim
                    .interner()
                    .object_type(best.type_ref(), rules)
                    .is_some_and(|object| object.jumpjet)
        }
        EntityCategory::Structure => false,
    };
    let action = if action_zero {
        ReleaseAction::Zero
    } else if hover.is_some_and(|target| {
        use super::HealerAction;
        use crate::sim::world::{InfantryHealAction, UnitRepairAction};
        matches!(
            super::healer_object_action(
                sim,
                rules,
                best_id,
                target.stable_id,
                issuing_house,
                OrderModifier::Normal,
                false,
            ),
            Some(
                HealerAction::Unit(UnitRepairAction::Select)
                    | HealerAction::Infantry(InfantryHealAction::Select)
            )
        )
    }) {
        ReleaseAction::Select
    } else {
        ReleaseAction::Other
    };
    left_release(sim, rules, action, hover.map(|target| target.stable_id))
}

#[derive(Debug, Clone, Copy)]
pub enum ContextOrderTarget {
    ScreenPoint(f32, f32),
    Radar(crate::render::radar::NativeRadarInputTarget),
    /// A minimap blip supplies a location only.
    ContactCell((u16, u16)),
}

/// What a click that reached the context order leaves to the selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextClick {
    /// The context dispatch consumed the click, including a refused event.
    Consumed,
    /// The selection's click pick takes the click as the held keys make it:
    /// under Shift, the toggle (action 8, `0x004ABD24`).
    Pick,
    /// DetermineAction answered Select or 0, whose arm of
    /// `DisplayClass::BandBox_LeftUp` clears the selection before it selects
    /// (`0x004ABDD3`, `0x004ABDE1` → `0x004ABE4A`), so Shift toggles nothing.
    Select,
}

/// Attempt to issue a context-sensitive order at the given input target.
///
/// When `select_friendly_clicks` is true, clicks on friendly units/structures
/// fall through to the selection so the caller can treat them as selection
/// clicks instead.
#[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for context order")]
pub fn try_queue_context_order(
    config: &crate::app::config::Config,
    input: &mut MatchInputState,
    painted_anchors: &PaintedAnchors,
    sandbox_full_visibility: bool,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    target_lines: &mut TargetLineState,
    strings: &Strings,
    sounds: &mut UiSounds,
    target: ContextOrderTarget,
    select_friendly_clicks: bool,
) -> ContextClick {
    let mut selects = false;
    if queue_context_order(
        config,
        input,
        painted_anchors,
        sandbox_full_visibility,
        bus,
        match_audio,
        target_lines,
        strings,
        sounds,
        target,
        select_friendly_clicks,
        &mut selects,
    ) {
        ContextClick::Consumed
    } else if selects {
        ContextClick::Select
    } else {
        ContextClick::Pick
    }
}

/// Outcome of evaluating a context click against the simulation before
/// [`finish_order`] commits commands, audio, target lines, and planning state.
enum ContextDispatchResult {
    /// Hand the click back to selection (`selects` set when `DetermineAction`
    /// answered Select or 0).
    Select(bool),
    /// Click consumed without dispatching commands or running `finish_order`
    /// (e.g. `LeftRelease::Nothing` or `BuildingClick::Nothing`).
    ConsumedNothing,
    /// Commit the accumulated commands through [`finish_order`].
    Finish {
        queued: Vec<CommandEnvelope>,
        speaker_id: Option<u64>,
        rally_announce: bool,
        planning_cell: Option<crate::app::input::planning_mode::PlanningCell>,
        fallback_consumed: bool,
    },
}

/// Immutable click parameters derived before taking the simulation write borrow.
struct ClickInputs<'a> {
    config: &'a crate::app::config::Config,
    painted_anchors: &'a PaintedAnchors,
    sandbox_full_visibility: bool,
    target: ContextOrderTarget,
    raw_cell: (u16, u16),
    world_point: Option<(f32, f32)>,
    bridge_target: Option<super::bridge_picker::BridgeTarget>,
    modifier: OrderModifier,
    force_move_key: bool,
    force_fire_key: bool,
    order_mode: OrderMode,
    owner: String,
    owner_id: InternedId,
    translucent_viewer: Option<InternedId>,
    selected_ids: Vec<u64>,
    select_friendly_clicks: bool,
    planning: bool,
    formation_locks: &'a crate::app::input::formation_lock::FormationLocks,
}

/// Resolved hover, selection, clamped cell, and effective modifiers for one click.
struct ResolvedClick {
    execute_tick: u64,
    hover_object: Option<HoverObject>,
    hover: Option<HoverTargetKindWithId>,
    target_rx: u16,
    target_ry: u16,
    current_objects: Vec<u64>,
    speaker_id: Option<u64>,
    head: Option<HeadRelease>,
    modifier: OrderModifier,
    key_modifier: OrderModifier,
    shift_click: bool,
    force_fire: bool,
    force_move: bool,
    context_actions_enabled: bool,
    order_mode: OrderMode,
}

/// Mutable state carried across the ordered context-order dispatch phases.
struct OrderAccumulator {
    selected_ids: Vec<u64>,
    selected_units: Vec<u64>,
    queued: Vec<CommandEnvelope>,
    rally_announce: bool,
    consumed_attack_action: bool,
}

impl OrderAccumulator {
    fn take_finish(
        &mut self,
        speaker_id: Option<u64>,
        fallback_consumed: bool,
    ) -> ContextDispatchResult {
        ContextDispatchResult::Finish {
            queued: std::mem::take(&mut self.queued),
            speaker_id,
            rally_announce: self.rally_announce,
            planning_cell: None,
            fallback_consumed,
        }
    }

    fn finish(
        self,
        speaker_id: Option<u64>,
        planning_cell: Option<crate::app::input::planning_mode::PlanningCell>,
        fallback_consumed: bool,
    ) -> ContextDispatchResult {
        ContextDispatchResult::Finish {
            queued: self.queued,
            speaker_id,
            rally_announce: self.rally_announce,
            planning_cell,
            fallback_consumed,
        }
    }

    fn retain_non_structure_from_units(&mut self, sim: &Simulation) {
        let remaining: std::collections::BTreeSet<_> = self.selected_units.iter().copied().collect();
        self.selected_ids.retain(|id| {
            remaining.contains(id)
                || sim
                    .entities()
                    .get(*id)
                    .is_some_and(|actor| actor.category().is_structure())
        });
    }
}

/// [`try_queue_context_order`]: `true` when the dispatch consumed the click,
/// `false` when the selection takes it, with `selects` set when DetermineAction
/// answered Select or 0 ([`LeftRelease::Select`]).
#[allow(clippy::too_many_arguments, reason = "disjoint narrow borrows for context order")]
fn queue_context_order(
    config: &crate::app::config::Config,
    input: &mut MatchInputState,
    painted_anchors: &PaintedAnchors,
    sandbox_full_visibility: bool,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    target_lines: &mut TargetLineState,
    strings: &Strings,
    sounds: &mut UiSounds,
    target: ContextOrderTarget,
    select_friendly_clicks: bool,
    selects: &mut bool,
) -> bool {
    if !bus.sim_runtime.is_installed() {
        return false;
    }
    let raw_cell = match target {
        ContextOrderTarget::ScreenPoint(x, y) => {
            crate::app::input::camera::screen_point_to_world_cell(input, bus.sim_runtime, x, y)
        }
        ContextOrderTarget::Radar(target) => target.cell,
        ContextOrderTarget::ContactCell(cell) => cell,
    };
    let world_point = match target {
        ContextOrderTarget::ScreenPoint(x, y) => {
            Some(crate::app::input::camera::screen_point_to_world(input, x, y))
        }
        ContextOrderTarget::Radar(_) | ContextOrderTarget::ContactCell(_) => None,
    };
    // Retail modifier map: Ctrl = force fire, Alt = force move,
    // Ctrl+Shift = attack move, Ctrl+Alt = guard area. Shift alone only makes a
    // Cell's What_Action answer Move — see `OrderModifier` for the full
    // derivation.
    let modifier = resolve_order_modifiers(
        is_ctrl_held(input),
        is_shift_held(input),
        is_alt_held(input),
    );
    // The object receiver 4D74E0 reads the force-move key itself
    // (`0x004D79EC..0x004D7A14`), whatever chord it is part of.
    let force_move_key = is_alt_held(input);
    // Ares' Ivan rung reads the force-fire key the same way
    // ([`super::ares_ivan_grinds`]).
    let force_fire_key = is_ctrl_held(input);
    let order_mode = input.queued_order_mode();
    let Some(owner) = preferred_local_owner(bus.sim_runtime) else {
        return false;
    };
    let owner_id: InternedId = bus
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .and_then(|s| s.interner().get(&owner))
        .unwrap_or_default();
    let translucent_viewer = bus.sim_runtime.runtime().and_then(|rt| {
        crate::app::match_runtime::tactical_queries::translucent_fog_viewer_for(
            config,
            sandbox_full_visibility,
            bus.sim_runtime.local_player_owner(),
            &rt.simulation,
        )
    });
    let selected_ids = selected_stable_ids_in_order(
        bus.sim_runtime.runtime().map(|rt| &rt.simulation),
        bus.rules(),
        input.selection_order(),
        input.selection_order_pending(),
    );
    let planning = input.planning().active();

    let outcome = if let Some(rt) = bus.sim_runtime.write_sim(SimWrite::Command) {
        let click_inputs = ClickInputs {
            config,
            painted_anchors,
            sandbox_full_visibility,
            target,
            raw_cell,
            world_point,
            bridge_target: world_point.and_then(|point| input.bridge_target_at(point)),
            modifier,
            force_move_key,
            force_fire_key,
            order_mode,
            owner,
            owner_id,
            translucent_viewer,
            selected_ids,
            select_friendly_clicks,
            planning,
            formation_locks: input.formation_locks(),
        };
        dispatch_context_order_in_sim(&rt.simulation, &rt.resources.rules, &click_inputs)
    } else {
        ContextDispatchResult::Finish {
            queued: Vec::new(),
            speaker_id: None,
            rally_announce: false,
            planning_cell: None,
            fallback_consumed: false,
        }
    };

    match outcome {
        ContextDispatchResult::Select(flag) => {
            if flag {
                *selects = true;
            }
            false
        }
        ContextDispatchResult::ConsumedNothing => true,
        ContextDispatchResult::Finish {
            queued,
            speaker_id,
            rally_announce,
            planning_cell,
            fallback_consumed,
        } => {
            finish_order(
                input,
                bus,
                match_audio,
                target_lines,
                strings,
                sounds,
                queued,
                speaker_id,
                rally_announce,
                planning_cell,
            ) || fallback_consumed
        }
    }
}

/// Runs the ordered native context-order dispatch ladder against `sim` and
/// returns the [`ContextDispatchResult`] for [`queue_context_order`] to commit.
fn dispatch_context_order_in_sim(
    sim: &Simulation,
    rules: &RuleSet,
    click: &ClickInputs<'_>,
) -> ContextDispatchResult {
    let overlay_registry = rules.overlay_registry();
    let control = sim.control_projection();
    let (resolved, mut acc) = match resolve_click_context(sim, &control, rules, click) {
        Ok(pair) => pair,
        Err(early) => return early,
    };

    if let Some(target) = click.bridge_target {
        // An explicit surface is a precise ground move. Preserve the
        // normal control and cell gates, but never retarget an adjacent
        // cell, activate an object or spread a formation onto another deck.
        let mut speaker = None;
        for &entity_id in &acc.selected_units {
            if crate::app::input::commands::cell_move_goal_with(
                sim,
                &control,
                rules,
                click.owner_id,
                entity_id,
                target.cell,
                Some(target.level),
                false,
            ) == Some(target.cell)
            {
                speaker.get_or_insert(entity_id);
                acc.queued.push(CommandEnvelope::new(
                    click.owner_id,
                    resolved.execute_tick,
                    Command::MoveToDeck {
                        entity_id,
                        target_rx: target.cell.0,
                        target_ry: target.cell.1,
                        level: target.level,
                    },
                ));
            }
        }
        if acc.queued.is_empty() {
            return ContextDispatchResult::ConsumedNothing;
        }
        return acc.finish(
            speaker,
            Some(crate::app::input::planning_mode::PlanningCell::Click(
                target.cell,
            )),
            true,
        );
    }

    if let Some(early) = dispatch_head_or_empty_selection(
        sim,
        &control,
        rules,
        overlay_registry,
        click,
        &resolved,
        &mut acc,
    ) {
        return early;
    }

    if let Some(early) =
        dispatch_special_object_prefixes(sim, &control, rules, click, &resolved, &mut acc)
    {
        return early;
    }

    let hover_terrain = match resolved.hover_object {
        Some(HoverObject::Terrain(id)) => Some(id),
        _ => None,
    };
    if let Some(early) = dispatch_attack_and_building_branches(
        sim,
        &control,
        rules,
        overlay_registry,
        click,
        &resolved,
        hover_terrain,
        &mut acc,
    ) {
        return early;
    }

    let (consumed_entry_action, friendly_unit_action) = match dispatch_mobile_capability_prefixes(
        sim,
        &control,
        rules,
        overlay_registry,
        click,
        &resolved,
        &mut acc,
    ) {
        Ok(pair) => pair,
        Err(early) => return early,
    };

    dispatch_mobile_ground_and_object_orders(
        sim,
        &control,
        rules,
        overlay_registry,
        click,
        &resolved,
        hover_terrain,
        consumed_entry_action,
        friendly_unit_action,
        acc,
    )
}

#[cfg(all(test, tests_app_input_a_c))]
#[test]
fn bridge_click_tests_dispatch_the_visible_level_through_the_move_record() {
    use crate::app::match_runtime::sim_tick::{tactical_cells, world_point_to_cell};
    use crate::sim::vision_fixtures::FogStateFixtures;
    let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::crossing_fixture();
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    let id = sim
        .spawn_object("MTNK", "Americans", 12, 18, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test().set_selected_for_test(id, true);
    for level in [4, 8] {
        let (x, y) = crate::map::terrain::iso_to_screen(16, 18, level);
        let point = (x + 30.25, y + 15.75);
        let cell = world_point_to_cell(point.0, point.1, tactical_cells(&sim));
        assert_eq!(cell, (16, 18));
        let click = ClickInputs {
            config: &crate::app::config::Config::new(None),
            painted_anchors: &PaintedAnchors::default(),
            sandbox_full_visibility: true,
            target: ContextOrderTarget::ScreenPoint(point.0, point.1),
            raw_cell: cell,
            world_point: Some(point),
            bridge_target: None,
            modifier: OrderModifier::Normal,
            force_move_key: false,
            force_fire_key: false,
            order_mode: OrderMode::Move,
            owner: "Americans".into(),
            owner_id: owner,
            translucent_viewer: None,
            selected_ids: vec![id],
            select_friendly_clicks: false,
            planning: false,
            formation_locks: &crate::app::input::formation_lock::FormationLocks::default(),
        };
        let ContextDispatchResult::Finish { queued, .. } =
            dispatch_context_order_in_sim(&sim, &rules, &click)
        else {
            panic!("expected move on deck {level}");
        };
        let issued = queued
            .iter()
            .find(|e| matches!(e.payload, Command::MoveToDeck { .. }))
            .unwrap_or_else(|| panic!("deck {level}, orders {queued:?}"));
        let decoded =
            crate::app::input::commands::roundtrip_ordinary_local_megamission(&sim, issued.clone())
                .unwrap();
        assert_eq!(
            decoded.payload,
            Command::MoveToDeck {
                entity_id: id,
                target_rx: 16,
                target_ry: 18,
                level: i16::from(level),
            }
        );
    }
}

#[cfg(all(test, tests_app_input_a_c))]
#[test]
fn bridge_click_tests_check_shroud_at_the_chosen_height_from_the_east_bank() {
    use super::bridge_picker::BridgeTarget;
    use crate::sim::vision_fixtures::FogStateFixtures;

    let (mut sim, mut rules, _) = crate::sim::world::entry_test_fixture::crossing_fixture();
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    let id = sim
        .spawn_object("MTNK", "Americans", 20, 18, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test().set_selected_for_test(id, true);
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
    let cell = (16, 18);
    let orders = |sim: &Simulation, rules: &RuleSet, screen_level, cycle: bool, order_mode| {
        let point = crate::app::input::camera::cell_centre_world_point(16, 18, screen_level);
        let click = ClickInputs {
            config: &crate::app::config::Config::new(None),
            painted_anchors: &PaintedAnchors::default(),
            sandbox_full_visibility: false,
            target: ContextOrderTarget::ScreenPoint(point.0, point.1),
            raw_cell: cell,
            world_point: Some(point),
            bridge_target: cycle.then_some(BridgeTarget { cell, level: 4 }),
            modifier: if cycle {
                OrderModifier::ForceMove
            } else {
                OrderModifier::Normal
            },
            force_move_key: cycle,
            force_fire_key: false,
            order_mode,
            owner: "Americans".into(),
            owner_id: owner,
            translucent_viewer: None,
            selected_ids: vec![id],
            select_friendly_clicks: false,
            planning: false,
            formation_locks: &crate::app::input::formation_lock::FormationLocks::default(),
        };
        let ContextDispatchResult::Finish { queued, .. } =
            dispatch_context_order_in_sim(sim, rules, &click)
        else {
            return Vec::new();
        };
        queued.into_iter().map(|e| e.payload).collect::<Vec<_>>()
    };
    let lower = Command::MoveToDeck {
        entity_id: id,
        target_rx: 16,
        target_ry: 18,
        level: 4,
    };
    let direct = [Command::MoveFlash { rx: 16, ry: 18 }, lower.clone()];
    // A tank allowed into unexplored territory keeps the exact deck.
    assert_eq!(orders(&sim, &rules, 4, false, OrderMode::Move), direct);
    rules.object_mut_for_test("MTNK").unwrap().move_to_shroud = false;
    assert!(orders(&sim, &rules, 4, false, OrderMode::Move).is_empty());

    // Level 4 projects onto (14,16). Leave the upper deck's (12,14)
    // unexplored and the crossing itself visible to the wheel picker.
    sim.fog_mut_for_test()
        .reveal_cells_for_owner(owner, [cell, (14, 16)]);
    assert!(sim.clicked_cell_is_shrouded(owner, cell).unwrap());
    assert_eq!(orders(&sim, &rules, 4, false, OrderMode::Move), direct);
    assert_eq!(orders(&sim, &rules, 8, true, OrderMode::Move), [lower]);
    assert!(orders(&sim, &rules, 8, false, OrderMode::Move).is_empty());

    // Sticky attack-move falls back to Move for this unarmed type.
    assert!(!sim.techno_can_attack_move(id, &rules));
    assert_eq!(
        orders(&sim, &rules, 4, false, OrderMode::AttackMove),
        direct
    );
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
    sim.fog_mut_for_test()
        .reveal_cells_for_owner(owner, [cell, (12, 14)]);
    assert!(!sim.clicked_cell_is_shrouded(owner, cell).unwrap());
    assert!(orders(&sim, &rules, 4, false, OrderMode::AttackMove).is_empty());
    assert!(orders(&sim, &rules, 4, false, OrderMode::Move).is_empty());
    assert!(orders(&sim, &rules, 8, true, OrderMode::Move).is_empty());
}

#[cfg(all(test, tests_app_input_a_c))]
#[test]
fn bridge_click_tests_cycle_under_a_vehicle_then_refuse_a_collapsed_destination() {
    use crate::app::input::cursor::CursorTargets;
    use crate::sim::vision_fixtures::FogStateFixtures;
    let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::crossing_fixture();
    let owner = sim.intern("Americans");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(33, 33);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    let upper = sim
        .spawn_object("MTNK", "Americans", 16, 13, 0, &rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::MoveToDeck {
            entity_id: upper,
            target_rx: 16,
            target_ry: 18,
            level: 8,
        },
        Some(&rules)
    ));
    for _ in 0..250 {
        let grid = sim.path_grid_snapshot();
        assert!(
            sim.advance_tick(&[], Some(&rules), grid.as_deref(), None, 67)
                .frame_committed
        );
    }
    let pos = sim.entities().get(upper).unwrap().position;
    assert_eq!((pos.rx(), pos.ry(), pos.z()), (16, 18, 8));
    let id = sim
        .spawn_object("MTNK", "Americans", 12, 18, 0, &rules)
        .unwrap();
    sim.entities_mut_for_test().set_selected_for_test(id, true);
    let point = (-59.75, 420.75);
    let mut input = MatchInputState::new(Default::default());
    input.set_camera_position(-200.0, 200.0);
    input.set_zoom_immediate(1.5);
    input.set_cursor_position((point.0 + 200.0) * 1.5, (point.1 - 200.0) * 1.5);
    let mut keys = Default::default();
    input.record_modifier_key(
        &mut keys,
        winit::keyboard::KeyCode::AltLeft,
        None,
        true,
        false,
    );
    let painted = PaintedAnchors::default();
    let hover = hover_object_at_point(
        crate::app::input::entity_pick::PresentedWorld {
            sim: &sim,
            rules: Some(&rules),
            painted_anchors: Some(&painted),
            translucent_viewer: None,
            high_terrain: crate::app::config::Config::new(None).high_terrain_building_lift(),
        },
        point.0,
        point.1,
        "Americans",
        true,
    );
    assert_eq!(hover.map(HoverObject::id), Some(upper));
    let targets = CursorTargets {
        selected: vec![id],
        hover,
    };
    assert!(input.cycle_bridge(&sim, true, &targets, -1.0));
    let expected = super::bridge_picker::BridgeTarget {
        cell: (16, 18),
        level: 4,
    };
    assert_eq!(
        input.bridge_preview(&sim, &rules, true, &targets),
        Some((expected, true))
    );
    let click = ClickInputs {
        config: &crate::app::config::Config::new(None),
        painted_anchors: &painted,
        sandbox_full_visibility: true,
        target: ContextOrderTarget::ScreenPoint(input.cursor_x(), input.cursor_y()),
        raw_cell: (16, 18),
        world_point: Some(point),
        bridge_target: input.bridge_target_at(point),
        modifier: OrderModifier::ForceMove,
        force_move_key: true,
        force_fire_key: false,
        order_mode: OrderMode::Move,
        owner: "Americans".into(),
        owner_id: owner,
        translucent_viewer: None,
        selected_ids: vec![id],
        select_friendly_clicks: true,
        planning: false,
        formation_locks: input.formation_locks(),
    };
    let ContextDispatchResult::Finish { queued, .. } =
        dispatch_context_order_in_sim(&sim, &rules, &click)
    else {
        panic!("upper vehicle intercepted a lower deck move")
    };
    assert_eq!(queued.len(), 1);
    let decoded =
        crate::app::input::commands::roundtrip_ordinary_local_megamission(&sim, queued[0].clone())
            .unwrap();
    assert_eq!(
        decoded.payload,
        Command::MoveToDeck {
            entity_id: id,
            target_rx: 16,
            target_ry: 18,
            level: 4,
        }
    );
    let terrain = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
    let section = terrain
        .bridge_spans()
        .unwrap()
        .at_level((16, 18), 4)
        .unwrap()
        .section;
    assert!(terrain.damage_span_section(section, true));
    assert_eq!(
        input.bridge_preview(&sim, &rules, true, &targets),
        Some((expected, false))
    );
    assert!(matches!(
        dispatch_context_order_in_sim(&sim, &rules, &click),
        ContextDispatchResult::ConsumedNothing
    ));
}

fn foot_shrouded(
    sim: &Simulation,
    rules: &RuleSet,
    click: &ClickInputs<'_>,
    resolved: &ResolvedClick,
    id: u64,
) -> bool {
    !click.sandbox_full_visibility
        && sim
            .foot_cell_shroud_action(
                click.owner_id,
                id,
                (resolved.target_rx, resolved.target_ry),
                rules,
            )
            .is_some()
}

/// Resolves the hovered object/blip, projected selection, clamped click cell,
/// head release hook, and effective modifiers.
fn resolve_click_context(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    click: &ClickInputs<'_>,
) -> Result<(ResolvedClick, OrderAccumulator), ContextDispatchResult> {
    let execute_tick = sim.session().tick();
    let mut modifier = click.modifier;
    let hover_object = match click.target {
        ContextOrderTarget::ScreenPoint(..) => {
            let (world_x, world_y) = click.world_point.expect("tactical input has a world point");
            hover_object_at_point(
                crate::app::input::entity_pick::PresentedWorld {
                    sim,
                    rules: Some(rules),
                    painted_anchors: Some(click.painted_anchors),
                    translucent_viewer: click.translucent_viewer,
                    high_terrain: click.config.high_terrain_building_lift(),
                },
                world_x,
                world_y,
                &click.owner,
                click.sandbox_full_visibility,
            )
        }
        // Radar653C6A asks What_Action for the tracker identity returned
        // by656750, never the tactical object at the camera-clamped cell.
        ContextOrderTarget::Radar(target) => target.tracker_hit.and_then(|id| {
            crate::app::input::entity_pick::hover_object_by_id(sim, id, &click.owner)
        }),
        ContextOrderTarget::ContactCell(_) => None,
    };
    // Resolve a blip as ground before any object action or order can
    // inspect the unseen enemy. Both views use the same displayed point.
    let (hover_object, (target_rx, target_ry)) =
        match (click.target, hover_object, click.bridge_target) {
            (ContextOrderTarget::ScreenPoint(..), hover, Some(target)) => {
                if !super::bridge_picker::allows_hover(hover)
                    || !target.available(sim, click.sandbox_full_visibility)
                {
                    return Err(ContextDispatchResult::ConsumedNothing);
                }
                (None, target.cell)
            }
            (_, Some(HoverObject::Contact(contact)), _) => {
                modifier = modifier.at_contact(click.order_mode);
                (None, contact.cell)
            }
            (ContextOrderTarget::ContactCell(cell), _, _) => {
                modifier = modifier.at_contact(click.order_mode);
                (None, cell)
            }
            _ => (hover_object, click.raw_cell),
        };
    let hover = hover_object.and_then(HoverObject::techno);
    let current_objects = projected_order_selection(
        sim,
        Some(rules),
        &click.selected_ids,
        hover.as_ref().map(|target| target.stable_id),
    );
    if current_objects.is_empty() {
        return Err(ContextDispatchResult::Select(false));
    }
    let speaker_id = current_objects.first().copied();
    // `CurrentObjects`: DetermineAction and the gates that read the
    // selection's size see every selected object. Orders go only to the
    // objects whose ClickedAction can still send one.
    let selected_ids = sim.click_order_receivers(&current_objects, rules.ares());
    let mut selected_units: Vec<u64> = Vec::new();
    for &sid in &selected_ids {
        let Some(entity) = sim.entities().get(sid) else {
            continue;
        };
        if !entity.category().is_structure() {
            selected_units.push(sid);
        }
    }
    // Techno's Shift rung (`0x00700082` -> action 8) precedes the
    // Infantry and Unit class rows, but not the Ares hooks at their heads
    // ([`head_release`]). Let the selection consumer handle Shift over a
    // visible object;
    // bare ground still reaches its immediate Move. Berserk-only groups
    // keep their native base-action-zero route below.
    let shift_key_action = hover_object
        .and_then(|object| object_key_target(object, hover.as_ref()))
        .filter(|_| modifier == OrderModifier::Shift && !selected_ids.is_empty())
        .and_then(|(object, target)| {
            let owner = cursor_owner(sim, rules, &current_objects, object)?;
            object_key_action_with(
                sim,
                control,
                rules,
                owner,
                object,
                target,
                modifier,
                click.force_move_key,
            )
        });
    // Selection__DispatchMultiUnitOrder clamps the shared Cell first
    // (`0x004AE77E`, `Clamp_To_Playfield @ 0x00586E50`); every later
    // receiver's What_Action and ClickedAction see it. Object hit-testing
    // above keeps the raw screen-derived world point.
    let (target_rx, target_ry) = sim.clamped_click_cell((target_rx, target_ry));
    let head = head_release(
        sim,
        rules,
        &current_objects,
        hover.as_ref(),
        (target_rx, target_ry),
        shift_key_action,
    );
    if head == Some(HeadRelease::ToggleSelect) {
        return Err(ContextDispatchResult::Select(false));
    }
    // The chord test fails — and the order resolves normally — unless every
    // selected object can accept an attack-move order. The walk covers the
    // whole selection, so a selected building or aircraft kills the chord.
    if modifier == OrderModifier::AttackMove
        && !selection_can_attack_move(sim, Some(rules), &current_objects)
    {
        modifier = if click.force_move_key {
            OrderModifier::ForceMove
        } else {
            OrderModifier::Normal
        };
    }
    // Techno What_Action answers Self for the lone selected object clicking
    // itself (`0x007000B9..0x007000E8`) before Alt's force-move rung
    // (`0x007001E9..0x00700217`), so Alt leaves that click a plain one.
    if modifier != OrderModifier::Shift
        && hover
            .as_ref()
            .is_some_and(|target| current_objects.as_ref() == [target.stable_id])
    {
        modifier = OrderModifier::Normal;
    }
    // Foot's shroud rung makes Shift's answer Move or NoMove, as it does
    // Alt's ([`object_key_action`]), and the release dispatches it: each
    // receiver takes its own, as under Alt. Infantry's Engineer arms
    // after the rung ignore its answer, so the Engineer prefixes below
    // run as they do for Alt. The key rungs still see Shift
    // (`key_modifier`): its rung admits a player's object that is no
    // loaner, Alt's only one the player may control (vt+0xA0). A
    // selected building's rungs read the force-move key itself
    // ([`building_click_orders`]), so its Shift orders nothing.
    let key_modifier = modifier;
    if matches!(
        shift_key_action,
        Some(ObjectKeyAction::Move | ObjectKeyAction::NoMove)
    ) {
        modifier = OrderModifier::ForceMove;
    }
    let shift_click = modifier == OrderModifier::Shift;
    let force_fire = modifier == OrderModifier::ForceFire;
    let force_move = modifier == OrderModifier::ForceMove
        || (modifier == OrderModifier::AttackMove && click.force_move_key);
    // Legacy capability batches below run for ordinary input. Engineer
    // overrides run in their native prefix for every chord except Shift;
    // forced C4/infiltration use the shared admitted-Attack suffix.
    let context_actions_enabled = matches!(
        modifier,
        OrderModifier::Normal | OrderModifier::Shift | OrderModifier::AttackMove
    );
    // A held chord overrides the sticky sidebar order mode for this click.
    let order_mode = match modifier {
        OrderModifier::AttackMove => OrderMode::AttackMove,
        _ => click.order_mode,
    };

    Ok((
        ResolvedClick {
            execute_tick,
            hover_object,
            hover,
            target_rx,
            target_ry,
            current_objects: current_objects.into_owned(),
            speaker_id,
            head,
            modifier,
            key_modifier,
            shift_click,
            force_fire,
            force_move,
            context_actions_enabled,
            order_mode,
        },
        OrderAccumulator {
            selected_ids,
            selected_units,
            queued: Vec::new(),
            rally_announce: false,
            consumed_attack_action: false,
        },
    ))
}

/// Handles `HeadRelease::Hook` (Detonate, EMP'd deployer NoDeploy) and
/// selections with no click-order receivers (self-detonate / berserk clicks).
fn dispatch_head_or_empty_selection(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    click: &ClickInputs<'_>,
    resolved: &ResolvedClick,
    acc: &mut OrderAccumulator,
) -> Option<ContextDispatchResult> {
    if let Some(HeadRelease::Hook(release)) = resolved.head {
        return Some(match release {
            // Detonate passes the ClickedAction refusal (0x4D74EC).
            Err(bombed) => {
                if let Some(record) = sim.encode_detonate_record(bombed) {
                    acc.queued.push(CommandEnvelope::new(
                        click.owner_id,
                        resolved.execute_tick,
                        Command::SynchronizedRecord { record },
                    ));
                }
                acc.take_finish(None, false)
            }
            // An EMP'd deployer's NoDeploy over himself: each other
            // receiver's ClickedAction asks its own What_Action over
            // him, as over any selected object; his own is NoDeploy
            // again, which orders nothing.
            Ok(LeftRelease::Dispatch) => {
                if let Some(target) = resolved.hover.as_ref() {
                    acc.queued.extend(
                        acc.selected_units
                            .iter()
                            .filter(|&&id| id != target.stable_id)
                            .filter_map(|&id| {
                                object_attack_click_command_with(
                                    sim,
                                    control,
                                    rules,
                                    overlay_registry,
                                    click.owner_id,
                                    resolved.order_mode,
                                    resolved.modifier,
                                    click.force_move_key,
                                    click.force_fire_key,
                                    id,
                                    target.stable_id,
                                )
                            })
                            .map(|order| {
                                CommandEnvelope::new(click.owner_id, resolved.execute_tick, order)
                            }),
                    );
                }
                acc.take_finish(resolved.speaker_id, false)
            }
            Ok(LeftRelease::Nothing) => ContextDispatchResult::ConsumedNothing,
            Ok(LeftRelease::Select) => ContextDispatchResult::Select(true),
        });
    }

    if acc.selected_ids.is_empty() {
        if let Some(target) = resolved.hover.as_ref()
            && self_detonates(sim, rules, &resolved.current_objects, target.stable_id)
            && let Some(record) = sim.encode_detonate_record(target.stable_id)
        {
            acc.queued.push(CommandEnvelope::new(
                click.owner_id,
                resolved.execute_tick,
                Command::SynchronizedRecord { record },
            ));
            return Some(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: None,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            });
        }
        return Some(match berserk_selection_click(
            sim,
            rules,
            &resolved.current_objects,
            resolved.hover.as_ref(),
            (resolved.target_rx, resolved.target_ry),
            click.owner_id,
        ) {
            LeftRelease::Dispatch => ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            },
            LeftRelease::Nothing => ContextDispatchResult::ConsumedNothing,
            LeftRelease::Select => ContextDispatchResult::Select(true),
        });
    }

    None
}

/// Handles the pre-attack object capability prefixes in native order:
/// repair-vehicle branch, Engineer bomb disarm, attached-bomb self-detonation,
/// Engineer building capture/repair, and vehicle capture / stock thief select.
fn dispatch_special_object_prefixes(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    click: &ClickInputs<'_>,
    resolved: &ResolvedClick,
    acc: &mut OrderAccumulator,
) -> Option<ContextDispatchResult> {
    let target = resolved.hover.as_ref()?;
    let hover_self_detonates =
        self_detonates(sim, rules, &resolved.current_objects, target.stable_id);

    let repair_dispatch = unit_repair_branch_orders(
        sim,
        rules,
        &resolved.current_objects,
        &acc.selected_ids,
        target,
        click.owner_id,
        resolved.modifier,
        resolved.order_mode,
        click.force_move_key,
    );
    if repair_dispatch.selects {
        return Some(ContextDispatchResult::Select(true));
    }
    acc.consumed_attack_action |= repair_dispatch.consumed;
    acc.queued.extend(
        repair_dispatch
            .commands
            .into_iter()
            .map(|payload| CommandEnvelope::new(click.owner_id, resolved.execute_tick, payload)),
    );
    acc.selected_units
        .retain(|id| !repair_dispatch.receivers.contains(id));
    acc.selected_ids
        .retain(|id| !repair_dispatch.receivers.contains(id));
    if acc.selected_ids.is_empty() {
        return Some(ContextDispatchResult::Finish {
            queued: std::mem::take(&mut acc.queued),
            speaker_id: resolved.speaker_id,
            rally_announce: acc.rally_announce,
            planning_cell: None,
            fallback_consumed: acc.consumed_attack_action && !repair_dispatch.select_fallback,
        });
    }

    // An Engineer's DisarmBomb is its first action over a bombed object.
    // Every selected object takes its own action
    // (`Selection__DispatchMultiUnitOrder` 0x004AE750, object loop
    // 0x004AE829..0x004AE85A): the Engineers defuse, and over an enemy the rest go on to
    // their own orders below. Over a friend the rest have nothing to do,
    // and the dispatch happens only when the object that owns the cursor
    // is one of the Engineers; otherwise the click selects.
    if resolved.modifier != OrderModifier::Shift || hover_self_detonates {
        let friendly = matches!(
            target.kind,
            HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
        );
        let engineers = disarm_bomb_engineers(
            sim,
            rules,
            &acc.selected_units,
            target.stable_id,
            click.owner_id,
        );
        let dispatched = !engineers.is_empty()
            && (!friendly
                || cursor_owner(sim, rules, &acc.selected_ids, target.stable_id)
                    .is_some_and(|best| engineers.contains(&best)));
        if dispatched {
            for &attacker_id in &engineers {
                acc.queued.push(CommandEnvelope::new(
                    click.owner_id,
                    resolved.execute_tick,
                    Command::Attack {
                        attacker_id,
                        target_id: target.stable_id,
                    },
                ));
            }
            acc.selected_units.retain(|id| !engineers.contains(id));
            acc.selected_ids.retain(|id| !engineers.contains(id));
            if friendly || acc.selected_units.is_empty() {
                return Some(ContextDispatchResult::Finish {
                    queued: std::mem::take(&mut acc.queued),
                    speaker_id: resolved.speaker_id,
                    rally_announce: acc.rally_announce,
                    planning_cell: None,
                    fallback_consumed: false,
                });
            }
        }
    }

    // Attached-bomb self-detonation applies to all four object categories
    // (including selected enemy targets carrying the player's bomb) ahead
    // of attack/entry dispatch, after healer-vehicle, engineer-disarm, and
    // healer-infantry self overrides.
    if hover_self_detonates {
        if let Some(order) = lone_self_healer_guard(
            sim,
            control,
            rules,
            &resolved.current_objects,
            target.stable_id,
        ) {
            acc.queued.extend(
                order.map(|order| CommandEnvelope::new(click.owner_id, resolved.execute_tick, order)),
            );
            return Some(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            });
        }
        if let Some(record) = sim.encode_detonate_record(target.stable_id) {
            acc.queued.push(CommandEnvelope::new(
                click.owner_id,
                resolved.execute_tick,
                Command::SynchronizedRecord { record },
            ));
            return Some(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: None,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            });
        }
    }

    // Infantry51E49E's Engineer building override precedes Ctrl/Alt's
    // base action. Reuse the existing admission/command producer here;
    // later legacy capability batches must not reclassify these actors.
    if resolved.modifier != OrderModifier::Shift
        && let Some(orders) = engineer_capture_orders(sim, rules, &mut acc.selected_units, target)
    {
        acc.consumed_attack_action = true;
        acc.queued.extend(
            orders
                .into_iter()
                .map(|payload| CommandEnvelope::new(click.owner_id, resolved.execute_tick, payload)),
        );
        acc.retain_non_structure_from_units(sim);
        if acc.selected_ids.is_empty() {
            return Some(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: acc.consumed_attack_action,
            });
        }
    }

    if cursor_owner(sim, rules, &resolved.current_objects, target.stable_id).is_some_and(|best| {
        !infantry_garrisons_with(
            sim,
            control,
            rules,
            best,
            target.stable_id,
            resolved.modifier,
            click.force_move_key,
        ) && stock_vehicle_thief_selects(
            sim,
            control,
            rules,
            best,
            target.stable_id,
            resolved.modifier,
            click.force_move_key,
        )
    }) {
        return Some(ContextDispatchResult::Select(true));
    }
    let mut consumed = false;
    acc.selected_units.retain(|&id| {
        if infantry_garrisons_with(
            sim,
            control,
            rules,
            id,
            target.stable_id,
            resolved.modifier,
            click.force_move_key,
        ) {
            return true;
        }
        if stock_vehicle_thief_selects(
            sim,
            control,
            rules,
            id,
            target.stable_id,
            resolved.modifier,
            click.force_move_key,
        ) {
            return false;
        }
        if !vehicle_capture_action(
            sim,
            control,
            rules,
            id,
            target.stable_id,
            resolved.modifier,
            click.force_move_key,
        ) {
            return true;
        }
        consumed = true;
        // Foot4D7716 asks vt+A0 before publishing the Capture event.
        if sim.local_techno_controllable_with(control, id, rules) {
            acc.queued.push(CommandEnvelope::new(
                click.owner_id,
                resolved.execute_tick,
                Command::MegaMission {
                    entity_id: id,
                    mission: crate::sim::mission::MissionType::Capture,
                    target: None,
                    destination: Some(TargetKind::Entity(target.stable_id)),
                },
            ));
        }
        false
    });
    if consumed {
        acc.consumed_attack_action = true;
        acc.retain_non_structure_from_units(sim);
        if acc.selected_ids.is_empty() {
            return Some(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: acc.consumed_attack_action,
            });
        }
    }

    None
}

/// Handles terrain-object / enemy-object / forced / unforced cell attack
/// branches, then selected-building orders (mixed with mobile receivers or
/// structure-only selections).
#[allow(clippy::too_many_arguments)]
fn dispatch_attack_and_building_branches(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    click: &ClickInputs<'_>,
    resolved: &ResolvedClick,
    hover_terrain: Option<u64>,
    acc: &mut OrderAccumulator,
) -> Option<ContextDispatchResult> {
    // Attack-capable Ctrl receivers, including fixed/occupied buildings,
    // resolve the same action as the cursor before the legacy rally/mobile
    // split. Non-attack capabilities keep their existing handlers below.
    // Over a Terrain object the cursor owner's key rungs answer first
    // ([`object_key_action`]): Alt's Move dispatches each receiver's own
    // (a building's are its own orders below). When they refuse, as for
    // a plain, Ctrl or Ctrl+Shift click, each receiver takes its
    // What_Action on the object (`terrain_object_feedback` for the
    // cursor).
    let terrain_target = hover_terrain.filter(|&terrain| {
        cursor_owner(sim, rules, &resolved.current_objects, terrain).is_none_or(|owner| {
            object_key_action_with(
                sim,
                control,
                rules,
                owner,
                terrain,
                None,
                resolved.key_modifier,
                click.force_move_key,
            )
            .is_none()
        })
    });
    // Ctrl+Alt over a Terrain object whose key rungs refused still holds
    // Ctrl for the later rungs ([`terrain_forced`]).
    let object_forced =
        resolved.force_fire || (terrain_target.is_some() && terrain_forced(resolved.modifier));
    let attack_target = match (resolved.hover_object, terrain_target) {
        (Some(HoverObject::Techno(target)), _) => TargetKind::Entity(target.stable_id),
        (_, Some(id)) => TargetKind::Entity(id),
        _ => TargetKind::Cell(resolved.target_rx, resolved.target_ry),
    };
    let enemy_object = resolved.hover.as_ref().is_some_and(|target| match target.kind {
        HoverTargetKind::EnemyUnit => true,
        // A campaign can give control without an outgoing alliance. Let
        // the lone selected player-controlled building answer its own
        // click before an armed building or garrison consumes the click
        // through the enemy-object attack branch.
        HoverTargetKind::EnemyStructure => {
            resolved.current_objects.as_ref() != [target.stable_id]
                || !sim
                    .entities()
                    .get(target.stable_id)
                    .is_some_and(|entity| control.can_order(entity.owner()))
        }
        _ => false,
    });
    let cell_shot = resolved.force_fire && matches!(attack_target, TargetKind::Cell(..));
    let attack_dispatch = if resolved.force_fire
        || terrain_target.is_some()
        || (enemy_object && resolved.context_actions_enabled)
    {
        // Foot's shroud wrapper takes a Foot's forced shot at a shrouded
        // Cell back.
        // At depth a transport can still answer Enter or NoEnter. In RA2
        // mode a Unit's building-entry arm also
        // runs over Ctrl's Attack base action. Let the entry rules handle
        // those receivers below before force-fire attacks the target.
        let submerged = resolved.hover.as_ref().filter(|target| {
            resolved.force_fire && super::action::below_attack_depth(sim, target.stable_id)
        });
        let ra2_structure_target = resolved.hover.as_ref().filter(|target| {
            resolved.force_fire
                && rules.ra2()
                && sim
                    .entities()
                    .get(target.stable_id)
                    .is_some_and(|e| e.category().is_structure())
        });
        let receivers: Vec<u64> = acc
            .selected_ids
            .iter()
            .copied()
            .filter(|&id| !(cell_shot && foot_shrouded(sim, rules, click, resolved, id)))
            .filter(|&id| {
                let target = submerged.or_else(|| {
                    ra2_structure_target.filter(|_| {
                        sim.entities()
                            .get(id)
                            .is_some_and(|e| e.category().is_unit())
                    })
                });
                !target.is_some_and(|target| {
                    super::hovered_entry_action(
                        sim,
                        control,
                        rules,
                        id,
                        target,
                        resolved.key_modifier,
                        click.force_move_key,
                        Some(overlay_registry),
                    )
                    .is_some()
                })
            })
            .collect();
        attack_branch_orders(
            sim,
            rules,
            &receivers,
            attack_target,
            object_forced,
            resolved.order_mode,
            overlay_registry,
        )
    } else if let TargetKind::Cell(rx, ry) = attack_target
        && !resolved.force_fire
        && resolved.modifier != OrderModifier::GuardArea
    {
        // Each selected object's What_Action on the Cell reaches its
        // unforced Attack rung on its own (0x004AE750's object loop);
        // its tail is the forced shot's (Attack, a healing Unit's
        // AttackSupport, or Infantry's GuardArea). Other answers keep the
        // object on its Move rungs below, as does Foot's shroud wrapper.
        let rung: Vec<u64> = acc
            .selected_ids
            .iter()
            .copied()
            .filter(|&id| {
                !foot_shrouded(sim, rules, click, resolved, id)
                    && sim.cell_attack_rung_admits_with(
                        control,
                        id,
                        (rx, ry),
                        rules,
                        Some(overlay_registry),
                    )
                    && matches!(
                        armed_action_with(
                            sim,
                            control,
                            rules,
                            id,
                            &attack_target,
                            true,
                            Some(overlay_registry),
                        ),
                        Some(
                            AttackAction::Attack
                                | AttackAction::AttackSupport
                                | AttackAction::GuardArea
                        )
                    )
            })
            .collect();
        attack_branch_orders(
            sim,
            rules,
            &rung,
            attack_target,
            true,
            resolved.order_mode,
            overlay_registry,
        )
    } else {
        AttackDispatch {
            receivers: std::collections::BTreeSet::new(),
            commands: Vec::new(),
            consumed: false,
            select_fallback: false,
            selects: false,
        }
    };
    acc.consumed_attack_action |= attack_dispatch.consumed;
    acc.queued.extend(
        attack_dispatch
            .commands
            .into_iter()
            .map(|command| CommandEnvelope::new(click.owner_id, resolved.execute_tick, command)),
    );
    let attack_receivers = attack_dispatch.receivers;
    let select_fallback = attack_dispatch.select_fallback;
    if let TargetKind::Entity(target_id) = attack_target {
        let receivers: Vec<u64> = attack_receivers.iter().copied().collect();
        match object_click_release(
            sim,
            rules,
            &resolved.current_objects,
            &receivers,
            target_id,
            overlay_registry,
            object_forced,
        ) {
            LeftRelease::Select => return Some(ContextDispatchResult::Select(true)),
            LeftRelease::Nothing => return Some(ContextDispatchResult::ConsumedNothing),
            LeftRelease::Dispatch => {}
        }
    }
    // A blocked stationary actor cannot suppress another selected actor's
    // accepted attack. An owner this branch took has decided the release
    // above; otherwise, with every receiver taken, Action7 alone allows
    // click-selection and Action0 consumes the click.
    acc.selected_ids.retain(|id| !attack_receivers.contains(id));
    if acc.selected_ids.is_empty() {
        return Some(ContextDispatchResult::Finish {
            queued: std::mem::take(&mut acc.queued),
            speaker_id: resolved.speaker_id,
            rally_announce: acc.rally_announce,
            planning_cell: None,
            fallback_consumed: acc.consumed_attack_action && !select_fallback,
        });
    }
    acc.selected_units
        .retain(|id| !attack_receivers.contains(id));
    let mobile_count = acc.selected_units.len();
    let structure_selected = acc.selected_ids.iter().any(|&id| {
        sim.entities()
            .get(id)
            .is_some_and(|entity| entity.category().is_structure())
    });

    // Each selected building answers its own What_Action in the click
    // loops (`0x004AE829..0x004AE85A` over an object, `0x004AE95B..0x004AE990`
    // on a Cell). Beside mobile receivers, theirs decide the release below.
    if structure_selected && mobile_count > 0 {
        let (orders, announce) = building_click_orders(
            sim,
            rules,
            &acc.selected_ids,
            click.owner_id,
            resolved.hover.as_ref(),
            hover_terrain,
            (resolved.target_rx, resolved.target_ry),
            resolved.modifier,
            click.force_move_key,
        );
        acc.queued.extend(
            orders
                .into_iter()
                .map(|command| CommandEnvelope::new(click.owner_id, resolved.execute_tick, command)),
        );
        acc.rally_announce |= announce;
    }

    if structure_selected && mobile_count == 0 {
        return Some(match building_selection_click(
            sim,
            rules,
            overlay_registry,
            &resolved.current_objects,
            &acc.selected_ids,
            click.owner_id,
            resolved.hover.as_ref(),
            hover_terrain,
            (resolved.target_rx, resolved.target_ry),
            resolved.modifier,
            click.force_move_key,
        ) {
            BuildingClick::Select => ContextDispatchResult::Select(true),
            BuildingClick::Nothing => ContextDispatchResult::ConsumedNothing,
            BuildingClick::Orders(orders, announce) => {
                acc.queued.extend(orders.into_iter().map(|command| {
                    CommandEnvelope::new(click.owner_id, resolved.execute_tick, command)
                }));
                acc.rally_announce |= announce;
                ContextDispatchResult::Finish {
                    queued: std::mem::take(&mut acc.queued),
                    speaker_id: resolved.speaker_id,
                    rally_announce: acc.rally_announce,
                    planning_cell: None,
                    fallback_consumed: acc.consumed_attack_action,
                }
            }
        });
    }

    None
}

/// Handles mobile-only hovered-object capabilities in native order:
/// infiltrator capture, garrison entry, passenger/building entry, C4 sabotage,
/// lone self-click / NoDeploy / foot self-release, friendly Ivans, and
/// friendly-click selection fallback. Returns `Ok((consumed_entry_action,
/// friendly_unit_action))` when remaining mobile units fall through to
/// ground/object movement or attack.
fn dispatch_mobile_capability_prefixes(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    click: &ClickInputs<'_>,
    resolved: &ResolvedClick,
    acc: &mut OrderAccumulator,
) -> Result<(bool, bool), ContextDispatchResult> {
    let mut consumed_building_action = false;
    // Unforced late infiltration follows the garrison/C4 prefixes.
    // Forced Attack uses the same suffix in attack_branch_orders.
    if resolved.context_actions_enabled
        && let Some(target) = resolved.hover.as_ref()
    {
        if let Some(orders) = infiltrator_capture_orders(
            sim,
            rules,
            Some(overlay_registry),
            &mut acc.selected_units,
            target,
            resolved.key_modifier,
            click.force_move_key,
        ) {
            consumed_building_action = true;
            acc.queued.extend(
                orders
                    .into_iter()
                    .map(|command| CommandEnvelope::new(click.owner_id, resolved.execute_tick, command)),
            );
        }
        if consumed_building_action && acc.selected_units.is_empty() {
            return Err(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            });
        }
    }

    // Infantry garrison precedes transport, hospital, armory, and grinder
    // entry actions, and also runs under Alt ([`infantry_garrisons`]).
    if let Some(target) = resolved.hover.as_ref() {
        let orders = garrison_entry_orders(
            sim,
            rules,
            &acc.selected_units,
            target.stable_id,
            resolved.key_modifier,
            click.force_move_key,
        );
        if !orders.is_empty() {
            acc.selected_units.retain(|&id| {
                !orders.iter().any(|order| {
                    matches!(order, Command::CaptureBuilding { engineer_id, .. } if *engineer_id == id)
                })
            });
            acc.queued.extend(
                orders
                    .into_iter()
                    .map(|command| CommandEnvelope::new(click.owner_id, resolved.execute_tick, command)),
            );
            if !resolved.force_move || acc.selected_units.is_empty() {
                return Err(ContextDispatchResult::Finish {
                    queued: std::mem::take(&mut acc.queued),
                    speaker_id: resolved.speaker_id,
                    rally_announce: acc.rally_announce,
                    planning_cell: None,
                    fallback_consumed: false,
                });
            }
        }
    }

    // The passenger rows take Alt's Move too, Ctrl's tail for an
    // unarmed receiver, and Ctrl+Alt where its guard rung refuses or
    // the campaign shroud rung rewrites it (plus RA2's Unit building
    // arm); the objects they leave take the force-move, guard-area, or
    // forced click below.
    let mut consumed_entry_action = false;
    if let Some(target) = resolved.hover.as_ref()
        && let Some(orders) = entry_orders(
            sim,
            rules,
            &resolved.current_objects,
            &mut acc.selected_units,
            target,
            resolved.key_modifier,
            click.force_move_key,
            Some(overlay_registry),
        )
    {
        consumed_building_action = true;
        consumed_entry_action = true;
        acc.queued.extend(
            orders
                .into_iter()
                .map(|command| CommandEnvelope::new(click.owner_id, resolved.execute_tick, command)),
        );
        if acc.selected_units.is_empty() {
            return Err(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            });
        }
    }

    // C4 precedes the late infiltration action (51E9DA before51EE54).
    if resolved.context_actions_enabled
        && let Some(target) = resolved.hover.as_ref()
    {
        let c4_attackers: Vec<_> = acc
            .selected_units
            .iter()
            .copied()
            .filter(|&id| {
                let attacks = infantry_arm_attacks_with(
                    sim,
                    control,
                    rules,
                    id,
                    target.stable_id,
                    resolved.key_modifier,
                    click.force_move_key,
                    Some(overlay_registry),
                );
                infantry_c4_action_with(sim, control, rules, id, target, attacks)
                    == Some(InfantryC4Action::Sabotage)
            })
            .collect();
        if !c4_attackers.is_empty() {
            for attacker_id in c4_attackers {
                acc.queued.push(CommandEnvelope::new(
                    click.owner_id,
                    resolved.execute_tick,
                    Command::PlantC4 {
                        attacker_id,
                        target_building_id: target.stable_id,
                    },
                ));
            }
            return Err(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            });
        }
    }

    let clicked_friendly = resolved.hover.as_ref().is_some_and(|target| {
        matches!(
            target.kind,
            HoverTargetKind::FriendlyUnit | HoverTargetKind::FriendlyStructure
        )
    });
    // Infantry's healer self arm (`0x0051E748`) replaces the lone
    // object's Detonate and self answers; the release dispatches.
    if resolved.context_actions_enabled
        && let Some(target) = resolved.hover.as_ref()
        && let Some(order) = lone_self_healer_guard(
            sim,
            control,
            rules,
            &resolved.current_objects,
            target.stable_id,
        )
    {
        acc.queued.extend(
            order.map(|order| CommandEnvelope::new(click.owner_id, resolved.execute_tick, order)),
        );
        return Err(ContextDispatchResult::Finish {
            queued: std::mem::take(&mut acc.queued),
            speaker_id: resolved.speaker_id,
            rally_announce: acc.rally_announce,
            planning_cell: None,
            fallback_consumed: false,
        });
    }
    if resolved.context_actions_enabled
        && let Some(cmd) = self_click_command(
            sim,
            rules,
            Some(overlay_registry),
            click.owner_id,
            &resolved.current_objects,
            resolved.hover.as_ref(),
            click.planning,
        )
    {
        acc.queued
            .push(CommandEnvelope::new(click.owner_id, resolved.execute_tick, cmd));
        return Err(ContextDispatchResult::Finish {
            queued: std::mem::take(&mut acc.queued),
            speaker_id: resolved.speaker_id,
            rally_announce: acc.rally_announce,
            planning_cell: None,
            fallback_consumed: false,
        });
    }
    if resolved.context_actions_enabled
        && resolved.hover.as_ref().is_some_and(|target| {
            self_answers_no_deploy(
                sim,
                rules,
                Some(overlay_registry),
                click.owner_id,
                &resolved.current_objects,
                target,
                click.planning,
            )
        })
    {
        return Err(ContextDispatchResult::Finish {
            queued: std::mem::take(&mut acc.queued),
            speaker_id: resolved.speaker_id,
            rally_announce: acc.rally_announce,
            planning_cell: None,
            fallback_consumed: false,
        });
    }
    if resolved.context_actions_enabled
        && let Some(target) = resolved.hover.as_ref()
        && let Some(release) = lone_self_foot_release(
            sim,
            rules,
            click.owner_id,
            &resolved.current_objects,
            target.stable_id,
            resolved.order_mode,
            click.force_move_key,
        )
    {
        return Err(match release {
            (LeftRelease::Dispatch, order) => {
                acc.queued.extend(order.map(|order| {
                    CommandEnvelope::new(click.owner_id, resolved.execute_tick, order)
                }));
                acc.take_finish(resolved.speaker_id, false)
            }
            _ => ContextDispatchResult::ConsumedNothing,
        });
    }
    // A Crazy Ivan bombs a friend by a plain click, or with Ares walks
    // into an allied Grinder, when the object that owns the cursor is
    // one of those Ivans.
    if clicked_friendly
        && resolved.context_actions_enabled
        && !resolved.force_move
        && let Some(target) = resolved.hover.as_ref()
    {
        let ivans = friendly_ivans(
            sim,
            rules,
            &acc.selected_units,
            resolved.current_objects.len(),
            target.stable_id,
            click.force_fire_key,
            Some(overlay_registry),
        );
        if cursor_owner(sim, rules, &acc.selected_ids, target.stable_id)
            .is_some_and(|best| ivans.iter().any(|&(id, _)| id == best))
        {
            for (id, action) in ivans {
                let order = match action {
                    FriendlyIvanAction::Bomb => Command::Attack {
                        attacker_id: id,
                        target_id: target.stable_id,
                    },
                    // Foot ClickedAction (`0x004D74E0`) case 0xB, for
                    // a receiver the player may order (vt+0xA0).
                    FriendlyIvanAction::Grind => {
                        if !sim.local_techno_controllable_with(control, id, rules) {
                            continue;
                        }
                        Command::MegaMission {
                            entity_id: id,
                            mission: crate::sim::mission::MissionType::Eaten,
                            target: None,
                            destination: Some(TargetKind::Entity(target.stable_id)),
                        }
                    }
                };
                acc.queued
                    .push(CommandEnvelope::new(click.owner_id, resolved.execute_tick, order));
            }
            return Err(ContextDispatchResult::Finish {
                queued: std::mem::take(&mut acc.queued),
                speaker_id: resolved.speaker_id,
                rally_announce: acc.rally_announce,
                planning_cell: None,
                fallback_consumed: false,
            });
        }
    }
    // The cursor owner's What_Action distinguishes a different allied
    // House from an own object. Preserve the capability routes above.
    // The shared release below, not display friendliness, decides
    // Select versus dispatch. Where the owner's action is the friendly
    // selection route it answers Select. RESIDUAL: Shift reaches here
    // only when the owner's Shift rung refused (a mission-only owner,
    // `+0x3D4`); its own action should decide, but the pick toggles.
    let friendly_unit_action = clicked_friendly
        && resolved.hover.as_ref().is_some_and(|target| {
            cursor_owner(sim, rules, &resolved.current_objects, target.stable_id).is_some_and(
                |id| object_action_answers_friendly(sim, &resolved.current_objects, id, target.stable_id),
            )
        });
    if click.select_friendly_clicks
        && clicked_friendly
        && resolved.context_actions_enabled
        && (!friendly_unit_action
            || resolved.modifier == OrderModifier::Shift
            || consumed_building_action
            || acc.consumed_attack_action)
    {
        return Err(
            if consumed_building_action || acc.consumed_attack_action {
                acc.take_finish(resolved.speaker_id, false)
            } else {
                ContextDispatchResult::Select(!friendly_unit_action)
            },
        );
    }

    Ok((consumed_entry_action, friendly_unit_action))
}

/// Dispatches the remaining mobile units to object attack, healer terrain
/// support, Alt force-move over an object, Ctrl+Alt guard area, cell harvest,
/// unarmed Ctrl cell fall-through, or ordinary/formation-locked cell movement.
#[allow(clippy::too_many_arguments)]
fn dispatch_mobile_ground_and_object_orders(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    overlay_registry: &OverlayTypeRegistry,
    click: &ClickInputs<'_>,
    resolved: &ResolvedClick,
    hover_terrain: Option<u64>,
    consumed_entry_action: bool,
    friendly_unit_action: bool,
    mut acc: OrderAccumulator,
) -> ContextDispatchResult {

    // Alt over an object: Techno's force-move rung answers Move for a
    // player's controllable receiver (`0x007001E9..0x00700217`), so
    // nothing under the cursor is a target, and the object receiver
    // 4D74E0 orders the object or a Cell near it
    // ([`Simulation::object_move_click`]). Rungs that answer first
    // (Self) or rewrite it (the passenger rows, [`entry_orders`]) are
    // handled above. The class rungs noted above are not asked here
    // (#605). In a campaign Foot's shroud rung makes the answer Move
    // or NoMove, Shift's too ([`object_key_action`]); each receiver
    // takes its own, and the release dispatches either, so it selects
    // nothing (`0x004ABE88`). An enemy the player cannot see is no
    // object to click, as for the cursor: the Cell under it takes the
    // click.
    let force_move_object = resolved
        .hover_object
        .and_then(|object| object_key_target(object, resolved.hover.as_ref()))
        .filter(|&(object, target)| {
            // A Techno's Ctrl+Alt Move goes through its guard click.
            (resolved.force_move || target.is_none())
                && cursor_owner(sim, rules, &resolved.current_objects, object).is_some_and(
                    |owner| {
                        matches!(
                            object_key_action_with(
                                sim,
                                control,
                                rules,
                                owner,
                                object,
                                target,
                                resolved.key_modifier,
                                click.force_move_key,
                            ),
                            Some(ObjectKeyAction::Move | ObjectKeyAction::NoMove)
                        )
                    },
                )
        });
    let force_move_target = force_move_object.map(|(object, _)| object);
    acc.consumed_attack_action |= force_move_target.is_some();
    // When the cursor owner's key rungs refuse the Techno (vt+0xA0,
    // `0x00700191..0x00700217`), its What_Action takes the attack
    // rung (`0x0070021A`), Ctrl still forcing it under Ctrl+Alt, and
    // that answer decides the release, as for a plain click.
    let owner_key_refused = |target_id| {
        cursor_owner(sim, rules, &resolved.current_objects, target_id).is_some_and(|owner| {
            object_key_action_with(
                sim,
                control,
                rules,
                owner,
                target_id,
                Some(target_id),
                resolved.key_modifier,
                click.force_move_key,
            )
            .is_none()
        })
    };

    // Scroll693271..69328B gives the same picked object to action
    // and release. Re-picking with an empty viewer for Ctrl lost the
    // local shroud and sensor policy; retain the original pick.
    let attack_target = resolved
        .hover
        .as_ref()
        .filter(|target| {
            !resolved.force_move
                && (resolved.force_fire
                    || (click.select_friendly_clicks
                        && friendly_unit_action
                        && matches!(
                            resolved.modifier,
                            OrderModifier::Normal | OrderModifier::AttackMove
                        ))
                    || resolved.modifier == OrderModifier::GuardArea
                    || matches!(
                        target.kind,
                        HoverTargetKind::EnemyUnit | HoverTargetKind::EnemyStructure
                    ))
                || (resolved.force_move
                    && resolved.key_modifier != OrderModifier::Shift
                    && force_move_object.is_none()
                    && target.kind != HoverTargetKind::HiddenEnemy
                    && owner_key_refused(target.stable_id))
        })
        .map(|target| target.stable_id);
    // Foot4DDDE0's hidden-cell wrapper rewrites a nonzero action
    // except the planning action 0x33 to Move when MoveToShroud and the playfield
    // admit it, otherwise NoMove (4DDE8F..4DDEB0). It does not preserve
    // Attack5. The ordinary MTNK fall-through below takes Move; other
    // class/shroud combinations remain part of the shared-cell audit.
    if let Some(target_id) = attack_target {
        // The cursor owner's attack rung, forced or not, decides
        // the release; its guard or Alt Move rung dispatches.
        let release_forced = match resolved.modifier {
            OrderModifier::Normal | OrderModifier::AttackMove => Some(false),
            OrderModifier::ForceFire => Some(true),
            OrderModifier::GuardArea => owner_key_refused(target_id).then_some(true),
            OrderModifier::ForceMove => Some(false),
            OrderModifier::Shift => None,
        };
        // Entries already dispatched the release.
        if !consumed_entry_action
            && let Some(forced) = release_forced
        {
            // A selected building is a receiver as well: when it
            // owns the cursor, its own answer decides the release.
            match object_click_release(
                sim,
                rules,
                &resolved.current_objects,
                &acc.selected_ids,
                target_id,
                overlay_registry,
                forced,
            ) {
                LeftRelease::Select => return ContextDispatchResult::Select(true),
                LeftRelease::Nothing => return ContextDispatchResult::ConsumedNothing,
                LeftRelease::Dispatch => {}
            }
        }
        // A dispatched release selects nothing, whatever each
        // receiver sends (`0x004ABE88`).
        acc.consumed_attack_action = true;
    }
    let planning_cell = if attack_target.is_none() && force_move_target.is_none() {
        Some(crate::app::input::planning_mode::PlanningCell::Click((
            resolved.target_rx,
            resolved.target_ry,
        )))
    } else {
        None
    };
    // VERA formation lock: a ground move, queued and forced ones
    // too, sends each locked unit to its own place around the
    // clicked Cell.
    let locked_cells = (!click.planning
        && attack_target.is_none()
        && force_move_target.is_none()
        && force_move_object.is_none())
    .then(|| {
        locked_move_cells(
            sim,
            click.formation_locks,
            &acc.selected_units,
            (resolved.target_rx, resolved.target_ry),
        )
    })
    .flatten();
    // Resolve the same projected diamond as the camera. Radar, contacts,
    // clamped destinations and object actions have no clicked surface.
    let deck = click.world_point.and_then(|point| {
        if resolved.hover_object.is_some()
            || click.raw_cell != (resolved.target_rx, resolved.target_ry)
        {
            return None;
        }
        super::bridge_picker::BridgeTarget::direct(sim, click.raw_cell, point)
    });
    let selected_units = std::mem::take(&mut acc.selected_units);
    for stable_id in selected_units {
        // An unarmed force-fire fallback always issues a plain move.
        let plain_fire_fallback = resolved.force_fire
            && attack_target.is_none()
            && !foot_shrouded(sim, rules, click, resolved, stable_id);
        let move_mode = if plain_fire_fallback {
            OrderMode::Move
        } else {
            resolved.order_mode
        };
        let deck_level =
            deck.and_then(|target| target.move_level(sim, rules, stable_id, move_mode));
        let payload = if let Some(target_id) = attack_target {
            let Some(payload) = object_attack_click_command_with(
                sim,
                control,
                rules,
                overlay_registry,
                click.owner_id,
                resolved.order_mode,
                resolved.modifier,
                click.force_move_key,
                click.force_fire_key,
                stable_id,
                target_id,
            ) else {
                continue;
            };
            payload
        } else if let Some(order) = hover_terrain.and_then(|terrain| {
            healer_terrain_key_order(
                sim,
                control,
                rules,
                stable_id,
                terrain,
                resolved.key_modifier,
                click.force_move_key,
            )
        }) {
            // A healer's AttackSupport over a Terrain object replaces
            // its Alt or Ctrl+Alt answer (`0x0051E797`).
            order
        } else if let Some((_, Some(target_id))) = force_move_object
            && resolved.key_modifier != OrderModifier::Shift
        {
            // Alt over a Techno: each receiver's own key rungs, and
            // the attack rung for one whose rungs refuse
            // ([`object_attack_click_command`]).
            let Some(payload) = object_attack_click_command_with(
                sim,
                control,
                rules,
                overlay_registry,
                click.owner_id,
                resolved.order_mode,
                resolved.key_modifier,
                click.force_move_key,
                click.force_fire_key,
                stable_id,
                target_id,
            ) else {
                continue;
            };
            payload
        } else if resolved.modifier == OrderModifier::GuardArea
            && force_move_target.is_none()
            && cell_guard_area_action_with(
                sim,
                control,
                rules,
                stable_id,
                Some(click.owner_id),
                (resolved.target_rx, resolved.target_ry),
            )
        {
            // Ctrl+Alt over bare ground uses the same rung as hover;
            // a Foot over shroud takes the Move path below.
            Command::Guard {
                entity_id: stable_id,
                target: Some(TargetKind::Cell(resolved.target_rx, resolved.target_ry)),
            }
        } else if force_move_target.is_none()
            && let Some(order) = cell_harvest_order(
                sim,
                control,
                rules,
                click.owner_id,
                stable_id,
                (resolved.target_rx, resolved.target_ry),
                deck_level,
                resolved.shift_click,
            )
        {
            // The receiver's own Cell action; under Ctrl too once it
            // has no weapon to force-fire (`0x007008C5`).
            order
        } else if plain_fire_fallback {
            // Unarmed Cell-click fall-through resolves the original
            // clicked Cell before committing its Move event.
            push_move_flash(
                &mut acc.queued,
                sim,
                control,
                rules,
                click.owner_id,
                resolved.execute_tick,
                &resolved.current_objects,
                stable_id,
                (resolved.target_rx, resolved.target_ry),
                deck_level,
                resolved.shift_click,
            );
            let Some(goal) = crate::app::input::commands::cell_move_goal_with(
                sim,
                control,
                rules,
                click.owner_id,
                stable_id,
                (resolved.target_rx, resolved.target_ry),
                deck_level,
                resolved.shift_click,
            ) else {
                continue;
            };
            Command::Move {
                entity_id: stable_id,
                target_rx: goal.0,
                target_ry: goal.1,
            }
        } else {
            match resolved.order_mode {
                OrderMode::Move | OrderMode::AttackMove => {
                    if force_move_target.is_none() {
                        push_move_flash(
                            &mut acc.queued,
                            sim,
                            control,
                            rules,
                            click.owner_id,
                            resolved.execute_tick,
                            &resolved.current_objects,
                            stable_id,
                            (resolved.target_rx, resolved.target_ry),
                            deck_level,
                            resolved.shift_click,
                        );
                    }
                    let destination = match force_move_object {
                        Some((object, target)) => {
                            // The receiver's own key answer.
                            let action = match object_key_action_with(
                                sim,
                                control,
                                rules,
                                stable_id,
                                object,
                                target,
                                resolved.key_modifier,
                                click.force_move_key,
                            ) {
                                Some(ObjectKeyAction::NoMove) => {
                                    crate::sim::world::MoveAction::NoMove
                                }
                                _ => crate::sim::world::MoveAction::Move,
                            };
                            crate::app::input::commands::object_move_destination_with(
                                sim,
                                control,
                                rules,
                                click.owner_id,
                                stable_id,
                                object,
                                action,
                                click.force_move_key,
                            )
                        }
                        None => {
                            let cell = locked_cells
                                .as_ref()
                                .and_then(|cells| cells.get(&stable_id))
                                .copied()
                                .unwrap_or((resolved.target_rx, resolved.target_ry));
                            crate::app::input::commands::cell_move_goal_with(
                                sim,
                                control,
                                rules,
                                click.owner_id,
                                stable_id,
                                cell,
                                deck_level.filter(|_| cell == click.raw_cell),
                                resolved.shift_click,
                            )
                            .map(|(rx, ry)| TargetKind::Cell(rx, ry))
                        }
                    };
                    let Some(destination) = destination else {
                        continue;
                    };
                    move_click_command(sim, rules, resolved.order_mode, stable_id, destination)
                }
            }
        };
        let payload = match (payload, deck_level) {
            (
                Command::Move {
                    entity_id,
                    target_rx,
                    target_ry,
                },
                Some(level),
            ) if (target_rx, target_ry) == click.raw_cell => Command::MoveToDeck {
                entity_id,
                target_rx,
                target_ry,
                level,
            },
            (order, _) => order,
        };
        acc.queued.push(CommandEnvelope::new(
            click.owner_id,
            resolved.execute_tick,
            payload,
        ));
    }

    let fallback_consumed = acc.consumed_attack_action;
    acc.finish(resolved.speaker_id, planning_cell, fallback_consumed)
}
