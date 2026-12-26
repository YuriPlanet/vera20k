//! The player-side selection: hotkey modifier state, the ordered selection
//! ledger and its reconciliation with the simulation, and selection mutations
//! with their voice and action-line policies.

use super::{ORDINARY_SELECTION_VOICE_POLICY, SelectionActionLinePolicy, SelectionVoicePolicy};
use crate::app::input::commands::CommandBus;
use crate::app::input::entity_pick::SelectionMutation;
use crate::app::input::state::MatchInputState;
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::beacons::BeaconManager;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::ui_sound::UiSounds;
use crate::sim::command::Command;
use std::collections::{HashSet, VecDeque};

/// Narrow borrowed owners needed to apply a local selection mutation and
/// schedule it through the local command queue.
pub struct SelectionCtx<'a> {
    pub input: &'a mut MatchInputState,
    pub bus: CommandBus<'a>,
    pub match_audio: &'a mut MatchAudioState,
    pub beacons: &'a mut BeaconManager,
    pub show_flash_on_selecting: bool,
}

/// The modifier bits a hotkey press carries.
///
/// The engine packs Shift, Ctrl and Alt into the key value as separate bits and
/// the command dispatcher matches the whole value, so every binding names an
/// exact modifier set. A command bound to a bare key is *rejected* while any
/// modifier is held — the base "does this command accept a modified form?"
/// predicate returns false for every stock command — and the dispatcher then
/// looks for a binding of the full chord instead. That is why holding Ctrl to
/// force-fire and tapping a letter does nothing in retail.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct KeyModifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
}

impl KeyModifiers {
    #[cfg(feature = "dev-overlays")]
    pub fn from_modifiers_state(modifiers: winit::keyboard::ModifiersState) -> Self {
        Self {
            shift: modifiers.shift_key(),
            ctrl: modifiers.control_key(),
            alt: modifiers.alt_key(),
        }
    }

    /// No modifier held — the only state in which a bare-key binding fires.
    pub fn none(self) -> bool {
        !self.shift && !self.ctrl && !self.alt
    }

    pub fn any(self) -> bool {
        !self.none()
    }

    pub fn only_shift(self) -> bool {
        self.shift && !self.ctrl && !self.alt
    }

    pub fn only_ctrl(self) -> bool {
        self.ctrl && !self.shift && !self.alt
    }

    pub fn only_alt(self) -> bool {
        self.alt && !self.shift && !self.ctrl
    }

    /// The VERA-internal dev chord. Stock binds nothing to Ctrl+Shift, so it
    /// collides with no retail hotkey.
    #[cfg(any(feature = "dev-overlays", test))]
    pub fn dev_chord(self) -> bool {
        self.ctrl && self.shift && !self.alt
    }
}

pub fn is_shift_held(input: &MatchInputState) -> bool {
    input.hotkey_modifiers().shift_key()
}

pub fn is_ctrl_held(input: &MatchInputState) -> bool {
    input.hotkey_modifiers().control_key() || input.force_fire_armed()
}

/// Return `true` if either Alt key is currently held.
///
/// Used in order resolution to detect Alt+Ctrl = attack-move (NOT force-fire),
/// matching gamemd's `What_Action_OnCell` Alt-overrides-Ctrl rule.
pub fn is_alt_held(input: &MatchInputState) -> bool {
    input.hotkey_modifiers().alt_key()
}

/// Use the one input order while its revision and rules still apply.
pub fn selected_in_order(
    input: &MatchInputState,
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) -> Vec<u64> {
    let sim = sim_runtime.runtime().map(|rt| &rt.simulation);
    let read = || {
        selected_stable_ids_in_order(
            sim,
            rules,
            input.selection_order(),
            input.selection_order_pending(),
        )
    };
    if let Some(sim) = sim
        && input.selection_order_is_current(sim.revision(), rules.map(|rules| rules.serial()))
    {
        debug_assert!(
            !crate::sim::live_read_check_enabled() || input.selection_order() == read(),
            "the committed selection ledger differs from the selected objects"
        );
        return input.selection_order().to_vec();
    }
    read()
}

