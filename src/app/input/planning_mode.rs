//! Local PlanningMode edges; world::planning owns synchronized path state.
//! Native PlanMgr6379C0/637A10, command536750 and connect63AD50.

use crate::app::PlatformState;
use crate::app::input::commands::CommandBus;
use crate::app::input::dispatch::{SelectionCtx, selected_in_order};
use crate::app::input::hotkeys::{HotkeyCommand, HotkeyResolution};
use crate::app::input::messages::MessageCtx;
use crate::app::input::state::{BandBoxState, MatchInputState};
use crate::app::match_audio::MatchAudioState;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::audio::events::{GameSoundEvent, SoundEventQueue};
use crate::rules::ruleset::RuleSet;
use crate::sim::command::CommandEnvelope;
use crate::sim::world::{
    ClientWorld, PlanningAppendMessage, PlanningPressRefusal, PlanningSelectionCheck,
};
use crate::ui::game_screen::GameScreen;
use crate::ui::sidebar::SidebarChromeLayoutSpec;
use winit::event::ElementState;
use winit::keyboard::KeyCode;

/// The local house's PLANCOMMIT that leaving Planning Mode issues
/// (Planning__EndMode ->637A10), stamped for the current tick.
pub use crate::app::match_runtime::deferred_effects::plan_commit_command;

#[derive(Debug, Default)]
pub struct PlanningInputState {
    active: bool,
    key: Option<KeyCode>,
    /// Z came up while the mouse was still drawing the last formation.
    commit_after_drag: bool,
    /// AC4C08: one refusal message and ScoldSound per PlanMgr637270 pass.
    refusal_latched: bool,
    /// PlanMgr AC4BF0, the node a click with nothing selected retains
    /// (0x0063B02F) for Delete (0x00731A10). Local display state, never
    /// synchronized; a destroyed node's id no longer resolves.
    highlighted_node: Option<u64>,
    /// The last valid node under the cursor. Only a change
    /// of node checks the selection again. Independent of the Del highlight.
    hovered_node: Option<u64>,
    /// AC4C90: the append's message for the next frame pass (0x006383BF).
    frame_pass_message: Option<PlanningAppendMessage>,
    /// AC4BF4..AC4C04: the help counters 0x0063A120 (0 Intro1Button,
    /// 1 Intro1Key, 2 Intro3) and 0x0063A1B0 (3 LoopHelp, 4 DeleteHelp)
    /// index. Planning__ResetState clears them (0x00637212).
    help_shown: [i32; 5],
    /// AC4C68/AC4C6C: the right press point 0x0063AAC0 keeps for the
    /// highlight's release test, -1 when it keeps none.
    right_press: [i32; 2],
    /// Hold the hover until the right mouse button is released.
    right_down: bool,
    /// Only a left press on an admitted node can connect on release.
    pressed_node: Option<u64>,
}

impl PlanningInputState {
    pub fn active(&self) -> bool {
        self.active
    }
    pub fn highlighted_node(&self) -> Option<u64> {
        self.highlighted_node
    }
    /// Planning__ExecuteEvent's delete hands the local house's highlight to
    /// the deleted node's first member successor (0x006380EE); the node's
    /// destructor clears a highlight on the node itself.
    pub fn node_deleted(&mut self, node_id: u64, next_node: Option<u64>) {
        if self.hovered_node == Some(node_id) {
            self.hovered_node = None;
        }
        // Keep the press id until release. Ids are never reused; the mismatch
        // consumes the release instead of issuing an order on the exposed ground.
        if next_node.is_some() {
            self.highlighted_node = next_node;
        } else if self.highlighted_node == Some(node_id) {
            self.highlighted_node = None;
        }
    }
    pub fn owns_key(&self, key: KeyCode) -> bool {
        self.key == Some(key)
    }
    pub fn reset(&mut self) {
        *self = Self::default();
    }
    /// Install supplied state for local-handler comparison fixtures. Player
    /// load uses reset; it does not restore active YR planning.
    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_active(&mut self, active: bool) {
        *self = Self {
            active,
            ..Self::default()
        };
    }

    /// The single PlanMgr6379C0/637A10 transition, also reached by
    /// House4FC1EE. Return the native OutList event to the caller's existing
    /// scheduler; a House visit must admit it before this frame's dispatch.
    /// Original gamemd controls: tools/spatial_oracle/planning_local_defeat.
    pub fn set_active(
        &mut self,
        active: bool,
        sim: Option<ClientWorld<'_>>,
        rules: Option<&RuleSet>,
        selection: &mut BandBoxState,
        sounds: &mut SoundEventQueue,
    ) -> Option<CommandEnvelope> {
        // Command536750 ->731A50 rejects entry after Session+300 is set.
        // Release731A70 still reaches637A10, including after defeat.
        if self.active == active || (active && sim.is_some_and(ClientWorld::local_player_defeated))
        {
            return None;
        }
        let commit = if active {
            None
        } else {
            sim.and_then(plan_commit_command)
        };
        // Leaving Planning Mode clears retained highlight, right hover, and press latch.
        if !active {
            self.commit_after_drag = false;
            self.highlighted_node = None;
            self.hovered_node = None;
            self.pressed_node = None;
        }
        self.active = active;
        selection.cancel_drag();
        let sound = rules.and_then(|rules| {
            if active {
                rules.general.start_planning_mode_sound.as_deref()
            } else {
                rules.general.end_planning_mode_sound.as_deref()
            }
            .map(|name| rules.sound_name(name))
        });
        if let Some(sound_id) = sound {
            sounds.push(GameSoundEvent::UiSound { sound_id });
        }
        commit
    }

    /// Hover runs before the frame's forced deselection. A rejected
    /// node leaves the cache empty, so the next pass may admit it. Changing
    /// selection over an admitted node does not invalidate the hover.
    fn update_hover(
        &mut self,
        sim: &crate::sim::world::Simulation,
        selected: &[u64],
        point: Option<[i32; 2]>,
    ) {
        if !self.active || self.right_down {
            return;
        }
        let hit = point.and_then(|point| {
            let owner = sim.control_projection().local_command_house()?;
            sim.planning_input_node_at_screen(owner, selected.first().copied(), point)
        });
        if hit != self.hovered_node {
            self.hovered_node = hit.filter(|&node| {
                self.pressed_node.is_none_or(|held| held == node)
                    && sim.planning_accepts_hover(selected, node)
            });
        }
    }

    /// A cached hover still needs a live hit test.
    pub(super) fn hover_hit(
        &self,
        sim: &crate::sim::world::Simulation,
        actor: Option<u64>,
        point: [i32; 2],
    ) -> Option<u64> {
        let node = self.hovered_node?;
        let owner = sim.control_projection().local_command_house()?;
        let hit = sim.planning_input_node_at_screen(owner, actor, point)?;
        (node == hit).then_some(node)
    }

    // Pointer moves, presses and releases can all arrive between logic frames.
    // Only a held right button freezes admission; still check the live position.
    fn left_edge_hit(
        &mut self,
        sim: &crate::sim::world::Simulation,
        selected: &[u64],
        point: [i32; 2],
    ) -> Option<u64> {
        if self.right_down {
            return self.hover_hit(sim, selected.first().copied(), point);
        }
        self.update_hover(sim, selected, Some(point));
        self.hovered_node
    }

    fn prepare_left_press(
        &mut self,
        sim: &crate::sim::world::Simulation,
        selected: &[u64],
        point: [i32; 2],
        rules: Option<&RuleSet>,
    ) -> Option<PlanningPressRefusal> {
        if let Some(hit) = self.left_edge_hit(sim, selected, point)
            && self.pressed_node != Some(hit)
        {
            return None;
        }
        sim.planning_press_refusal(selected, point, rules)
    }

    fn note_left_press(&mut self, node: Option<u64>) {
        self.pressed_node = node;
    }

    fn take_pressed_node(&mut self) -> Option<u64> {
        self.pressed_node.take()
    }

    fn admit_refusal(&mut self) -> bool {
        !std::mem::replace(&mut self.refusal_latched, true)
    }

    /// One key walk's `calls` to 639FD0 (ClickedEvent6FFE00 in Planning
    /// Mode). Each call posts the message with a ScoldSound when AC4C08 is
    /// clear (`0x00639FD6..0x0063A09E`), then plays ScoldSound again whatever
    /// the latch (`0x0063A0A3..0x0063A0BB`). Returns whether the message
    /// posts and how many ScoldSounds start.
    fn clicked_event_refusal(&mut self, calls: usize) -> (bool, usize) {
        let posts = calls > 0 && self.admit_refusal();
        (posts, calls + usize::from(posts))
    }

