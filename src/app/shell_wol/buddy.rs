//! The Buddy List runner `0x0079F140` (WOL mode 5) and `0x116`'s app
//! adapter. The runner lists the chat lobbies, leaves a channel it is in,
//! then loops on `0x116` (proc `0x0079E520`). Back returns to the mode in
//! `[0xA8B248]`; Create and Join end the dialog and run the lobby's Create
//! (`0x00789B60`) and Join (`0x00789960`) over the empty backdrop with the
//! runner's records ([`super::lobby`] with [`super::lobby::Runner::Buddy`]);
//! their stop paths and C2/C9 Back loop back to `0x116`. A buddy in a chat
//! lobby is joined by switching to mode 4. The model is
//! [`crate::ui::wol_buddy`]; the mirror is [`super::buddies`]. No RNG is
//! drawn on these paths.

use crate::app::frontend::shell_art::ShellArt;
use crate::app::shell_route::ShellRoute;
use crate::util::time::{Duration, Instant};

use super::WolPage;
use super::leaf::{self, Pointer};
use super::service;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::frontend::{shell_layout, shell_transition};
use crate::app::maps::Maps;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::online_steps::ClientStep;
use crate::app::shell_wol::WolVisit;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds, play_ui_sounds};
use crate::app::{App, AppState};
use crate::render::gpu::GpuContext;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::page::PageEvent;
use crate::ui::wol_buddy::*;
use crate::ui::wol_login::WolAccountGlobals;
use crate::ui::wol_shell::WolMode;
use vera20k_gui::NodeId;
use winit::keyboard::KeyCode;

/// `SetTimer(dlg, 0, 1000)`.
const TIMER_PERIOD: Duration = Duration::from_millis(1000);
/// Refresh `0x704` stays disabled for `SetTimer(dlg, 0x704, 3000)`.
const REFRESH_HOLD: Duration = Duration::from_millis(3000);

/// `0x116` while it runs: its children and its two timers.
#[derive(Debug, Clone)]
pub(crate) struct BuddyDialog {
    pub(crate) ui: WolBuddyPage,
    timer_at: Instant,
    refresh_at: Option<Instant>,
}

pub(crate) fn page(wol: Option<&WolVisit>) -> Option<&BuddyDialog> {
    match &wol?.page {
        WolPage::Buddy(dialog) => Some(dialog),
        _ => None,
    }
}

fn page_mut(wol: Option<&mut WolVisit>) -> Option<&mut BuddyDialog> {
    match &mut wol?.page {
        WolPage::Buddy(dialog) => Some(dialog),
        _ => None,
    }
}

pub(super) fn page_open(wol: Option<&WolVisit>) -> bool {
    page(wol).is_some()
}

pub(crate) fn layout(gpu: &GpuContext) -> WolBuddyLayout {
    shell_layout::on(gpu, WolBuddyLayout::new)
}

/// Builds and places `0x116`'s widgets; the root.
pub(crate) fn sync(
    wol: Option<&WolVisit>,
    dialogs: &mut DialogController,
    renderer: &RendererState,
) -> Option<NodeId> {
    let layout = layout(&renderer.gpu);
    let root = leaf::sync(
        dialogs,
        &renderer.bit_font,
        DIALOG,
        layout.page.scale,
        spec,
        |id| layout.rect_of(id),
    )?;
    // The painter's nodes, found once the tree is built.
    if let Some(dialog) = page(wol) {
        dialog.ui.nodes(dialogs.gui(), root);
    }
    Some(root)
}

/// Shows the page in its widgets (under `0x115` too).
fn present(
    wol: Option<&WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    renderer: &RendererState,
) {
    let unknown = strings.text(UNKNOWN_STATS_KEY);
    sync(wol, dialogs, renderer);
    let image = layout(&renderer.gpu).rect_of(crate::ui::wol_buddy::OBSERVER_IMAGE);
    let Some(root) = dialogs.root_in(DIALOG) else {
        return;
    };
    // The observer image 0x75F toggles on a press anywhere on it.
    let gui = dialogs.gui_mut();
    let hit = vera20k_gui::Value::Rect(image.unwrap_or_default());
    crate::ui::shell::page::set(
        gui,
        root,
        crate::ui::wol_buddy::OBSERVER_IMAGE,
        vera20k_gui::Prop::HitRect,
        hit,
    );
    if let Some(WolPage::Buddy(dialog)) = wol.map(|visit| &visit.page) {
        dialog.ui.present(dialogs.gui_mut(), root, &unknown);
    }
}