/// Read the player-side selection vector in native order. While a selection
/// command is queued the ledger is already the newest local state; after the
/// sim tick, reconciliation trusts the committed selected bits and admits any
/// lifecycle-transferred selection that was not issued by input.
pub fn selected_stable_ids_in_order(
    sim: Option<&crate::sim::world::Simulation>,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    selection_order: &[u64],
    selection_order_pending: bool,
) -> Vec<u64> {
    let Some(sim) = sim else {
        return Vec::new();
    };
    if selection_order_pending {
        selection_order
            .iter()
            .copied()
            .filter(|&id| sim.entities().contains(id))
            .collect()
    } else {
        committed_order(selection_order, sim, rules, &[])
    }
}

/// Successful selections in call order, including contacts that differed
/// from the provisional group after a tag ran.
pub(super) fn frame_selects(outputs: &[crate::sim::world::LifecycleOutput]) -> Vec<u64> {
    outputs
        .iter()
        .filter_map(|output| output.selection_contact())
        .collect()
}

/// Insert the frame's live selections (`frame_selects`, in call order) into the
/// ledger with ObjectClass::Select's front/back rule. Only an unselected
/// object's Select succeeds, so an entry already in a committed ledger left
/// the vector at its Deselect (`0x005F44A0` removes it from `0x00A8ECB8`) and
/// re-enters at its last Select. A pending ledger is input's newest order,
/// which the simulation has not yet committed; its entries keep their place.
fn admit_frame_selects(
    ordered: &mut VecDeque<u64>,
    members: &mut HashSet<u64>,
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    frame_selects: &[u64],
    committed: bool,
) {
    if frame_selects.is_empty() {
        return;
    }
    let mut seen = HashSet::with_capacity(frame_selects.len());
    let last: Vec<_> = frame_selects
        .iter()
        .rev()
        .copied()
        .filter(|&id| seen.insert(id))
        .collect();
    if committed {
        ordered.retain(|id| !seen.contains(id));
        members.retain(|id| !seen.contains(id));
    }
    for id in last.into_iter().rev() {
        if sim.entities().is_selected(id) && members.insert(id) {
            insert_selected_id(ordered, id, sim, rules);
        }
    }
}

/// Selection membership is a transient index, never an iteration authority.
/// The ledger keeps prior order; the frame's live selections enter in call
/// order ([`admit_frame_selects`]); other lifecycle transfers (the raw Select
/// writers) still enter in entity-store order, with the same native
/// front/back insertion as input selection. A deque avoids shifting the whole
/// list for each insertion at the front.
fn committed_order(
    prior: &[u64],
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    frame_selects: &[u64],
) -> Vec<u64> {
    let mut ordered: VecDeque<_> = prior
        .iter()
        .copied()
        .filter(|&id| sim.entities().is_selected(id))
        .collect();
    let mut members: HashSet<_> = ordered.iter().copied().collect();
    admit_frame_selects(&mut ordered, &mut members, sim, rules, frame_selects, true);
    for id in sim.entities().selected_ids() {
        if members.insert(id) {
            insert_selected_id(&mut ordered, id, sim, rules);
        }
    }
    ordered.into()
}

pub(super) fn selection_membership_committed(
    sim: &crate::sim::world::Simulation,
    ordered: &[u64],
) -> bool {
    let mut members: HashSet<_> = ordered.iter().copied().collect();
    members.len() == ordered.len()
        && sim.entities().selected_ids().all(|id| members.remove(&id))
        && members.is_empty()
}

/// Synchronize the app ledger after the due selection commands and lifecycle
/// removals have committed for this frame. `outputs` are the frame's
/// lifecycle facts, whose live selections enter in call order.
pub fn reconcile_selection_order_after_sim(
    input: &mut MatchInputState,
    sim_runtime: &mut SimHost,
    show_flash_on_selecting: bool,
    outputs: &[crate::sim::world::LifecycleOutput],
) {
    let _ = show_flash_on_selecting;
    let Some(runtime) = sim_runtime.runtime() else {
        input.clear_selection_order();
        *input.category_navigation_mut() = Default::default();
        // RESIDUAL: native keeps the scope byte B0FE64 from one scenario
        // into the next; a new VERA match starts with an on-screen scope.
        input.type_select_mut().reset_scope();
        return;
    };
    let selected = frame_selects(outputs);
    reconcile_selection_order_for_sim(
        input,
        &runtime.simulation,
        Some(&runtime.resources.rules),
        &selected,
    );
    // Phobos "Flashing Technos on selecting" sits in ObjectClass::Select
    // (`0x005F46AE`/`0x005F4718`), so the frame's logic Selects flash too.
    #[cfg(feature = "phobos")]
    if show_flash_on_selecting && !selected.is_empty() {
        let automatic: Vec<_> = outputs
            .iter()
            .filter_map(|output| match output {
                crate::sim::world::LifecycleOutput::ObjectSelected { stable_id } => {
                    Some(*stable_id)
                }
                _ => None,
            })
            .collect();
        if !automatic.is_empty()
            && let Some(runtime) = sim_runtime.write_sim(SimWrite::Command)
        {
            runtime
                .simulation
                .flash_selected_for_current_player(&automatic, &runtime.resources.rules);
        }
    }
}