    /// The help counter test of 0x0063A1B0 (`threshold` 1) and 0x0063A120,
    /// which counts every attempt it shows.
    fn admit_help(&mut self, index: usize, threshold: i32) -> bool {
        if self.help_shown[index] >= threshold {
            return false;
        }
        self.help_shown[index] += 1;
        true
    }

    /// FUN_0063A120 after PlanningModeCommand__OnPress 0x00731A50 (DL=1) or
    /// __OnRelease 0x00731A70 (DL=0): the message to show, if any. The
    /// keyboard's (CL=0) show once per scenario; the button's (CL=1) compare
    /// against count+1 and so show every time, still counting.
    fn intro(&mut self, button: bool, press: bool) -> Option<&'static str> {
        let (index, csf_key) = match (press, button) {
            (true, true) => (0, "MSG:PlanningModeIntro1Button"),
            (true, false) => (1, "MSG:PlanningModeIntro1Key"),
            (false, _) => (2, "MSG:PlanningModeIntro3"),
        };
        let threshold = if button {
            self.help_shown[index] + 1
        } else {
            1
        };
        self.admit_help(index, threshold).then_some(csf_key)
    }

    /// Planning__ConnectSelectionToNode 0x0063AD50 with nothing selected
    /// (0x0063AD79 -> 0x0063B02F): retain the node as AC4BF0, then
    /// 0x0063A1B0(4) answers DeleteHelp once.
    fn retain_clicked_node(&mut self, node: u64) -> Option<&'static str> {
        self.highlighted_node = Some(node);
        self.admit_help(4, 1)
            .then_some("MSG:PlanningModeDeleteHelp")
    }

    /// FUN_0063AAC0: hold the current hover (AC4CB0) and keep `point` only
    /// while planning with nothing selected, else -1.
    fn right_press(&mut self, empty_selection: bool, point: [i32; 2]) {
        self.right_down = true;
        self.right_press = if self.active && empty_selection {
            point
        } else {
            [-1, -1]
        };
    }

    /// Game__PlanningManager_WM_RBUTTONUP 0x0063AB00: release the hover; a
    /// release within 3 pixels of the press, planning with nothing selected,
    /// drops the retained highlight.
    fn right_release(&mut self, empty_selection: bool, point: [i32; 2]) {
        self.right_down = false;
        if self.active
            && empty_selection
            && self.highlighted_node.is_some()
            && (point[0] - self.right_press[0]).abs() <= 3
            && (point[1] - self.right_press[1]).abs() <= 3
        {
            self.highlighted_node = None;
        }
    }

    /// PlanMgr_Process_Frame's input head: a selection drops the retained
    /// highlight (0x0063727B..0x0063728F); answers the queued AC4C90
    /// message (0x0063744E), consumed (0x00637524).
    fn begin_frame_pass(&mut self, empty_selection: bool) -> Option<PlanningAppendMessage> {
        if !empty_selection {
            self.highlighted_node = None;
        }
        self.frame_pass_message.take()
    }

    /// PlanMgr_Process_Frame's input tail: AC4C08 resets (0x0063753F).
    fn end_frame_pass(&mut self) {
        self.refusal_latched = false;
    }

    fn key_transition(
        &mut self,
        planning: bool,
        key: KeyCode,
        pressed: bool,
        repeat: bool,
    ) -> Option<bool> {
        if pressed {
            if !planning {
                return None;
            }
            if !repeat {
                self.key = Some(key);
            }
            Some(if repeat { self.active } else { true })
        } else if self.key == Some(key) {
            self.key = None;
            Some(false)
        } else {
            None
        }
    }
}

pub fn key_edge(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    resolution: HotkeyResolution,
    key: KeyCode,
    edge: ElementState,
    repeat: bool,
) -> bool {
    let planning = resolution == HotkeyResolution::Command(HotkeyCommand::PlanningMode);
    let Some(active) =
        input
            .planning_mut()
            .key_transition(planning, key, edge.is_pressed(), repeat)
    else {
        return false;
    };
    // A drag belongs to the plan even if the player releases Z a moment
    // before the mouse. A fresh press keeps editing the same route.
    if !active && input.planning().active() && input.formation_line().drawing() {
        input.planning_mut().commit_after_drag = true;
        return true;
    }
    if active && !repeat {
        input.planning_mut().commit_after_drag = false;
    }
    // PlanningModeCommandClass::Execute 0x00536750 passes CL=0 (keyboard).
    set_active(
        input,
        bus,
        match_audio,
        strings,
        active,
        (!repeat).then_some(false),
    );
    true
}

/// TabClass::Action 0x006D07B4/0x006D07BE passes CL=1 (the command-bar
/// button); the retail hotkey route is the keyboard's.
pub fn toggle(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    button: bool,
) {
    let active = !input.planning().active();
    set_active(input, bus, match_audio, strings, active, Some(button));
}

#[derive(Debug, Clone, Copy)]
pub enum PlanningRefusal {
    Guard,
    Stop,
    Scatter,
    Deploy,
    Capacity,
    Heterogeneous,
    /// Refused with no message, sound or latch (a selection with no Techno).
    Silent,
    Press(PlanningPressRefusal),
    Append(PlanningAppendMessage),
}

impl PlanningRefusal {
    fn csf_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Guard => "MSG:PlanningModeNoGuardArea",
            Self::Stop => "MSG:PlanningModeNoStop",
            Self::Scatter => "MSG:PlanningModeNoScatter",
            Self::Deploy => "MSG:PlanningModeNoDeploy",
            Self::Capacity => "MSG:PlannerMaximum",
            Self::Heterogeneous => "MSG:PlanningModeHeteroSel",
            // 0x0063A5A0 loads these literals; "X" is part of the key.
            Self::Press(PlanningPressRefusal::InvalidNode) => "MSG:PlanningModeInvalidNodeX",
            Self::Press(PlanningPressRefusal::NoAircraft) => "MSG:PlanningModeNoAircraft",
            Self::Press(PlanningPressRefusal::NoBuildings) => "MSG:PlanningModeNoBuildings",
            Self::Press(PlanningPressRefusal::NoUnknowns) => "MSG:PlanningModeNoUnknowns",
            // 0x00638120 and PlanMgr637270 load these literals.
            Self::Append(PlanningAppendMessage::PostTerminatingCommand) => {
                "MSG:PostTerminatingCommand"
            }
            Self::Append(PlanningAppendMessage::PostContinualCommand) => "MSG:PostContinualCommand",
            Self::Append(PlanningAppendMessage::PostLoop) => "MSG:PostLoop",
            Self::Append(PlanningAppendMessage::NodeMaximum) => "MSG:NodeMaximum",
            Self::Silent => return None,
        })
    }
}

/// Guard730D60 ->63A0D0, 639130, the append 638120 and PlanMgr637270 share
/// AC4C08, silent730A90 duration1E0, and Rules+700 ScoldSound.
/// ClickedEvent6FFE00 ->639FD0 shares them too and scolds once more:
/// [`refuse_clicked_event_with`].
pub fn refuse_with(
    planning: &mut PlanningInputState,
    ctx: &mut MessageCtx<'_>,
    rules: Option<&RuleSet>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    action: PlanningRefusal,
) {
    let Some(csf_key) = action.csf_key() else {
        return;
    };
    if !planning.admit_refusal() {
        return;
    }
    crate::app::input::messages::post_planning_message(ctx, strings, csf_key);
    let sound =
        rules.and_then(|rules| Some(rules.sound_name(rules.general.scold_sound.as_deref()?)));
    ui_sound(match_audio, sound);
}

fn refuse_bus(
    planning: &mut PlanningInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    action: PlanningRefusal,
) {
    let mut ctx = bus.message_ctx();
    let rules = ctx.rules;
    refuse_with(planning, &mut ctx, rules, match_audio, strings, action);
}

/// ClickedEvent6FFE00 ->639FD0 for the Stop, Scatter and Deploy keys: the
/// latched message of [`refuse_with`], and an unlatched second ScoldSound on every
/// call. The Stop and Scatter walks end at their first refusal
/// (`0x00730EF5`, ScatterSelectedObjects `0x00730FE0`), one call; the Deploy
/// walk goes on (`0x00730D1D`), one call per object it admits.
pub fn refuse_clicked_event_with(
    planning: &mut PlanningInputState,
    ctx: &mut MessageCtx<'_>,
    rules: Option<&RuleSet>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    action: PlanningRefusal,
    calls: usize,
) {
    let Some(csf_key) = action.csf_key() else {
        return;
    };
    let (posts, scolds) = planning.clicked_event_refusal(calls);
    if posts {
        crate::app::input::messages::post_planning_message(ctx, strings, csf_key);
    }
    let sound =
        rules.and_then(|rules| Some(rules.sound_name(rules.general.scold_sound.as_deref()?)));
    for _ in 0..scolds {
        ui_sound(match_audio, sound.clone());
    }
}