/// The lobby list arrived: the dialog loop starts. Step 3 leaves the
/// channel in `[0xB77DD0]` first (`WOL:LeavingChannel`); no entry here is
/// in one, since the lobby's Buddy List left its channel (API+0x24) and the
/// welcome and `0x114` have none, so that wait is not modelled.
pub(super) fn lobbies_listed(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    window: &crate::app::state::PlatformWindow,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
) {
    open_dialog(
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        window,
        process_assets,
        strings,
        renderer,
        options_profile,
    );
}

/// The dialog loop (`0x0079F312`): the art, then `0x116` and its init
/// (`0x0079E62D..0x0079E7FE`): the mirror restarts and the 1000 ms timer
/// runs. The rows wait for the buddy list.
pub(super) fn open_dialog(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    window: &crate::app::state::PlatformWindow,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
) {
    super::lobby::buddy_dialog_opens(frontend.wol.as_mut());
    let observer = frontend.multiplayer_shell_runtime.lan_observer();
    let Some(visit) = frontend.wol.as_mut() else {
        return;
    };
    visit.page = WolPage::Buddy(Box::new(BuddyDialog {
        ui: WolBuddyPage::new(observer),
        timer_at: Instant::now() + TIMER_PERIOD,
        refresh_at: None,
    }));
    frontend.chrome.set_shell_route(ShellRoute::Wol);
    let _ = crate::app::shell_skirmish::ensure_skirmish_shell_chrome(renderer, shell_art, process_assets, options_profile);
    super::leaf::open_art(&mut frontend.wol_art, shell_layout, process_assets, renderer, DIALOG);
    dialogs.reset_to(DIALOG);
    super::buddies::restart(frontend.wol.as_mut(), &mut frontend.wol_buddies);
    present(frontend.wol.as_ref(), dialogs, strings, renderer);
    window.request_redraw();
}

/// `0x116` has ended (`0x00622720`) and its art is released (`0x0072C0B0`):
/// the runner continues over the empty backdrop.
pub(super) fn dialog_ended(frontend: &mut FrontendState, dialogs: &mut DialogController) {
    if let Some(visit) = frontend.wol.as_mut() {
        visit.page = WolPage::Lobby;
    }
    super::page::close_received(frontend.wol.as_mut(), dialogs);
    super::leaf::free_art(&mut frontend.wol_art, DIALOG);
    frontend.chrome.set_shell_route(ShellRoute::Wol);
}

/// The stop paths of Create and Join (`0x0079F4D7`), a failed or refused
/// Join and C2/C9 Back: back to the dialog loop.
/// RESIDUAL: Create's stop path shows a set `[0xB77AD0]` in a box first;
/// no path here leaves one set.
pub(crate) fn stopped(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
) {
    if frontend.chrome.shell_route() == ShellRoute::NetworkSetup {
        let session_mode = match_state.session_mode();
        crate::app::shell_network_setup::abandon_for_wol_runner(
            shell_art,
            frontend.wol.as_ref(),
            &mut frontend.multiplayer_shell_runtime,
            &mut frontend.multiplayer_setup,
            &mut frontend.network_setup_protocol,
            &mut frontend.skirmish_shell_state,
            shell_layout,
            maps,
            &mut match_state.lan_service,
            &mut match_state.session,
            session_mode,
        );
    }
    dialog_ended(frontend, dialogs);
    super::lobby::buddy_runner_resumes(frontend.wol.as_mut());
    open_dialog(
        shell_art,
        frontend,
        dialogs,
        shell_layout,
        window,
        process_assets,
        strings,
        renderer,
        options_profile,
    );
}

