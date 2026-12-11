//! In-battle multiplayer chat: the key pre-hook `0x0055E420` that Process_Command
//! (`0x0055DEE0`) calls first, the chat mask `0xA8D108[8]` that dialog 0x73's
//! chat boxes write, and the chat packet `0x0C`'s send and receive.
//!
//! The MessageList edit itself is `ui::messages`. A send queues
//! [`NetworkSendRequest::Chat`](crate::app::match_runtime::session::NetworkSendRequest),
//! which `lan_service`'s match-request drain sends as packet `0x0C`; a
//! received `0x0C` comes through `lan_service`'s global demux to
//! [`receive_packet`].
//!
//! With an own beacon selected, the same three keys open a hidden beacon
//! edit instead (`0x0055E4F0..0x0055E5F8`): the typed text, with a `_`
//! cursor, is written into the selected beacon's label as it changes
//! (`0x0055E642..0x0055E734`) and Enter sends it as the label
//! (`0x0055E77B..0x0055E7AE`), not as a line. VERA also writes the label
//! after committed input-method text; native's head loop
//! (`0x0055E42C..0x0055E465`) leaves that to the next key.
//!
//! RESIDUAL: WOL's chat commands, which take a line before the send block
//! (page `0x0078A6B0`, online `0x0078A470`, reply `0x0078A8F0`), and its relay
//! mask (`0x0055F056`) are WOL backend. Reply also takes a line that starts
//! with `TXT_REPLY_COMMAND_SHORT`; a port must leave VERA's `/pause` and
//! `/resume` lines ([`pause_command`]) to the send block, which sends them like
//! any line before they ask for the shared pause. Typed text arrives as the
//! key event's text, every UTF-16 unit of it, and input-method text through
//! [`commit_text`]. Native WM_CHAR delivers one ANSI byte per character
//! (`0x0054F56C`), and Shift/Ctrl+Backspace delete twice or append `0x7F`
//! there; VERA deletes once.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::keyboard::InGameKeyEdge;
use crate::app::match_runtime::beacons::{self, BeaconTarget};
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::sim::intern::InternedId;
use crate::sim::skirmish_cheats::SkirmishCheat;
use crate::ui::messages::{EditInput, EditKey};
use winit::event::MouseButton;
use winit::keyboard::{Key, ModifiersState, NamedKey};

/// `[0xABCE18]`: who the open line goes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ChatTarget {
    #[default]
    None,
    /// Local messages and cheat commands in an offline skirmish.
    Skirmish,
    /// 1, Enter: the Houses whose chat-mask byte is set.
    Listeners,
    /// 2, Backspace or Home: allies.
    Allies,
    /// 3, `\` or End: everyone.
    All,
}

/// The chat target and the chat mask. Init_Game (`0x0052CAC8`) and
/// Post_Map_Init (`0x00686B08`) set every mask byte, so a new scenario
/// starts from `default()`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ChatState {
    target: ChatTarget,
    /// Indexed by House array index. Dialog 0x73 writes it (`0x006582C3`);
    /// the local player's own byte is never written there.
    muted: std::collections::BTreeSet<usize>,
    /// Locks the kind of the full line when the editor starts emitting chunks.
    overflow: Option<LineKind>,
}