/// A sim lifecycle output of the append 0x00638120 for `owner`; only the
/// local house's are shown (event house == PlayerPtr, 0x0063814C).
pub fn append_output(
    input: &mut MatchInputState,
    ctx: &mut MessageCtx<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    local: bool,
    message: PlanningAppendMessage,
    frame_pass: bool,
) {
    if !local {
        return;
    }
    if frame_pass {
        input.planning_mut().frame_pass_message = Some(message);
    } else {
        let rules = ctx.rules;
        refuse_with(
            input.planning_mut(),
            ctx,
            rules,
            match_audio,
            strings,
            PlanningRefusal::Append(message),
        );
    }
}

// A release in the map border or over a modal can bypass the tactical
// click handler. Only a live gesture may constrain the next hover.
fn clear_ended_gestures(input: &mut MatchInputState) {
    if !input.tactical_mouse().left_held() || !input.tactical_mouse().is_captured() {
        input.planning_mut().pressed_node = None;
    }
    if !input.tactical_mouse().right_held() {
        input.planning_mut().right_down = false;
    }
}

/// Per-logic-frame planning pass: clears the retained highlight once a
/// selection exists, unselects units (without clearing selected tactical
/// beacons) when an append message queued a forced unselect, and resets the
/// per-frame refusal latch.
pub fn frame_pass(
    ctx: &mut SelectionCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    point: Option<[i32; 2]>,
) {
    // Canceled drags and short clicks can end without sending an order.
    finish_released_drag(ctx.input, &mut ctx.bus, ctx.match_audio, strings);
    clear_ended_gestures(ctx.input);
    let selected = selected_planning_actors(ctx.input, ctx.bus.sim_runtime, ctx.bus.rules());
    if let Some(rt) = ctx.bus.sim_runtime.runtime() {
        ctx.input
            .planning_mut()
            .update_hover(&rt.simulation, &selected, point);
    }
    if let Some(message) = ctx
        .input
        .planning_mut()
        .begin_frame_pass(selected.is_empty())
    {
        crate::app::input::dispatch::unselect_all_keeping_beacons(ctx, sounds);
        refuse_bus(
            ctx.input.planning_mut(),
            &mut ctx.bus,
            ctx.match_audio,
            strings,
            PlanningRefusal::Append(message),
        );
    }
    ctx.input.planning_mut().end_frame_pass();
}

/// 0x0063A120/0x0063A1B0's help: a silent 730A90 post with duration 1E0,
/// no latch and no sound.
fn post_help(bus: &mut CommandBus<'_>, strings: &Strings, csf_key: Option<&str>) {
    if let Some(csf_key) = csf_key {
        let mut ctx = bus.message_ctx();
        crate::app::input::messages::post_planning_message(&mut ctx, strings, csf_key);
    }
}

/// Host adaptation: a lost release must not leave the local mode latched.
/// Commit the streamed plan once before dropping the physical-key owner;
/// native WM_ACTIVATEAPP planning equivalence is not established here.
pub fn release_on_focus_change(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
) {
    input.planning_mut().key = None;
    set_active(input, bus, match_audio, strings, false, None);
}

fn ui_sound(match_audio: &mut MatchAudioState, sound: Option<crate::rules::ruleset::SoundName>) {
    if let Some(sound_id) = sound {
        match_audio
            .sound_events_mut()
            .push(GameSoundEvent::UiSound { sound_id });
    }
}

/// `intro_source` is the OnPress/OnRelease CL source (true for the button);
/// None for the host focus release, which has no native command.
fn set_active(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    active: bool,
    intro_source: Option<bool>,
) {
    // Key repeats and redundant focus releases are no-ops; skip `write_sim`
    // so holding the Planning Mode key does not reclaim lent ticks or
    // invalidate the presentation frame cache on every repeat.
    if input.planning().active() == active && intro_source.is_none() {
        return;
    }
    let mut defeated = bus
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.local_player_defeated());
    if input.planning().active() != active && !(active && defeated) {
        let shell_rules = bus.message_env.shell_rules;
        let rt = bus.sim_runtime.write_sim(SimWrite::Command);
        defeated = rt
            .as_ref()
            .is_some_and(|rt| rt.simulation.local_player_defeated());
        let (planning, selection_state) = input.planning_and_selection_mut();
        let command = planning.set_active(
            active,
            rt.as_ref().map(|rt| rt.simulation.client_world()),
            rt.as_ref()
                .map(|rt| &rt.resources.rules)
                .or(shell_rules.rules()),
            selection_state,
            match_audio.sound_events_mut(),
        );
        if let (Some(rt), Some(command)) = (rt, command) {
            rt.simulation.issue_local_command(command);
        }
    }
    if let Some(button) = intro_source
        && !defeated
    {
        let message = input.planning_mut().intro(button, active);
        post_help(bus, strings, message);
    }
}

fn finish_released_drag(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
) {
    if input.planning().commit_after_drag && !input.formation_line().drawing() {
        set_active(input, bus, match_audio, strings, false, Some(false));
    }
}

/// The shared waypoint and how its members get their destinations.
#[derive(Clone, Copy)]
pub(super) enum PlanningCell {
    Click((u16, u16)),
    Formation((u16, u16)),
}

/// Encode resolved missions through the planning producer. Building primary
/// selection keeps its ordinary Event17 route; unsupported actions are
/// consumed, never downgraded to immediate orders.
pub(super) fn queue_orders(
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    strings: &Strings,
    selected: &[u64],
    orders: Vec<CommandEnvelope>,
    clicked_cell: Option<PlanningCell>,
) -> bool {
    let result = {
        let Some(rt) = bus.sim_runtime.write_sim(SimWrite::Command) else {
            return false;
        };
        let Some(owner) = rt.simulation.control_projection().local_command_house() else {
            return false;
        };
        queue_orders_in_sim(&mut rt.simulation, owner, selected, orders, clicked_cell)
    };
    let admitted = match result {
        Ok(_) => true,
        Err(refusal) => {
            refuse_bus(input.planning_mut(), bus, match_audio, strings, refusal);
            false
        }
    };
    if matches!(clicked_cell, Some(PlanningCell::Formation(_))) {
        finish_released_drag(input, bus, match_audio, strings);
    }
    admitted
}

fn queue_orders_in_sim(
    sim: &mut crate::sim::world::Simulation,
    owner: crate::sim::intern::InternedId,
    selected: &[u64],
    orders: Vec<CommandEnvelope>,
    waypoint: Option<PlanningCell>,
) -> Result<bool, PlanningRefusal> {
    //4ABF7F's selection-wide admission precedes4AE750 for primary clicks
    // and ordinary planned missions. It is not a receiver/encoding guard.
    // 0x004ABF78 runs both checks before testing either, so under the
    // per-frame refusal latch the mixed-selection message wins.
    let check = sim.planning_selection_check(selected);
    let capacity = sim.planning_selection_has_capacity(owner, selected);
    match check {
        PlanningSelectionCheck::Admit => {}
        PlanningSelectionCheck::Heterogeneous => return Err(PlanningRefusal::Heterogeneous),
        PlanningSelectionCheck::Refuse if capacity => return Err(PlanningRefusal::Silent),
        PlanningSelectionCheck::Refuse => {}
    }
    if !capacity {
        return Err(PlanningRefusal::Capacity);
    }
    let clicked_cell = waypoint.map(|cell| match cell {
        PlanningCell::Click(cell) | PlanningCell::Formation(cell) => cell,
    });
    let mut encoded = Vec::with_capacity(orders.len());
    let mut planned_members = 0;
    for order in orders {
        if matches!(
            order.payload,
            crate::sim::command::Command::TogglePrimaryFactory { .. }
                | crate::sim::command::Command::SetRally { .. }
                | crate::sim::command::Command::ArchiveObject { .. }
                | crate::sim::command::Command::SellBuilding { .. }
                | crate::sim::command::Command::UndeployBuilding { .. }
                | crate::sim::command::Command::MoveFlash { .. }
        ) {
            // Selection4AE750 -> Building443410/4436F0 sends direct
            // PRIMARY17 / ARCHIVE1E / SELL16. These do not use
            // Player_Send_Command6FFBE0. The deploy key is separately
            // refused as DEPLOY9; a mobile self-click is Unload16.
            // ClickedAction_Cell builds the MoveFlash (`0x004D7EB5`) before
            // its Move reaches Player_Send_Command.
            let Some(order) = super::commands::encode_ordinary_local_command(sim, order) else {
                continue;
            };
            encoded.push(order);
            continue;
        }
        let Some(record) =
            sim.encode_planning_order_record(order.owner, &order.payload, clicked_cell)
        else {
            continue;
        };
        encoded.push(CommandEnvelope::synchronized(record, order.execute_tick));
        planned_members += 1;
    }
    // A unit that cannot move to its slot (for example, a deployed tank)
    // must not leave half the selection on a different planning path.
    if matches!(waypoint, Some(PlanningCell::Formation(_))) && planned_members != selected.len() {
        return Err(PlanningRefusal::Heterogeneous);
    }
    submit_plan_click(sim, encoded, waypoint)
}