/// The runner returned 0 with mode 5: `WOL_Main` takes the return mode and
/// clears it (`0x0077B491..0x0077B4A6`). Mode 4 keeps the login and runs
/// the custom lobby; mode 6 is My Information's driver; mode 0 is the
/// welcome. The runner that follows is the returned step.
#[must_use]
fn returned(
    frontend: &mut FrontendState,
    session: &mut MatchSession,
    audio: &mut AppAudioRuntime,
) -> Option<ClientStep> {
    super::leaf::free_art(&mut frontend.wol_art, DIALOG);
    let visit = frontend.wol.as_mut()?;
    let mode = visit.return_mode.take();
    super::lobby::drop_runner(frontend.wol.as_mut());
    match mode {
        Some(WolMode::CustomMatch) => Some(ClientStep::Now(Box::new(super::reopen_lobby))),
        Some(WolMode::MyInformation) => {
            if let Some(visit) = frontend.wol.as_mut() {
                visit.mode = Some(WolMode::MyInformation);
                visit.page = WolPage::Backdrop { wait: None };
            }
            super::apply_wol_preferences(frontend, audio);
            Some(ClientStep::Now(Box::new(service::begin_my_information)))
        }
        _ => {
            session.leave_network();
            Some(ClientStep::Now(Box::new(App::reopen_wol_welcome)))
        }
    }
}

/// `0x116`'s teardown has run with the button that ended it. Back's
/// runner and Join's slide are the returned step.
#[must_use]
pub(crate) fn commit_close(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
    control: u16,
) -> Option<ClientStep> {
    match control {
        // 0x0079FB06: back to the lobby rejoins its lobby whatever its
        // population.
        BACK => {
            if let Some(visit) = frontend.wol.as_mut()
                && visit.return_mode == Some(WolMode::CustomMatch)
            {
                visit.lobby_joined_before = false;
            }
            returned(frontend, &mut match_state.session, audio)
        }
        CREATE => {
            dialog_ended(frontend, dialogs);
            super::lobby::begin_create(
                shell_art,
                frontend,
                dialogs,
                strings,
                renderer,
                options_profile,
            );
            None
        }
        JOIN => join_selected(
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            maps,
            window,
            match_state,
            shell_rules,
            process_assets,
            strings,
            renderer,
            options_profile,
            audio,
        ),
        _ => {
            dialog_ended(frontend, dialogs);
            open_dialog(
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                window,
                process_assets,
                strings,
                renderer,
                options_profile,
            );
            None
        }
    }
}

/// Join (`0x0079F566`) for `[0xB76E24]` with its record and status; the
/// runner or the join's slide is the returned step.
#[must_use]
fn join_selected(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
) -> Option<ClientStep> {
    dialog_ended(frontend, dialogs);
    let rules_source =
        crate::app::shell_rules::RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen());
    let buddies = &frontend.wol_buddies;
    let name = buddies.selected().to_owned();
    let status = buddies.status(&name);
    let Some(channel) = buddies.channel(&name).cloned().filter(|_| !name.is_empty()) else {
        open_dialog(
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            window,
            process_assets,
            strings,
            renderer,
            options_profile,
        );
        return None;
    };
    match status {
        // 0x0079FA75: mode 4 through the return mode; the buddy's chat
        // lobby, when listed, is the one the picker rejoins.
        Some(4) => {
            let listed = super::lobby::lobbies(frontend.wol.as_ref())
                .iter()
                .any(|lobby| {
                    crate::util::native_string::crt_strcmpi(&lobby.name, &channel.name).is_eq()
                });
            if listed {
                frontend.wol_lobby_globals.set_lobby_number(
                    channel
                        .name
                        .get(crate::ui::wol_lobby::LOBBY_PREFIX.len()..)
                        .map(crate::rules::ini_value::crt_atoi)
                        .unwrap_or_default(),
                );
            }
            if let Some(visit) = frontend.wol.as_mut() {
                visit.return_mode = Some(WolMode::CustomMatch);
                if listed {
                    visit.lobby_joined_before = false;
                }
            }
            returned(frontend, &mut match_state.session, audio)
        }
        Some(5) => game_listed(
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            maps,
            window,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            renderer,
            options_profile,
            &channel.name,
            false,
        ),
        _ => {
            open_dialog(
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                window,
                process_assets,
                strings,
                renderer,
                options_profile,
            );
            None
        }
    }
}

