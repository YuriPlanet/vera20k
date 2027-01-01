//! Chat/system message surface driver (study §3.1): anchors the
//! `ui::messages::MessageList` to the tactical viewport,
//! posts system messages (insert sound = [AudioVisual] IncomingMessage),
//! expires rows on Main_Tick against the advancing process wall clock,
//! and builds the text instances drawn between sidebar text and tooltip.
//!
//! ## Dependency rules
//! - `Layer::Messages`: may depend on `Leaf`, `Match`, `Services`, `Render`,
//!   `Ui`, `Audio`, `I18n` and simulation/rules crates; never `Input`,
//!   `Presentation`, `Menus`, `Pages`, `Navigation`, or `Entry`.

use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::ui::game_screen::GameScreen;

/// Shared read-only environment for constructing a [`MessageCtx`] once the
/// caller finishes borrowing `&mut SimHost` (`Layer::Messages`).
#[derive(Clone, Copy)]
pub struct MessageEnv<'a> {
    pub bit_font: &'a crate::render::bit_font::BitFont,
    pub rules_source: crate::app::shell_rules::RulesSource,
    pub shell_rules: &'a crate::app::shell_rules::ShellRules,
    pub house_colors: &'a crate::map::houses::HouseColorMap,
    pub now_ms: u64,
    pub replay_playback: bool,
    pub lane: crate::app::presentation::sidebar_surface::MessageLaneView,
    pub detailed_eva_text: bool,
    pub campaign_faction_colors: bool,
    /// VERA's experimental chat box: None while it is off, else what the
    /// top-left area keeps.
    pub chat_box: Option<crate::ui::main_menu_dialogs::options::ChatBoxTopLeft>,
    /// The player's top-left choice, for a match whose lobby turns the box on.
    pub chat_box_top_left: crate::ui::main_menu_dialogs::options::ChatBoxTopLeft,
}

/// The chat box setting as the message owners read it.
pub fn chat_box_mode(
    settings: &RetailOptionsProfile,
) -> Option<crate::ui::main_menu_dialogs::options::ChatBoxTopLeft> {
    settings
        .effective_chat_box()
        .then(|| settings.chat_box_top_left())
}

/// The chat box as a match uses it: the player's own setting, or else on
/// when the online lobby offers `chat_box` (docs/en/lobby-protocol.md) and
/// this is one of its matches.
pub fn match_chat_box_mode(
    own: Option<crate::ui::main_menu_dialogs::options::ChatBoxTopLeft>,
    top_left: crate::ui::main_menu_dialogs::options::ChatBoxTopLeft,
    lobby: bool,
) -> Option<crate::ui::main_menu_dialogs::options::ChatBoxTopLeft> {
    own.or(lobby.then_some(top_left))
}

impl<'a> MessageEnv<'a> {
    pub fn from_parts(
        platform: &PlatformState,
        renderer: &'a RendererState,
        diag: &DiagnosticsState,
        screen: &GameScreen,
        scroll_text: bool,
        sidebar_layout_spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
        match_diagnostics: &crate::app::match_diagnostics::MatchDiagnosticsState,
        sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
        house_colors: &'a crate::map::houses::HouseColorMap,
        rules_source: crate::app::shell_rules::RulesSource,
        shell_rules: &'a crate::app::shell_rules::ShellRules,
        settings: &RetailOptionsProfile,
    ) -> Self {
        Self {
            bit_font: &renderer.bit_font,
            rules_source,
            shell_rules,
            house_colors,
            now_ms: match_diagnostics.presentation_now_ms(diag, sim_runtime),
            replay_playback: match_diagnostics.is_replay_playback(),
            lane: crate::app::presentation::sidebar_surface::message_lane_view(
                platform,
                renderer,
                screen,
                sidebar_layout_spec,
                settings,
                scroll_text,
            ),
            detailed_eva_text: detailed_eva_text_from_settings(settings),
            campaign_faction_colors: settings.campaign_faction_colors(),
            chat_box: chat_box_mode(settings),
            chat_box_top_left: settings.chat_box_top_left(),
        }
    }

    pub fn active_rules<'b>(
        &self,
        sim_runtime: &'b crate::app::match_runtime::sim_host::SimHost,
    ) -> Option<&'b crate::rules::ruleset::RuleSet>
    where
        'a: 'b,
    {
        crate::app::shell_rules::active_rules(
            self.rules_source,
            self.shell_rules,
            sim_runtime.rules(),
        )
    }

    pub fn ctx<'b>(
        self,
        sim_runtime: &'b crate::app::match_runtime::sim_host::SimHost,
        messages: &'b mut MatchMessagesState,
    ) -> MessageCtx<'b>
    where
        'a: 'b,
    {
        messages.chat_box_mode =
            match_chat_box_mode(self.chat_box, self.chat_box_top_left, messages.lobby_chat_box);
        MessageCtx {
            messages,
            bit_font: self.bit_font,
            sim_runtime,
            rules: self.active_rules(sim_runtime),
            house_colors: self.house_colors,
            now_ms: self.now_ms,
            replay_playback: self.replay_playback,
            lane: self.lane,
            detailed_eva_text: self.detailed_eva_text,
            campaign_faction_colors: self.campaign_faction_colors,
        }
    }
}

fn detailed_eva_text_from_settings(settings: &RetailOptionsProfile) -> bool {
    settings.effective_detailed_eva_text()
}

/// Borrowed context for posting and updating in-match messages (`Layer::Messages`).
pub struct MessageCtx<'a> {
    pub messages: &'a mut MatchMessagesState,
    pub bit_font: &'a crate::render::bit_font::BitFont,
    pub sim_runtime: &'a crate::app::match_runtime::sim_host::SimHost,
    pub rules: Option<&'a crate::rules::ruleset::RuleSet>,
    pub house_colors: &'a crate::map::houses::HouseColorMap,
    pub now_ms: u64,
    pub replay_playback: bool,
    pub lane: crate::app::presentation::sidebar_surface::MessageLaneView,
    pub detailed_eva_text: bool,
    pub campaign_faction_colors: bool,
}

impl<'a> MessageCtx<'a> {
    pub fn from_parts(
        platform: &PlatformState,
        renderer: &'a RendererState,
        diag: &DiagnosticsState,
        screen: &GameScreen,
        scroll_text: bool,
        sidebar_layout_spec: &crate::ui::sidebar::SidebarChromeLayoutSpec,
        match_diagnostics: &crate::app::match_diagnostics::MatchDiagnosticsState,
        sim_runtime: &'a crate::app::match_runtime::sim_host::SimHost,
        house_colors: &'a crate::map::houses::HouseColorMap,
        rules: Option<&'a crate::rules::ruleset::RuleSet>,
        messages: &'a mut MatchMessagesState,
        settings: &RetailOptionsProfile,
    ) -> Self {
        messages.chat_box_mode = match_chat_box_mode(
            chat_box_mode(settings),
            settings.chat_box_top_left(),
            messages.lobby_chat_box,
        );
        Self {
            messages,
            bit_font: &renderer.bit_font,
            sim_runtime,
            rules,
            house_colors,
            now_ms: match_diagnostics.presentation_now_ms(diag, sim_runtime),
            replay_playback: match_diagnostics.is_replay_playback(),
            lane: crate::app::presentation::sidebar_surface::message_lane_view(
                platform,
                renderer,
                screen,
                sidebar_layout_spec,
                settings,
                scroll_text,
            ),
            detailed_eva_text: detailed_eva_text_from_settings(settings),
            campaign_faction_colors: settings.campaign_faction_colors(),
        }
    }

    pub fn sync_view(&mut self) {
        self.messages.list.set_typing(self.lane.typing);
        self.messages
            .list
            .set_view(self.lane.x, self.lane.y, self.lane.width);
    }
}

/// Closed owner for in-match messages, chat state, and Android touch-chat
/// timers (`Layer::Messages`).
pub struct MatchMessagesState {
    list: crate::ui::messages::MessageList,
    chat: crate::app::input::chat::ChatState,
    /// VERA's experimental chat box, fed while the option is on.
    chat_box: crate::ui::chat_box::ChatBox,
    chat_box_mode: Option<crate::ui::main_menu_dialogs::options::ChatBoxTopLeft>,
    /// This is a match of an online lobby that offers `chat_box`.
    lobby_chat_box: bool,
    #[cfg(target_os = "android")]
    chat_hint_due: Option<crate::util::time::Instant>,
    #[cfg(target_os = "android")]
    touch_opened_at: Option<crate::util::time::Instant>,
}

impl Default for MatchMessagesState {
    fn default() -> Self {
        Self {
            // The Constructor `0x005D39D0` (from Session's static constructor
            // `0x00697256`) leaves an empty list that nothing posts to before
            // Read_Scenario's Init.
            list: crate::ui::messages::MessageList::scenario(),
            chat: Default::default(),
            chat_box: Default::default(),
            chat_box_mode: None,
            lobby_chat_box: false,
            #[cfg(target_os = "android")]
            chat_hint_due: None,
            #[cfg(target_os = "android")]
            touch_opened_at: None,
        }
    }
}

impl MatchMessagesState {
    pub fn list(&self) -> &crate::ui::messages::MessageList {
        &self.list
    }

    pub(super) fn list_mut(&mut self) -> &mut crate::ui::messages::MessageList {
        &mut self.list
    }

    pub fn replace_list(&mut self, list: crate::ui::messages::MessageList) {
        self.list = list;
    }

    pub fn reset_for_restore(&mut self, width: i32) {
        self.list = crate::ui::messages::MessageList::scenario();
        self.list.set_width(width);
    }

    pub fn chat(&self) -> &crate::app::input::chat::ChatState {
        &self.chat
    }

    pub fn chat_mut(&mut self) -> &mut crate::app::input::chat::ChatState {
        &mut self.chat
    }

    pub fn reset_chat(&mut self) {
        self.chat = Default::default();
        self.chat_box = Default::default();
    }

    pub fn chat_box(&self) -> &crate::ui::chat_box::ChatBox {
        &self.chat_box
    }

    pub fn chat_box_mut(&mut self) -> &mut crate::ui::chat_box::ChatBox {
        &mut self.chat_box
    }

    /// None while the experimental chat box is off.
    pub fn chat_box_mode(&self) -> Option<crate::ui::main_menu_dialogs::options::ChatBoxTopLeft> {
        self.chat_box_mode
    }

    /// Whether this match's online lobby turns the chat box on.
    pub fn set_lobby_chat_box(&mut self, on: bool) {
        self.lobby_chat_box = on;
    }

    /// Whether the chat box is on: chat keys open it and it draws.
    pub fn chat_box_on(&self) -> bool {
        self.chat_box_mode.is_some()
    }

    /// The chat box on, as its option or a lobby turns it on.
    #[cfg(test)]
    pub(super) fn turn_chat_box_on(&mut self) {
        self.chat_box_mode = Some(Default::default());
    }

    /// The open edit line is the chat box's input.
    pub fn box_owns_edit(&self) -> bool {
        self.list.editing() && self.chat.target() == crate::app::input::chat::ChatTarget::Box
    }

    pub(super) fn list_and_chat_mut(
        &mut self,
    ) -> (
        &mut crate::ui::messages::MessageList,
        &mut crate::app::input::chat::ChatState,
    ) {
        (&mut self.list, &mut self.chat)
    }

    pub fn editing(&self) -> bool {
        self.list.editing()
    }

    pub fn revealing(&self) -> bool {
        self.list.revealing()
    }

    pub fn messages(&self) -> &[crate::ui::messages::Message] {
        self.list.messages()
    }

    pub fn x(&self) -> i32 {
        self.list.x()
    }

    #[cfg(target_os = "android")]
    pub fn touch_opened_recently(&self) -> bool {
        self.touch_opened_at
            .is_some_and(|at| at.elapsed() < crate::util::time::Duration::from_millis(400))
    }

    #[cfg(target_os = "android")]
    pub fn mark_touch_opened(&mut self) {
        self.touch_opened_at = Some(crate::util::time::Instant::now());
    }