impl Default for ChatState {
    fn default() -> Self {
        Self {
            target: ChatTarget::None,
            muted: Default::default(),
            overflow: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineKind {
    Message,
    Command,
}

#[derive(Debug, PartialEq, Eq)]
enum SkirmishPost {
    Message(String),
    Command(String),
    CommandTooLong,
}

impl ChatState {
    /// The first chunk determines whether this whole input is chat or a slash
    /// command. An overflowing command cannot execute from a partial line.
    fn skirmish_post(&mut self, result: EditInput) -> Option<SkirmishPost> {
        let (line, more) = match result {
            EditInput::Sent(line) => (line, false),
            EditInput::Overflowed(line) => (line, true),
            EditInput::Ended => {
                self.target = ChatTarget::None;
                self.overflow = None;
                return None;
            }
            _ => return None,
        };
        let previous = self.overflow;
        let kind = previous.unwrap_or_else(|| {
            if line.trim_start().starts_with('/') {
                LineKind::Command
            } else {
                LineKind::Message
            }
        });
        self.overflow = more.then_some(kind);
        if !more {
            self.target = ChatTarget::None;
        }
        match kind {
            LineKind::Message => Some(SkirmishPost::Message(line)),
            LineKind::Command if more => None,
            LineKind::Command if previous.is_some() => Some(SkirmishPost::CommandTooLong),
            LineKind::Command => Some(SkirmishPost::Command(line)),
        }
    }

    pub(crate) fn listens(&self, house_index: usize) -> bool {
        // VERA extends the native eight-byte mask to actual House indices,
        // including player Houses after Neutral/Special in a large roster.
        !self.muted.contains(&house_index)
    }

    /// A chat box click: the byte takes the box's new check state
    /// (`HIWORD(wParam) == 1`, `0x00658294..0x006582C3`).
    pub(crate) fn set_listens(&mut self, house_index: usize, listens: bool) {
        if listens {
            self.muted.remove(&house_index);
        } else {
            self.muted.insert(house_index);
        }
    }

    /// MPlayer_Defeated's local branch (`0x004FC23E`) sets every byte.
    pub(crate) fn local_player_defeated(&mut self) {
        self.muted.clear();
    }
}

/// KeyToASCII `0x0054F450` for the three keys that open the edit: Enter
/// `0x0D`, Backspace or Home `8` and `\` or End `0x5C`. Home and End map
/// before any modifier is read; for the others ToAscii gives a control
/// character with Ctrl held, unless Alt is held too (AltGr).
fn start_target(logical: &Key, ctrl: bool, alt: bool) -> Option<ChatTarget> {
    match logical {
        Key::Named(NamedKey::Home) => Some(ChatTarget::Allies),
        Key::Named(NamedKey::End) => Some(ChatTarget::All),
        _ if ctrl && !alt => None,
        Key::Named(NamedKey::Enter) => Some(ChatTarget::Listeners),
        Key::Named(NamedKey::Backspace) => Some(ChatTarget::Allies),
        Key::Character(text) if text.as_str() == "\\" => Some(ChatTarget::All),
        _ => None,
    }
}

/// The plain chat keys in Skirmish. Modified keys remain available to hotkey bindings.
fn opens_skirmish_chat(key: &Key, modifiers: ModifiersState) -> bool {
    modifiers.is_empty() && matches!(key, Key::Named(NamedKey::Enter | NamedKey::Backspace))
}

/// The keys one press feeds Input `0x005D4510`. The window procedure drops
/// key-down repeats (`0x0054F81D`, lParam bit 30) but not WM_CHAR repeats,
/// so held Backspace and held characters repeat while Enter, Escape, Home
/// and End do not. The keyboard map `0x0054F530` turns Home into a delete
/// and End into `\`; a raw VK_BACK deletes nothing, its WM_CHAR does.
fn edit_keys(edge: &InGameKeyEdge<'_>) -> Vec<EditKey> {
    let once = |key| if edge.repeat { Vec::new() } else { vec![key] };
    match edge.logical {
        Key::Named(NamedKey::Enter) => once(EditKey::Enter),
        Key::Named(NamedKey::Escape) => once(EditKey::Escape),
        Key::Named(NamedKey::Home) => once(EditKey::Delete),
        Key::Named(NamedKey::End) => once(EditKey::Unit(u16::from(b'\\'))),
        Key::Named(NamedKey::Backspace) => vec![EditKey::Delete],
        _ => edge
            .text
            .map(|text| text.encode_utf16().map(EditKey::Unit).collect())
            .unwrap_or_else(|| vec![EditKey::Other]),
    }
}

/// The pre-hook for one in-game key edge. True when the key is consumed:
/// it opened the edit, or an edit is open (Input zeroes every key's slot).
pub(crate) fn key_edge(state: &mut AppState, edge: &InGameKeyEdge<'_>) -> bool {
    let list = &state.match_state.match_presentation.message_list;
    if !list.editing() {
        if !edge.state.is_pressed() || edge.repeat {
            return false;
        }
        let modifiers = state.match_state.input.hotkey_modifiers;
        if !state.match_state.session_mode().is_network() {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            if edge.logical == &Key::Named(NamedKey::Escape)
                && spawn_cancel_input_available(&state.match_state)
                && cancel_skirmish_spawn(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                )
            {
                return true;
            }
            if opens_skirmish_chat(edge.logical, modifiers)
                && skirmish_input_available(&state.match_state)
            {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                return open_edit(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.strings,
                    &state.settings,
                    ChatTarget::Skirmish,
                );
            }
            if edge.text == Some("/")
                && !modifiers.super_key()
                && state.settings.skirmish_cheats()
                && skirmish_input_available(&state.match_state)
            {
                let presentation = &mut state.match_state.match_presentation;
                if presentation.message_list.add_edit("", [1.0; 3], true) {
                    presentation.chat.target = ChatTarget::Skirmish;
                    presentation.chat.overflow = None;
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    );
                    cancel_skirmish_spawn(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.settings,
                    );
                    apply_input(state, EditKey::Unit(u16::from(b'/')));
                    return true;
                }
            }
            return false;
        }
        let Some(target) = start_target(edge.logical, modifiers.control_key(), modifiers.alt_key())
        else {
            return false;
        };
        // 0x0055E4E2: PlayerPtr's selected beacon picks the branch.
        if beacons::own_selected(
            &state.match_state.match_presentation.beacons,
            &state.match_state.sim_runtime,
        ) {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            return open_beacon_edit(
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
            );
        }
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.shell_route,
            &state.frontend.screen,
        );
        return open_edit(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            &mut state.match_state,
            rules_source,
            &state.shell_rules,
            &state.strings,
            &state.settings,
            target,
        );
    }
    if !edge.state.is_pressed() {
        return true;
    }
    for key in edit_keys(edge) {
        apply_input(state, key);
    }
    true
}

/// The pre-hook's head (`0x0055E42C..0x0055E465`): every unit queued from
/// WM_IME_CHAR at `0xB730EC` goes to Input before the frame's key.
pub(crate) fn commit_text(state: &mut AppState, text: &str) {
    if !state.match_state.match_presentation.message_list.editing() {
        return;
    }
    for unit in text.encode_utf16() {
        apply_input(state, EditKey::Unit(unit));
    }
    // VERA: the label shows the committed text now (see the module notes).
    if state.match_state.match_presentation.chat.target != ChatTarget::Skirmish
        && beacons::own_selected(
            &state.match_state.match_presentation.beacons,
            &state.match_state.sim_runtime,
        )
    {
        follow_label(&state.platform.ime, &mut state.match_state, None);
    }
}

/// The pre-hook's composition test `[0x00B7356C]` (`0x0055E671`): while an
/// input-method composition is open, the selected beacon's label follows
/// the line and the composition.
pub(crate) fn composition_changed(
    ime: &crate::app::input::ime::ImeState,
    match_state: &mut MatchState,
) {
    if match_state.match_presentation.chat.target != ChatTarget::Skirmish
        && match_state.match_presentation.message_list.editing()
        && composition(ime).is_some()
    {
        follow_label(ime, match_state, None);
    }
}

/// The open composition `0x00B73318` the label appends.
fn composition(ime: &crate::app::input::ime::ImeState) -> Option<Vec<u16>> {
    ime.composition(crate::app::input::ime::ImeTarget::InGameChat)
        .map(|(units, _)| units.to_vec())
}

/// `0x0055E6B3..0x0055E734`: GetEditBuffer, then the composition and `_`,
/// written into the first selected beacon without sending it. `typed`
/// stands in for the list's buffer once Input has ended the edit.
fn follow_label(
    ime: &crate::app::input::ime::ImeState,
    match_state: &mut MatchState,
    typed: Option<Vec<u16>>,
) {
    let mut text = typed
        .or_else(|| {
            let list = &match_state.match_presentation.message_list;
            list.edit_typed().map(<[u16]>::to_vec)
        })
        .unwrap_or_default();
    text.extend(composition(ime).unwrap_or_default());
    text.push(u16::from(b'_'));
    edit_beacon_and_apply(match_state, Some(&text), BeaconTarget::Selected, false);
}

fn edit_beacon_and_apply(
    match_state: &mut MatchState,
    text: Option<&[u16]>,
    target: BeaconTarget,
    broadcast: bool,
) {
    let mode = match_state.session_mode();
    let effects = beacons::edit_beacon_message(
        &mut match_state.match_presentation.beacons,
        &match_state.sim_runtime,
        &mut match_state.session,
        mode,
        text,
        target,
        broadcast,
    );
    if let Some(((rx, ry), _)) = effects.radar_event
        && let Some(runtime) = match_state.sim_runtime.runtime()
    {
        let tick = runtime.simulation.session().tick();
        let rules = &runtime.resources.rules;
        if let Some(minimap) = match_state.match_presentation.minimap.as_mut() {
            minimap.admit_radar_event(
                crate::sim::radar::RadarEventRequest::new(
                    crate::sim::radar::RadarEventType::BeaconPlaced,
                    rx,
                    ry,
                ),
                tick,
                Some(rules),
            );
        }
    }
}

/// A right press or release (key 2 or `0x802`) ends an open edit; the game
/// still handles the click.
pub(crate) fn right_button(state: &mut AppState) {
    // Android: the long press that opened this edit also carries the mapper's
    // right click, which would end it at once.
    #[cfg(target_os = "android")]
    if TOUCH_OPENED_AT.with(|at| {
        at.borrow()
            .is_some_and(|at| at.elapsed() < crate::util::time::Duration::from_millis(400))
    }) {
        return;
    }
    if state.match_state.match_presentation.message_list.editing() {
        apply_input(state, EditKey::RightClick);
    }
}

#[cfg(target_os = "android")]
thread_local! {
    /// Android: when the lane's long press opened the edit, so the right click
    /// it came with is dropped. Thread-local, like the rest of the input state.
    static TOUCH_OPENED_AT: std::cell::RefCell<Option<crate::util::time::Instant>> =
        const { std::cell::RefCell::new(None) };
}

/// Android: the message lane's long press opens the chat as Enter does: the
/// Skirmish target in an offline skirmish (which also cancels a pending spawn
/// order), the listeners otherwise. The browser's touch HUD opens it the
/// same way for the line it sends ([`send_line`]). Returns whether the edit
/// opened.
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn open_touch_edit(state: &mut AppState) -> bool {
    if state.match_state.match_presentation.message_list.editing() {
        return false;
    }
    // Enter's own choice: plain Enter in a skirmish session is the Skirmish
    // chat (`opens_skirmish_chat`), so a long press must not pick a target the
    // keyboard would not, or a pending spawn order survives it.
    let target = if skirmish_input_available(&state.match_state) {
        ChatTarget::Skirmish
    } else {
        ChatTarget::Listeners
    };
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.shell_route,
        &state.frontend.screen,
    );
    let opened = open_edit(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.strings,
        &state.settings,
        target,
    );
    #[cfg(target_os = "android")]
    if opened {
        TOUCH_OPENED_AT.with(|at| *at.borrow_mut() = Some(crate::util::time::Instant::now()));
    }
    opened
}