/// A buddy's game is searched in the game list (`strcmpi`): found, the
/// lobby's Join runs (its slide is the returned step); missing the first
/// time, the list is asked again; missing again (`again`), the loop goes on
/// without a box.
#[must_use]
pub(super) fn game_listed(
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    maps: &Maps,
    window: &crate::app::state::PlatformWindow,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
    name: &str,
    again: bool,
) -> Option<ClientStep> {
    let game = super::lobby::games(frontend.wol.as_ref())
        .iter()
        .find(|game| crate::util::native_string::crt_strcmpi(&game.name, name).is_eq())
        .cloned();
    match (game, again) {
        (Some(game), _) => super::lobby::buddy_join(
            shell_art,
            frontend,
            dialogs,
            shell_layout,
            maps,
            window,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            renderer,
            options_profile,
            game,
        ),
        (None, false) => {
            super::lobby::buddy_find_game(frontend, dialogs, strings, name.to_owned());
            None
        }
        (None, true) => {
            log::debug!("WOL Buddy List Join: no game {name} (Find Channel by name failed)");
            open_dialog(
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                window,
                process_assets,
                strings,
                renderer,
                options_profile,
            );
            None
        }
    }
}

fn texts(wol: Option<&WolVisit>, strings: &Strings) -> BuddyTexts {
    let [
        find_disabled,
        offline,
        online,
        playing,
        quick_matching,
        unknown,
    ] = BuddyTexts::KEYS.map(|key| strings.text(key));
    BuddyTexts {
        find_disabled,
        offline,
        online,
        playing,
        quick_matching,
        unknown,
        lobby_names: super::lobby::base_names(wol, strings),
    }
}

/// The mirror changed: an open `0x116` rebuilds its rows (`0x0079AF10`);
/// after the buddy list Refresh is enabled again (`KillTimer(0x704)`).
pub(super) fn buddies_changed(
    mut wol: Option<&mut WolVisit>,
    buddies: &super::buddies::WolBuddies,
    lobby_globals: &super::lobby::WolLobbyGlobals,
    runtime: &crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
    list_arrived: bool,
) {
    if !page_open(wol.as_deref()) {
        return;
    }
    rows(wol.as_deref_mut(), buddies, lobby_globals, runtime, strings);
    if list_arrived && let Some(dialog) = page_mut(wol.as_deref_mut()) {
        dialog.refresh_at = None;
        dialog.ui.set_enabled(REFRESH, true);
    }
    present(wol.as_deref(), dialogs, strings, renderer);
    window.request_redraw();
}

/// `0x0079AF10`: every buddy's row, the selection found again, then the
/// enables and statistics.
fn rows(
    mut wol: Option<&mut WolVisit>,
    buddies: &super::buddies::WolBuddies,
    lobby_globals: &super::lobby::WolLobbyGlobals,
    runtime: &crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    strings: &Strings,
) {
    let texts = texts(wol.as_deref(), strings);
    let games = super::lobby::games(wol.as_deref());
    let rows: Vec<WolBuddyRow> = buddies
        .names()
        .iter()
        .map(|name| {
            buddy_row(
                name,
                buddies.status(name),
                buddies.channel(name),
                games,
                &texts,
            )
        })
        .collect();
    let selected = buddies.selected().to_owned();
    if let Some(dialog) = page_mut(wol.as_deref_mut()) {
        dialog.ui.update_rows(rows, &selected);
    }
    enables(wol, buddies, lobby_globals, runtime, strings);
}

/// The Remove, Join and Page enables, then `0x0079C040`.
fn enables(
    mut wol: Option<&mut WolVisit>,
    buddies: &super::buddies::WolBuddies,
    lobby_globals: &super::lobby::WolLobbyGlobals,
    runtime: &crate::app::frontend::skirmish_session::MultiplayerShellRuntime,
    strings: &Strings,
) {
    let observer = runtime.lan_observer();
    let games = super::lobby::games(wol.as_deref());
    let selected = buddies.selected();
    let status = buddies.status(selected);
    let join = join_enabled(
        selected,
        status,
        buddies.channel(selected),
        games,
        observer,
        super::lobby::squad_id(wol.as_deref()),
    );
    let page = page_enabled(selected, status);
    let remove = !selected.is_empty();
    if let Some(dialog) = page_mut(wol.as_deref_mut()) {
        dialog.ui.set_enables(remove, join, page);
    }
    stats(wol, buddies, lobby_globals, strings);
}

/// The ladder sink while `0x116` is open: `0x0079C040`.
pub(super) fn stats_changed(
    mut wol: Option<&mut WolVisit>,
    buddies: &super::buddies::WolBuddies,
    lobby_globals: &super::lobby::WolLobbyGlobals,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
) {
    if page_open(wol.as_deref()) {
        stats(wol.as_deref_mut(), buddies, lobby_globals, strings);
        present(wol.as_deref(), dialogs, strings, renderer);
        window.request_redraw();
    }
}