/// Reconcile the existing input owner against its bound simulation. Kept
/// independent of the window so lifecycle boundaries use this same path.
pub(super) fn reconcile_selection_order_for_sim(
    input: &mut crate::app::input::state::MatchInputState,
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    frame_selects: &[u64],
) {
    // Navigation733160 consumes actual pointer expiry through LifecycleOutput,
    // independently of this membership ledger. Alive/Health/Deselect alone
    // do not remove an entry from its retained vector.
    // Keep the existing group order on an exact match. Membership still
    // follows the live selection, including any removals by a tag.
    let insertions = if frame_selects == input.predicted_selection_contacts() {
        &[][..]
    } else {
        frame_selects
    };
    let (order, pending) = selection_order_for_world(
        sim,
        rules,
        input.selection_order(),
        input.selection_order_pending(),
        insertions,
    );
    if pending {
        input.replace_selection_order(order, true);
    } else {
        input.commit_selection_order(order, sim.revision(), rules.map(|rules| rules.serial()));
    }
}

/// Shared reconciliation decision for the live input ledger and a saved
/// local-view record. The simulation's command queue remains authoritative;
/// observing a save boundary neither drains nor applies queued commands.
/// `frame_selects` are the just-finished frame's live selections. A save
/// boundary, between frames, has none.
pub fn selection_order_for_world(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    order: &[u64],
    pending: bool,
    frame_selects: &[u64],
) -> (Vec<u64>, bool) {
    if pending && sim.has_pending_selection_commands() {
        let mut ordered: VecDeque<u64> = order
            .iter()
            .copied()
            .filter(|id| sim.entities().is_object_alive(*id))
            .collect();
        // Native Selects all write the one vector at once, so a logic Select
        // joins the provisional ledger too.
        //
        // RESIDUAL: native commits an input Select at input time, before any
        // later logic Select; here the queued snapshot commits after it.
        // Trigger: a logic Select (crew, escaping passenger, released
        // parasite or their planning partners) while a selection snapshot
        // is queued. Effect: this ledger holds that object beside the
        // input's members, even across owners, and the logic Select's
        // Unselect_All tests and drains the older committed selection; then
        // the snapshot deselects the object, which native keeps (alone,
        // across owners). Frequency: only within a selection input's command
        // latency. Downstream risk: the selection, its Follow and the next
        // orders' recipients.
        let mut members = ordered.iter().copied().collect();
        admit_frame_selects(&mut ordered, &mut members, sim, rules, frame_selects, false);
        return (ordered.into(), true);
    }
    // MainTick55D8AB/55D8B4 commits local Select before Logic55DC9E.
    // A consumed snapshot may have been refused or then deselected by
    // ObjectDestroy/Conceal. Trust committed bits once the queue is drained,
    // rather than waiting forever for those bits to equal the provisional
    // ledger. Deselect5F44A0/expiry733160 do not reset mode or map scope.
    let reconciled = committed_order(order, sim, rules, frame_selects);
    debug_assert!(selection_membership_committed(sim, &reconciled));
    (reconciled, false)
}

pub fn apply_selection_mutation(
    ctx: &mut SelectionCtx<'_>,
    sounds: &mut UiSounds,
    mutation: SelectionMutation,
    voice_policy: SelectionVoicePolicy,
) -> bool {
    apply_selection_mutation_with_beacon_policy(ctx, sounds, mutation, voice_policy, true)
}