    #[cfg(target_os = "android")]
    pub fn poll_chat_hint_due(&mut self, now: crate::util::time::Instant) -> bool {
        use crate::util::time::Duration;
        let Some(due) = self.chat_hint_due else {
            self.chat_hint_due = Some(now + Duration::from_secs(5));
            return false;
        };
        if now < due {
            return false;
        }
        // One attempt per match: `chat_hint::consume` writes the flag when the
        // line is posted, and a spent flag keeps later matches silent.
        self.chat_hint_due = Some(now + Duration::from_secs(3600));
        true
    }
}

/// Fallback while match color schemes are unavailable.
const MESSAGE_RGB_SYSTEM: [f32; 3] = [1.0, 1.0, 1.0];
/// `0xF0` native 16 ms timer buckets.
const TYPE_SELECT_MESSAGE_TIMEOUT_MS: u64 = 3_840;
/// The Supers' lines' `0x96` native 16 ms timer buckets.
const SUPER_WEAPON_MESSAGE_TIMEOUT_MS: u64 = 0x96 * 16;
/// PlaceBeacon's help lines' `0xE1` buckets (`0x00430D01`, `0x00430D38`).
const BEACON_HELP_TIMEOUT_MS: u64 = 0xE1 * 16;
/// Native falls back to runtime color-scheme 3. Rust stores the undoubled
/// `[Colors]` entry index, so that scheme is entry 1.
const TYPE_SELECT_FALLBACK_SCHEME_ENTRY: crate::rules::house_colors::HouseColorIndex =
    crate::rules::house_colors::HouseColorIndex(3 / 2);

/// Original TAction11 6DE0B0..6DE122 resolves its CSF label, selects the
/// scenario-side priority through69A310 and adds a non-silent4046 row.
/// MessageDelay's ftol result is in WallClock16ms buckets, not sim frames.
pub fn post_trigger_message(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    csf_key: &str,
) {
    let Some((rgb, timeout)) = trigger_message_style(ctx) else {
        return;
    };
    post_localized_message(
        ctx,
        strings,
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: csf_key,
            rgb,
            timeout_ms: timeout,
            silent: false,
        },
    );
}

/// A client module's `ShowMessage` (RFC 0001 appendix 5.4): the CSF entry
/// `text` names, or else `text` itself (the rule of the node `Label`,
/// appendix 7.10), as a trigger message row; `rgb` replaces the trigger
/// message's colour.
pub fn post_module_message(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    text: &str,
    rgb: Option<[f32; 3]>,
) {
    let Some((side_rgb, timeout)) = trigger_message_style(ctx) else {
        return;
    };
    let resolved = strings
        .table()
        .and_then(|csf| csf.get(text))
        .unwrap_or(text)
        .to_owned();
    post_resolved_message(
        ctx,
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: &resolved,
            rgb: rgb.unwrap_or(side_rgb),
            timeout_ms: timeout,
            silent: false,
        },
    );
}

/// TAction11's row style: the scenario side's colour and MessageDelay.
fn trigger_message_style(ctx: &MessageCtx<'_>) -> Option<([f32; 3], Option<u64>)> {
    let runtime = ctx.sim_runtime.runtime()?;
    // The selected campaign opening keeps its startup player/country. The
    // existing House owner supplies that side; a later scenario-side change
    // independent of the current House remains a separate retained-field gap.
    // Ares `TActionClass_Execute_MessageColor @ 0x1002FA80` reads the saved
    // Scenario.PlayerSideIndex instead. Its `[Side] MessageTextColor=` lives
    // in the SideExt only Rules read the Ares way hold.
    let rules = &runtime.resources.rules;
    let ares = rules.ares_form();
    let side = if ares {
        runtime.simulation.session().scenario_side()
    } else {
        runtime
            .simulation
            .session()
            .current_house()
            .and_then(|owner| runtime.simulation.houses().get(&owner))
            .map_or(0, |house| i32::from(house.side_index()))
    };
    let rgb = if ares {
        ares_message_text_rgb(rules, side).unwrap_or_else(|| {
            trigger_message_rgb(&rules.color_schemes, side, rules.skirmish_colors())
        })
    } else {
        trigger_message_rgb(&rules.color_schemes, side, rules.skirmish_colors())
    };
    let timeout = message_delay_timeout_ms(rules.general.message_delay_minutes);
    Some((
        ctx.sim_runtime
            .campaign_text_color(ctx.campaign_faction_colors)
            .unwrap_or(rgb),
        timeout,
    ))
}

fn message_delay_buckets(delay: crate::util::native_x87::NativeF64Bits) -> i32 {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53};
    X87Chop53::load_f64(delay)
        .map(|delay| {
            X87Chop53::mul(
                delay,
                X87Chop53::load_f64(NativeF64Bits::from_bits(0x408C_2000_0000_0000))
                    .expect("native900 constant is finite"),
            )
        })
        .map_or(0, X87Chop53::ftol_i32_low_masked)
}

/// Ares `[Side] MessageTextColor=`: the stored runtime ColorScheme index (two
/// schemes per `[Colors]` entry) resolves to that entry. `-1`/an
/// out-of-range entry leaves the stock side-priority path unchanged.
fn ares_message_text_rgb(rules: &crate::rules::ruleset::RuleSet, side: i32) -> Option<[f32; 3]> {
    let index = rules.side_message_text_color_index(side)?;
    if index < 0 {
        return None;
    }
    let entry = usize::try_from(index).ok()? / 2;
    crate::rules::color_scheme::scheme_hsv_by_entry(&rules.color_schemes, entry)
        .map(crate::rules::color_scheme::hsv_to_rgb)
        .map(|rgb| rgb.map(|channel| f32::from(channel) / 255.0))
}

fn trigger_message_rgb(
    schemes: &[crate::rules::color_scheme::ColorSchemeEntry],
    side: i32,
    skirmish_colors: crate::rules::skirmish_colors::SkirmishColorMode,
) -> [f32; 3] {
    let priority = match side {
        0 => 2,
        1 => 1,
        _ => 5,
    };
    let entry = skirmish_colors.entry_for_priority(priority);
    crate::rules::color_scheme::scheme_hsv_by_entry(schemes, entry)
        .map(crate::rules::color_scheme::hsv_to_rgb)
        .unwrap_or([255; 3])
        .map(|channel| f32::from(channel) / 255.0)
}

/// Post the localized, silent HUD result of one executed TypeSelect tap.
pub fn post_type_select_feedback(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    csf_key: &str,
) {
    post_silent_house_feedback(ctx, strings, csf_key, TYPE_SELECT_MESSAGE_TIMEOUT_MS);
}

/// PlanMgr's refusals (63A0D0/639FD0/639130/638120/637270) and help
/// (63A120/63A1B0) use the same silent730A90 HUD owner with duration1E0.
/// A refusal's separate ScoldSound belongs to the planning input owner.
pub fn post_planning_message(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    csf_key: &str,
) {
    post_silent_house_feedback(ctx, strings, csf_key, 0x1E0 * 16);
}

fn post_silent_house_feedback(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    csf_key: &str,
    timeout_ms: u64,
) {
    ctx.sync_view();
    let rgb = house_message_rgb(
        ctx.sim_runtime.local_player_owner(),
        ctx.house_colors,
        ctx.rules.map(|rules| rules.color_schemes.as_slice()),
    );
    let font = ctx.bit_font;
    let measure = |s: &str| font.text_width(s) as i32;
    let outcome = add_localized_message(
        &mut ctx.messages.list,
        strings.table(),
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: csf_key,
            rgb,
            timeout_ms: Some(timeout_ms),
            silent: true,
        },
        ctx.now_ms,
        &measure,
    );
    debug_assert!(
        !outcome.play_sound,
        "TypeSelect feedback is a silent message add"
    );
}

#[cfg(test)]
fn add_type_select_feedback(
    list: &mut crate::ui::messages::MessageList,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    csf_key: &str,
    rgb: [f32; 3],
    now_ms: u64,
    measure: &dyn Fn(&str) -> i32,
) -> crate::ui::messages::AddOutcome {
    add_localized_message(
        list,
        csf,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: csf_key,
            rgb,
            timeout_ms: Some(TYPE_SELECT_MESSAGE_TIMEOUT_MS),
            silent: true,
        },
        now_ms,
        measure,
    )
}

fn add_localized_message(
    list: &mut crate::ui::messages::MessageList,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    post: &crate::ui::messages::MessagePost<'_>,
    now_ms: u64,
    measure: &dyn Fn(&str) -> i32,
) -> crate::ui::messages::AddOutcome {
    let text = csf
        .map(|table| table.text(post.text))
        .unwrap_or(std::borrow::Cow::Borrowed(post.text));
    list.add_message(
        &crate::ui::messages::MessagePost {
            text: text.as_ref(),
            ..*post
        },
        now_ms,
        measure,
    )
}

/// HealthNav uses the same silent, house-colored 0xF0-bucket message add as
/// TypeSelect, after formatting MSG:UnitsWorth/NoUnitsSel/NavEmpty (733569).
pub fn post_selection_navigation_text(ctx: &mut MessageCtx<'_>, text: &str) {
    ctx.sync_view();
    let rgb = house_message_rgb(
        ctx.sim_runtime.local_player_owner(),
        ctx.house_colors,
        ctx.rules.map(|rules| rules.color_schemes.as_slice()),
    );
    let font = ctx.bit_font;
    ctx.messages.list.add_message(
        &crate::ui::messages::MessagePost {
            prefix: None,
            text,
            rgb,
            timeout_ms: Some(TYPE_SELECT_MESSAGE_TIMEOUT_MS),
            silent: true,
        },
        ctx.now_ms,
        &|s| font.text_width(s) as i32,
    );
}

/// Local message facts share one ordered projection with the Supers' lines.
pub use crate::app::match_runtime::hud_message::HudMessage;

fn hud_message_csf_key(message: HudMessage) -> Option<&'static str> {
    Some(match message {
        HudMessage::AresSuperWeaponRefused(_)
        | HudMessage::AresSuperWeaponMessage { .. }
        | HudMessage::PhobosSuperWeaponMessage { .. }
        | HudMessage::PhobosSuperWeaponLinkedAcquired { .. }
        | HudMessage::AresTechCaptureLabel(_) => return None,
        HudMessage::LowPower => "TXT_LOW_POWER", // original House4F8D4A
        HudMessage::SuperWeapon(key) | HudMessage::BeaconHelp(key) => key,
        HudMessage::PlayerDefeated(_) => "TXT_PLAYER_DEFEATED",
        HudMessage::PlayerChangedSpeed(_) => "TXT_PLAYER_CHANGED_SPEED",
        HudMessage::Alliance { formed: true, .. } => "TXT_HAS_ALLIED",
        HudMessage::Alliance { formed: false, .. } => "TXT_AT_WAR",
        HudMessage::EvaObjectLine { .. } | HudMessage::EvaTextLine { .. } => return None,
    })
}

fn hud_message_timeout_ms(
    message: HudMessage,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<u64> {
    match message {
        // House4F8D20..31 uses the same MessageDelay*900/ftol as
        // TAction11; these are 16 ms clock buckets, never speed normalized.
        HudMessage::LowPower
        | HudMessage::PlayerDefeated(_)
        | HudMessage::PlayerChangedSpeed(_)
        | HudMessage::Alliance { .. } => {
            message_delay_timeout_ms(rules.general.message_delay_minutes)
        }
        HudMessage::SuperWeapon(_) => Some(SUPER_WEAPON_MESSAGE_TIMEOUT_MS),
        HudMessage::AresSuperWeaponRefused(_)
        | HudMessage::AresSuperWeaponMessage { .. }
        | HudMessage::PhobosSuperWeaponMessage { .. }
        | HudMessage::PhobosSuperWeaponLinkedAcquired { .. }
        | HudMessage::AresTechCaptureLabel(_) => {
            ares_message_delay_timeout_ms(rules.general.message_delay_minutes)
        }
        HudMessage::BeaconHelp(_) => Some(BEACON_HELP_TIMEOUT_MS),
        // `post_hud_message` posts these through `post_eva_text`.
        HudMessage::EvaObjectLine { .. } | HudMessage::EvaTextLine { .. } => None,
    }
}

fn hud_message_post(
    message: HudMessage,
    rules: &crate::rules::ruleset::RuleSet,
    rgb: [f32; 3],
) -> Option<crate::ui::messages::MessagePost<'static>> {
    Some(crate::ui::messages::MessagePost {
        prefix: None,
        text: hud_message_csf_key(message)?,
        rgb,
        timeout_ms: hud_message_timeout_ms(message, rules),
        silent: false,
    })
}