/// The browser touch HUD's chat: a whole line from the page's own text box
/// (the phone's keyboard and input methods are the page's), sent as Enter
/// sends the edit.
#[cfg(any(
    target_os = "android",
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
pub(crate) fn send_line(state: &mut AppState, text: &str) {
    let editing = state.match_state.match_presentation.message_list.editing();
    if text.trim().is_empty() || (!editing && !open_touch_edit(state)) {
        return;
    }
    commit_text(state, text);
    apply_input(state, EditKey::Enter);
}

/// Android: one Backspace in the open chat edit.
#[cfg(target_os = "android")]
pub(crate) fn backspace(state: &mut AppState) {
    if state.match_state.match_presentation.message_list.editing() {
        apply_input(state, EditKey::Delete);
    }
}

/// Android: a tap on the message lane while the edit is open sends it, as
/// Enter does; returns whether it did.
#[cfg(target_os = "android")]
pub(crate) fn send_touch(state: &mut AppState) -> bool {
    if !state.match_state.match_presentation.message_list.editing() {
        return false;
    }
    apply_input(state, EditKey::Enter);
    true
}

/// The chat branch `0x0055E519..0x0055E5B4`: the prefix is `TXT_FROM` with
/// the player's House UI name, in the player's colour; overflow is on and
/// no sound plays. The cursor character 0 draws no caret.
fn open_edit(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    settings: &RetailOptionsProfile,
    target: ChatTarget,
) -> bool {
    let Some(local) = local_house(&match_state.sim_runtime) else {
        return false;
    };
    // VERA shared control: a shared House's player writes under its own name.
    let session = &match_state.session;
    let Some(name) = crate::app::match_runtime::network_match::local_source(session)
        .and_then(|source| {
            crate::app::match_runtime::network_match::shared_house_player_name(session, source)
        })
        .or_else(|| {
            crate::app::presentation::house_ui::house_ui_name(
                match_state,
                crate::app::shell_rules::active_rules(
                    rules_source,
                    shell_rules,
                    match_state.sim_runtime.rules(),
                ),
                strings,
                local,
            )
        })
    else {
        return false;
    };
    let template = strings.text("TXT_FROM");
    let prefix = crate::assets::csf_file::format_csf(
        &template,
        &[crate::assets::csf_file::CsfArg::Str(&name)],
    );
    let rgb = crate::app::input::messages::player_line_rgb(
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        local,
    );
    let presentation = &mut match_state.match_presentation;
    if presentation.message_list.add_edit(&prefix, rgb, true) {
        presentation.chat.target = target;
        presentation.chat.overflow = None;
        if target == ChatTarget::Skirmish {
            cancel_skirmish_spawn(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                rules_source,
                shell_rules,
                settings,
            );
        }
    }
    true
}

/// The beacon branch `0x0055E4F0..0x0055E5F8`: a `TXT_BEACON_MESSAGE` edit
/// in the player's colour, hidden (`0x0055E5C1`), without overflow
/// (`0x0055E5CA`) and with the chat target untouched; the selected beacon's
/// label becomes the bare cursor.
fn open_beacon_edit(
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
) -> bool {
    let Some(local) = local_house(&match_state.sim_runtime) else {
        return false;
    };
    let prefix = strings.text("TXT_BEACON_MESSAGE");
    let rgb = crate::app::input::messages::player_line_rgb(
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        local,
    );
    let list = &mut match_state.match_presentation.message_list;
    if list.add_edit(&prefix, rgb, false) {
        list.hide_edit();
    }
    let cursor = [u16::from(b'_')];
    edit_beacon_and_apply(match_state, Some(&cursor), BeaconTarget::Selected, false);
    true
}

