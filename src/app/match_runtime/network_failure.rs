//! Blocking network-interruption / checksum-error message box (`Layer::Menus`).
//!
//! Simulation owns the suspended frame; this module owns only the modal's
//! acknowledgment state and input routing, returning any online chat problem
//! line for the host shell to hold when returning to the lobby.

use crate::app::PlatformState;
use crate::app::input::dialog_page;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::mods::Mods;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSounds;
use crate::net::live_commands::LiveCommandSession;
use crate::sim::world::NetworkInterruption;
use crate::ui::game_screen::GameScreen;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::modal::{control, message_box_parts};
use crate::ui::shell::page::PageEvent;
use vera20k_gui::{InputEvent, NodeKind, NodeSpec, Prop, Value};
use winit::event::{KeyEvent, MouseButton};
use winit::keyboard::PhysicalKey;

pub const DIALOG: DialogResourceId = DialogResourceId(0xCE);
pub const BODY: (&str, &str) = ("TXT_OUT_OF_SYNC", "Reconnection Error!");
pub const STOP: (&str, &str) = ("TXT_STOP", "Stop");

fn interruption(sim_runtime: &SimHost) -> Option<NetworkInterruption> {
    sim_runtime
        .runtime()
        .and_then(|rt| rt.simulation.pending_network_interruption())
}

pub fn labels(sim_runtime: &SimHost) -> ((&'static str, &'static str), (&'static str, &'static str)) {
    let body = match interruption(sim_runtime) {
        Some(NetworkInterruption::ScenariosDiffer) => {
            ("TXT_SCENARIOS_DO_NOT_MATCH", "Scenarios do not match.")
        }
        Some(NetworkInterruption::QueueFull) => ("TXT_QUEUE_FULL", "Network event queue is full."),
        Some(
            NetworkInterruption::ConnectionFailed
            | NetworkInterruption::NewerClientRequired
            | NetworkInterruption::StartMismatch
            | NetworkInterruption::StartCancelled
            | NetworkInterruption::FederationLost,
        ) => (
            "TXT_SYSTEM_NOT_RESPONDING",
            "The other system is not responding.",
        ),
        None => return (BODY, STOP),
    };
    (body, ("TXT_OK", "OK"))
}

/// Optional VERA-specific body text overriding the stock CSF interruption text
/// (e.g., internal frame error with log path, relay mismatch/cancel reasons).
pub fn vera_body(
    mods: &Mods,
    sim_runtime: &SimHost,
    session_mode: SessionMode,
    frame_stopped: bool,
    process_assets: &ProcessAssets,
    external_launch: bool,
) -> Option<String> {
    let mut body = reason(
        mods,
        sim_runtime,
        session_mode,
        frame_stopped,
        process_assets,
        external_launch,
    )?;
    if frame_stopped && let Some(path) = crate::util::logging::log_file() {
        body.push_str("\n\n");
        body.push_str(&crate::i18n::tr_fill(
            "VERA:LogFileDetails",
            &[("path", &path.display())],
        ));
    }
    Some(body)
}

fn reason(
    mods: &Mods,
    sim_runtime: &SimHost,
    session_mode: SessionMode,
    frame_stopped: bool,
    process_assets: &ProcessAssets,
    external_launch: bool,
) -> Option<String> {
    if frame_stopped {
        return Some(crate::i18n::tr("VERA:MatchInternalError"));
    }
    match interruption(sim_runtime)? {
        NetworkInterruption::NewerClientRequired => Some(crate::i18n::tr_fill(
            "VERA:MatchNeedsNewerVera",
            &[("url", &crate::app::web_link::DOWNLOAD_PAGE)],
        )),
        NetworkInterruption::ConnectionFailed if session_mode == SessionMode::Wol => {
            Some(crate::i18n::tr("VERA:GameServerConnectionFailed"))
        }
        NetworkInterruption::FederationLost => Some(crate::i18n::tr("VERA:FederationLost")),
        NetworkInterruption::StartMismatch => Some(start_mismatch_text(
            mods,
            sim_runtime,
            process_assets,
            external_launch,
        )),
        NetworkInterruption::StartCancelled => Some(crate::i18n::tr("VERA:MatchStartCancelled")),
        _ => None,
    }
}