fn message_delay_timeout_ms(delay: crate::util::native_x87::NativeF64Bits) -> Option<u64> {
    let buckets = message_delay_buckets(delay);
    message_timeout_ms_from_buckets(buckets)
}

fn message_timeout_ms_from_buckets(buckets: i32) -> Option<u64> {
    (buckets != -1).then(|| u64::try_from(buckets).unwrap_or(0) * 16)
}

/// Ares PrintMessage10033BD0 uses CRT100772B0's signed32 conversion,
/// unlike the stock callers' Math7C5F00 low dword. Reuse the numeric owner.
fn ares_message_delay_timeout_ms(delay: crate::util::native_x87::NativeF64Bits) -> Option<u64> {
    use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF64Bits};
    let scaled = X::mul(
        X::load_f64(delay),
        X::load_f64(NativeF64Bits::from_bits(0x408c_2000_0000_0000)),
    );
    message_timeout_ms_from_buckets(X::fistp_i32_masked(scaled))
}

/// Installed Ares PrintMessage10033BD0: retain the caller's label, choose
/// firer/configured/player colour (Gold only for a null house), MessageDelay
/// in900 wall-clock buckets, no prefix and silent0. The existing message list
/// owns CSF lookup, empty-text admission, repeated rows, expiry and insert audio.
fn ares_message_post<'a>(
    settings: &'a crate::rules::superweapon_type::AresSuperWeaponMessages,
    message: crate::rules::superweapon_type::AresSuperWeaponMessage,
    schemes: &[crate::rules::color_scheme::ColorSchemeEntry],
    colors: &crate::map::houses::HouseColorMap,
    firer: Option<&str>,
    player: Option<&str>,
    delay: crate::util::native_x87::NativeF64Bits,
) -> Option<crate::ui::messages::MessagePost<'a>> {
    let text = settings.label(message);
    if text.is_empty() {
        return None;
    }
    let house = if settings.firer_color() {
        firer
    } else {
        player
    };
    let rgb = if !settings.firer_color() && settings.color_scheme() >= 0 {
        country_message_rgb(settings.color_scheme(), schemes)
    } else if let Some(house) = house {
        house_message_rgb(Some(house), colors, Some(schemes))
    } else {
        // PrintMessage10033BD0 calls ColorScheme::Find("Gold", 1): the even member.
        let gold = crate::rules::color_scheme::scheme_entry_by_name(schemes, "Gold")
            .map_or(-1, |entry| (entry as i32).wrapping_mul(2));
        country_message_rgb(gold, schemes)
    };
    Some(crate::ui::messages::MessagePost {
        prefix: None,
        text,
        rgb,
        timeout_ms: ares_message_delay_timeout_ms(delay),
        silent: false,
    })
}

/// A cameo press refusal's line, with the local player as the firer: the
/// select hook 10034DA0 prints only the funds and CannotFire labels.
pub fn post_ares_superweapon_refusal(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    section: &str,
    refusal: crate::sim::superweapon::AresCameoRefusal,
) {
    use crate::rules::superweapon_type::AresSuperWeaponMessage as M;
    use crate::sim::superweapon::AresCameoRefusal as R;
    let message = match refusal {
        R::CannotFire => M::CannotFire,
        R::InsufficientFunds => M::InsufficientFunds,
        R::NotReady | R::ManualFireDisabled | R::Unstoppable => return,
    };
    let owner = ctx.sim_runtime.local_player_owner().map(str::to_owned);
    post_ares_superweapon_message(ctx, strings, sounds, section, message, owner.as_deref());
}

/// SWTypeExt::PrintMessage10033BD0 of one label of `section`, for `firer`
/// (the House whose colour Message.FirerColor picks; None prints Gold).
pub fn post_ares_superweapon_message(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    section: &str,
    message: crate::rules::superweapon_type::AresSuperWeaponMessage,
    firer: Option<&str>,
) {
    let Some(rules) = ctx.rules else {
        return;
    };
    let Some(sw) = rules.super_weapon(section) else {
        return;
    };
    let player = ctx.sim_runtime.local_player_owner();
    let Some(post) = ares_message_post(
        sw.ares_messages(),
        message,
        &rules.color_schemes,
        ctx.house_colors,
        firer,
        player,
        rules.general.message_delay_minutes,
    ) else {
        return;
    };
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        strings.table(),
        sounds,
        &post,
    );
}

/// Phobos `ApplyActivatedMessage`/`ApplyLinkedSW`: print one configured CSF
/// label in the firing house's colour with Ares's MessageDelay buckets.
fn post_phobos_superweapon_message(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    owner: crate::sim::intern::InternedId,
    sw_type: crate::sim::intern::InternedId,
    audience: Option<crate::rules::phobos_superweapon::PhobosActivatedAudience>,
) {
    let Some(rules) = ctx.rules else {
        return;
    };
    let Some(runtime) = ctx.sim_runtime.runtime() else {
        return;
    };
    let interner = runtime.simulation.interner();
    let Some(section) = interner.try_resolve(sw_type) else {
        return;
    };
    let Some(metadata) = rules.phobos_super_weapon_metadata(section) else {
        return;
    };
    let text = match audience {
        Some(audience) => metadata.activated.message(audience),
        None => metadata.activated.message_linked_sw_acquired.as_str(),
    };
    if text.is_empty() {
        return;
    }
    let owner_name = interner.try_resolve(owner);
    let rgb = house_message_rgb(owner_name, ctx.house_colors, Some(&rules.color_schemes));
    let post = crate::ui::messages::MessagePost {
        prefix: None,
        text,
        rgb,
        timeout_ms: ares_message_delay_timeout_ms(rules.general.message_delay_minutes),
        silent: false,
    };
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        strings.table(),
        sounds,
        &post,
    );
}

/// House4F8D5C and the Super print callers use MessageList5D3BA0 with
/// PlayerPtr's color, no sender, and silent0. Keep the existing list/clock,
/// localization and IncomingMessage owners; no warning timer/guard lives here.
/// The callers' text flags still share the existing bitmap-text lane; this
/// transport does not establish native glyph/style raster equivalence.
pub fn post_hud_message(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    message: HudMessage,
) {
    if let HudMessage::AresSuperWeaponRefused(sw_type) = message {
        let section = ctx.sim_runtime.runtime().and_then(|runtime| {
            runtime
                .simulation
                .interner()
                .try_resolve(sw_type)
                .map(str::to_owned)
        });
        if let Some(section) = section {
            post_ares_superweapon_refusal(
                ctx,
                strings,
                sounds,
                &section,
                crate::sim::superweapon::AresCameoRefusal::CannotFire,
            );
        }
        return;
    }
    if let HudMessage::AresSuperWeaponMessage {
        sw_type,
        message,
        firer,
    } = message
    {
        let names = ctx.sim_runtime.runtime().and_then(|runtime| {
            let interner = runtime.simulation.interner();
            Some((
                interner.try_resolve(sw_type)?.to_owned(),
                firer.and_then(|firer| interner.try_resolve(firer).map(str::to_owned)),
            ))
        });
        if let Some((section, firer)) = names {
            post_ares_superweapon_message(
                ctx,
                strings,
                sounds,
                &section,
                message,
                firer.as_deref(),
            );
        }
        return;
    }
    if let HudMessage::PhobosSuperWeaponMessage {
        owner,
        sw_type,
        audience,
    } = message
    {
        post_phobos_superweapon_message(ctx, strings, sounds, owner, sw_type, Some(audience));
        return;
    }
    if let HudMessage::PhobosSuperWeaponLinkedAcquired { owner, sw_type } = message {
        post_phobos_superweapon_message(ctx, strings, sounds, owner, sw_type, None);
        return;
    }
    if let HudMessage::AresTechCaptureLabel(label) = message {
        let Some(label) = ctx.sim_runtime.runtime().and_then(|runtime| {
            runtime
                .simulation
                .interner()
                .try_resolve(label)
                .map(str::to_owned)
        }) else {
            return;
        };
        let Some(rules) = ctx.rules else {
            return;
        };
        let post = crate::ui::messages::MessagePost {
            prefix: None,
            text: &label,
            rgb: house_message_rgb(
                ctx.sim_runtime.local_player_owner(),
                ctx.house_colors,
                Some(&rules.color_schemes),
            ),
            timeout_ms: hud_message_timeout_ms(message, rules),
            silent: false,
        };
        post_message_inner(
            ctx.messages,
            ctx.bit_font,
            ctx.now_ms,
            ctx.lane,
            strings.table(),
            sounds,
            &post,
        );
        return;
    }
    if let HudMessage::EvaObjectLine { label, type_id } = message {
        if let Some(name) = eva_text_product_name(ctx.sim_runtime, ctx.rules, strings, type_id) {
            post_eva_text(ctx, sounds, label, &name);
        }
        return;
    }
    if let HudMessage::EvaTextLine { label } = message {
        post_eva_plain_text(ctx, sounds, label);
        return;
    }
    let Some(key) = hud_message_csf_key(message) else {
        return;
    };
    if let HudMessage::PlayerDefeated(house) | HudMessage::PlayerChangedSpeed(house) = message {
        post_house_line(ctx, strings, sounds, key, house, HouseLineColor::Player);
        return;
    }
    if let HudMessage::Alliance { owner, other, .. } = message {
        post_house_names_line(
            ctx,
            strings,
            sounds,
            key,
            &[owner, other],
            HouseLineColor::Country,
        );
        return;
    }
    let Some(rules) = ctx.rules else {
        return;
    };
    let rgb = house_message_rgb(
        ctx.sim_runtime.local_player_owner(),
        ctx.house_colors,
        Some(&rules.color_schemes),
    );
    if let Some(post) = hud_message_post(message, rules, rgb) {
        post_message_inner(
            ctx.messages,
            ctx.bit_font,
            ctx.now_ms,
            ctx.lane,
            strings.table(),
            sounds,
            &post,
        );
    }
}

/// The visible name of a sim type, through the owner every tooltip uses
/// ([`crate::assets::csf_file::type_ui_name`]); a type with no `UIName=`
/// keeps its rules key (e.g. `HTNK`).
fn eva_text_product_name(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    strings: &Strings,
    type_id: crate::sim::intern::InternedId,
) -> Option<String> {
    let section = sim_runtime.runtime()?.simulation.interner().resolve(type_id);
    eva_text_name(section, rules?, strings.table())
}