// A click must leave room for releasing the key. A partially queued group
// would make the next waypoint fail the homogeneous selection check.
fn submit_plan_click(
    sim: &mut crate::sim::world::Simulation,
    commands: Vec<CommandEnvelope>,
    waypoint: Option<PlanningCell>,
) -> Result<bool, PlanningRefusal> {
    if commands.is_empty() {
        return Ok(false);
    }
    // Raw missions are staged until after batches and commits. Keep
    // object orders, ground clicks and drags in issue order even offline.
    // Generated moves still spread when their leg starts.
    // Lockstep batches also retain the issue frame across relay restamps.
    let commands = if matches!(waypoint, Some(PlanningCell::Formation(_))) {
        crate::sim::command::planning_batch::pack_formation(commands)
    } else {
        crate::sim::command::planning_batch::pack(commands)
    };
    if commands.len() >= sim.available_local_command_slots() || !sim.issue_local_commands(commands)
    {
        return Err(PlanningRefusal::Capacity);
    }
    Ok(true)
}

fn selected_planning_actors(
    input: &MatchInputState,
    sim_runtime: &SimHost,
    rules: Option<&RuleSet>,
) -> Vec<u64> {
    let mut selected = selected_in_order(input, sim_runtime, rules);
    if let Some(rt) = sim_runtime.runtime()
        && rt.simulation.session().has_custom_control_grants()
    {
        let sim = &rt.simulation;
        let control = sim.control_projection();
        selected.retain(|&id| super::context_order::projected_actor_can_order(sim, &control, id));
    }
    selected
}

/// Read the frame's admitted node at the current pointer. Drawing and
/// polling the cursor never re-run the selection gate.
#[allow(
    clippy::too_many_arguments,
    reason = "disjoint narrow borrows for planning hover query"
)]
pub fn hover_node(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<u64> {
    input.planning().hovered_node?;
    let point = hover_native_screen(
        platform,
        renderer,
        screen,
        input,
        sidebar_layout_spec,
        settings,
    )?;
    // While the world is lent, draw the last committed hover. Input itself
    // runs with the world home and checks the live position and authority.
    if sim_runtime.is_lent() {
        return input.planning().hovered_node;
    }
    let sim = &sim_runtime.runtime()?.simulation;
    let actor = if sim.session().has_custom_control_grants() {
        selected_planning_actors(input, sim_runtime, rules)
            .first()
            .copied()
    } else {
        None
    };
    input.planning().hover_hit(sim, actor, point)
}

/// Planning__UpdateNodeHoverCursor 0x0063AB60 answers the planning cursor
/// over the hover node, and nothing while AC4CB0 is set (0x0063AB76).
#[allow(
    clippy::too_many_arguments,
    reason = "disjoint narrow borrows for planning cursor query"
)]
pub fn node_at_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sim_runtime: &SimHost,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<u64> {
    if input.planning().right_down {
        return None;
    }
    hover_node(
        platform,
        renderer,
        screen,
        input,
        sim_runtime,
        sidebar_layout_spec,
        rules,
        settings,
    )
}

/// ScrollClass's left press runs PlanMgr 0x0063A5A0 (0x00693187) before it
/// takes the capture. A refusal consumes the press, even while the AC4C08
/// latch keeps its message and ScoldSound back, so the press arms nothing
/// and its release finds no capture (0x00693232).
#[allow(
    clippy::too_many_arguments,
    reason = "disjoint narrow borrows for planning press refusal"
)]
pub fn refuse_press_at_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    match_audio: &mut MatchAudioState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) -> bool {
    let Some(point) = hover_native_screen(
        platform,
        renderer,
        screen,
        input,
        sidebar_layout_spec,
        settings,
    ) else {
        return false;
    };
    clear_ended_gestures(input);
    let selected = selected_planning_actors(input, bus.sim_runtime, bus.rules());
    let Some(refusal) = bus.sim_runtime.runtime().and_then(|rt| {
        input
            .planning_mut()
            .prepare_left_press(&rt.simulation, &selected, point, bus.rules())
    }) else {
        return false;
    };
    refuse_bus(
        input.planning_mut(),
        bus,
        match_audio,
        strings,
        PlanningRefusal::Press(refusal),
    );
    true
}

/// The drawing projection and input hit test share the native tactical point.
pub fn hover_native_screen(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    settings: &RetailOptionsProfile,
) -> Option<[i32; 2]> {
    // An explicit Alt+wheel destination can be behind an existing node.
    if !input.planning().active() || input.bridge_choice_active() {
        return None;
    }
    if !crate::app::input::camera::cursor_over_battlefield(
        platform,
        renderer,
        screen,
        input,
        sidebar_layout_spec,
        settings,
    ) {
        return None;
    }
    Some(cursor_native_screen(input))
}

fn cursor_native_screen(input: &MatchInputState) -> [i32; 2] {
    input_native_screen(input)
}

fn input_native_screen(input: &crate::app::input::state::MatchInputState) -> [i32; 2] {
    // Match the overlay's rounded camera and zoomed-in integer target-pixel
    // subpixel offset (`world_block_corner`), using the shared inverse view
    // transform before quantizing its native hit point. The camera is the
    // world point at the frame's corner, so the cursor's frame pixel needs
    // no battlefield origin.
    let scale = input.cursor_frame_scale();
    let zoom = input.zoom_level();
    let camera = [input.camera_x(), input.camera_y()];
    let rounded = [camera[0].round() + 0.0, camera[1].round() + 0.0];
    let [sub_x, sub_y] =
        crate::render::batch::camera_subpixel_offset(camera, rounded, zoom * scale);
    let point = crate::app::match_runtime::sim_tick::screen_point_to_world_with_camera(
        (
            input.cursor_x() - sub_x / scale,
            input.cursor_y() - sub_y / scale,
        ),
        (rounded[0], rounded[1]),
        zoom,
    );
    [point.0.floor() as i32, point.1.floor() as i32]
}

/// Latch the planning node under the cursor on a tactical left-button press so
/// the matching release only connects or highlights if it ends on that same node.
pub fn note_left_press(input: &mut MatchInputState, node: Option<u64>) {
    input.planning_mut().note_left_press(node);
}

/// Resolve the target planning node on left-button release against any latched
/// press node: returns `Ok(node)` to connect/highlight, `Err(true)` when a
/// press-or-release node mismatch swallows the release without connecting, and
/// `Err(false)` when neither press nor release touched a connectable node.
fn resolve_release_node(pressed: Option<u64>, hit: Option<u64>) -> Result<u64, bool> {
    match (pressed, hit) {
        (Some(node), Some(released)) if node == released => Ok(node),
        (None, None) => Err(false),
        _ => Err(true),
    }
}