fn apply_input(state: &mut AppState, key: EditKey) {
    // GetEditBuffer 0x005D4400 reads the list's own buffer, which keeps the
    // last text after Input ends the edit.
    let before = state
        .match_state
        .match_presentation
        .message_list
        .edit_typed()
        .map(<[u16]>::to_vec)
        .unwrap_or_default();
    let font = &state.renderer.bit_font;
    let presentation = &mut state.match_state.match_presentation;
    let result = presentation
        .message_list
        .input(key, &|text| font.text_width(text) as i32);
    if presentation.chat.target == ChatTarget::Skirmish {
        match presentation.chat.skirmish_post(result) {
            Some(SkirmishPost::Message(text)) => {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                if let Some(local) = local_house(&state.match_state.sim_runtime)
                    && let Some(name) = crate::app::presentation::house_ui::house_ui_name(
                        &state.match_state,
                        rules,
                        &state.strings,
                        local,
                    )
                {
                    let rules = crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.shell_route,
                            &state.frontend.screen,
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    );
                    let rgb = crate::app::input::messages::player_line_rgb(
                        &state.match_state,
                        rules,
                        local,
                    );
                    let mut sounds = UiSounds::default();
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    );
                    crate::app::input::messages::post_chat_line(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.strings,
                        &mut sounds,
                        &state.settings,
                        &name,
                        &text,
                        rgb,
                    );
                    play_ui_sounds(
                        crate::app::shell_rules::active_rules(
                            crate::app::shell_rules::RulesSource::of(
                                state.frontend.shell_route,
                                &state.frontend.screen,
                            ),
                            &state.shell_rules,
                            state.match_state.sim_runtime.rules(),
                        ),
                        state.process_assets.audio_catalog(),
                        &mut state.audio.sfx_player,
                        sounds,
                    );
                }
            }
            Some(SkirmishPost::Command(line)) => {
                let reply = skirmish_command(state, &line).unwrap_or_else(crate::i18n::tr);
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                crate::app::input::messages::post_selection_navigation_text(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                    &reply,
                );
            }
            Some(SkirmishPost::CommandTooLong) => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                crate::app::input::messages::post_selection_navigation_text(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                    &crate::i18n::tr("VERA:CheatTooLong"),
                );
            }
            None => {}
        }
        return;
    }
    let typed = match &result {
        EditInput::Sent(text) => text.encode_utf16().collect(),
        _ => presentation
            .message_list
            .edit_typed()
            .map_or(before, <[u16]>::to_vec),
    };
    // 0x0055E642..0x0055E734: result 1 with an own beacon selected, results
    // 2 and 4 and an open composition update the first selected beacon;
    // Escape clears and sends its label instead.
    let own = beacons::own_selected(
        &state.match_state.match_presentation.beacons,
        &state.match_state.sim_runtime,
    );
    if (own && result == EditInput::Typed)
        || matches!(
            result,
            EditInput::Deleted | EditInput::Ended | EditInput::Overflowed(_)
        )
        || composition(&state.platform.ime).is_some()
    {
        if key == EditKey::Escape {
            edit_beacon_and_apply(&mut state.match_state, None, BeaconTarget::Selected, true);
        } else {
            follow_label(
                &state.platform.ime,
                &mut state.match_state,
                Some(typed.clone()),
            );
        }
    }
    // 0x0055E77B..0x0055E7AE: results 3 and 4 with an own beacon selected
    // send the buffer as its label, and no line.
    if matches!(result, EditInput::Sent(_) | EditInput::Overflowed(_)) && own {
        edit_beacon_and_apply(
            &mut state.match_state,
            Some(&typed),
            BeaconTarget::Selected,
            true,
        );
        if matches!(result, EditInput::Sent(_)) {
            state.match_state.match_presentation.chat.target = ChatTarget::None;
        }
        return;
    }
    let presentation = &mut state.match_state.match_presentation;
    match result {
        EditInput::Ended if key == EditKey::Escape => presentation.chat.target = ChatTarget::None,
        EditInput::Sent(text) => {
            let target = state.match_state.match_presentation.chat.target;
            let whole_line = state.match_state.match_presentation.chat.overflow.is_none();
            // The line goes to its recipients like any other, so a `/pause`
            // or `/resume` line tells them who asked before it asks.
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            send(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
                &mut sounds,
                &state.settings,
                target,
                &text,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
            if let Some(want) = pause_command(&text).filter(|_| whole_line) {
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                crate::app::input::pause_menu::chat_command(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.strings,
                    &mut sounds,
                    &state.settings,
                    want,
                );
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.shell_route,
                            &state.frontend.screen,
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    sounds,
                );
            }
            // 0x0055F1BD: result 3 clears the target.
            state.match_state.match_presentation.chat.target = ChatTarget::None;
        }
        EditInput::Overflowed(chunk) => {
            state.match_state.match_presentation.chat.overflow = Some(LineKind::Message);
            let target = state.match_state.match_presentation.chat.target;
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            send(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.strings,
                &mut sounds,
                &state.settings,
                target,
                &chunk,
            );
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.shell_route,
                        &state.frontend.screen,
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                sounds,
            );
        }
        _ => {}
    }
}

/// Skirmish chat follows the active local match, including its ordinary input locks.
fn skirmish_input_available(match_state: &MatchState) -> bool {
    match_state.session_mode() == SessionMode::Skirmish
        && !match_state.match_diagnostics.is_replay_playback()
        && !match_state.frame_stopped
        && !match_state.paused()
        && !crate::app::input::campaign_input::is_locked(match_state)
        && !crate::app::App::house_outcome_wait_pending(&match_state.sim_runtime)
}

fn spawn_cancel_allowed(
    mode: SessionMode,
    replay_playback: bool,
    frame_stopped: bool,
    paused: bool,
    campaign_locked: bool,
    outcome_wait_pending: bool,
) -> bool {
    matches!(mode, SessionMode::Skirmish | SessionMode::Campaign)
        && !replay_playback
        && !frame_stopped
        && !paused
        && !campaign_locked
        && !outcome_wait_pending
}