fn eva_text_name(
    section: &str,
    rules: &crate::rules::ruleset::RuleSet,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> Option<String> {
    let object = rules.object(section)?;
    let name = crate::assets::csf_file::type_ui_name(object.ui_name.as_deref(), csf);
    Some(if name.is_empty() {
        section.to_owned()
    } else {
        name
    })
}

/// The sidebar speaks `EVA_Building` / `EVA_Training` without naming the
/// object, while the clicked cameo carries its type key. Only these two lines
/// get a row: hold/resume arms speak the same line and name the resumed type,
/// while on-hold, unable-to-comply and select-target arms speak other lines.
/// The cancel line has its own row; see [`post_eva_cancel`].
pub fn post_eva_production_start(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    eva_line: &str,
    type_key: &str,
) {
    let label = match eva_line {
        crate::app::input::sidebar_eva::EVA_BUILDING => "VERA:EvaBuildingStarted",
        crate::app::input::sidebar_eva::EVA_TRAINING => "VERA:EvaTrainingStarted",
        _ => return,
    };
    post_eva_type_line(ctx, strings, sounds, label, type_key);
}

/// `EVA_Canceled` (`SelectClass::Action @ 0x006AAD00`, `0x006AAE39`) names
/// nothing either, and a single `ABANDON` removed exactly the clicked cameo's
/// type. `structure` comes from the strip that owns the click.
pub fn post_eva_cancel(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    type_key: &str,
    structure: bool,
) {
    let label = if structure {
        "VERA:EvaBuildingCanceled"
    } else {
        "VERA:EvaTrainingCanceled"
    };
    post_eva_type_line(ctx, strings, sounds, label, type_key);
}

fn post_eva_type_line(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    label: &str,
    type_key: &str,
) {
    if !ctx.detailed_eva_text {
        return;
    }
    let Some(name) = ctx
        .rules
        .and_then(|rules| eva_text_name(type_key, rules, strings.table()))
    else {
        return;
    };
    post_eva_text(ctx, sounds, label, &name);
}

/// Post one detailed EVA text row from the VERA template `label`, with the
/// object's `{name}` filled in. The rows are subtitles, not chat: `silent`
/// skips the `IncomingMessage` insert sound and the typing reveal, so the
/// EVA voice stays the only sound.
/// Detailed EVA text for a newly unlocked construction option. The voice is
/// app-local (sidebar cameo insert), so its text is posted beside that voice
/// rather than through the sim sound-events bridge.
pub fn post_eva_new_construction(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds) {
    post_eva_plain_text(ctx, sounds, "VERA:EvaNewConstruction");
}

/// Post one detailed EVA row with no subject object: `label` is a complete
/// VERA template (no `{name}` slot), used for alerts whose sim event carries
/// no type id. Shares the switch and the subtitle styling with
/// [`post_eva_text`].
fn post_eva_plain_text(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, label: &str) {
    if !ctx.detailed_eva_text {
        return;
    }
    let Some(text) = crate::i18n::find(label) else {
        return;
    };
    let Some(rules) = ctx.rules else {
        return;
    };
    let timeout_ms = message_delay_timeout_ms(rules.general.message_delay_minutes);
    let rgb = house_message_rgb(
        ctx.sim_runtime.local_player_owner(),
        ctx.house_colors,
        Some(&rules.color_schemes),
    );
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        None,
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: &text,
            rgb,
            timeout_ms,
            silent: true,
        },
    );
}

fn post_eva_text(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, label: &str, name: &str) {
    if !ctx.detailed_eva_text {
        return;
    }
    let Some(template) = crate::i18n::find(label) else {
        return;
    };
    let text = crate::i18n::fill(&template, &[("name", &name)]);
    let Some(rules) = ctx.rules else {
        return;
    };
    let timeout_ms = message_delay_timeout_ms(rules.general.message_delay_minutes);
    let rgb = house_message_rgb(
        ctx.sim_runtime.local_player_owner(),
        ctx.house_colors,
        Some(&rules.color_schemes),
    );
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        None,
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: &text,
            rgb,
            timeout_ms,
            silent: true,
        },
    );
}

/// The localized smart-command result line for `count` issued orders.
fn auto_loaded_line(count: usize) -> Option<String> {
    let template = crate::i18n::find("VERA:EvaAutoLoaded")?;
    Some(crate::i18n::fill(&template, &[("count", &count)]))
}

/// VERA's smart-command result line: the number of orders Ctrl+D issued.
/// Shares the detailed-EVA text lane and every one of its gates; the count is
/// the number of orders the hotkey actually scheduled, never a guess.
pub fn post_eva_auto_loaded(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    count: usize,
) {
    if !ctx.detailed_eva_text {
        return;
    }
    let Some(text) = auto_loaded_line(count) else {
        return;
    };
    let Some(rules) = ctx.rules else {
        return;
    };
    let timeout_ms = message_delay_timeout_ms(rules.general.message_delay_minutes);
    let rgb = house_message_rgb(
        ctx.sim_runtime.local_player_owner(),
        ctx.house_colors,
        Some(&rules.color_schemes),
    );
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        None,
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: &text,
            rgb,
            timeout_ms,
            silent: true,
        },
    );
}

/// The colour of a House-named line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HouseLineColor {
    /// The player's colour scheme: MPlayer_Defeated (House+0x16054 remote,
    /// Session+0x15C local, which VERA reads as the House's own scheme).
    Player,
    /// The HouseType's `Color=` scheme `[[House+0x34]+0xC0]`:
    /// DestroyConnection (`0x005DA827..0x005DA834`).
    Country,
}

/// A House-named line: the CSF template formatted with House+0x1602A, for
/// MessageDelay*900 buckets, silent 0. DestroyConnection5DA750 posts
/// TXT_LEFT_GAME/TXT_CONNECTION_LOST (name read at 5DA772); MPlayer_Defeated
/// posts TXT_PLAYER_DEFEATED (4FC271..4FC2DB local, 4FC34F..4FC3AD remote).
pub fn post_house_line(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    key: &str,
    house: crate::sim::intern::InternedId,
    color: HouseLineColor,
) {
    post_house_names_line(ctx, strings, sounds, key, &[house], color);
}

/// [`post_house_line`] naming player `name` instead of the House: VERA
/// shared control names which of a shared House's players left.
pub fn post_player_house_line(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    key: &str,
    house: crate::sim::intern::InternedId,
    name: &str,
    color: HouseLineColor,
) {
    post_named_house_line(ctx, strings, sounds, key, house, &[name.to_owned()], color);
}

/// [`post_house_line`] with one `%s` per House, coloured by the first.
fn post_house_names_line(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    key: &str,
    houses: &[crate::sim::intern::InternedId],
    color: HouseLineColor,
) {
    let Some(names) = houses
        .iter()
        .map(|&house| {
            crate::app::match_protocol::house_ui::house_ui_name(
                ctx.sim_runtime,
                ctx.rules,
                strings,
                house,
            )
        })
        .collect::<Option<Vec<String>>>()
    else {
        return;
    };
    let Some(&house) = houses.first() else {
        return;
    };
    post_named_house_line(ctx, strings, sounds, key, house, &names, color);
}

/// The line itself: the template with `names`, coloured by `house`.
fn post_named_house_line(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    key: &str,
    house: crate::sim::intern::InternedId,
    names: &[String],
    color: HouseLineColor,
) {
    let Some(sim) = ctx.sim_runtime.runtime().map(|runtime| &runtime.simulation) else {
        return;
    };
    let owner = sim.interner().resolve(house).to_string();
    let country = sim
        .houses()
        .get(&house)
        .and_then(|house_state| house_state.country())
        .map(|country| sim.interner().resolve(country).to_string());
    let Some(rules) = ctx.rules else {
        return;
    };
    let rgb = match color {
        HouseLineColor::Player => {
            house_message_rgb(Some(&owner), ctx.house_colors, Some(&rules.color_schemes))
        }
        HouseLineColor::Country => {
            // HouseType+0xC0 holds 2*entry+1 (ReadColor 0x474A90).
            // RESIDUAL (kept by the maintainer, 2026-11-15): a multiplayer
            // SetCreditsAndColor overwrites it with the slot's raw colour
            // priority (`0x004FCE17`), so gamemd colours these lines with that
            // scheme of the country's last slot house; VERA keeps Color=.
            let scheme = country.map_or(0, |country| rules.country_color_scheme(&country));
            country_message_rgb(scheme, &rules.color_schemes)
        }
    };
    let timeout_ms = message_delay_timeout_ms(rules.general.message_delay_minutes);
    let template = strings.text(key);
    let args: Vec<crate::assets::csf_file::CsfArg<'_>> = names
        .iter()
        .map(|name| crate::assets::csf_file::CsfArg::Str(name))
        .collect();
    let text = crate::assets::csf_file::format_csf(&template, &args);
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        None,
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: &text,
            rgb,
            timeout_ms,
            silent: false,
        },
    );
}

/// MapPlayerColorToScheme `0x0069A310` of a player's Session colour: VERA
/// reads it as the House's own scheme, as MPlayer_Defeated's lines do.
pub fn player_line_rgb(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    house_colors: &crate::map::houses::HouseColorMap,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    owner: crate::sim::intern::InternedId,
) -> [f32; 3] {
    let owner = sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.interner().resolve(owner));
    house_message_rgb(
        owner,
        house_colors,
        rules.map(|rules| rules.color_schemes.as_slice()),
    )
}

/// Network packet colour is a Session priority, converted by69A310 before
/// TextLabel72A4A0. Keep this in the same message-colour owner as local echoes.
pub fn packet_player_line_rgb(
    rules: Option<&crate::rules::ruleset::RuleSet>,
    priority: i32,
) -> [f32; 3] {
    let Some(rules) = rules else {
        return MESSAGE_RGB_SYSTEM;
    };
    country_message_rgb(
        rules.skirmish_colors().scheme_index_for_priority(priority) as i32,
        &rules.color_schemes,
    )
}

/// A chat line: Add_Message with the sender's name as prefix, style 4046,
/// MessageDelay*900 buckets and silent 0, so IncomingMessage plays once
/// (`0x0055F0A8..0x0055F104` echo, `0x0048D93A..0x0048D98D` receive).
pub fn post_chat_line(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    name: &str,
    text: &str,
    rgb: [f32; 3],
) {
    post_chat_line_kind(
        ctx,
        sounds,
        name,
        text,
        rgb,
        crate::ui::chat_box::ChatLineKind::Public,
    );
}

/// VERA: a chat line whose kind the chat box sorts into its tabs. With the
/// box on, the top-left area shows player chat only in its Classic setting,
/// and a player the box has muted nowhere.
pub fn post_chat_line_kind(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    name: &str,
    text: &str,
    rgb: [f32; 3],
    kind: crate::ui::chat_box::ChatLineKind,
) {
    let Some(rules) = ctx.rules else {
        return;
    };
    if let Some(mode) = ctx.messages.chat_box_mode {
        let heard = ctx.messages.chat_box.push(
            crate::ui::chat_box::ChatLine {
                kind,
                sender: Some(name.to_string()),
                text: text.to_string(),
                rgb,
                clock_min: local_clock_min(),
            },
            ctx.now_ms,
        );
        if !heard {
            return;
        }
        if mode != crate::ui::main_menu_dialogs::options::ChatBoxTopLeft::Classic {
            sounds.push(UiSound::IncomingMessage);
            return;
        }
    }
    let timeout_ms = message_delay_timeout_ms(rules.general.message_delay_minutes);
    add_to_top_left(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        None,
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: Some(name),
            text,
            rgb,
            timeout_ms,
            silent: false,
        },
    );
}

/// Radar subtitle callback `0x005BF360`: literal text, scheme 0 and native
/// MessageList duration buckets; cue Position/RGB belong to full-screen movies.
pub fn post_movie_subtitle(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    text: &str,
    duration: u32,
) {
    let rgb = ctx
        .rules
        .map_or(MESSAGE_RGB_SYSTEM, |rules| {
            country_message_rgb(0, &rules.color_schemes)
        });
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        None,
        sounds,
        &movie_subtitle_post(text, duration, rgb),
    );
}

fn movie_subtitle_post(
    text: &str,
    duration: u32,
    rgb: [f32; 3],
) -> crate::ui::messages::MessagePost<'_> {
    crate::ui::messages::MessagePost {
        prefix: None,
        text,
        rgb,
        // 0x005BF360 passes the cue duration as Add_Message's signed timeout.
        timeout_ms: message_timeout_ms_from_buckets(duration as i32),
        silent: false,
    }
}

/// The observer gate's silent `TXT_OBSERVER_CANT_SEND` row in the "Grey"
/// scheme (`0x004E12D0` with `0x00822728`), flags 0x16, MessageDelay*900
/// (`0x0055EED0..0x0055EF2C`).
pub fn post_observer_refusal(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    post_grey_row(ctx, Some(strings), sounds, "TXT_OBSERVER_CANT_SEND", true);
}