/// Handle a left-button release in Planning Mode: connect or highlight when the
/// release lands on the same hover node latched at press (honoring any frozen
/// right-press hover), swallow mismatched node presses/releases without
/// connecting the wrong node, or swallow a release over an invalid node.
#[allow(
    clippy::too_many_arguments,
    reason = "disjoint narrow borrows for planning connect"
)]
pub fn connect_at_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &mut MatchInputState,
    bus: &mut CommandBus<'_>,
    sidebar_layout_spec: &SidebarChromeLayoutSpec,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) -> bool {
    let rules = bus.rules();
    let selected = selected_planning_actors(input, bus.sim_runtime, rules);
    let point = hover_native_screen(
        platform,
        renderer,
        screen,
        input,
        sidebar_layout_spec,
        settings,
    );
    let hit = point.and_then(|point| {
        let sim = &bus.sim_runtime.runtime()?.simulation;
        input.planning_mut().left_edge_hit(sim, &selected, point)
    });
    let pressed = input.planning_mut().take_pressed_node();
    let node = match resolve_release_node(pressed, hit) {
        Ok(node) => node,
        Err(swallowed) => {
            return swallowed
                || point.is_some_and(|point| {
                    bus.sim_runtime
                        .runtime()
                        .is_some_and(|rt| rt.simulation.planning_release_refused(&selected, point))
                });
        }
    };
    if selected.is_empty() {
        let message = input.planning_mut().retain_clicked_node(node);
        post_help(bus, strings, message);
        return true;
    }
    let point = cursor_native_screen(input);
    let mut collected = false;
    if let Some(rt) = bus.sim_runtime.write_sim(SimWrite::Command)
        && let Some(owner) = rt.simulation.control_projection().local_command_house()
    {
        let sim = &mut rt.simulation;
        let commands = sim
            .planning_connect_actors(&selected)
            .into_iter()
            .filter_map(|actor| {
                let record = sim.encode_plan_connect_record_at_screen(owner, actor, point)?;
                Some(CommandEnvelope::synchronized(record, sim.session().tick()))
            })
            .collect();
        match submit_plan_click(sim, commands, None) {
            Ok(issued) => collected = issued || !sim.session().has_custom_control_grants(),
            Err(refusal) => {
                if input.planning_mut().admit_refusal() {
                    post_help(bus, strings, refusal.csf_key());
                }
                return true;
            }
        }
    }
    if collected && input.planning_mut().admit_help(3, 1) {
        post_help(bus, strings, Some("MSG:PlanningModeLoopHelp"));
    }
    true
}

/// DeleteCommand__DeletePlanNodeOrBeacon 0x00731A10: with a retained
/// highlight (FUN_0063AC60) queue its node delete event
/// (Planning__QueueNodeDeleteEvent 0x00637D00); false without one, where
/// Delete turns to the selected beacon (0x00731A24).
pub fn delete_highlighted(input: &MatchInputState, sim_runtime: &mut SimHost) -> bool {
    let Some(node) = input.planning().highlighted_node() else {
        return false;
    };
    let Some(rt) = sim_runtime.write_sim(SimWrite::Command) else {
        return false;
    };
    if !rt.simulation.planning_node_exists(node) {
        return false;
    }
    if let Some(owner) = rt.simulation.control_projection().local_command_house()
        && let Some(record) = rt
            .simulation
            .encode_plan_node_delete_record_for_node(owner, node)
    {
        let command = CommandEnvelope::synchronized(record, rt.simulation.session().tick());
        rt.simulation.issue_local_command(command);
    }
    true
}

/// The tactical client point (logical pixels) ScrollClass hands PlanMgr's
/// right-button handlers (0x006932BD..0x006932C4).
fn tactical_point(input: &MatchInputState) -> [i32; 2] {
    [
        (input.cursor_x() / input.zoom_level()).floor() as i32,
        (input.cursor_y() / input.zoom_level()).floor() as i32,
    ]
}

/// FUN_0063AAC0, called on every tactical right press (0x006932D0) before
/// the capture test.
pub fn right_press(input: &mut MatchInputState, sim_runtime: &SimHost, rules: Option<&RuleSet>) {
    let empty = selected_planning_actors(input, sim_runtime, rules).is_empty();
    let point = tactical_point(input);
    input.planning_mut().right_press(empty, point);
}