/// Armed map-spawn cancellation via `Escape` applies in both offline Skirmish
/// and offline Campaign (where the Cheat Panel can arm map spawns).
fn spawn_cancel_input_available(match_state: &MatchState) -> bool {
    spawn_cancel_allowed(
        match_state.session_mode(),
        match_state.match_diagnostics.is_replay_playback(),
        match_state.frame_stopped,
        match_state.paused(),
        crate::app::input::campaign_input::is_locked(match_state),
        crate::app::App::house_outcome_wait_pending(&match_state.sim_runtime),
    )
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct SpawnOrder {
    type_id: String,
    count: u16,
    target_house: Option<String>,
    target_label: Option<String>,
}

impl SpawnOrder {
    pub(crate) fn new(type_id: String, count: u16) -> Self {
        Self {
            type_id,
            count,
            target_house: None,
            target_label: None,
        }
    }

    pub(crate) fn new_for_house(
        type_id: String,
        count: u16,
        target_house: Option<String>,
        target_label: Option<String>,
    ) -> Self {
        Self {
            type_id,
            count,
            target_house,
            target_label,
        }
    }

    pub(crate) fn type_id(&self) -> &str {
        &self.type_id
    }

    pub(crate) fn count(&self) -> u16 {
        self.count
    }

    pub(crate) fn target_house(&self) -> Option<&str> {
        self.target_house.as_deref()
    }

    pub(crate) fn target_label(&self) -> Option<&str> {
        self.target_label.as_deref()
    }
}

#[derive(Debug, PartialEq, Eq)]
enum SkirmishCommand {
    Help,
    TogglePanel,
    Apply(SkirmishCheat),
    Place(SpawnOrder),
}

fn parse_skirmish_command(line: &str) -> Result<SkirmishCommand, &'static str> {
    const USAGE: &str = "VERA:CheatUsage";
    let mut words = line.split_ascii_whitespace();
    let name = words
        .next()
        .and_then(|word| word.strip_prefix('/'))
        .ok_or(USAGE)?;
    let command = if name.eq_ignore_ascii_case("help") {
        SkirmishCommand::Help
    } else if name.eq_ignore_ascii_case("cheats") || name.eq_ignore_ascii_case("cheat") {
        SkirmishCommand::TogglePanel
    } else if name.eq_ignore_ascii_case("spysat") {
        SkirmishCommand::Apply(SkirmishCheat::SpySat)
    } else if name.eq_ignore_ascii_case("money") {
        SkirmishCommand::Apply(SkirmishCheat::Money(
            words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?,
        ))
    } else if name.eq_ignore_ascii_case("spawn") || name.eq_ignore_ascii_case("rhino") {
        let type_id = if name.eq_ignore_ascii_case("rhino") {
            "HTNK"
        } else {
            words.next().ok_or(USAGE)?
        };
        let count = words.next().and_then(|n| n.parse().ok()).ok_or(USAGE)?;
        SkirmishCommand::Place(SpawnOrder::new(type_id.to_owned(), count))
    } else {
        return Err(USAGE);
    };
    if words.next().is_some() {
        return Err(USAGE);
    }
    Ok(command)
}

fn ready_skirmish_cheats(state: &mut AppState) -> Result<(), &'static str> {
    if !skirmish_input_available(&state.match_state) {
        return Err("VERA:CheatUnavailable");
    }
    if !state.settings.skirmish_cheats() {
        return Err("VERA:CheatDisabled");
    }
    crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
    skirmish_input_available(&state.match_state)
        .then_some(())
        .ok_or("VERA:CheatUnavailable")
}

fn skirmish_command(state: &mut AppState, line: &str) -> Result<String, &'static str> {
    ready_skirmish_cheats(state)?;
    match parse_skirmish_command(line)? {
        SkirmishCommand::Help => Ok(crate::i18n::tr("VERA:CheatHelp")),
        SkirmishCommand::TogglePanel => {
            if !state.match_state.cheat_panel().admitted() {
                return Err("VERA:CheatUnavailable");
            }
            if state.match_state.cheat_panel_mut().toggle_open() {
                Ok("Cheat Panel opened.".to_owned())
            } else {
                Ok("Cheat Panel closed.".to_owned())
            }
        }
        SkirmishCommand::Apply(command) => {
            apply_skirmish_cheat(&mut state.match_state, &state.process_assets, command)
        }
        SkirmishCommand::Place(order) => {
            let rt = state
                .match_state
                .sim_runtime
                .home_runtime()
                .ok_or("VERA:CheatUnavailable")?;
            let unit = crate::sim::skirmish_cheats::skirmish_spawn_type(
                &rt.resources.rules,
                &order.type_id,
                order.count,
            )?;
            let prompt = crate::i18n::tr_fill(
                "VERA:CheatChooseSpawnCell",
                &[("count", &order.count), ("unit", &unit.id)],
            );
            // A button held while typing cannot confirm the new order.
            state.match_state.input.cancel_tactical_drag();
            crate::app::input::chrome_input::cancel(&mut state.match_state.match_presentation);
            state.match_state.input.skirmish_spawn = Some(order);
            Ok(prompt)
        }
    }
}

fn cancel_skirmish_spawn(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
) -> bool {
    if match_state.input.skirmish_spawn.take().is_none() {
        return false;
    }
    match_state.input.tactical_mouse.release();
    let cancelled = crate::i18n::tr("VERA:CheatSpawnCancelled");
    match_state.cheat_panel_mut().set_status(cancelled.clone());
    super::messages::post_selection_navigation_text(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        settings,
        &cancelled,
    );
    true
}

/// Consume the whole placement gesture before gadgets, selection and unit orders.
/// A right drag still pans the view, and a right click cancels.
pub(crate) fn skirmish_spawn_mouse(
    state: &mut AppState,
    button: MouseButton,
    pressed: bool,
) -> bool {
    if state.match_state.input.skirmish_spawn.is_none() {
        return false;
    }
    let mouse = &mut state.match_state.input.tactical_mouse;
    match (button, pressed) {
        (MouseButton::Left, _) if mouse.right_held() => {}
        (MouseButton::Left, true) => {
            if super::camera::spawn_pointer_world_point(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &state.match_state,
                &state.settings,
            )
            .is_some()
            {
                state.match_state.input.tactical_mouse.begin_left_press();
            } else {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.shell_route,
                    &state.frontend.screen,
                );
                super::messages::post_selection_navigation_text(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &mut state.match_state,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                    &crate::i18n::tr("VERA:CheatPointAtMap"),
                );
            }
        }
        (MouseButton::Left, false) if mouse.end_left_press() => {
            let result = place_skirmish_spawn(state);
            if !matches!(result, Err("VERA:CheatPointAtMap")) {
                state.match_state.input.skirmish_spawn = None;
            }
            let feedback = result.unwrap_or_else(crate::i18n::tr);
            state.match_state.cheat_panel_mut().set_status(feedback.clone());
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            super::messages::post_selection_navigation_text(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.settings,
                &feedback,
            );
        }
        (MouseButton::Right, true) => {
            let cursor = state.match_state.input.cursor_position();
            state
                .match_state
                .input
                .tactical_mouse
                .begin_right_drag(cursor);
        }
        (MouseButton::Right, false) if mouse.end_right_press() == Some(true) => {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.shell_route,
                &state.frontend.screen,
            );
            cancel_skirmish_spawn(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
        }
        (MouseButton::Left | MouseButton::Right, false) => {}
        _ => return false,
    }
    true
}

fn offline_trainer_spawn_available(
    match_state: &MatchState,
    settings: &RetailOptionsProfile,
) -> bool {
    matches!(
        match_state.session_mode(),
        SessionMode::Campaign | SessionMode::Skirmish
    ) && settings.skirmish_cheats()
        && !match_state.match_diagnostics.is_replay_playback()
        && match_state.live_network.is_none()
        && !match_state.frame_stopped
        && !match_state.paused()
        && !crate::app::input::campaign_input::is_locked(match_state)
        && !crate::app::App::house_outcome_wait_pending(&match_state.sim_runtime)
        && match_state.scenario_exit.is_none()
        && match_state.scenario_outcome.is_none()
}