/// The message row for a WOL page, locate or send result during a match
/// (0x007A92F9, 0x007AA5D5, 0x007A9800). VERA omits the retail pager's
/// reply hint because that dialog is only available outside the match.
pub fn post_wol_row(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, text: &str) {
    post_grey_row(ctx, None, sounds, text, false);
}

/// A page received in a match (`0x007A92F9..0x007A93DC`): a Grey row
/// `(pager) text`. VERA's chat box takes it as a PM instead, so it can be
/// answered with `/r` or from the PM tab.
pub fn post_wol_page(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, pager: &str, text: &str) {
    if ctx.messages.chat_box_on() {
        post_chat_line_kind(
            ctx,
            sounds,
            pager,
            text,
            crate::ui::chat_box::ChatTab::Pm.accent(),
            crate::ui::chat_box::ChatLineKind::PmFrom,
        );
        return;
    }
    post_wol_row(ctx, sounds, &format!("({pager}) {text}"));
}

/// The WOL NetStatus sink's lost connection in a match (`0x007AA7C0..`):
/// one `TXT_WOL_CONNLOST` row in the same scheme, flags and timeout, with
/// its sound.
pub fn post_wol_connection_lost(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
) {
    post_grey_row(ctx, Some(strings), sounds, "TXT_WOL_CONNLOST", false);
}

/// Cooperative `+0xA0`'s save result (`0x005C37B7..0x005C381F`):
/// `TXT_COOP_SAVE_SUCCESS` or `TXT_COOP_SAVE_FAILED`, a Grey row with its
/// sound.
pub fn post_cooperative_save_result(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    saved: bool,
) {
    let key = if saved {
        "TXT_COOP_SAVE_SUCCESS"
    } else {
        "TXT_COOP_SAVE_FAILED"
    };
    post_grey_row(ctx, Some(strings), sounds, key, false);
}

/// `GadgetClass::GetColorScheme`'s "Grey" (`0x004E12D0`) as a row colour.
fn grey_rgb(rules: &crate::rules::ruleset::RuleSet) -> [f32; 3] {
    crate::rules::color_scheme::scheme_entry_by_name(&rules.color_schemes, "Grey")
        .and_then(|entry| u8::try_from(entry).ok())
        .map_or(MESSAGE_RGB_SYSTEM, |entry| {
            crate::rules::house_colors::house_text_rgb(
                &rules.color_schemes,
                crate::rules::house_colors::HouseColorIndex(entry),
            )
            .map(|channel| f32::from(channel) / 255.0)
        })
}

/// Spectator chat colour: "LightGrey" (matching retail observer lines),
/// falling back to "Grey" or white when rules lack it.
pub fn observer_chat_rgb(rules: Option<&crate::rules::ruleset::RuleSet>) -> [f32; 3] {
    let Some(rules) = rules else {
        return MESSAGE_RGB_SYSTEM;
    };
    crate::rules::color_scheme::scheme_entry_by_name(&rules.color_schemes, "LightGrey")
        .and_then(|entry| u8::try_from(entry).ok())
        .map_or_else(
            || grey_rgb(rules),
            |entry| {
                crate::rules::house_colors::house_text_rgb(
                    &rules.color_schemes,
                    crate::rules::house_colors::HouseColorIndex(entry),
                )
                .map(|channel| f32::from(channel) / 255.0)
            },
        )
}

/// A row in `GadgetClass::GetColorScheme` (`0x004E12D0`, "Grey"), flags
/// 0x16, `MessageDelay * 900`; `text` is a CSF key when `strings` is `Some`.
fn post_grey_row(
    ctx: &mut MessageCtx<'_>,
    strings: Option<&Strings>,
    sounds: &mut UiSounds,
    text: &str,
    silent: bool,
) {
    let Some(rules) = ctx.rules else {
        return;
    };
    let timeout_ms = message_delay_timeout_ms(rules.general.message_delay_minutes);
    let rgb = grey_rgb(rules);
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        strings.and_then(Strings::table),
        sounds,
        &crate::ui::messages::MessagePost {
            prefix: None,
            text,
            rgb,
            timeout_ms,
            silent,
        },
    );
}

/// A change to the relay's shared timeline (`network_match`): a speed
/// change, or another player's shared pause or resume. gamemd has no such
/// lines, so `text` is VERA's own, not a CSF key.
/// VERA: the chat box's own notice (a `/w` to no one, a PM to yourself).
/// It goes where system messages go: the box's System tab, and the
/// top-left area unless its setting hides system messages there.
pub fn post_chat_box_notice(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, text: &str) {
    post_grey_row(ctx, None, sounds, text, true);
}

pub fn post_relay_notice(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, text: &str) {
    post_grey_row(ctx, None, sounds, text, false);
}

/// VERA: the answer to a `/pause` or `/resume` chat line
/// (`pause_menu::chat_command`); `text` is VERA's own, not a CSF key.
pub fn post_chat_command_answer(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    text: &str,
) {
    post_grey_row(ctx, None, sounds, text, false);
}

/// Silent grey HUD notice for local chat feedback (e.g., watcher chat mute
/// toggle or local send cooldown) without playing notification audio.
pub fn post_silent_grey_notice(ctx: &mut MessageCtx<'_>, text: &str) {
    let mut sounds = UiSounds::default();
    post_grey_row(ctx, None, &mut sounds, text, true);
}

/// VERA: what online play and a replay are doing, as silent Grey rows
/// ([`crate::ui::messages::MessageList::show_notice`]): the game server
/// connection, the shared pause and the replay. Each frame of a match brings
/// them up to date, also while a pause holds Main_Tick and the rows' expiry.
/// A replay's hint expires as any row does; the other notices stay while
/// their state lasts. gamemd has none of these, so the texts are VERA's own.
pub fn show_status_notices(
    ctx: &mut MessageCtx<'_>,
    screen: &GameScreen,
    live_network: Option<&crate::net::live_commands::LiveCommandSession>,
    match_diagnostics: &crate::app::match_diagnostics::MatchDiagnosticsState,
    pause_status: Option<&'static str>,
    pass_lapsed: bool,
) {
    use crate::ui::messages::NoticeSlot;
    if *screen != GameScreen::InGame {
        return;
    }
    let Some(rules) = ctx.rules else {
        return;
    };
    let rgb = grey_rgb(rules);
    let delay_ms = message_delay_timeout_ms(rules.general.message_delay_minutes);
    let now_u32 = crate::app::match_runtime::frame_pacer::wall_clock_ms() as u32;
    let network = crate::app::match_runtime::network_match::recovery_notice(
        live_network,
        ctx.sim_runtime,
        now_u32,
        pass_lapsed,
    );
    let pause = pause_status.map(crate::i18n::tr);
    let replay_ms = if match_diagnostics.playback_playing() {
        delay_ms
    } else {
        None
    };
    let replay = match_diagnostics.playback_status();
    ctx.sync_view();
    if crate::render::gpu_memory::take_picture_hd_oom_notice() {
        post_silent_grey_notice(ctx, &crate::i18n::tr("VERA:HdPictureMemoryFallback"));
    }
    let now = ctx.now_ms;
    let font = ctx.bit_font;
    let list = &mut ctx.messages.list;
    let network_cadence = network
        .as_ref()
        .map_or(crate::ui::messages::NoticeCadence::Settled, |n| n.cadence);
    for (slot, text, cadence, timeout_ms) in [
        (
            NoticeSlot::Network,
            network.map(|n| n.text),
            network_cadence,
            None,
        ),
        (
            NoticeSlot::Pause,
            pause,
            crate::ui::messages::NoticeCadence::Settled,
            None,
        ),
        (
            NoticeSlot::Replay,
            replay,
            crate::ui::messages::NoticeCadence::Settled,
            replay_ms,
        ),
    ] {
        let post = text
            .as_deref()
            .map(|text| crate::ui::messages::MessagePost {
                prefix: None,
                text,
                rgb,
                timeout_ms,
                silent: true,
            });
        list.show_notice_with_cadence(slot, post.as_ref(), cadence, now, &|s| {
            font.text_width(s) as i32
        });
    }
}

/// VERA: a match whose `veraui.ini` had lines the game could not use says so
/// once, naming the first; the log lists them all.
pub fn post_layout_problem(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    problems: &[crate::ui::match_layout::LayoutProblem],
) {
    let Some(place) = problems
        .first()
        .map(crate::ui::match_layout::LayoutProblem::place)
    else {
        return;
    };
    let text = crate::i18n::tr_fill("VERA:LayoutFileProblem", &[("where", &place)]);
    post_grey_row(ctx, None, sounds, &text, false);
}

/// The most art problems [`post_art_problems`] shows as rows of their own.
const ART_PROBLEM_ROWS: usize = 3;

/// VERA: declared `Picture=` or `Model=` art that this load could not use as
/// written (`rules::art_problems`, docs/en/picture-model-art.md), said once when
/// the match has loaded: the first few problems, then how many more the log
/// lists. The lines name sections, keys and files, so they stay in English.
/// Art that declares neither key reports nothing, and nothing is shown.
pub fn post_art_problems(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds) {
    let problems = crate::rules::art_problems::take();
    // One incoming-message sound for the lot.
    for (row, line) in problems.iter().take(ART_PROBLEM_ROWS).enumerate() {
        post_grey_row(ctx, None, sounds, line, row > 0);
    }
    if problems.len() > ART_PROBLEM_ROWS {
        let more = problems.len() - ART_PROBLEM_ROWS;
        post_grey_row(
            ctx,
            None,
            sounds,
            &format!("And {more} more art problems (see the log)."),
            true,
        );
    }
}

/// What the layout edit mode tells the player (`input::layout_edit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LayoutEditLine {
    /// It is on, and how to use it.
    On,
    /// Save ended it, and what they moved is kept.
    Saved,
    /// It ended without saving.
    Cancelled,
}

/// Tell the player the layout edit mode is on and how to use it, or that it
/// is off and whether what they moved is kept.
pub fn post_layout_edit(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    line: LayoutEditLine,
) {
    let key = match line {
        LayoutEditLine::On => "VERA:LayoutEditHint",
        LayoutEditLine::Saved => "VERA:LayoutEditDone",
        LayoutEditLine::Cancelled => "VERA:LayoutEditCancelled",
    };
    post_grey_row(ctx, None, sounds, &crate::i18n::tr(key), false);
}

/// Confirm a coordinated move after the command queue accepts it.
pub fn post_move_together(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds) {
    post_grey_row(
        ctx,
        None,
        sounds,
        &crate::i18n::tr("VERA:MoveTogether"),
        false,
    );
}

/// VERA formation lock (`context_order::toggle_formation_lock`): say that
/// the selection's units were locked, and how many, or unlocked. gamemd has
/// no such line, so the text is VERA's own.
pub fn post_formation_lock(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    locked: bool,
    units: usize,
) {
    let text = if locked {
        crate::i18n::tr_fill("VERA:FormationLocked", &[("count", &units)])
    } else {
        crate::i18n::tr("VERA:FormationUnlocked")
    };
    post_grey_row(ctx, None, sounds, &text, true);
}

/// VERA primary rotation (`input::primary_rotation`): say how many factories
/// now take turns, or that the selected ones stopped. gamemd has no such
/// line, so the text is VERA's own.
pub fn post_primary_rotation(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    factories: usize,
) {
    let text = if factories > 0 {
        crate::i18n::tr_fill("VERA:PrimaryRotationOn", &[("count", &factories)])
    } else {
        crate::i18n::tr("VERA:PrimaryRotationOff")
    };
    post_grey_row(ctx, None, sounds, &text, true);
}