fn start_mismatch_text(
    mods: &Mods,
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
    external_launch: bool,
) -> String {
    use crate::app::shell_network_setup::agreement::{
        match_keeps_ares_off, match_picture_files, match_theater, start_changes_text,
    };
    let mut text = crate::i18n::tr("VERA:MatchStartMismatch");
    text.push_str("\n\n");
    text.push_str(
        &start_changes_text(mods, sim_runtime, process_assets)
            .unwrap_or_else(|| crate::i18n::tr("VERA:RulesDifferOriginal")),
    );
    if external_launch
        && !process_assets.match_reads_folder_terrain()
        && !match_keeps_ares_off(sim_runtime)
        && match_picture_files(sim_runtime, process_assets).is_empty()
        && !process_assets.shipped_art_differs(match_theater(sim_runtime))
    {
        text.push('\n');
        text.push_str(&crate::i18n::tr("VERA:LauncherShowsMismatch"));
    }
    text
}

fn chat_problem_line(
    mods: &Mods,
    sim_runtime: &SimHost,
    session_mode: SessionMode,
    frame_stopped: bool,
    process_assets: &ProcessAssets,
    strings: &Strings,
    external_launch: bool,
) -> Option<String> {
    if session_mode != SessionMode::Wol {
        return None;
    }
    reason(
        mods,
        sim_runtime,
        session_mode,
        frame_stopped,
        process_assets,
        external_launch,
    )
    .or_else(|| {
        let ((key, _), _) = labels(sim_runtime);
        let csf = strings.table()?;
        Some(csf.get(key)?.to_string())
    })
}

/// When quitting the wait screen of an online match the relay never started,
/// return the problem line to hold for lobby chat.
pub fn quit_problem_line(
    session_mode: SessionMode,
    live_network: Option<&LiveCommandSession>,
) -> Option<String> {
    let never_started = live_network
        .and_then(|live| live.delivery_counters())
        .is_some_and(|counters| !counters.started);
    (session_mode == SessionMode::Wol && never_started)
        .then(|| crate::i18n::tr("VERA:MatchStartCancelled"))
}

fn nodes() -> NodeSpec {
    NodeSpec::new(NodeKind::Dialog).child(
        NodeSpec::new(NodeKind::Button)
            .id(control::OK.into())
            .with(Prop::Default, Value::Bool(true))
            .with(Prop::Cancel, Value::Bool(true)),
    )
}

/// Synchronize the single-button failure message box before painting.
pub fn sync_box(
    shell_controller: &mut DialogController,
    shell_box: &crate::ui::shell::modal::ShellBox,
    parts: &crate::ui::shell::modal::BoxParts,
) {
    let rect = |id| (id == control::OK).then(|| parts.button(0));
    let sync = |gui: &mut vera20k_gui::Gui, root| shell_box.sync(gui, root, parts);
    dialog_page::sync_dialog(shell_controller, DIALOG, nodes, rect, sync);
}

#[derive(Debug, Default)]
pub struct NetworkFailureModal {
    acknowledged: bool,
}

impl NetworkFailureModal {
    fn input(
        &mut self,
        controller: &mut DialogController,
        event: InputEvent,
        ok: RectPx,
    ) -> Vec<PageEvent> {
        let rect = |id| (id == control::OK).then_some(ok);
        let events =
            dialog_page::route(controller, DIALOG, nodes, rect, dialog_page::no_sync, event);
        self.acknowledged |= events.contains(&PageEvent::Activated(control::OK));
        events
    }
}

pub fn pending(screen: &GameScreen, frame_stopped: bool, sim_runtime: &SimHost) -> bool {
    crate::app::match_runtime::sim_tick::network_failure_pending(screen, frame_stopped, sim_runtime)
}