fn place_skirmish_spawn(state: &mut AppState) -> Result<String, &'static str> {
    use crate::app::match_runtime::sim_tick;
    // Preserve the point in the displayed camera before joining an outstanding tick.
    let (x, y) = super::camera::spawn_pointer_world_point(
        &state.platform,
        &state.renderer,
        &state.frontend.screen,
        &state.match_state,
        &state.settings,
    )
    .ok_or("VERA:CheatPointAtMap")?;
    // Offline Campaign spawns and spawns targeted at another house route
    // through the offline trainer, while self-targeted offline Skirmish spawns
    // preserve the replay-recorded SkirmishCheat path.
    let is_campaign = state.match_state.session_mode() == SessionMode::Campaign;
    let has_target_house = state
        .match_state
        .input
        .skirmish_spawn
        .as_ref()
        .is_some_and(|order| order.target_house().is_some());
    let use_trainer = is_campaign || has_target_house;
    if use_trainer {
        if !offline_trainer_spawn_available(&state.match_state, &state.settings) {
            return Err("VERA:CheatUnavailable");
        }
        crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
        if !offline_trainer_spawn_available(&state.match_state, &state.settings) {
            return Err("VERA:CheatUnavailable");
        }
    } else {
        ready_skirmish_cheats(state)?;
    }
    let sim = &state
        .match_state
        .sim_runtime
        .home_runtime()
        .ok_or("VERA:CheatUnavailable")?
        .simulation;
    let terrain = sim_tick::tactical_cells(sim).ok_or("VERA:CheatPointAtMap")?;
    let cell = sim_tick::world_point_to_cell(x, y, Some(terrain));
    let order = state
        .match_state
        .input
        .skirmish_spawn
        .as_ref()
        .ok_or("VERA:CheatUnavailable")?;
    if use_trainer {
        let type_id = order.type_id.clone();
        let count = order.count;
        let target_house = order.target_house.clone();
        let target_label = order.target_label.clone();
        // Pre-validate read-only so rejected placements (e.g. map border,
        // defeated recipient) never terminate replay recording or take a write lock.
        let Some(home) = state.match_state.sim_runtime.home_runtime() else {
            return Err("VERA:CheatUnavailable");
        };
        home.simulation.can_trainer_spawn_units(
            &type_id,
            count,
            Some(cell),
            target_house.as_deref(),
            &home.resources.rules,
        )?;
        if !home.simulation.trainer_modified() {
            sim_tick::close_home_replay_segment_for_new_timeline(
                &state.match_state.sim_runtime,
                &mut state.match_state.match_diagnostics,
                state.match_state.frame_stopped,
            );
        }
        let Some(rt) = state
            .match_state
            .sim_runtime
            .write_sim(crate::app::match_runtime::sim_host::SimWrite::Debug)
        else {
            return Err("VERA:CheatUnavailable");
        };
        let effect = rt.simulation.trainer_spawn_units(
            &type_id,
            count,
            Some(cell),
            target_house.as_deref(),
            &rt.resources.rules,
        )?;
        return Ok(match effect {
            crate::sim::skirmish_cheats::CheatEffect::Spawned {
                placed,
                requested,
                type_id,
            } => {
                if let Some(label) = target_label {
                    format!("Spawned {placed}/{requested} {type_id} for {label}")
                } else {
                    crate::i18n::tr_fill(
                        "VERA:CheatSpawn",
                        &[
                            ("placed", &placed),
                            ("count", &requested),
                            ("unit", &type_id),
                        ],
                    )
                }
            }
            _ => String::new(),
        });
    }
    // The replay owns the confirmed order. Keep the cursor armed if the map
    // rejects the cell, so the player can click again without retyping.
    let command = SkirmishCheat::SpawnAt {
        type_id: order.type_id.clone(),
        count: order.count,
        cell,
    };
    apply_skirmish_cheat(&mut state.match_state, &state.process_assets, command)
}

fn apply_skirmish_cheat(
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    command: SkirmishCheat,
) -> Result<String, &'static str> {
    use crate::app::match_runtime::{sim_host::SimWrite, sim_tick};
    use crate::i18n::{tr, tr_fill};
    use crate::sim::skirmish_cheats::CheatEffect;
    sim_tick::prepare_replay_recording(
        &match_state.sim_runtime,
        &match_state.session,
        &match_state.startup,
        &mut match_state.match_diagnostics,
        match_state.loaded_map_source.as_ref(),
        match_state.loaded_map_hash,
        match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.dispatches_every_frame()),
        process_assets,
    );
    let Some(rt) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return Err("VERA:CheatUnavailable");
    };
    let result = match match_state.match_diagnostics.replay_log_mut() {
        Some(log) => log.apply_skirmish_cheat(&mut rt.simulation, &rt.resources.rules, command),
        None => rt
            .simulation
            .apply_skirmish_cheat(&command, &rt.resources.rules),
    };
    Ok(match result? {
        CheatEffect::Money(amount) => tr_fill("VERA:CheatMoney", &[("amount", &amount)]),
        CheatEffect::SpySat => tr("VERA:CheatSpySat"),
        CheatEffect::Spawned {
            placed,
            requested,
            type_id,
        } => tr_fill(
            "VERA:CheatSpawn",
            &[
                ("placed", &placed),
                ("count", &requested),
                ("unit", &type_id),
            ],
        ),
    })
}

/// VERA: a typed line that is only `/pause` or `/resume`, ASCII
/// case-insensitively, also asks for the shared pause (true) or its end,
/// after it is sent as chat like any other line.
fn pause_command(line: &str) -> Option<bool> {
    let word = line.trim_matches(' ');
    if word.eq_ignore_ascii_case("/pause") {
        Some(true)
    } else if word.eq_ignore_ascii_case("/resume") {
        Some(false)
    } else {
        None
    }
}

/// VERA: a line this game sends to everyone by itself, sent and echoed like
/// a typed one: the caught-up line (`network_match::post_caught_up`).
pub(crate) fn send_to_all(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    text: &str,
) {
    send(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        ChatTarget::All,
        text,
    );
}