/// `0x0079C040`: no selection empties the heading and statistics;
/// otherwise `GUI:UserProfileLabel` names the buddy and the ladder table
/// (by lowered name) gives the five values, or `GUI:UnknownStats`.
fn stats(
    wol: Option<&mut WolVisit>,
    buddies: &super::buddies::WolBuddies,
    lobby_globals: &super::lobby::WolLobbyGlobals,
    strings: &Strings,
) {
    use crate::assets::csf_file::{CsfArg, format_csf};
    let selected = buddies.selected().to_owned();
    let texts = if selected.is_empty() {
        [HEADING]
            .into_iter()
            .chain(STATS)
            .map(|id| (id, String::new()))
            .collect()
    } else {
        let heading = format_csf(
            &strings.text("GUI:UserProfileLabel"),
            &[CsfArg::Str(&selected)],
        );
        let record = lobby_globals.ladder().get(&selected.to_ascii_lowercase());
        let values = match record {
            Some(record) => [
                record.wins,
                record.losses,
                record.disconnects,
                record.rank,
                record.points,
            ]
            .map(|value| value.to_string()),
            None => std::array::from_fn(|_| strings.text(UNKNOWN_STATS_KEY)),
        };
        std::iter::once((HEADING, heading))
            .chain(STATS.into_iter().zip(values))
            .collect()
    };
    if let Some(dialog) = page_mut(wol) {
        dialog.ui.texts = Some(texts);
    }
}

fn local_nickname(account: &crate::app::frontend::online_owners::WolAccountOwner) -> String {
    account.nickname().to_owned()
}

fn apply(state: &mut AppState, action: WolBuddyAction) {
    match action {
        WolBuddyAction::End(control) => {
            App::leave_shell_dialog(
                state,
                shell_transition::ShellSlideKind::WolBuddyList,
                move |state| {
                    let step = crate::app::shell_wol::buddy::commit_close(
                        &mut state.shell_art,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &state.maps,
                        &state.platform.window,
                        &mut state.match_state,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &state.renderer,
                        &state.settings,
                        &mut state.audio,
                        control,
                    );
                    if let Some(step) = step {
                        App::apply_step(state, step);
                    }
                },
            );
        }
        WolBuddyAction::Select(name) => {
            state.frontend.wol_buddies.set_selected(name);
            enables(
                state.frontend.wol.as_mut(),
                &state.frontend.wol_buddies,
                &state.frontend.wol_lobby_globals,
                &state.frontend.multiplayer_shell_runtime,
                &state.strings,
            );
        }
        WolBuddyAction::Page => super::page::open_received_modal(
            state.frontend.wol.as_mut(),
            &state.frontend.wol_buddies,
            &mut state.dialogs,
            &state.platform.window,
            &state.renderer,
        ),
        WolBuddyAction::OpenAdd => {
            if let Some(dialog) = page_mut(state.frontend.wol.as_mut()) {
                dialog.ui.add = Some(WolAddBuddy);
            }
            // 0x115 runs over 0x116, which keeps its list but loses the
            // pointer: no hover, so no status help, while the box is up.
            let controller = &mut state.dialogs;
            controller.drop_pointer_in(DIALOG);
            controller.push(ADD_DIALOG);
            if sync_add(&mut state.dialogs, &state.renderer).is_some() {
                leaf::focus(&mut state.dialogs, ADD_DIALOG, Some(NAME));
            }
        }
        WolBuddyAction::Add(name) => {
            close_add(&mut state.frontend, &mut state.dialogs);
            let local = local_nickname(&state.frontend.wol_account);
            if state.frontend.wol_buddies.valid_new(&name, &local) {
                super::buddies::add(
                    state.frontend.wol.as_mut(),
                    &mut state.frontend.wol_buddies,
                    name,
                );
            }
            rows(
                state.frontend.wol.as_mut(),
                &state.frontend.wol_buddies,
                &state.frontend.wol_lobby_globals,
                &state.frontend.multiplayer_shell_runtime,
                &state.strings,
            );
        }
        WolBuddyAction::CloseAdd => {
            close_add(&mut state.frontend, &mut state.dialogs);
            rows(
                state.frontend.wol.as_mut(),
                &state.frontend.wol_buddies,
                &state.frontend.wol_lobby_globals,
                &state.frontend.multiplayer_shell_runtime,
                &state.strings,
            );
        }
        WolBuddyAction::Remove(name) => {
            super::buddies::remove(
                state.frontend.wol.as_mut(),
                &mut state.frontend.wol_buddies,
                &name,
            );
            state.frontend.wol_buddies.clear_selected();
            if let Some(dialog) = page_mut(state.frontend.wol.as_mut()) {
                dialog.ui.delete_row(&name);
            }
            rows(
                state.frontend.wol.as_mut(),
                &state.frontend.wol_buddies,
                &state.frontend.wol_lobby_globals,
                &state.frontend.multiplayer_shell_runtime,
                &state.strings,
            );
        }
        WolBuddyAction::Refresh => {
            super::buddies::refresh(state.frontend.wol.as_mut(), &mut state.frontend.wol_buddies);
            if let Some(dialog) = page_mut(state.frontend.wol.as_mut()) {
                dialog.refresh_at = Some(Instant::now() + REFRESH_HOLD);
            }
        }
        WolBuddyAction::Observer(observer) => state
            .frontend
            .multiplayer_shell_runtime
            .set_lan_observer(observer),
    }
    present(
        state.frontend.wol.as_ref(),
        &mut state.dialogs,
        &state.strings,
        &state.renderer,
    );
    state.frontend.chrome.status_line_mut().repaint();
    state.platform.window.request_redraw();
}