/// Android BACK acknowledges the single-button failure dialog.
#[cfg(target_os = "android")]
pub fn acknowledge(network_failure: &mut Option<NetworkFailureModal>) {
    if let Some(modal) = network_failure.as_mut() {
        modal.acknowledged = true;
    }
}

/// Ensure the failure modal is active and cancel any in-flight tactical input.
pub fn show(
    platform: &PlatformState,
    shell_controller: &mut DialogController,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    presentation: &mut MatchPresentationState,
    network_failure: &mut Option<NetworkFailureModal>,
) {
    if network_failure.is_none() {
        if let Some(failure) = sim_runtime
            .runtime()
            .and_then(|rt| rt.simulation.pending_network_failure())
        {
            log::error!("{failure}");
        }
        if let Some(failure) = sim_runtime
            .runtime()
            .and_then(|rt| rt.simulation.pending_network_interruption())
        {
            log::error!("{failure}");
        }
        *network_failure = Some(NetworkFailureModal::default());
        input.cancel_tactical_drag();
        input.clear_held_keys();
        crate::app::input::chrome_input::cancel(presentation);
    }
    shell_controller.ensure_active(DIALOG);
    platform.window.request_redraw();
}

/// Take an acknowledged failure dialog, returning `Some(wol_problem_line)` when
/// dismissed (with `Some(line)` if the host should hold a chat notice for WOL)
/// or `None` while still unacknowledged.
pub fn take_acknowledged(
    mods: &Mods,
    dialogs: &mut DialogController,
    sim_runtime: &SimHost,
    session_mode: SessionMode,
    frame_stopped: bool,
    network_failure: &mut Option<NetworkFailureModal>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    external_launch: bool,
) -> Option<Option<String>> {
    if !network_failure
        .as_ref()
        .is_some_and(|modal| modal.acknowledged)
    {
        return None;
    }
    let problem_line = chat_problem_line(
        mods,
        sim_runtime,
        session_mode,
        frame_stopped,
        process_assets,
        strings,
        external_launch,
    );
    *network_failure = None;
    if dialogs.top_id() == Some(DIALOG) {
        dialogs.pop();
    }
    Some(problem_line)
}

fn ok_rect(width: i32, height: i32) -> RectPx {
    message_box_parts(1, RectPx::new(0, 0, width, height)).button(0)
}

/// Whether OK currently shows pushed.
pub fn ok_pressed(shell_controller: &DialogController) -> bool {
    shell_controller.top_id() == Some(DIALOG) && dialog_page::pressed(shell_controller, control::OK)
}

pub fn key(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    dialogs: &mut DialogController,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    presentation: &mut MatchPresentationState,
    network_failure: &mut Option<NetworkFailureModal>,
    sounds: &mut UiSounds,
    event: &KeyEvent,
) {
    show(platform, dialogs, sim_runtime, input, presentation, network_failure);
    if let PhysicalKey::Code(code) = event.physical_key {
        if !event.state.is_pressed() {
            input.release_held_key(code);
        } else if !event.repeat
            && let Some(key) = crate::ui::shell::controller::gui_key(code, false)
        {
            route(
                renderer,
                screen,
                dialogs,
                network_failure,
                sounds,
                InputEvent::Key(key),
            );
        }
    }
}

fn pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    dialogs: &mut DialogController,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    presentation: &mut MatchPresentationState,
    network_failure: &mut Option<NetworkFailureModal>,
    sounds: &mut UiSounds,
    down: Option<bool>,
) {
    show(platform, dialogs, sim_runtime, input, presentation, network_failure);
    let (x, y) = input.cursor_px();
    route(
        renderer,
        screen,
        dialogs,
        network_failure,
        sounds,
        dialog_page::event_at(x, y, down),
    );
}

fn route(
    renderer: &RendererState,
    screen: &GameScreen,
    dialogs: &mut DialogController,
    network_failure: &mut Option<NetworkFailureModal>,
    sounds: &mut UiSounds,
    event: InputEvent,
) {
    let ok = ok_rect(
        renderer.render_width(screen) as i32,
        renderer.render_height(screen) as i32,
    );
    let events = network_failure
        .as_mut()
        .expect("shown modal")
        .input(dialogs, event, ok);
    dialog_page::take_cues(sounds, events);
}