/// The send block `0x0055EDBF..0x0055F110` for results 3 and 4.
fn send(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    target: ChatTarget,
    text: &str,
) {
    if !match_state.session_mode().is_network() {
        return;
    }
    let Some(local) = local_house(&match_state.sim_runtime) else {
        return;
    };
    let Some((recipients, refused)) = route(match_state, local, target) else {
        return;
    };
    if refused {
        crate::app::input::messages::post_observer_refusal(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            strings,
            sounds,
            settings,
        );
        match_state.match_presentation.chat.target = ChatTarget::None;
    } else if !recipients.is_empty() {
        match_state
            .session
            .request_chat(recipients, text.to_owned());
    }
    // 0x0055F0A8..0x0055F104: the local echo under the node name, sent or not.
    let session = &match_state.session;
    let name = crate::app::match_runtime::network_match::local_source(session)
        .map(|source| crate::app::match_runtime::network_match::participant_name(session, source))
        .unwrap_or_default();
    let rgb = crate::app::input::messages::player_line_rgb(
        match_state,
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        local,
    );
    crate::app::input::messages::post_chat_line(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        &name,
        text,
        rgb,
    );
}

/// The observer gate `0x0055EE60..0x0055EF32` and the recipients
/// `0x0055EF38..0x0055F04E`. Returns the participants that get the packet
/// and whether the gate refused the line: once the local player is out
/// (Session+0x300), a Listeners or Allies line with any Multiplay House
/// outside it is not sent. Each Multiplay House inside the target gets the
/// packet on the connection whose name equals its UI name; VERA's
/// participant-to-House map stands in for that match. AI Houses and the
/// local House have no connection.
fn route(
    match_state: &MatchState,
    local: InternedId,
    target: ChatTarget,
) -> Option<(Vec<usize>, bool)> {
    let runtime = match_state.sim_runtime.runtime()?;
    let sim = &runtime.simulation;
    let rules = &runtime.resources.rules;
    let session = &match_state.session;
    let connected = session.network_connected_source_indices();
    let local_source = crate::app::match_runtime::network_match::local_source(session);
    let houses: Vec<ChatHouse> = sim
        .houses()
        .order()
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, house)| {
            sim.houses()
                .get(house)
                .and_then(|state| state.country())
                .is_some_and(|country| rules.country_multiplay(sim.interner().resolve(country)))
        })
        .map(|(index, house)| ChatHouse {
            index,
            allied: crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(sim.house_alliances()),
                sim.interner(),
                local,
                house,
            ),
            peers: session
                .network_owner_sources(sim.interner().resolve(house))
                .into_iter()
                .filter(|source| connected.contains(source) && Some(*source) != local_source)
                .collect(),
        })
        .collect();
    Some(route_houses(
        target,
        sim.local_player_defeated(),
        &match_state.match_presentation.chat,
        &houses,
    ))
}

/// The taunt recipients (`0x0053645A..0x0053652B`): the connected peers of
/// the Multiplay Houses whose chat-mask byte is set. The taunt command has
/// already refused a local player who is out, so the observer gate never
/// refuses here.
pub(crate) fn listener_peers(match_state: &MatchState, local: InternedId) -> Vec<usize> {
    route(match_state, local, ChatTarget::Listeners)
        .map_or_else(Vec::new, |(recipients, _)| recipients)
}

/// One Multiplay House as the send block sees it.
#[derive(Debug, Clone)]
struct ChatHouse {
    /// House array index, the chat mask's index.
    index: usize,
    /// IsAlliedWith(local House, this House).
    allied: bool,
    /// The connected peers whose connections carry this House's name: one,
    /// or each other player sharing it (VERA shared control), so a line to
    /// the local House reaches its teammates.
    peers: Vec<usize>,
}

fn route_houses(
    target: ChatTarget,
    local_inactive: bool,
    chat: &ChatState,
    houses: &[ChatHouse],
) -> (Vec<usize>, bool) {
    let inside = |house: &ChatHouse| match target {
        ChatTarget::None | ChatTarget::Skirmish => false,
        ChatTarget::Listeners => chat.listens(house.index),
        ChatTarget::Allies => house.allied,
        ChatTarget::All => true,
    };
    if local_inactive
        && matches!(target, ChatTarget::Listeners | ChatTarget::Allies)
        && houses.iter().any(|house| !inside(house))
    {
        return (Vec::new(), true);
    }
    let recipients = houses
        .iter()
        .filter(|house| inside(house))
        .flat_map(|house| house.peers.iter().copied())
        .collect();
    (recipients, false)
}

/// Receive `0x0048D8DD..0x0048D9B8`: the line under the sender's name in its
/// colour, then one more IncomingMessage (`0x0048D995`) on top of
/// Add_Message's own. No mask, alliance or defeat filter applies. Native
/// takes both from the packet; VERA's caller takes an admitted sender's from
/// the roster ([`chat_sender`](crate::app::match_runtime::network_match::chat_sender)).
/// RESIDUAL: the `-MESSAGES` game-name hash filter (`[0xA8D60D]`, off by
/// default) is not ported; the switch is accepted and ignored.
pub(crate) fn receive_packet(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &Strings,
    sounds: &mut UiSounds,
    settings: &RetailOptionsProfile,
    name: &str,
    color: i32,
    text: &str,
) {
    let rgb = crate::app::input::messages::packet_player_line_rgb(
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        color,
    );
    crate::app::input::messages::post_chat_line(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        rules_source,
        shell_rules,
        strings,
        sounds,
        settings,
        name,
        text,
        rgb,
    );
    sounds.push(UiSound::IncomingMessage);
    let units: Vec<u16> = text.encode_utf16().collect();
    crate::app::shell_wol::translation::received(
        frontend.wol.as_mut(),
        settings,
        &units,
        false,
        crate::app::shell_wol::translation::TranslatedLine::Match {
            name: name.to_owned(),
            color,
        },
    );
}