/// `0x115`'s modal loop ends; `0x116` is current again.
fn close_add(frontend: &mut FrontendState, dialogs: &mut DialogController) {
    if let Some(dialog) = page_mut(frontend.wol.as_mut()) {
        dialog.ui.add = None;
    }
    let controller = dialogs;
    if controller.top_id() == Some(ADD_DIALOG) {
        controller.pop();
    }
    controller.ensure_active(DIALOG);
}

/// Builds and places `0x115`'s widgets (the box's retail pixels); its
/// NewEdit keeps its caret in view (`0x00623880`).
fn sync_add(controller: &mut DialogController, renderer: &RendererState) -> Option<NodeId> {
    let (width, height) = (
        renderer.gpu.config().width as i32,
        renderer.gpu.config().height as i32,
    );
    let layout = crate::ui::shell::modal::wol_add_buddy_layout(width, height);
    leaf::sync(
        controller,
        &renderer.bit_font,
        ADD_DIALOG,
        crate::ui::shell::geom::RETAIL_SCALE,
        add_spec,
        |id| layout.rect_of(id),
    )
}

fn add_open(wol: Option<&WolVisit>) -> bool {
    page(wol).is_some_and(|dialog| dialog.ui.add.is_some())
}

pub(super) fn cursor_moved(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    match_state: &MatchState,
    renderer: &RendererState,
    sounds: &mut UiSounds,
) {
    if add_open(frontend.wol.as_ref()) {
        sync_add(dialogs, renderer);
    } else {
        sync(frontend.wol.as_ref(), dialogs, renderer);
    }
    leaf::pointer(
        frontend.chrome.status_line_mut(),
        dialogs,
        window,
        match_state.input.cursor_px(),
        sounds,
        Pointer::Move,
    );
}