pub fn cursor_moved(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    dialogs: &mut DialogController,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    presentation: &mut MatchPresentationState,
    network_failure: &mut Option<NetworkFailureModal>,
    sounds: &mut UiSounds,
) {
    pointer(
        platform,
        renderer,
        screen,
        dialogs,
        sim_runtime,
        input,
        presentation,
        network_failure,
        sounds,
        None,
    );
}

pub fn mouse(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    dialogs: &mut DialogController,
    sim_runtime: &SimHost,
    input: &mut MatchInputState,
    presentation: &mut MatchPresentationState,
    network_failure: &mut Option<NetworkFailureModal>,
    sounds: &mut UiSounds,
    button: MouseButton,
    pressed: bool,
) {
    if button == MouseButton::Left {
        pointer(
            platform,
            renderer,
            screen,
            dialogs,
            sim_runtime,
            input,
            presentation,
            network_failure,
            sounds,
            Some(pressed),
        );
    } else {
        show(platform, dialogs, sim_runtime, input, presentation, network_failure);
    }
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;

    #[test]
    fn checksum_stop_requires_the_shared_press_and_release_capture() {
        let mut controller = DialogController::default();
        controller.ensure_active(DIALOG);
        let mut modal = NetworkFailureModal::default();
        let rect = ok_rect(800, 600);
        let (x, y) = (rect.x + 1, rect.y + 1);
        let mut send = |modal: &mut NetworkFailureModal, x, y, down| {
            modal.input(&mut controller, dialog_page::event_at(x, y, down), rect);
        };
        send(&mut modal, x, y, None);
        send(&mut modal, x, y, Some(false));
        assert!(!modal.acknowledged);
        send(&mut modal, x, y, Some(true));
        send(&mut modal, 0, 0, Some(false));
        assert!(!modal.acknowledged);
        send(&mut modal, x, y, None);
        send(&mut modal, x, y, Some(true));
        send(&mut modal, x, y, Some(false));
        assert!(modal.acknowledged);
    }

    #[test]
    fn checksum_message_uses_the_shared_single_button_key_results() {
        use vera20k_gui::Key;
        for key in [Key::Enter, Key::Escape] {
            let mut controller = DialogController::default();
            controller.ensure_active(DIALOG);
            let mut modal = NetworkFailureModal::default();
            let ok = ok_rect(800, 600);
            modal.input(&mut controller, InputEvent::Key(Key::Tab), ok);
            assert!(!modal.acknowledged);
            modal.input(&mut controller, InputEvent::Key(key), ok);
            assert!(modal.acknowledged);
        }
    }

    #[test]
    fn start_mismatch_text_names_edited_original_art_without_launcher_fallback() {
        let mods = Mods::default();
        let sim_runtime = SimHost::without_drivers_for_test();
        let mut process_assets = ProcessAssets::new(
            vera20k_rules::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
            false,
        );
        let clean = start_mismatch_text(&mods, &sim_runtime, &process_assets, true);
        assert!(clean.contains(&crate::i18n::tr("VERA:RulesDifferOriginal")));
        assert!(clean.contains(&crate::i18n::tr("VERA:LauncherShowsMismatch")));

        process_assets.set_shipped_art_differs_for_test(Some(true));
        let edited = start_mismatch_text(&mods, &sim_runtime, &process_assets, true);
        assert!(edited.contains(&crate::i18n::tr("VERA:RulesChangeEditedArt")));
        assert!(edited.contains(&crate::i18n::tr("VERA:RulesFixEditedFiles")));
        assert!(!edited.contains(&crate::i18n::tr("VERA:RulesDifferOriginal")));
        assert!(!edited.contains(&crate::i18n::tr("VERA:LauncherShowsMismatch")));
    }
}