fn apply_selection_mutation_with_beacon_policy(
    ctx: &mut SelectionCtx<'_>,
    sounds: &mut UiSounds,
    mut mutation: SelectionMutation,
    voice_policy: SelectionVoicePolicy,
    clear_beacons: bool,
) -> bool {
    if !mutation.clear && mutation.deselect.is_empty() && mutation.select.is_empty() {
        return false;
    }
    let planning = ctx.input.planning().active();
    let placement_armed = ctx.input.armed_building_type().is_some();
    let (effects, callbacks) = {
        let Some(sim) = ctx.bus.sim_runtime.runtime().map(|rt| &rt.simulation) else {
            return false;
        };
        let rules = ctx.bus.rules();
        let current = selected_stable_ids_in_order(
            Some(sim),
            rules,
            ctx.input.selection_order(),
            ctx.input.selection_order_pending(),
        );
        let effects = resolve_selection_mutation(
            sim,
            rules,
            current,
            ctx.input.follow_target(),
            placement_armed,
            planning,
            &mutation,
        );
        let callbacks = !sim.session().execution_topology().is_lockstep()
            && (sim
                .trigger_runtime()
                .observes_selection(&effects.successful_adds)
                || (ctx.input.selection_order_pending() && sim.has_pending_selection_gesture()));
        (effects, callbacks)
    };
    let SelectionMutationEffects {
        ordered,
        successful_adds,
        first_select_adds,
        first_attempt_added,
        follow_target,
        native_selection_mode_reset,
        unselected_all,
    } = effects;
    ctx.input.set_follow_target(follow_target);
    // Phobos "Flashing Technos on selecting": the client switch gates the
    // `[AudioVisual] SelectionFlashDuration` the sim's flash owner reads.
    // ObjectClass_Select flashes each newly selected Techno the current player
    // controls (0x005F46AE/0x005F4718); an already-selected object makes no
    // Select call and therefore no flash.
    #[cfg(feature = "phobos")]
    if ctx.show_flash_on_selecting
        && !successful_adds.is_empty()
        && let Some(runtime) = ctx.bus.sim_runtime.write_sim(SimWrite::Command)
    {
        runtime
            .simulation
            .flash_selected_for_current_player(&successful_adds, &runtime.resources.rules);
    }
    if unselected_all && clear_beacons {
        // Ordinary unselect also clears beacon selection; planning-mode frame
        // passes clear only unit selection and keep selected beacons intact.
        ctx.beacons.clear_selection();
    }

    // Select and Unselect_All reset only the selection mode (0x00731D00);
    // nothing but the T and P keys writes the map-scope byte B0FE64.
    if native_selection_mode_reset {
        ctx.input
            .type_select_mut()
            .note_successful_selection_mutation(false);
    }
    for id in selection_voice_recipients(
        voice_policy,
        ctx.input.selection_voice_enabled(),
        &successful_adds,
        first_select_adds,
        first_attempt_added,
    ) {
        emit_selection_voice(
            ctx.bus.sim_runtime,
            ctx.match_audio,
            ctx.input.selection_voice_enabled(),
            *id,
        );
    }
    let command = if callbacks {
        // Partners and implicit removals are predictions. A tag may change
        // the live group before the next contact, even within one click.
        if placement_armed {
            mutation.select.clear();
            mutation.kind = crate::sim::command::SelectionKind::Direct;
        }
        ctx.input.predict_selection_order(ordered, successful_adds);
        Command::SelectGesture { mutation, planning }
    } else {
        ctx.input.replace_selection_order(ordered.clone(), true);
        Command::Select {
            entity_ids: ordered,
            additive: !mutation.clear,
        }
    };
    ctx.input.guard_zone_mut().disarm();
    let Some(owner) = ctx.bus.local_owner() else {
        return true;
    };
    ctx.bus.schedule(sounds, &owner, command);
    true
}

/// Object5F44A0/5F4520 effects on the immediate local selection ledger. This
/// is also the read-only native-comparison seam; the command receiver commits
/// the final membership through the same Simulation admission owner.
pub(super) struct SelectionMutationEffects {
    pub(super) ordered: Vec<u64>,
    pub(super) successful_adds: Vec<u64>,
    /// The adds made by the first successful Select call, its planning
    /// expansion included.
    pub(super) first_select_adds: usize,
    /// Whether the first Select call made (an object not already selected)
    /// succeeded; true when none was made.
    pub(super) first_attempt_added: bool,
    pub(super) follow_target: Option<u64>,
    pub(super) native_selection_mode_reset: bool,
    /// Unselect_All ran: the mutation's clear, or a Select draining another
    /// selection (0x005F45F8).
    unselected_all: bool,
}