fn local_house(sim_runtime: &SimHost) -> Option<InternedId> {
    sim_runtime.runtime()?.simulation.session().current_house()
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;

    #[test]
    fn three_keys_open_the_edit_and_ctrl_blocks_them() {
        let named = |key| Key::Named(key);
        assert_eq!(
            start_target(&named(NamedKey::Enter), false, false),
            Some(ChatTarget::Listeners)
        );
        assert_eq!(
            start_target(&named(NamedKey::Backspace), false, false),
            Some(ChatTarget::Allies)
        );
        assert_eq!(
            start_target(&named(NamedKey::Home), false, false),
            Some(ChatTarget::Allies)
        );
        assert_eq!(
            start_target(&named(NamedKey::End), false, false),
            Some(ChatTarget::All)
        );
        assert_eq!(
            start_target(&Key::Character("\\".into()), false, false),
            Some(ChatTarget::All)
        );
        assert_eq!(
            start_target(&Key::Character("a".into()), false, false),
            None
        );
        assert_eq!(start_target(&named(NamedKey::Enter), true, false), None);
        assert_eq!(
            start_target(&named(NamedKey::End), true, false),
            Some(ChatTarget::All),
            "Home and End ignore Ctrl"
        );
        assert_eq!(
            start_target(&Key::Character("\\".into()), true, true),
            Some(ChatTarget::All),
            "AltGr"
        );
    }

    #[test]
    fn skirmish_chat_opens_on_plain_enter_and_backspace_and_accepts_chat_or_commands() {
        for key in [NamedKey::Enter, NamedKey::Backspace] {
            assert!(opens_skirmish_chat(
                &Key::Named(key),
                ModifiersState::empty()
            ));
            assert!(!opens_skirmish_chat(
                &Key::Named(key),
                ModifiersState::CONTROL
            ));
        }
        let mut chat = ChatState::default();
        let mut list = crate::ui::messages::MessageList::scenario();
        list.set_width(640);
        for (text, expected) in [
            ("hello", SkirmishPost::Message("hello ".into())),
            ("/help", SkirmishPost::Command("/help ".into())),
        ] {
            chat.target = ChatTarget::Skirmish;
            assert!(list.add_edit("Player: ", [1.0; 3], true));
            for unit in text.encode_utf16() {
                assert_eq!(
                    chat.skirmish_post(list.input(EditKey::Unit(unit), &|s| s.len() as i32)),
                    None
                );
            }
            assert_eq!(
                chat.skirmish_post(list.input(EditKey::Enter, &|s| s.len() as i32)),
                Some(expected)
            );
            assert_eq!(chat.target, ChatTarget::None);
        }
    }

    #[test]
    fn wrapped_skirmish_chat_cannot_turn_into_a_cheat() {
        let mut chat = ChatState::default();
        let message = "Here is the command ";
        assert_eq!(
            chat.skirmish_post(EditInput::Overflowed(message.into())),
            Some(SkirmishPost::Message(message.into()))
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Sent("/money 10000".into())),
            Some(SkirmishPost::Message("/money 10000".into()))
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Overflowed("/spawn ".into())),
            None
        );
        assert_eq!(
            chat.skirmish_post(EditInput::Sent("/money 10000".into())),
            Some(SkirmishPost::CommandTooLong)
        );
    }

    #[test]
    fn only_a_whole_pause_or_resume_line_is_a_command() {
        assert_eq!(pause_command("/pause"), Some(true));
        assert_eq!(pause_command(" /Resume "), Some(false));
        assert_eq!(pause_command("/pause please"), None);
        assert_eq!(pause_command("pause"), None);
    }

    fn houses() -> [ChatHouse; 3] {
        [
            // The local House, an allied peer and an enemy peer.
            ChatHouse {
                index: 0,
                allied: true,
                peers: Vec::new(),
            },
            ChatHouse {
                index: 1,
                allied: true,
                peers: vec![1],
            },
            ChatHouse {
                index: 2,
                allied: false,
                peers: vec![2],
            },
        ]
    }

    #[test]
    fn each_target_picks_its_houses_connections() {
        let mut chat = ChatState::default();
        let houses = houses();
        let route = |target, chat: &ChatState| route_houses(target, false, chat, &houses);
        assert_eq!(route(ChatTarget::Listeners, &chat), (vec![1, 2], false));
        assert_eq!(route(ChatTarget::Allies, &chat), (vec![1], false));
        assert_eq!(route(ChatTarget::All, &chat), (vec![1, 2], false));
        assert_eq!(route(ChatTarget::None, &chat), (vec![], false));
        chat.set_listens(2, false);
        assert_eq!(route(ChatTarget::Listeners, &chat), (vec![1], false));
    }

    #[test]
    fn an_inactive_player_may_only_reach_everyone() {
        let mut chat = ChatState::default();
        let houses = houses();
        assert_eq!(
            route_houses(ChatTarget::Listeners, true, &chat, &houses),
            (vec![1, 2], false),
            "every House listens"
        );
        assert_eq!(
            route_houses(ChatTarget::Allies, true, &chat, &houses),
            (vec![], true),
            "an enemy is outside"
        );
        chat.set_listens(1, false);
        assert_eq!(
            route_houses(ChatTarget::Listeners, true, &chat, &houses),
            (vec![], true)
        );
        assert_eq!(
            route_houses(ChatTarget::All, true, &chat, &houses),
            (vec![1, 2], false)
        );
    }

    #[test]
    fn later_house_chat_and_beacons_survive_defeat_and_reset() {
        let mut chat = ChatState::default();
        let houses = [
            ChatHouse {
                index: 8,
                allied: false,
                peers: vec![7],
            },
            ChatHouse {
                index: 31,
                allied: true,
                peers: vec![29],
            },
        ];
        assert_eq!(
            route_houses(ChatTarget::Listeners, false, &chat, &houses),
            (vec![7, 29], false)
        );
        chat.set_listens(31, false);
        assert_eq!(
            route_houses(ChatTarget::Listeners, false, &chat, &houses),
            (vec![7], false)
        );
        chat.local_player_defeated();
        assert_eq!(
            route_houses(ChatTarget::Listeners, true, &chat, &houses),
            (vec![7, 29], false)
        );
        let mut beacons = crate::app::match_runtime::beacons::BeaconManager::default();
        assert_eq!(beacons.store(31, [10, 20, 0], None), Some(0));
        assert_eq!(
            beacons.iter().next().map(|(house, slot, _)| (house, slot)),
            Some((31, 0))
        );
        beacons = Default::default();
        assert_eq!(beacons.iter().count(), 0);
        assert!(beacons.can_place(31));
    }

    #[test]
    fn the_mask_starts_set_and_defeat_sets_it_again() {
        let mut chat = ChatState::default();
        assert!((0..8).all(|index| chat.listens(index)));
        chat.set_listens(2, false);
        assert!(!chat.listens(2));
        assert!(chat.listens(31), "VERA includes every House registry index");
        chat.local_player_defeated();
        assert!(chat.listens(2));
    }

    #[test]
    fn escape_spawn_cancel_is_admitted_in_offline_campaign_and_skirmish_only() {
        assert!(spawn_cancel_allowed(
            SessionMode::Skirmish,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(spawn_cancel_allowed(
            SessionMode::Campaign,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Lan,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Wol,
            false,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Campaign,
            true,
            false,
            false,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Campaign,
            false,
            false,
            true,
            false,
            false
        ));
        assert!(!spawn_cancel_allowed(
            SessionMode::Campaign,
            false,
            false,
            false,
            true,
            false
        ));
    }
}