/// VERA's HD art key (`render::hd_switch`): say that HD art is now on or off, or,
/// for None, that it needs an HD art pack mod. gamemd has no such line.
pub fn post_hd_art(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds, on: Option<bool>) {
    let text = crate::i18n::tr(match on {
        Some(true) => "VERA:HdArtOnLine",
        Some(false) => "VERA:HdArtOffLine",
        None => "VERA:HdLookNeedsPack",
    });
    post_grey_row(ctx, None, sounds, &text, true);
}

pub(super) fn post_command_backpressure(ctx: &mut MessageCtx<'_>, sounds: &mut UiSounds) {
    post_grey_row(
        ctx,
        None,
        sounds,
        &crate::i18n::tr("VERA:CommandsStillSending"),
        true,
    );
}

/// Post a row whose `text` is a CSF key.
fn post_localized_message(
    ctx: &mut MessageCtx<'_>,
    strings: &Strings,
    sounds: &mut UiSounds,
    post: &crate::ui::messages::MessagePost<'_>,
) {
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        strings.table(),
        sounds,
        post,
    );
}

/// Post a row whose `text` is already formatted from its CSF template.
fn post_resolved_message(
    ctx: &mut MessageCtx<'_>,
    sounds: &mut UiSounds,
    post: &crate::ui::messages::MessagePost<'_>,
) {
    post_message_inner(
        ctx.messages,
        ctx.bit_font,
        ctx.now_ms,
        ctx.lane,
        None,
        sounds,
        post,
    );
}

fn post_message_inner(
    messages: &mut MatchMessagesState,
    bit_font: &crate::render::bit_font::BitFont,
    now_ms: u64,
    lane: crate::app::presentation::sidebar_surface::MessageLaneView,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    sounds: &mut UiSounds,
    post: &crate::ui::messages::MessagePost<'_>,
) {
    // VERA's chat box keeps every system message in its System tab; the
    // top-left area keeps them unless its setting hides them.
    if let Some(mode) = messages.chat_box_mode {
        let text = csf
            .map(|table| table.text(post.text))
            .unwrap_or(std::borrow::Cow::Borrowed(post.text));
        messages.chat_box.push(
            crate::ui::chat_box::ChatLine {
                kind: crate::ui::chat_box::ChatLineKind::System,
                sender: post.prefix.map(str::to_string),
                text: text.into_owned(),
                rgb: post.rgb,
                clock_min: local_clock_min(),
            },
            now_ms,
        );
        if mode == crate::ui::main_menu_dialogs::options::ChatBoxTopLeft::Hidden {
            if !post.silent {
                sounds.push(UiSound::IncomingMessage);
            }
            return;
        }
    }
    add_to_top_left(messages, bit_font, now_ms, lane, csf, sounds, post);
}

fn add_to_top_left(
    messages: &mut MatchMessagesState,
    bit_font: &crate::render::bit_font::BitFont,
    now_ms: u64,
    lane: crate::app::presentation::sidebar_surface::MessageLaneView,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    sounds: &mut UiSounds,
    post: &crate::ui::messages::MessagePost<'_>,
) {
    messages.list.set_typing(lane.typing);
    messages.list.set_view(lane.x, lane.y, lane.width);
    let outcome = add_localized_message(
        &mut messages.list,
        csf,
        post,
        now_ms,
        &|s| bit_font.text_width(s) as i32,
    );
    if outcome.play_sound {
        sounds.push(UiSound::IncomingMessage);
    }
}