pub(super) fn resolve_selection_mutation(
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    current: Vec<u64>,
    mut follow_target: Option<u64>,
    placement_armed: bool,
    planning_active: bool,
    mutation: &SelectionMutation,
) -> SelectionMutationEffects {
    let deselected: HashSet<_> = mutation.deselect.iter().copied().collect();
    let mut native_selection_mode_reset = mutation.clear;
    let mut ordered: VecDeque<_> = current
        .into_iter()
        .filter(|id| {
            let remove = mutation.clear || deselected.contains(id);
            if remove {
                // Deselect's Follow clear precedes Select, even for a singleton
                // that will immediately be reselected. A final-set diff loses it.
                //5F44A0 itself retains SelectionMode; UnselectAll and a
                // successful new Select are the reset callers.
                if follow_target == Some(*id) {
                    follow_target = None;
                }
            }
            !remove
        })
        .collect();
    let mut members: HashSet<_> = ordered.iter().copied().collect();
    let mut successful_adds = Vec::new();
    let mut first_select_adds = 0;
    let mut first_attempt_added = None;
    let mut unselected_all = mutation.clear;
    // Every input Select is vt+0x14C, TechnoClass::Select (0x006FBFA0 in
    // each Techno vtable; click 0x004ABDBA/0x004ABE72, band 0x004AC2F1,
    // team 0x00731344/0x0073156C, the type, combatant, category and
    // next-object walks): its gate (`techno_select_admits`), then
    // ObjectClass::Select (0x005F4520, called only from 0x006FBFC7): the
    // admission against the newest ledger and placement and, into a
    // non-empty selection, Unselect_All (0x0048DC90 at 0x005F45F8,
    // `select_unselects_all`) against the ledger's first entry, whose
    // Deselects (0x005F44A0) release Follow, before the insert. So the
    // player's object drains another house's selection, and the reverse.
    // VERA-only residual: the trainer's Reveal Map lets the picker reach an
    // enemy the current house has not discovered, and this gate refuses it
    // (gamemd has no presentation-only reveal). Debug builds only.
    let mut select = |id: u64,
                      ordered: &mut VecDeque<u64>,
                      members: &mut HashSet<u64>,
                      adds: &mut Vec<u64>,
                      follow_target: &mut Option<u64>| {
        if placement_armed
            || members.contains(&id)
            || !sim.techno_select_admits(id)
            || !rules.is_some_and(|rules| sim.can_select_object(id, rules))
        {
            return false;
        }
        if ordered
            .front()
            .is_some_and(|&first| sim.select_unselects_all(first, id))
        {
            unselected_all = true;
            for removed in ordered.drain(..) {
                members.remove(&removed);
                if *follow_target == Some(removed) {
                    *follow_target = None;
                }
            }
        }
        members.insert(id);
        adds.push(id);
        insert_selected_id(ordered, id, sim, rules);
        true
    };
    let mut select_ids = Vec::new();
    for &id in &mutation.select {
        let mut include_original = true;
        if let Some((master, enabled, select_to_master, virtual_unit)) =
            sim.entities().get(id).and_then(|entity| {
                entity
                    .kratos_attach_effects()
                    .stand_link
                    .as_ref()
                    .map(|link| {
                        (
                            link.master,
                            link.data.enabled,
                            link.data.select_to_master,
                            link.data.virtual_unit,
                        )
                    })
            })
        {
            if enabled && select_to_master {
                select_ids.push(master);
            }
            if virtual_unit {
                include_original = false;
            }
        }
        if include_original {
            select_ids.push(id);
        }
    }
    for id in select_ids {
        let attempted = !members.contains(&id);
        let added = select(
            id,
            &mut ordered,
            &mut members,
            &mut successful_adds,
            &mut follow_target,
        );
        if attempted && first_attempt_added.is_none() {
            first_attempt_added = Some(added);
        }
        if !added {
            continue;
        }
        native_selection_mode_reset = true;
        // TechnoClass::Select ends with 0x00637840 (0x006FC020), whose one
        // port names the tail-node partners to Select (vt+0x14C) here; these
        // nested Selects do not expand again (AC4CF6). They run before the
        // band-box callback clears the voice latch (0x004AC2FB), so they
        // speak with their Select. A connect (0x0063AD50) can put another
        // house's object on the player's node; its Select drains the ledger
        // like any other.
        for member in sim.planning_select_partners(id, planning_active) {
            select(
                member,
                &mut ordered,
                &mut members,
                &mut successful_adds,
                &mut follow_target,
            );
        }
        if first_select_adds == 0 {
            first_select_adds = successful_adds.len();
        }
    }
    SelectionMutationEffects {
        ordered: ordered.into(),
        successful_adds,
        first_select_adds,
        first_attempt_added: first_attempt_added.unwrap_or(true),
        follow_target,
        native_selection_mode_reset,
        unselected_all,
    }
}