/// 0x0063AB00, called on every tactical right release (0x0069338A) before
/// the capture test.
pub fn right_release(input: &mut MatchInputState, sim_runtime: &SimHost, rules: Option<&RuleSet>) {
    let empty = selected_planning_actors(input, sim_runtime, rules).is_empty();
    let point = tactical_point(input);
    input.planning_mut().right_release(empty, point);
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::command::Command;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn zoomed_planning_node_hit_connect_and_delete_use_drawn_logical_pixels() {
        for zoom in [0.75, 1.0, 1.03, 1.25, 2.0, 3.03] {
            let (mut sim, local) = populated_sim();
            let record = sim
                .encode_planning_order_record(
                    local,
                    &Command::Move {
                        entity_id: 42,
                        target_rx: 5,
                        target_ry: 7,
                    },
                    None,
                )
                .unwrap();
            let command = sim.decode_native_command_record(&record, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, None));
            let coord = sim.planning_draw_graph(local, None, None).nodes[0].coord;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            let mut input = crate::app::input::state::MatchInputState::new(Default::default());
            input.set_camera_position(x - 100.25, y - 80.75);
            input.set_zoom_level(zoom);
            // Forward projection mirrors the render viewport, including its
            // rounded camera and zoomed-in subpixel offset.
            let camera = [input.camera_x(), input.camera_y()];
            let rounded = [camera[0].round() + 0.0, camera[1].round() + 0.0];
            let [sub_x, sub_y] =
                crate::render::batch::camera_subpixel_offset(camera, rounded, zoom);
            input.set_cursor_position(
                (x as i32 - rounded[0] as i32) as f32 * zoom + sub_x,
                (y as i32 - rounded[1] as i32) as f32 * zoom + sub_y,
            );
            let point = input_native_screen(&input);
            let node = sim.planning_hover_node(local, &[], point);
            assert!(node.is_some(), "zoom {zoom}");
            let connect = sim
                .encode_plan_connect_record_at_screen(local, 43, point)
                .unwrap();
            let command = sim.decode_native_command_record(&connect, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, None));
            assert_eq!(sim.planning_paths(local).len(), 2);
            let delete = sim
                .encode_plan_node_delete_record_for_node(local, node.unwrap())
                .unwrap();
            let command = sim.decode_native_command_record(&delete, 0).unwrap();
            assert!(sim.apply_command("Local", &command.payload, None));
            assert!(sim.planning_paths(local).is_empty());
        }
    }

    #[test]
    fn quick_click_closes_a_triangle_and_retargets_delete_before_the_next_hover_pass() {
        let (mut sim, owner) = populated_sim();
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        for (target_rx, target_ry) in [(5, 7), (9, 7), (9, 11)] {
            let record = sim
                .encode_planning_order_record(
                    owner,
                    &Command::Move {
                        entity_id: 42,
                        target_rx,
                        target_ry,
                    },
                    None,
                )
                .unwrap();
            let cmd = sim.decode_native_command_record(&record, 0).unwrap();
            assert!(sim.apply_command("Local", &cmd.payload, None));
        }
        let graph = sim.planning_draw_graph(owner, None, None);
        let point = |i: usize| {
            let c = graph.nodes[i].coord;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(c.x, c.y, c.z);
            [x as i32, y as i32]
        };
        let mut input = PlanningInputState::default();
        input.restore_active(true);
        let a = point(0);
        // A two-pixel slip from the ground into the marker must neither
        // connect nor append an ordinary move, even without a frame pass.
        let outside = [a[0] + 9, a[1]];
        let inside = [a[0] + 7, a[1]];
        assert_eq!(input.prepare_left_press(&sim, &[42], outside, None), None);
        input.note_left_press(input.hover_hit(&sim, Some(42), outside));
        let hit = input.left_edge_hit(&sim, &[42], inside);
        assert_eq!(
            resolve_release_node(input.take_pressed_node(), hit),
            Err(true)
        );

        input.update_hover(&sim, &[42], Some(outside));
        assert_eq!(input.prepare_left_press(&sim, &[42], a, None), None);
        input.note_left_press(input.hover_hit(&sim, Some(42), a));
        let hit = input.left_edge_hit(&sim, &[42], a);
        assert_eq!(
            resolve_release_node(input.take_pressed_node(), hit),
            Ok(graph.nodes[0].id)
        );
        let close = sim
            .encode_plan_connect_record_at_screen(owner, 42, a)
            .unwrap();
        let cmd = sim.decode_native_command_record(&close, 0).unwrap();
        assert!(sim.apply_command("Local", &cmd.payload, None));
        assert_eq!(sim.planning_paths(owner)[0].loop_start, Some(0));

        // A is still hovered and highlighted when the user presses B.
        input.retain_clicked_node(graph.nodes[0].id);
        let b = point(1);
        assert_eq!(input.prepare_left_press(&sim, &[], b, None), None);
        input.note_left_press(input.hover_hit(&sim, None, b));
        input.update_hover(&sim, &[], Some(b));
        let hit = input.left_edge_hit(&sim, &[], b);
        let clicked = resolve_release_node(input.take_pressed_node(), hit).unwrap();
        input.retain_clicked_node(clicked);
        assert_eq!(input.highlighted_node(), Some(graph.nodes[1].id));
    }

    #[test]
    fn admitted_hover_closes_one_or_two_nodes_until_the_pointer_leaves() {
        for len in [1, 2] {
            let (mut sim, owner) = populated_sim();
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
            let apply = |sim: &mut Simulation, record| {
                let cmd = sim.decode_native_command_record(&record, 0).unwrap();
                assert!(sim.apply_command("Local", &cmd.payload, None));
            };
            for index in 0..len {
                let record = sim
                    .encode_planning_order_record(
                        owner,
                        &Command::Move {
                            entity_id: 42,
                            target_rx: 5 + index * 4,
                            target_ry: 7,
                        },
                        None,
                    )
                    .unwrap();
                apply(&mut sim, record);
            }
            let graph = sim.planning_draw_graph(owner, None, None);
            let node = &graph.nodes[0];
            let coord = node.coord;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            let point = [x as i32, y as i32];
            let off = [point[0] + 8, point[1]];
            let mut input = PlanningInputState::default();
            input.restore_active(true);
            input.update_hover(&sim, &[42], Some(point));
            assert_eq!(
                input.prepare_left_press(&sim, &[42], point, None),
                Some(PlanningPressRefusal::InvalidNode)
            );

            // Neither a click nor a team key is required. Only an admitted
            // hover survives changing the selection over the same marker.
            input.update_hover(&sim, &[], Some(point));
            input.update_hover(&sim, &[42], Some(point));
            assert_eq!(input.highlighted_node(), None);
            assert_eq!(input.prepare_left_press(&sim, &[42], point, None), None);
            assert_eq!(input.hover_hit(&sim, Some(42), off), None);
            input.right_press(false, point);
            input.update_hover(&sim, &[42], Some(off));
            assert_eq!(input.hovered_node, Some(node.id));
            input.right_release(false, off);
            input.update_hover(&sim, &[42], Some(off));
            input.update_hover(&sim, &[42], Some(point));
            assert_eq!(
                input.prepare_left_press(&sim, &[42], point, None),
                Some(PlanningPressRefusal::InvalidNode)
            );

            input.update_hover(&sim, &[], Some(point));
            input.retain_clicked_node(node.id);
            input.begin_frame_pass(false);
            assert_eq!(input.highlighted_node(), None);
            input.update_hover(&sim, &[42], Some(point));
            let hit = input.hover_hit(&sim, Some(42), point);
            input.note_left_press(hit);
            input.update_hover(&sim, &[42], Some(point));
            let release = input.hover_hit(&sim, Some(42), point);
            assert_eq!(
                resolve_release_node(input.take_pressed_node(), release),
                Ok(node.id)
            );
            let close = sim
                .encode_plan_connect_record_at_screen(owner, 42, point)
                .unwrap();
            apply(&mut sim, close);
            assert_eq!(sim.planning_paths(owner)[0].loop_start, Some(0));
            assert_eq!(
                sim.planning_draw_graph(owner, None, None).nodes.len(),
                len as usize
            );
        }
    }

    #[test]
    fn offset_clicks_inside_the_same_cell_can_close_a_stationary_or_straight_patrol() {
        for middle_x in [5, 9] {
            let (mut sim, owner) = populated_sim();
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(owner));
            for (frame, x) in [5, middle_x, middle_x].into_iter().enumerate() {
                sim.session_mut_for_test()
                    .set_binary_frame_for_test(frame as u32);
                if frame > 0 && (frame == 2 || middle_x == 5) {
                    let graph = sim.planning_draw_graph(owner, None, None);
                    let last = graph.nodes.last().unwrap().coord;
                    let (px, py) =
                        crate::util::lepton::absolute_leptons_to_screen(last.x, last.y, last.z);
                    let offset = [px as i32 + 9, py as i32];
                    assert_eq!(sim.planning_press_refusal(&[42], offset, None), None);
                    assert!(!sim.planning_release_refused(&[42], offset));
                }
                let record = sim
                    .encode_planning_order_record(
                        owner,
                        &Command::Move {
                            entity_id: 42,
                            target_rx: x,
                            target_ry: 7,
                        },
                        Some((x, 7)),
                    )
                    .unwrap();
                let cmd = sim.decode_native_command_record(&record, 0).unwrap();
                assert!(sim.apply_command("Local", &cmd.payload, None));
            }
            let graph = sim.planning_draw_graph(owner, None, None);
            assert_eq!(graph.nodes.len(), 3);
            let first = graph.nodes[0].coord;
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(first.x, first.y, first.z);
            let point = [x as i32, y as i32];
            assert_eq!(
                sim.planning_hover_node(owner, &[42], point),
                Some(graph.nodes[0].id)
            );
            let close = sim
                .encode_plan_connect_record_at_screen(owner, 42, point)
                .unwrap();
            let cmd = sim.decode_native_command_record(&close, 0).unwrap();
            assert!(sim.apply_command("Local", &cmd.payload, None));
            assert_eq!(sim.planning_paths(owner)[0].loop_start, Some(0));
        }
    }

    #[test]
    fn deleting_a_pressed_node_does_not_redirect_the_click_to_the_ground_or_successor() {
        let mut input = PlanningInputState::default();
        input.restore_active(true);
        input.hovered_node = Some(4);
        input.note_left_press(Some(4));
        input.node_deleted(4, Some(5));
        assert_eq!(input.highlighted_node(), Some(5));
        assert_eq!(input.hovered_node, None);
        assert_eq!(resolve_release_node(input.pressed_node, None), Err(true));
        assert_eq!(
            resolve_release_node(input.take_pressed_node(), Some(5)),
            Err(true)
        );
        assert_eq!(resolve_release_node(None, Some(5)), Err(true));
    }

    #[test]
    fn empty_selection_click_retains_node_until_a_selection_or_right_click() {
        let mut input = PlanningInputState::default();
        input.restore_active(true);
        assert_eq!(
            input.retain_clicked_node(5),
            Some("MSG:PlanningModeDeleteHelp")
        );
        assert_eq!(input.retain_clicked_node(5), None, "DeleteHelp is once");
        assert_eq!(input.highlighted_node(), Some(5));
        // 63AB00 compares |dx|,|dy| <= 3 against the 63AAC0 press point.
        input.hovered_node = Some(9);
        input.right_press(true, [10, 10]);
        assert!(input.right_down);
        assert_eq!(input.hovered_node, Some(9));
        input.right_release(true, [14, 10]);
        assert!(!input.right_down);
        assert_eq!(input.highlighted_node(), Some(5));
        input.right_press(true, [10, 10]);
        input.right_release(true, [13, 7]);
        assert_eq!(input.highlighted_node(), None);
        // A press with a selection keeps -1, so its release keeps the node.
        input.retain_clicked_node(5);
        input.right_press(false, [10, 10]);
        input.right_release(true, [10, 10]);
        assert_eq!(input.highlighted_node(), Some(5));
        assert_eq!(input.begin_frame_pass(true), None);
        assert_eq!(input.highlighted_node(), Some(5));
        input.begin_frame_pass(false);
        assert_eq!(input.highlighted_node(), None);
    }

    #[test]
    fn planning_intro_shows_once_by_key_and_every_time_by_button() {
        let mut input = PlanningInputState::default();
        assert_eq!(input.intro(false, true), Some("MSG:PlanningModeIntro1Key"));
        assert_eq!(input.intro(false, true), None);
        for _ in 0..2 {
            assert_eq!(
                input.intro(true, true),
                Some("MSG:PlanningModeIntro1Button")
            );
            assert_eq!(input.intro(true, false), Some("MSG:PlanningModeIntro3"));
        }
        // The button's releases counted Intro3, so the key's never shows.
        assert_eq!(input.intro(false, false), None);
        input.reset();
        assert_eq!(input.intro(false, false), Some("MSG:PlanningModeIntro3"));
    }

    #[test]
    fn delete_handoff_keeps_local_highlight_until_its_node_expires() {
        let mut input = PlanningInputState::default();
        input.node_deleted(2, Some(3));
        assert_eq!(input.highlighted_node(), Some(3));
        input.node_deleted(7, None);
        assert_eq!(input.highlighted_node(), Some(3));
        input.node_deleted(3, None);
        assert_eq!(input.highlighted_node(), None);
        input.node_deleted(8, Some(9));
        input.restore_active(true);
        assert_eq!(input.highlighted_node(), None);
    }

    fn populated_sim() -> (Simulation, crate::sim::intern::InternedId) {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let kind = sim.intern("TESTUNIT");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, false, 0, 10));
        for id in [42, 43] {
            let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
                id,
                1,
                1,
                0,
                0,
                local,
                Health::new(100),
                kind,
                EntityCategory::Unit,
                0,
                5,
                false,
            );
            hot.status_mut_for_test()
                .lifecycle_mut_for_test()
                .set_in_limbo_for_test(false);
            sim.entities_mut_for_test().insert_pair((entity, hot));
        }
        (sim, local)
    }

    #[test]
    fn planning_edges_ignore_repeat_and_release_original_physical_key() {
        let mut input = PlanningInputState::default();
        assert_eq!(
            input.key_transition(true, KeyCode::KeyZ, true, false),
            Some(true)
        );
        input.active = true;
        assert_eq!(
            input.key_transition(true, KeyCode::KeyZ, true, true),
            Some(true)
        );
        assert_eq!(
            input.key_transition(false, KeyCode::ShiftLeft, false, false),
            None
        );
        assert_eq!(
            input.key_transition(false, KeyCode::KeyZ, false, false),
            Some(false)
        );
        assert_eq!(
            input.key_transition(false, KeyCode::KeyZ, false, false),
            None
        );
    }

    #[test]
    fn unsupported_planning_actions_never_fall_back_to_ordinary_execution() {
        let (mut sim, local) = populated_sim();
        for payload in [
            Command::Stop { entity_id: 42 },
            Command::Scatter { entity_id: 42 },
        ] {
            assert!(
                queue_orders_in_sim(
                    &mut sim,
                    local,
                    &[42],
                    vec![CommandEnvelope::new(local, 0, payload)],
                    None,
                )
                .is_ok_and(|added| !added)
            );
            assert!(sim.pending_command_snapshot().is_empty());
        }
    }

    fn retail_primary_planning_fixture() -> Option<(
        Simulation,
        crate::rules::retail_ini_fixture::RetailBattleRules,
        u64,
        u64,
    )> {
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
        let rules = &retail.rules;
        let mut sim = Simulation::with_seed(0x004A_BFA9);
        sim.intern_rule_type_ids(rules);
        sim.resolve_type_handles(rules);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        let owner = sim.intern("Americans");
        let side = rules.country_side_index("Americans").unwrap().0;
        let mut house = HouseState::new(owner, side, Some(owner), true, 50_000, 10);
        house.project_country_mults(rules, sim.interner());
        sim.houses_mut_for_test().register(house);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        crate::sim::arena_fixture::flat_ground(&mut sim, rules);
        let first = sim
            .spawn_object("GAWEAP", "Americans", 6, 6, 0, rules)
            .expect("stock initial primary War Factory");
        let second = sim
            .spawn_object("GAWEAP", "Americans", 20, 6, 0, rules)
            .expect("stock nonprimary War Factory");
        assert!(sim.production().is_primary_factory(first));
        assert!(!sim.production().is_primary_factory(second));
        Some((sim, retail, first, second))
    }

    #[test]
    fn planning_primary_click_stays_available_past_the_retail_capacity() {
        let corpus = crate::test_fixture::json("tools/spatial_oracle/building_manual_primary.json");
        let admission = &corpus["planning_admission"];
        assert_eq!(
            PlanningRefusal::Capacity.csf_key(),
            admission["csf"]["key"].as_str()
        );
        for case in admission["controls"].as_array().unwrap() {
            let Some((mut sim, retail, first, second)) = retail_primary_planning_fixture() else {
                return;
            };
            let owner = sim.session().current_house().unwrap();
            assert_eq!(
                retail.rules.general.scold_sound.as_deref(),
                admission["scold_sound"]["name"].as_str()
            );
            let count = case["input"]["planning_admission"]["prior_house_nonempty_paths"]
                .as_u64()
                .unwrap() as u16;
            // Create the native control's other retained plans through the
            // production producer/receiver, rather than a fabricated counter.
            for index in 0..count {
                let actor = sim
                    .spawn_object(
                        "MTNK",
                        "Americans",
                        1 + index % 16,
                        16 + index / 16,
                        0,
                        &retail.rules,
                    )
                    .expect("retail tank for one retained House plan");
                let record = sim
                    .encode_planning_order_record(
                        owner,
                        &Command::Move {
                            entity_id: actor,
                            target_rx: 25,
                            target_ry: 25,
                        },
                        None,
                    )
                    .unwrap();
                let envelope = sim.decode_native_command_record(&record, 0).unwrap();
                assert!(sim.apply_command("Americans", &envelope.payload, Some(&retail.rules)));
            }
            assert_eq!(sim.planning_paths(owner).len(), usize::from(count));
            assert!(sim.pending_command_snapshot().is_empty());
            let result = queue_orders_in_sim(
                &mut sim,
                owner,
                &[second],
                vec![CommandEnvelope::new(
                    owner,
                    2,
                    Command::TogglePrimaryFactory { entity_id: second },
                )],
                None,
            );
            let native = &case["phases"][0];
            // The formerly refused click now issues the same primary switch
            // as the admitted control. Neither click consumes a unit path.
            let admitted = native["admitted"].as_bool().unwrap();
            assert_eq!(admitted, count < 128);
            assert!(result.unwrap(), "count {count}");
            let pending = sim.pending_command_snapshot();
            assert_eq!(pending.len(), 1);
            assert_eq!(pending[0].execute_tick, 2);
            assert!(sim.apply_command("Americans", &pending[0].payload, Some(&retail.rules)));
            assert!(!sim.production().is_primary_factory(first));
            assert!(sim.production().is_primary_factory(second));
            assert_eq!(sim.planning_paths(owner).len(), usize::from(count));
            if !admitted {
                // Commit consumes each single-leg path but retains its
                // executing record until acknowledgement. Those128 empty
                // paths must release capacity before their records complete.
                let commit = sim.encode_plan_commit_record(owner).unwrap();
                let envelope = sim.decode_native_command_record(&commit, 0).unwrap();
                assert!(sim.apply_command("Americans", &envelope.payload, Some(&retail.rules)));
                // PlanMgr 0x00637550 publishes the consumed orders after the DoList.
                sim.publish_planning_commands_for_test();
                assert!(sim.planning_paths(owner).is_empty());
                assert_eq!(sim.pending_command_snapshot().len(), usize::from(count) + 1);
                assert!(sim.planning_selection_has_capacity(owner, &[second]));
            }
        }
    }

    #[test]
    fn planning_producer_streams_resolved_moves_in_selection_order() {
        let (mut sim, local) = populated_sim();
        let orders: Vec<_> = [43, 42]
            .into_iter()
            .map(|entity_id| {
                CommandEnvelope::new(
                    local,
                    17,
                    Command::Move {
                        entity_id,
                        target_rx: 5,
                        target_ry: 7,
                    },
                )
            })
            .collect();
        assert!(queue_orders_in_sim(&mut sim, local, &[43, 42], orders.clone(), None).unwrap());
        let pending = sim.pending_command_snapshot();
        assert_eq!(pending.len(), 1);
        let Command::SynchronizedRecord { record } = &pending[0].payload else {
            panic!("expected a planning batch");
        };
        let planned: Vec<_> = crate::sim::command::planning_batch::unpack(record)
            .unwrap()
            .map(|record| {
                sim.decode_native_command_record(&record, pending[0].execute_tick)
                    .unwrap()
            })
            .collect();
        assert_eq!(planned.len(), orders.len());
        for (planned, ordinary) in planned.iter().zip(&orders) {
            assert_eq!(planned.owner, ordinary.owner);
            assert_eq!(planned.execute_tick, ordinary.execute_tick);
            assert_eq!(
                planned.payload,
                Command::PlanningRecord {
                    record: sim
                        .encode_planning_order_record(local, &ordinary.payload, None)
                        .unwrap()
                }
            );
        }
        assert!(
            sim.entities()
                .get(42)
                .unwrap()
                .navigation
                .nav_com()
                .is_none()
        );
        assert!(
            sim.entities()
                .get(43)
                .unwrap()
                .navigation
                .nav_com()
                .is_none()
        );
    }

    #[test]
    fn fixture_activation_does_not_retain_physical_key() {
        let mut input = PlanningInputState::default();
        input.key_transition(true, KeyCode::KeyZ, true, false);
        input.restore_active(true);
        assert!(input.active());
        assert!(!input.owns_key(KeyCode::KeyZ));
        input.key_transition(true, KeyCode::KeyZ, true, false);
        input.node_deleted(99, Some(7));
        assert!(input.owns_key(KeyCode::KeyZ));
        input.reset();
        assert!(!input.active());
        assert!(!input.owns_key(KeyCode::KeyZ));
        assert_eq!(input.highlighted_node(), None);
    }

    #[test]
    fn local_planning_transitions_match_executed_native_defeat_histories() {
        let corpus = crate::test_fixture::json("tools/spatial_oracle/planning_local_defeat.json");
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let rules = &retail.rules;
        let cases = corpus["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 4);
        for case in cases {
            let mut sim = Simulation::with_seed(31);
            let local = sim.intern("Local");
            let index = case["input"]["house_index"].as_u64().unwrap();
            for slot in 0..=index {
                let owner = if slot == index {
                    local
                } else {
                    sim.intern(&format!("Other{slot}"))
                };
                sim.houses_mut_for_test().register(HouseState::new(
                    owner,
                    0,
                    None,
                    slot == index,
                    0,
                    10,
                ));
            }
            sim.session_mut_for_test()
                .set_current_house_for_test(Some(local));
            sim.houses_mut_for_test()
                .get_mut(&local)
                .unwrap()
                .set_is_defeated_for_test(case["initial"]["session300"] != 0);
            let before_rng = sim.rng_state();
            let mut input = PlanningInputState::default();
            input.restore_active(case["initial"]["active"].as_bool().unwrap());
            input.node_deleted(0, case["initial"]["highlight"].as_u64());
            let mut selection = BandBoxState::new();
            let mut sounds = SoundEventQueue::new();
            assert_eq!(case["rng_before"], case["rng_after"]);
            assert_eq!(case["rng_requests"], serde_json::json!([]));
            assert_eq!(case["raw_advances"], serde_json::json!([]));
            assert_eq!(case["detach"], serde_json::json!([]));
            for phase in case["phases"].as_array().unwrap() {
                let frame = phase["frame"].as_u64().unwrap();
                sim.session_mut_for_test().set_tick_for_test(frame);
                sim.session_mut_for_test()
                    .set_binary_frame_for_test(frame as u32);
                let requested = match phase["input"].as_str().unwrap() {
                    "house_defeat_tail" => {
                        // The native component starts after the House flag
                        // store. Its production trigger is tested through the
                        // real lifecycle/House rung in planning_defeat_tests.
                        sim.houses_mut_for_test()
                            .get_mut(&local)
                            .unwrap()
                            .set_is_defeated_for_test(true);
                        Some(false)
                    }
                    "keyboard_press" => input.key_transition(true, KeyCode::KeyZ, true, false),
                    "keyboard_release" => input.key_transition(true, KeyCode::KeyZ, false, false),
                    "direct_press" => Some(true),
                    "direct_release" => Some(false),
                    other => panic!("unhandled native operation {other}"),
                };
                if let Some(active) = requested
                    && let Some(commit) = input.set_active(
                        active,
                        Some(sim.client_world()),
                        Some(rules),
                        &mut selection,
                        &mut sounds,
                    )
                {
                    sim.queue_command(commit);
                }
                assert_eq!(
                    input.active(),
                    phase["state"]["active"].as_bool().unwrap(),
                    "{} {}",
                    case["input"]["name"],
                    phase["input"]
                );
                assert_eq!(
                    input.highlighted_node(),
                    phase["state"]["highlight"].as_u64()
                );
                let events: Vec<_> = sim.pending_command_snapshot().iter().map(|event| {
                    let Command::PlanningRecord { record } = &event.payload else { panic!("unexpected non-planning event") };
                    serde_json::json!({"opcode":record.opcode(),"issuer":record.house_id(),"frame":record.frame_stamp()})
                }).collect();
                assert_eq!(serde_json::json!(events), phase["state"]["events"]);
                let actual_cues: Vec<_> = sounds
                    .drain()
                    .into_iter()
                    .map(|event| {
                        let GameSoundEvent::UiSound { sound_id } = event else {
                            panic!("unexpected planning cue")
                        };
                        sound_id.name_in(rules).to_string()
                    })
                    .collect();
                let native_cues: Vec<_> = phase["effects"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|effect| effect["event"] == "sound")
                    .map(|effect| {
                        let role = effect["role"].as_str().unwrap();
                        corpus["inputs"]["sound_bindings"][role]["name"]
                            .as_str()
                            .unwrap()
                            .to_string()
                    })
                    .collect();
                assert_eq!(actual_cues, native_cues);
                assert_eq!(
                    sim.rng_state(),
                    before_rng,
                    "local transition must not draw from any simulation stream"
                );
                assert_eq!(phase["rng"], case["rng_before"]);
                assert_eq!(
                    phase["state"]["house_timer"],
                    case["initial"]["house_timer"]
                );
                assert_eq!(
                    phase["state"]["action_line_timer"],
                    case["initial"]["action_line_timer"]
                );
            }
        }
    }

    #[test]
    fn planning_refusal_is_latched_until_the_frame_pass() {
        let mut input = PlanningInputState::default();
        assert!(input.admit_refusal());
        assert!(!input.admit_refusal());
        input.refusal_latched = false;
        assert!(input.admit_refusal());
        input.restore_active(true);
        assert!(input.admit_refusal());
    }

    #[test]
    fn left_press_latch_requires_release_on_same_planning_node() {
        let mut planning = PlanningInputState::default();
        planning.note_left_press(Some(11));
        assert_eq!(resolve_release_node(planning.take_pressed_node(), Some(11)), Ok(11));

        // Pressing node 11 and releasing over node 22 or ground swallows without connecting.
        planning.note_left_press(Some(11));
        assert_eq!(
            resolve_release_node(planning.take_pressed_node(), Some(22)),
            Err(true)
        );
        planning.note_left_press(Some(11));
        assert_eq!(
            resolve_release_node(planning.take_pressed_node(), None),
            Err(true)
        );

        // Pressing empty ground and releasing over node 22 also swallows without connecting.
        planning.note_left_press(None);
        assert_eq!(
            resolve_release_node(planning.take_pressed_node(), Some(22)),
            Err(true)
        );
        planning.note_left_press(None);
        assert_eq!(
            resolve_release_node(planning.take_pressed_node(), None),
            Err(false)
        );
    }

    #[test]
    fn planning_frame_pass_unselects_units_without_clearing_selected_beacon() {
        use crate::app::input::commands::CommandBus;
        use crate::app::input::dispatch::SelectionCtx;
        use crate::app::input::messages::MessageEnv;
        use crate::app::presentation::sidebar_surface::MessageLaneView;
        use crate::app::shell_rules::{RulesSource, ShellRules};
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::world::Simulation;

        let mut sim = Simulation::with_seed(29);
        let owner = sim.intern("Americans");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 1000, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        let mut sim_host = SimHost::without_drivers_for_test();
        sim_host.install(Some(SimRuntime::from_simulation(sim)));

        let mut input = MatchInputState::new(Default::default());
        input.replace_selection_order(vec![42], true);
        input.planning_mut().restore_active(true);
        input.planning_mut().frame_pass_message =
            Some(PlanningAppendMessage::PostTerminatingCommand);

        let mut beacons = crate::app::match_runtime::beacons::BeaconManager::default();
        let slot = beacons.store(0, [5 * 256, 5 * 256, 0], None).unwrap();
        beacons.set_selected(0, slot);
        assert_eq!(beacons.selected_of(0), Some(slot));

        let mut messages = Default::default();
        let mut match_audio = MatchAudioState::default();
        let mut sounds = UiSounds::default();
        let mut ctx = SelectionCtx {
            input: &mut input,
            bus: CommandBus {
                sim_runtime: &mut sim_host,
                match_diagnostics: &Default::default(),
                live_network: None,
                messages: &mut messages,
                message_env: MessageEnv {
                    bit_font: &crate::render::bit_font::tests::make_test_font(&[], 4),
                    rules_source: RulesSource::MatchThenShell,
                    shell_rules: &ShellRules::new(None),
                    house_colors: &Default::default(),
                    now_ms: 0,
                    replay_playback: false,
                    lane: MessageLaneView {
                        x: 0,
                        y: 0,
                        width: 640,
                        typing: false,
                    },
                    detailed_eva_text: false,
                    campaign_faction_colors: false,
                    chat_box: None,
                    chat_box_top_left: Default::default(),
                },
            },
            match_audio: &mut match_audio,
            beacons: &mut beacons,
            show_flash_on_selecting: false,
        };
        frame_pass(&mut ctx, &Strings::new(None), &mut sounds, None);
        assert!(
            ctx.input.selection_order().is_empty(),
            "planning frame pass must unselect units"
        );
        assert_eq!(
            ctx.beacons.selected_of(0),
            Some(slot),
            "planning frame pass must keep selected tactical beacons intact"
        );
    }
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "planning_scale_tests.rs"]
mod scale;