pub(super) fn mouse(state: &mut AppState, pressed: bool) {
    if shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit) {
        return;
    }
    let at = if pressed { Pointer::Down } else { Pointer::Up };
    if add_open(state.frontend.wol.as_ref()) {
        sync_add(&mut state.dialogs, &state.renderer);
        let mut sounds = UiSounds::default();
        let events = leaf::pointer(
            state.frontend.chrome.status_line_mut(),
            &mut state.dialogs,
            &state.platform.window,
            state.match_state.input.cursor_px(),
            &mut sounds,
            at,
        );
        play_ui_sounds(
            crate::app::shell_rules::active_rules(
                crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                ),
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        for event in events {
            if let PageEvent::Activated(id) = event
                && let Some(action) = WolAddBuddy::activate(&mut state.dialogs, id)
            {
                apply(state, action);
            }
        }
        return;
    }
    if sync(state.frontend.wol.as_ref(), &mut state.dialogs, &state.renderer).is_none() {
        return;
    }
    present(
        state.frontend.wol.as_ref(),
        &mut state.dialogs,
        &state.strings,
        &state.renderer,
    );
    let mut sounds = UiSounds::default();
    let events = leaf::pointer(
        state.frontend.chrome.status_line_mut(),
        &mut state.dialogs,
        &state.platform.window,
        state.match_state.input.cursor_px(),
        &mut sounds,
        at,
    );
    play_ui_sounds(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
        state.process_assets.audio_catalog(),
        &mut state.audio.sfx_player,
        sounds,
    );
    for event in events {
        let Some(ui) = page_mut(state.frontend.wol.as_mut()).map(|dialog| &mut dialog.ui) else {
            return;
        };
        let (action, doubled) = match event {
            PageEvent::Cue(cue) => {
                play_ui_sounds(
                    crate::app::shell_rules::active_rules(
                        crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        ),
                        &state.shell_rules,
                        state.match_state.sim_runtime.rules(),
                    ),
                    state.process_assets.audio_catalog(),
                    &mut state.audio.sfx_player,
                    UiSound::from(cue).into(),
                );
                continue;
            }
            // LBN_SELCHANGE runs first, then LBN_DBLCLK.
            PageEvent::Selected(LIST, row) => (ui.select(row as usize), false),
            PageEvent::DoubleClicked(LIST, row) => (ui.select(row as usize), true),
            PageEvent::Toggled(id, _) | PageEvent::Activated(id) => (ui.activate(id), false),
            _ => continue,
        };
        if doubled {
            play_ui_sounds(
                crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                ),
                state.process_assets.audio_catalog(),
                &mut state.audio.sfx_player,
                UiSound::GenericClick.into(),
            );
        }
        if let Some(action) = action {
            apply(state, action);
        }
        if doubled {
            double_click(state);
        }
    }
    present(
        state.frontend.wol.as_ref(),
        &mut state.dialogs,
        &state.strings,
        &state.renderer,
    );
}

/// `LBN_DBLCLK` (`0x0079EB52`) after the selection.
fn double_click(state: &mut AppState) {
    let enabled = page(state.frontend.wol.as_ref())
        .map(|dialog| (dialog.ui.enabled(JOIN), dialog.ui.enabled(PAGE_BUTTON)));
    let Some((join, page_enabled)) = enabled else {
        return;
    };
    let action = page_mut(state.frontend.wol.as_mut())
        .and_then(|dialog| dialog.ui.double_click(join, page_enabled));
    if let Some(action) = action {
        apply(state, action);
    }
}

/// Keys reach only `0x115`'s edit while it runs.
pub(super) fn key_press(state: &mut AppState, code: Option<KeyCode>, text: Option<&str>) {
    if shell_transition::blocks_shell_input(&state.frontend.slide_context(), &state.exit) {
        return;
    }
    let local = local_nickname(&state.frontend.wol_account);
    let names = state.frontend.wol_buddies.names().to_vec();
    let valid = |name: &str| super::buddies::valid_new_buddy(&names, name, &local);
    let shift = state.platform.modifiers.live().shift_key();
    let event = crate::ui::shell::controller::gui_input(code, shift, text);
    let Some(event) = event.filter(|_| add_open(state.frontend.wol.as_ref())) else {
        return;
    };
    if let Some(action) = WolAddBuddy::input(&mut state.dialogs, event, &valid) {
        apply(state, action);
    }
    sync_add(&mut state.dialogs, &state.renderer);
}

/// `0x116`'s timers (the 1000 ms status refresh and Refresh's 3000 ms
/// hold) and the list's scroll repeats.
pub(super) fn poll(
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
) -> Option<Instant> {
    let now = Instant::now();
    let dialog = page_mut(frontend.wol.as_mut())?;
    let mut tick = false;
    if now >= dialog.timer_at {
        dialog.timer_at = now + TIMER_PERIOD;
        tick = true;
    }
    let reenabled = dialog.refresh_at.is_some_and(|at| now >= at);
    if reenabled {
        dialog.refresh_at = None;
        dialog.ui.set_enabled(REFRESH, true);
    }
    let deadlines = [
        Some(dialog.timer_at),
        dialog.refresh_at,
        leaf::poll(dialogs, window, true),
    ];
    if tick {
        super::buddies::timer(frontend.wol.as_mut(), &mut frontend.wol_buddies, now);
    }
    if reenabled {
        present(frontend.wol.as_ref(), dialogs, strings, renderer);
        window.request_redraw();
    }
    deadlines.into_iter().flatten().min()
}