fn insert_selected_id(
    ordered: &mut VecDeque<u64>,
    id: u64,
    sim: &crate::sim::world::Simulation,
    rules: Option<&crate::rules::ruleset::RuleSet>,
) {
    let at_front = rules.is_some_and(|rules| sim.selection_inserts_at_front(id, rules));
    insert_selected_id_by_role(ordered, id, at_front);
}

// Successful-add voices stay in candidate order regardless of insertion order.
pub(super) fn insert_selected_id_by_role(ordered: &mut VecDeque<u64>, id: u64, at_front: bool) {
    if at_front {
        ordered.push_front(id);
    } else {
        ordered.push_back(id);
    }
}

pub(super) fn selection_voice_recipients(
    policy: SelectionVoicePolicy,
    voice_enabled: bool,
    successful_adds: &[u64],
    first_select_adds: usize,
    first_attempt_added: bool,
) -> &[u64] {
    if !voice_enabled || policy == SelectionVoicePolicy::Suppressed {
        return &[];
    }
    match policy {
        SelectionVoicePolicy::FirstAttempted if !first_attempt_added => &[],
        SelectionVoicePolicy::FirstAdded | SelectionVoicePolicy::FirstAttempted => {
            &successful_adds[..successful_adds.len().min(first_select_adds)]
        }
        SelectionVoicePolicy::EveryAdded => successful_adds,
        SelectionVoicePolicy::Suppressed => &[],
    }
}

pub fn queue_selection_snapshot_command(
    ctx: &mut SelectionCtx<'_>,
    sounds: &mut UiSounds,
    selected_ids: Vec<u64>,
    additive: bool,
) {
    apply_selection_mutation(
        ctx,
        sounds,
        SelectionMutation {
            clear: !additive,
            select: selected_ids,
            ..Default::default()
        },
        ORDINARY_SELECTION_VOICE_POLICY,
    );
}

pub fn unselect_all(ctx: &mut SelectionCtx<'_>, sounds: &mut UiSounds) {
    queue_selection_snapshot_command(ctx, sounds, Vec::new(), false);
}

/// Deselect all selected objects without clearing any selected tactical beacon.
pub fn unselect_all_keeping_beacons(ctx: &mut SelectionCtx<'_>, sounds: &mut UiSounds) {
    apply_selection_mutation_with_beacon_policy(
        ctx,
        sounds,
        SelectionMutation {
            clear: true,
            ..Default::default()
        },
        ORDINARY_SELECTION_VOICE_POLICY,
        false,
    );
}

/// Apply the selection caller's action-line policy.
///
/// Band-box release, click-select and control-group recall all call the
/// engine's start-timer helper unconditionally, so the freshly selected units
/// flash their current orders for the 25-frame window. TypeSelect tap preserves
/// the prior timer instead.
pub fn apply_selection_action_line_policy(
    sim_runtime: &SimHost,
    target_lines: &mut crate::app::match_runtime::tactical_queries::TargetLineState,
    policy: SelectionActionLinePolicy,
) {
    let Some(frame) = sim_runtime
        .runtime()
        .map(|rt| rt.simulation.session().binary_frame())
    else {
        return;
    };
    apply_selection_action_line_policy_at_frame(target_lines, frame, policy);
}

pub(super) fn apply_selection_action_line_policy_at_frame(
    target_lines: &mut crate::app::match_runtime::tactical_queries::TargetLineState,
    frame: u32,
    policy: SelectionActionLinePolicy,
) {
    if policy == SelectionActionLinePolicy::Start {
        target_lines.start_timer(frame);
    }
}

/// Emit the modeled VoiceSelect side effect for one successful Select call.
fn emit_selection_voice(
    sim_runtime: &mut SimHost,
    match_audio: &mut MatchAudioState,
    selection_voice_enabled: bool,
    entity_id: u64,
) {
    let Some(runtime) = sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    if let Some(event) = crate::app::match_runtime::sound_dispatch::selection_voice_event(
        &mut runtime.simulation,
        &runtime.resources.rules,
        entity_id,
        selection_voice_enabled,
    ) {
        match_audio.sound_events_mut().push(event);
    }
}