/// The player's local time of day in minutes after midnight, for the chat
/// box's timestamps; midnight where the platform cannot say.
pub fn local_clock_min() -> u16 {
    let now = crate::util::time::SystemTime::now()
        .duration_since(crate::util::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    crate::util::native_file_time::local_hour_minute(now)
        .map_or(0, |(hour, minute)| u16::from(hour) * 60 + u16::from(minute))
}

/// TextLabel72A4A0 reads scheme+308's original HSV, unlike the unit
/// palette ramp. Shared by TypeSelect732BF0, HUD730AC3, HealthNav7335A7,
/// Super prints53AE42/53B452 and House4F8D5C. Native caller-null fallback3
/// is [Colors] entry1; TextLabel72A4D6's invalid-index fallback is scheme0.
/// Source: tools/procedural_drawing_oracle/house_color.md, message consumer.
/// A runtime scheme index through TextLabel's invalid-index fallback to
/// scheme 0 (`0x0072A4D6`).
fn country_message_rgb(
    scheme: i32,
    schemes: &[crate::rules::color_scheme::ColorSchemeEntry],
) -> [f32; 3] {
    let entry = u8::try_from(scheme / 2)
        .ok()
        .filter(|entry| usize::from(*entry) < schemes.len())
        .unwrap_or(0);
    crate::rules::house_colors::house_text_rgb(
        schemes,
        crate::rules::house_colors::HouseColorIndex(entry),
    )
    .map(|channel| f32::from(channel) / 255.0)
}

fn house_message_rgb(
    local_owner: Option<&str>,
    house_colors: &crate::map::houses::HouseColorMap,
    schemes: Option<&[crate::rules::color_scheme::ColorSchemeEntry]>,
) -> [f32; 3] {
    let Some(schemes) = schemes else {
        return MESSAGE_RGB_SYSTEM;
    };
    let mut scheme = local_owner
        .and_then(|owner| house_colors.get(owner).copied())
        .unwrap_or(TYPE_SELECT_FALLBACK_SCHEME_ENTRY);
    if usize::from(scheme.0) >= schemes.len() {
        scheme = crate::rules::house_colors::HouseColorIndex(0);
    }
    crate::rules::house_colors::house_text_rgb(schemes, scheme)
        .map(|channel| f32::from(channel) / 255.0)
}

/// Main_Tick55DDA5 polls Manage only when its offline menu/Scenario holds
/// permit it. On the first resumed pass, deadlines include the entire hold.
pub fn update(
    ctx: &mut MessageCtx<'_>,
    screen: &GameScreen,
    main_tick_frozen: bool,
    main_tick_admitted: bool,
) -> Option<u64> {
    if *screen != GameScreen::InGame || !poll_is_admitted(main_tick_admitted, main_tick_frozen) {
        return None;
    }
    ctx.sync_view();
    ctx.messages.list.manage(ctx.now_ms);
    Some(ctx.now_ms)
}

/// A hold created by an already-admitted Logic cannot revoke this pass's
/// Manage call. An expired hold is released before runtime admission.
fn poll_is_admitted(main_tick_admitted: bool, currently_frozen: bool) -> bool {
    main_tick_admitted || !currently_frozen
}

/// Android: whether a window-space point lies in the message lane, where a
/// long press opens the chat instead of the right-click cancel.
#[cfg(target_os = "android")]
pub fn lane_contains_window_px(
    renderer: &RendererState,
    screen: &GameScreen,
    messages: &MatchMessagesState,
    px: i32,
    py: i32,
) -> bool {
    let (lx, ly, lw, lh) = messages.list.lane_box();
    let (lx, ly, lw, lh) = match renderer.tactical_zoom(screen) {
        Some(zoom) => {
            let (x, y) = zoom.source_to_window(lx as f32, ly as f32);
            let scale = zoom.scale();
            (
                x.round() as i32,
                y.round() as i32,
                (lw as f32 * scale).round() as i32,
                (lh as f32 * scale).round() as i32,
            )
        }
        None => (lx, ly, lw, lh),
    };
    px >= lx && px < lx + lw && py >= ly && py < ly + lh
}

/// Android/Horizon: the open chat edit's text and caret, for seeding the input method.
#[cfg(any(target_os = "android", target_os = "horizon"))]
pub fn ime_edit_state(messages: &MatchMessagesState) -> Option<(String, usize)> {
    messages.list.edit_ime_state()
}

/// Android: the one-shot "touch here to chat" line, five seconds into the first
/// network match a profile plays (`persistence::chat_hint`). A match played
/// with Touch Controls has its own Chat button, and its long press shows what
/// is under the finger instead, so it neither posts the line nor spends it.
#[cfg(target_os = "android")]
pub fn maybe_post_chat_hint(
    ctx: &mut MessageCtx<'_>,
    session_mode: crate::app::match_runtime::session::SessionMode,
    settings_dir: Option<&std::path::Path>,
) {
    if !session_mode.is_network() || crate::app::presentation::sidebar_surface::touch_hud_active() {
        return;
    }
    let now = crate::util::time::Instant::now();
    if !ctx.messages.poll_chat_hint_due(now) {
        return;
    }
    let Some(settings_dir) = settings_dir else {
        return;
    };
    if crate::app::persistence::chat_hint::consume(settings_dir) {
        post_chat_hint(ctx);
    }
}

/// Android: the hint line itself, in neutral white so it never reads as a
/// player's chat message, expiring after ten seconds.
#[cfg(target_os = "android")]
fn post_chat_hint(ctx: &mut MessageCtx<'_>) {
    ctx.sync_view();
    let text = crate::i18n::tr("VERA:TouchToChat");
    let font = ctx.bit_font;
    ctx.messages.list.add_message(
        &crate::ui::messages::MessagePost {
            prefix: None,
            text: &text,
            rgb: [1.0, 1.0, 1.0],
            timeout_ms: Some(10_000),
            silent: true,
        },
        ctx.now_ms,
        &|s| font.text_width(s) as i32,
    );
}

/// Prepare one successful offline TextLabel paint, using raw wall time for
/// typing and putting every MessageCharTyped request in `sounds`.
/// Expiry uses the same wall clock, but is polled only by admitted Main_Tick passes.
/// Each drawn frame's message step, before the messages are drawn:
/// nonsilent TextLabel72A4A0 advances its raw-wall reveal and requests the
/// typing sound once per successful paint. It steps whether or not a layout
/// shows the messages.
pub fn advance_messages(
    messages: &mut MatchMessagesState,
    screen: &GameScreen,
    wall_ms: u32,
    sounds: &mut UiSounds,
) {
    if *screen != GameScreen::InGame {
        return;
    }
    // The box's input can close without the box hearing (another line took
    // the keys, the view changed the list): it must not stay focused, or
    // it would keep taking battlefield clicks.
    if messages.chat_box.focused() && !messages.box_owns_edit() {
        messages.chat_box.lose_focus(u64::from(wall_ms));
    }
    let requests = messages.list.advance_reveal(wall_ms);
    if requests > 0 {
        for _ in 0..requests {
            sounds.push(UiSound::MessageCharTyped);
        }
    }
}

/// The open edit line in window pixels, where the input method shows its
/// candidates; `None` while no edit is open.
pub fn ime_edit_rect(
    renderer: &RendererState,
    screen: &GameScreen,
    messages: &MatchMessagesState,
) -> Option<crate::ui::shell::geom::RectPx> {
    if *screen != GameScreen::InGame {
        return None;
    }
    let list = &messages.list;
    let edit = list.edit_line()?;
    let font = &renderer.bit_font;
    // The message rows are frame pixels, which a zoomed match shows scaled
    // and centred in the window.
    let (x, y) = (list.x() as f32, edit.y as f32);
    let ((x, y), scale) = renderer
        .tactical_zoom(screen)
        .map_or(((x, y), 1.0), |zoom| {
            (zoom.source_to_window(x, y), zoom.scale())
        });
    Some(crate::ui::shell::geom::RectPx::new(
        x as i32,
        y as i32,
        (font.text_width(&edit.text) as f32 * scale) as i32,
        (font.cell_height() * scale) as i32,
    ))
}

/// One message row as it draws: where its text starts, the text, its row,
/// its colour in whole 255ths and how many of its units the label reveals.
#[derive(Clone, Debug, PartialEq)]
pub struct MessageRow {
    pub x: f32,
    pub text: String,
    pub y: i32,
    pub rgb: [u8; 3],
    pub reveal: u32,
}

/// The rows Draw `0x005D49A0` paints, in order: the open edit line, whole
/// (its reveal flag is never set and the chat cursor character 0 draws no
/// caret), the input method's composition after its typed text, then the
/// messages. A hidden edit (the beacon label's) draws nothing, nor its
/// composition.
pub fn message_rows(
    font: &crate::render::bit_font::BitFont,
    list: &crate::ui::messages::MessageList,
    composition: Option<&[u16]>,
) -> Vec<MessageRow> {
    let x = list.x() as f32;
    let edit = list
        .edit_line()
        .filter(|edit| !edit.hidden)
        .map(|edit| crate::ui::messages::Message::edit_row(&edit));
    let composition = edit.as_ref().zip(composition).map(|(row, units)| {
        let mut row = row.clone();
        row.text = String::from_utf16_lossy(units);
        row.rgb = crate::app::types::COMPOSITION_RGB.map(|c| f32::from(c) / 255.0);
        row
    });
    let composition_x = edit
        .as_ref()
        .map_or(x, |row| x + font.text_width(&row.text) as f32);
    edit.iter()
        .map(|row| (x, row))
        .chain(composition.iter().map(|row| (composition_x, row)))
        .chain(list.messages().iter().map(|row| (x, row)))
        .map(|(x, m)| MessageRow {
            x,
            text: m.text.clone(),
            y: m.y,
            rgb: m.rgb.map(|channel| (channel * 255.0).round() as u8),
            reveal: m.reveal_count(),
        })
        .collect()
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    #[test]
    fn a_lobby_that_offers_the_chat_box_turns_it_on_over_the_players_setting() {
        use crate::ui::main_menu_dialogs::options::ChatBoxTopLeft as T;
        assert_eq!(match_chat_box_mode(None, T::Classic, false), None);
        assert_eq!(match_chat_box_mode(None, T::Classic, true), Some(T::Classic));
        assert_eq!(match_chat_box_mode(Some(T::Hidden), T::Hidden, false), Some(T::Hidden));
        assert_eq!(match_chat_box_mode(Some(T::Hidden), T::Hidden, true), Some(T::Hidden));
    }

    #[test]
    fn movie_subtitle_rows_keep_native_duration_and_literal_text() {
        let rgb = [0.2, 0.3, 0.4];
        let post = movie_subtitle_post("test subtitle", 180, rgb);
        assert_eq!(post.text, "test subtitle");
        assert_eq!(post.rgb, rgb);
        assert!(post.prefix.is_none());
        let mut list = crate::ui::messages::MessageList::new(3, 0, 6, 600);
        let result = list.add_message(&post, 1_000, &|s| s.len() as i32);
        assert!(result.play_sound, "native callback uses silent=0");
        assert_eq!(list.messages()[0].deadline_ms, Some(3_880));
        list.manage(3_879);
        assert_eq!(list.messages().len(), 1);
        list.manage(3_880);
        assert_eq!(
            list.messages().len(),
            1,
            "MessageList expires strictly after its deadline"
        );
        list.manage(3_881);
        assert!(list.messages().is_empty());
        assert!(
            movie_subtitle_post("persistent", u32::MAX, rgb)
                .timeout_ms
                .is_none()
        );
        assert_eq!(movie_subtitle_post("zero", 0, rgb).timeout_ms, Some(0));
    }

    #[test]
    fn ares_refusal_post_uses_localized_message_owner_colour_and_expiry() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::RulesLayerStack;
        use crate::rules::superweapon_type::AresSuperWeaponMessage;
        let ini = IniFile::from_str(
            "[AudioVisual]\nMessageDelay=1\n[Colors]\nGold=85,255,255\nOwner=0,255,255\nPlayer=170,255,255\n\
             [SuperWeaponTypes]\n0=Strike\n1=Configured\n2=Firer\n\
             [Strike]\nType=GenericWarhead\nMessage.CannotFire=MSG:Denied\nMessage.InsufficientFunds=MSG:Funds\n\
             [Configured]\nType=GenericWarhead\nMessage.CannotFire=MSG:Denied\nMessage.Color=Owner\n\
             [Firer]\nType=GenericWarhead\nMessage.CannotFire=MSG:Denied\nMessage.FirerColor=yes\nMessage.Color=Player\n",
        );
        let processed = RulesLayerStack::new(ini)
            .process_with_fixed_art(&IniFile::empty())
            .unwrap();
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed).unwrap();
        let mut colors = crate::map::houses::HouseColorMap::new();
        colors.insert(
            "FirerHouse".into(),
            crate::rules::house_colors::HouseColorIndex(1),
        );
        colors.insert(
            "PlayerHouse".into(),
            crate::rules::house_colors::HouseColorIndex(2),
        );
        let build = |id: &str, firer| {
            ares_message_post(
                rules.super_weapon(id).unwrap().ares_messages(),
                AresSuperWeaponMessage::CannotFire,
                &rules.color_schemes,
                &colors,
                firer,
                Some("PlayerHouse"),
                rules.general.message_delay_minutes,
            )
            .unwrap()
        };
        let post = build("Strike", Some("FirerHouse"));
        assert_eq!(post.rgb, [0.0, 0.0, 1.0]);
        assert_eq!(post.timeout_ms, Some(14_400));
        assert!(post.prefix.is_none() && !post.silent);
        assert_eq!(build("Configured", Some("FirerHouse")).rgb, [1.0, 0.0, 0.0]);
        assert_eq!(build("Firer", Some("FirerHouse")).rgb, [1.0, 0.0, 0.0]);
        assert_eq!(
            build("Firer", None).rgb,
            [0.0, 1.0, 0.0],
            "null firer uses Gold"
        );
        let csf = test_csf("MSG:Denied", "No eligible target");
        let mut list = crate::ui::messages::MessageList::new(3, 0, 6, 600);
        assert!(
            add_localized_message(&mut list, Some(&csf), &post, 100, &|s| s.len() as i32)
                .play_sound
        );
        assert_eq!(list.messages()[0].text, "No eligible target");
        assert_eq!(list.messages()[0].deadline_ms, Some(14_500));
        assert!(
            add_localized_message(&mut list, Some(&csf), &post, 101, &|s| s.len() as i32)
                .play_sound
        );
        assert_eq!(
            list.messages().len(),
            2,
            "retain native repeated rows; no new debounce"
        );
        let empty = test_csf("MSG:Denied", "");
        assert!(
            !add_localized_message(&mut list, Some(&empty), &post, 102, &|s| s.len() as i32)
                .play_sound
        );
        assert_eq!(list.messages().len(), 2);
        list.manage(14_502);
        assert!(list.messages().is_empty());
    }

    #[test]
    fn timed_release_admission_survives_a_new_pause_in_the_same_logic_pass() {
        use crate::app::match_runtime::session::SessionMode;
        use crate::app::match_runtime::sim_tick::{RuntimePassInputs, decide_runtime_pass};
        let mut sim = crate::sim::world::Simulation::with_seed(0);
        let decide = |paused| {
            decide_runtime_pass(RuntimePassInputs {
                exact_step: false,
                window_active: true,
                focus_frozen: false,
                startup_admitted: true,
                frame_stepping: false,
                paused: false,
                scenario_paused: paused,
                menu_open: false,
                session_mode: SessionMode::Campaign,
                pacer_timing_admits: true,
                network_wait: false,
                network_dialog_open: false,
            })
        };
        let blocked = |sim: &crate::sim::world::Simulation| {
            crate::app::match_runtime::scenario_pause::blocks_main_tick(
                SessionMode::Campaign,
                sim.session().scenario_paused(),
            )
        };
        sim.pause_scenario_for_test(1);
        assert!(!poll_is_admitted(decide(true).run_sim, blocked(&sim)));
        // Main_Tick releases the timed credit before its admission test.
        sim.expire_scenario_pause_for_test();
        let admitted = decide(sim.session().scenario_paused()).run_sim;
        assert!(admitted);
        // Action110 can acquire another credit during this admitted Logic.
        sim.pause_scenario_for_test(1);
        assert!(blocked(&sim));
        assert!(poll_is_admitted(admitted, blocked(&sim)));
        let mut list = crate::ui::messages::MessageList::new(0, 0, 6, 600);
        list.add_message(
            &crate::ui::messages::MessagePost {
                prefix: None,
                text: "objective",
                rgb: [1.0; 3],
                timeout_ms: Some(1_000),
                silent: true,
            },
            0,
            &|text| text.len() as i32,
        );
        if poll_is_admitted(admitted, blocked(&sim)) {
            assert!(list.manage(1_001));
        }
        assert!(list.messages().is_empty());
    }

    fn original_trigger_messages() -> serde_json::Value {
        let rows: Vec<serde_json::Value> = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/trigger_action_values.json",
        ))
        .unwrap();
        rows.into_iter()
            .find(|row| row["case_kind"] == "localized_message")
            .expect("original action11 MessageDelay/color/CSF controls")
    }

    fn original_delay_bits(row: &serde_json::Value) -> u64 {
        let hex = row["delay_f64_le_hex"].as_str().unwrap();
        assert_eq!(hex.len(), 16);
        u64::from_le_bytes(std::array::from_fn(|index| {
            u8::from_str_radix(&hex[index * 2..index * 2 + 2], 16).unwrap()
        }))
    }

    #[test]
    fn trigger_message_rules_reader_and_bucket_conversion_match_original_binary64_controls() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let native = original_trigger_messages();
        let rows = native["histories"].as_array().unwrap();
        assert_eq!(rows.len(), 21);
        for row in rows {
            let ini = if let Some(delay) = row["input_delay"].as_str() {
                IniFile::from_str(&format!("[AudioVisual]\nMessageDelay={delay}\n"))
            } else {
                IniFile::from_str("[AudioVisual]\n")
            };
            // GeneralRules::from_ini is private to its existing owner. Use
            // its production RuleSet entry, without exposing another reader.
            let rules = RuleSet::from_ini(&ini).unwrap();
            let delay = rules.general.message_delay_minutes;
            assert_eq!(delay.bits(), original_delay_bits(row), "{row} parsed bits");
            let message = row["calls"].as_array().unwrap().last().unwrap();
            assert_eq!(message["call"], "message_add");
            assert_eq!(
                i64::from(message_delay_buckets(delay)),
                message["duration"].as_i64().unwrap(),
                "{row} native ftol duration"
            );
            let buckets = message["duration"].as_i64().unwrap();
            assert_eq!(
                hud_message_timeout_ms(HudMessage::LowPower, &rules),
                (buckets != -1).then(|| u64::try_from(buckets).unwrap_or(0) * 16),
                "House and Action11 share the native conversion"
            );
        }
        // The stock `.6` spelling and the native control's `0.6` both pass
        // through the same production ReadDouble owner. Constructor omission
        // has distinct observed bits and is covered above.
        let Some(stock) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let recorded = rows.iter().find(|row| row["input_delay"] == "0.6").unwrap();
        assert_eq!(
            stock.general.message_delay_minutes.bits(),
            original_delay_bits(recorded)
        );
        assert_eq!(
            i64::from(message_delay_buckets(stock.general.message_delay_minutes)),
            recorded["calls"].as_array().unwrap().last().unwrap()["duration"]
                .as_i64()
                .unwrap()
        );
    }

    #[test]
    fn trigger_message_scenario_side_selects_original_runtime_scheme_in_stock_colors() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let native = original_trigger_messages();
        for row in native["histories"].as_array().unwrap() {
            let color = row["calls"].as_array().unwrap().last().unwrap()["color"]
                .as_u64()
                .unwrap() as usize;
            // Original69A310's output indexes the doubled runtime scheme
            // list. The shared color owner handles HSV conversion; this
            // comparison establishes priority selection, not GPU pixels.
            let scheme = &rules.color_schemes[color / 2];
            let expected = crate::rules::color_scheme::hsv_to_rgb(scheme.hsv)
                .map(|channel| f32::from(channel) / 255.0);
            assert_eq!(
                trigger_message_rgb(
                    &rules.color_schemes,
                    row["side"].as_i64().unwrap() as i32,
                    crate::rules::skirmish_colors::SkirmishColorMode::VANILLA,
                ),
                expected,
                "{row}"
            );
        }
    }

    #[test]
    fn trigger_message_csf_labels_match_original_lookup_through_retail_archive_reader() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let selected = assets
            .load_file_from_mix("ra2md.csf")
            .expect("active-YR retail CSF");
        let native = original_trigger_messages();
        assert_eq!(
            crate::util::sha256::sha256_hex(&selected.bytes),
            native["csf"]["source_sha256"].as_str().unwrap(),
            "the corpus and production loader must select the same physical CSF"
        );
        let table = crate::assets::csf_file::CsfFile::from_bytes(&selected.bytes).unwrap();
        let rows = native["histories"]
            .as_array()
            .unwrap()
            .iter()
            .chain(native["label_controls"].as_array().unwrap());
        let mut compared = 0;
        for row in rows {
            let Some(message) = row["calls"].as_array().unwrap().last() else {
                continue;
            };
            assert_eq!(message["call"], "message_add");
            let label = row["label"].as_str().unwrap();
            assert_eq!(
                table.text(label).as_ref(),
                message["text"].as_str().unwrap(),
                "{label}"
            );
            compared += 1;
        }
        assert_eq!(compared, 27);
        // Archive selection, CSF parsing, case-insensitive lookup and missing
        // labels are compared. Full AppState posting, wrapping, expiration
        // and the rendered message surface remain separate validation.
    }

    fn test_csf(label: &str, value: &str) -> crate::assets::csf_file::CsfFile {
        let encoded_value: Vec<u8> = value
            .encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .map(|byte| !byte)
            .collect();
        let mut data = Vec::new();
        data.extend_from_slice(&0x4353_4620u32.to_le_bytes());
        data.extend_from_slice(&3u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0u32.to_le_bytes());
        data.extend_from_slice(&0x4C42_4C20u32.to_le_bytes());
        data.extend_from_slice(&1u32.to_le_bytes());
        data.extend_from_slice(&(label.len() as u32).to_le_bytes());
        data.extend_from_slice(label.as_bytes());
        data.extend_from_slice(&0x5354_5220u32.to_le_bytes());
        data.extend_from_slice(&(value.encode_utf16().count() as u32).to_le_bytes());
        data.extend_from_slice(&encoded_value);
        crate::assets::csf_file::CsfFile::from_bytes(&data).expect("item83 CSF fixture")
    }

    #[test]
    fn item83_type_select_feedback_resolves_csf_into_one_real_silent_message_row() {
        let csf = test_csf("msg:selacrossscreen", "Lokalisierte Bildschirmauswahl");
        let mut list = crate::ui::messages::MessageList::new(3, 0, 6, 1_000);
        let rgb = [0.25, 0.5, 0.75];
        let now_ms = 1_200;
        let measure = |text: &str| text.chars().count() as i32 * 8;

        let outcome = add_type_select_feedback(
            &mut list,
            Some(&csf),
            "MSG:SelAcrossScreen",
            rgb,
            now_ms,
            &measure,
        );

        assert_eq!(outcome.added, 1);
        assert!(!outcome.play_sound, "silent=1 suppresses IncomingMessage");
        assert_eq!(list.messages().len(), 1);
        let row = &list.messages()[0];
        assert_eq!(row.text, "Lokalisierte Bildschirmauswahl");
        assert_eq!(row.rgb, rgb);
        assert_eq!(row.deadline_ms, Some(now_ms + 3_840));
    }

    #[test]
    fn house_low_power_native_post_reaches_retail_text_and_wall_clock_expiry() {
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let bytes = assets
            .load_file_from_mix("ra2md.csf")
            .expect("active-YR CSF");
        let csf = crate::assets::csf_file::CsfFile::from_bytes(&bytes.bytes).unwrap();
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/house_power_consumers.json",
        ))
        .unwrap();
        let native = corpus["advice_controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["input"]["name"] == "local_short_first")
            .unwrap();
        let presentation = native["receipt"]["presentation"].as_array().unwrap();
        let lookup = presentation
            .iter()
            .find(|call| call["kind"] == "text_lookup")
            .unwrap();
        // Original file-backed label at824714 is TXT_LOW_POWER, not the
        // synthetic UTF16 pointer the native harness supplies to MessageList.
        assert_eq!(lookup["key"], 0x824714);
        let message = presentation
            .iter()
            .find(|call| call["kind"] == "message")
            .unwrap();
        let args = message["args"].as_array().unwrap();
        assert_eq!((args[0].as_i64(), args[1].as_i64()), (Some(0), Some(0)));
        assert_eq!(args[4], 0x4046);
        let mut colors = crate::map::houses::HouseColorMap::new();
        colors.insert(
            "Americans".into(),
            crate::rules::house_colors::HouseColorIndex(0),
        );
        let rgb = house_message_rgb(
            Some("Americans"),
            &colors,
            Some(&retail.rules.color_schemes),
        );
        let post = hud_message_post(HudMessage::LowPower, &retail.rules, rgb).unwrap();
        assert!(post.prefix.is_none());
        assert_eq!(post.text, "TXT_LOW_POWER");
        assert_eq!(post.silent, args[6] != 0);
        assert_eq!(post.timeout_ms, Some(args[5].as_u64().unwrap() * 16));
        assert_ne!(
            csf.text(post.text).as_ref(),
            post.text,
            "physical localized label exists"
        );

        let mut list = crate::ui::messages::MessageList::new(3, 0, 6, 1_000);
        let now = 1_200;
        let outcome = add_localized_message(&mut list, Some(&csf), &post, now, &|text| {
            text.chars().count() as i32 * 8
        });
        assert_eq!(outcome.added, 1);
        assert!(
            outcome.play_sound,
            "native silent0 requests IncomingMessage"
        );
        assert_eq!(list.messages()[0].text, csf.text(post.text));
        assert_eq!(list.messages()[0].rgb, rgb);
        let deadline = now + post.timeout_ms.unwrap();
        assert_eq!(list.messages()[0].deadline_ms, Some(deadline));
        let font = crate::render::bit_font::tests::make_test_font(
            &[(b'L' as u16, 6), (b'o' as u16, 6)],
            4,
        );
        assert_eq!(list.advance_reveal(now as u32), 1);
        assert_eq!(message_rows(&font, &list, None)[0].reveal, 1);
        assert_eq!(list.advance_reveal(now as u32 + 16), 1);
        assert_eq!(message_rows(&font, &list, None)[0].reveal, 2);
        // Offline menus skip Manage. Equality still retains the row; a
        // first resumed poll past the deadline removes it immediately.
        assert!(!list.manage(deadline));
        let resumed_wall_ms = deadline + 20_000;
        assert!(list.manage(resumed_wall_ms));
        assert!(list.messages().is_empty());

        // Admission failure cannot play the message-insertion sound.
        list.set_view(0, 0, 0);
        let rejected =
            add_localized_message(&mut list, Some(&csf), &post, resumed_wall_ms + 2, &|_| 8);
        assert_eq!(rejected.added, 0);
        assert!(!rejected.play_sound);
    }

    #[test]
    fn item83_type_select_feedback_uses_local_scheme_color_zero_and_runtime_three_fallback() {
        use crate::rules::color_scheme::ColorSchemeEntry;
        use crate::rules::house_colors::HouseColorIndex;
        let schemes = [25, 43, 153].map(|hue| ColorSchemeEntry {
            name: format!("Hue{hue}"),
            hsv: [hue, 255, 255],
        });
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/color_oracle/hsv_to_rgb.json",
        ))
        .unwrap();
        let row = native["cases"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["saturation"] == 255 && row["value"] == 255)
            .unwrap();
        let rgb = row["rgb_by_hue"].as_str().unwrap();
        let expected = |hue: usize| {
            std::array::from_fn(|channel| {
                let at = hue * 6 + channel * 2;
                f32::from(u8::from_str_radix(&rgb[at..at + 2], 16).unwrap()) / 255.0
            })
        };
        let mut house_colors = crate::map::houses::HouseColorMap::new();
        house_colors.insert("Americans".into(), HouseColorIndex(2));
        assert_eq!(
            house_message_rgb(Some("Americans"), &house_colors, Some(&schemes)),
            expected(153)
        );
        assert_eq!(
            house_message_rgb(None, &house_colors, Some(&schemes)),
            expected(43),
            "a null House uses runtime3/Colors entry1"
        );
        house_colors.insert("Americans".into(), HouseColorIndex(255));
        assert_eq!(
            house_message_rgb(Some("Americans"), &house_colors, Some(&schemes)),
            expected(25),
            "TextLabel falls back to runtime0 for an invalid scheme"
        );
    }

    #[test]
    fn message_ctx_enables_detailed_eva_text_when_compensation_is_active() {
        let mut settings = RetailOptionsProfile::default();
        assert!(!settings.detailed_eva_text());
        assert!(!detailed_eva_text_from_settings(&settings));

        settings.choose_eva_notification_compensation(2);
        assert!(!settings.detailed_eva_text());
        assert!(detailed_eva_text_from_settings(&settings));

        let glyphs: Vec<_> = (0x20u16..=0x7E).map(|cp| (cp, 5)).collect();
        let bit_font = crate::render::bit_font::tests::make_test_font(&glyphs, 5);
        let sim_runtime = crate::app::match_runtime::sim_host::SimHost::without_drivers_for_test();
        let house_colors = crate::map::houses::HouseColorMap::new();
        let lane = crate::app::presentation::sidebar_surface::MessageLaneView {
            x: 0,
            y: 0,
            width: 600,
            typing: false,
        };

        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::empty())
                .unwrap();
        let mut off_settings = RetailOptionsProfile::default();
        off_settings.choose_eva_notification_compensation(0);
        let mut off_messages = MatchMessagesState::default();
        let mut off_ctx = MessageCtx {
            messages: &mut off_messages,
            bit_font: &bit_font,
            sim_runtime: &sim_runtime,
            rules: Some(&rules),
            house_colors: &house_colors,
            now_ms: 0,
            replay_playback: false,
            lane,
            detailed_eva_text: detailed_eva_text_from_settings(&off_settings),
            campaign_faction_colors: false,
        };
        off_ctx.sync_view();
        assert!(!off_ctx.detailed_eva_text);
        let mut sounds = UiSounds::default();
        post_eva_new_construction(&mut off_ctx, &mut sounds);
        assert!(off_messages.list.messages().is_empty());

        let mut on_messages = MatchMessagesState::default();
        let mut on_ctx = MessageCtx {
            messages: &mut on_messages,
            bit_font: &bit_font,
            sim_runtime: &sim_runtime,
            rules: Some(&rules),
            house_colors: &house_colors,
            now_ms: 0,
            replay_playback: false,
            lane,
            detailed_eva_text: detailed_eva_text_from_settings(&settings),
            campaign_faction_colors: false,
        };
        on_ctx.sync_view();
        assert!(on_ctx.detailed_eva_text);
        post_eva_new_construction(&mut on_ctx, &mut sounds);
        assert_eq!(on_messages.list.messages().len(), 1);
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod ares_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn fourth_side_message_text_color_resolves_to_its_colors_entry() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let mut colors = String::from("[Colors]\n");
        for index in 0..11 {
            colors.push_str(&format!("C{index}={},{},{}\n", index, index, index));
        }
        colors.push_str("DarkRed=0,230,255\n");
        let ini = IniFile::from_str(&format!(
            "{colors}\
             [Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n\
             [Fourth]\nMessageTextColor=DarkRed\n"
        ));
        let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
            .process()
            .expect("message color rules process");
        let rules = crate::rules::ruleset::RuleSet::from_processed_rules(&processed)
            .expect("message color projection");
        let entry =
            crate::rules::color_scheme::scheme_entry_by_name(&rules.color_schemes, "DarkRed")
                .expect("DarkRed entry");
        assert_eq!(
            ares_message_text_rgb(&rules, 3),
            Some(
                crate::rules::color_scheme::hsv_to_rgb(rules.color_schemes[entry].hsv)
                    .map(|channel| f32::from(channel) / 255.0)
            )
        );
    }
}
