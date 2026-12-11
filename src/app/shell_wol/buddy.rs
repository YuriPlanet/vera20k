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

use super::leaf::{self, Pointer};
use super::service;
use super::{WolEffects, WolPage, WolRuntime, WolShellOwners, WolSlide, WolVisit};
use crate::app::frontend::online_owners::{WolAccountOwner, WolArtOwner};
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::shell_route::ShellRoute;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::render::gpu::GpuContext;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::page::PageEvent;
use crate::ui::shell::static_reveal::PresentedKind1Static;
use crate::ui::wol_buddy::*;
use crate::ui::wol_shell::WolMode;
use crate::util::time::{Duration, Instant};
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
pub(super) fn lobbies_listed(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>) {
    open_dialog(
        rt.shell_art,
        owners.chrome,
        owners.wol.as_mut(),
        owners.wol_art,
        owners.wol_buddies,
        owners.multiplayer_shell_runtime,
        rt.dialogs,
        rt.shell_layout,
        &rt.platform.window,
        rt.process_assets,
        rt.strings,
        rt.renderer,
        rt.settings,
    );
}

/// The dialog loop (`0x0079F312`): the art, then `0x116` and its init
/// (`0x0079E62D..0x0079E7FE`): the mirror restarts and the 1000 ms timer
/// runs. The rows wait for the buddy list.
pub(super) fn open_dialog(
    shell_art: &mut ShellArt,
    chrome: &mut ShellChromeOwner,
    mut wol: Option<&mut WolVisit>,
    wol_art: &mut WolArtOwner,
    wol_buddies: &mut super::buddies::WolBuddies,
    multiplayer_shell_runtime: &MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    window: &crate::app::state::PlatformWindow,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
) {
    super::lobby::buddy_dialog_opens(wol.as_deref_mut());
    let observer = multiplayer_shell_runtime.lan_observer();
    let Some(visit) = wol.as_deref_mut() else {
        return;
    };
    visit.page = WolPage::Buddy(Box::new(BuddyDialog {
        ui: WolBuddyPage::new(observer),
        timer_at: Instant::now() + TIMER_PERIOD,
        refresh_at: None,
    }));
    chrome.set_shell_route(ShellRoute::Wol);
    let _ = crate::app::shell_skirmish::ensure_skirmish_shell_chrome(
        renderer,
        shell_art,
        process_assets,
        options_profile,
    );
    super::leaf::open_art(wol_art, shell_layout, process_assets, renderer, DIALOG);
    dialogs.reset_to(DIALOG);
    super::buddies::restart(wol.as_deref_mut(), wol_buddies);
    present(wol.as_deref(), dialogs, strings, renderer);
    window.request_redraw();
}

/// `0x116` has ended (`0x00622720`) and its art is released (`0x0072C0B0`):
/// the runner continues over the empty backdrop.
pub(super) fn dialog_ended(
    chrome: &mut ShellChromeOwner,
    mut wol: Option<&mut WolVisit>,
    wol_art: &mut WolArtOwner,
    dialogs: &mut DialogController,
) {
    if let Some(visit) = wol.as_deref_mut() {
        visit.page = WolPage::Lobby;
    }
    super::page::close_received(wol, dialogs);
    super::leaf::free_art(wol_art, DIALOG);
    chrome.set_shell_route(ShellRoute::Wol);
}

/// The stop paths of Create and Join (`0x0079F4D7`), a failed or refused
/// Join and C2/C9 Back: back to the dialog loop.
/// RESIDUAL: Create's stop path shows a set `[0xB77AD0]` in a box first;
/// no path here leaves one set.
pub(crate) fn stopped(owners: &mut WolShellOwners<'_>, rt: &mut WolRuntime<'_>) {
    if owners.chrome.shell_route() == ShellRoute::NetworkSetup {
        crate::app::shell_network_setup::abandon_for_wol_runner(
            rt.shell_art,
            owners.wol.as_ref(),
            owners.multiplayer_shell_runtime,
            owners.multiplayer_setup,
            owners.network_setup_protocol,
            owners.skirmish_shell_state,
            rt.shell_layout,
            rt.maps,
            rt.lan_service,
            rt.session,
            rt.session_mode,
        );
    }
    dialog_ended(owners.chrome, owners.wol.as_mut(), owners.wol_art, rt.dialogs);
    super::lobby::buddy_runner_resumes(owners.wol.as_mut());
    open_dialog(
        rt.shell_art,
        owners.chrome,
        owners.wol.as_mut(),
        owners.wol_art,
        owners.wol_buddies,
        owners.multiplayer_shell_runtime,
        rt.dialogs,
        rt.shell_layout,
        &rt.platform.window,
        rt.process_assets,
        rt.strings,
        rt.renderer,
        rt.settings,
    );
}

/// The runner returned 0 with mode 5: `WOL_Main` takes the return mode and
/// clears it (`0x0077B491..0x0077B4A6`). Mode 4 keeps the login and runs
/// the custom lobby; mode 6 is My Information's driver; mode 0 is the
/// welcome.
fn returned(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    super::leaf::free_art(owners.wol_art, DIALOG);
    let Some(visit) = owners.wol.as_mut() else {
        return;
    };
    let mode = visit.return_mode.take();
    super::lobby::drop_runner(owners.wol.as_mut());
    match mode {
        Some(WolMode::CustomMatch) => super::reopen_lobby(owners, rt, effects),
        Some(WolMode::MyInformation) => {
            if let Some(visit) = owners.wol.as_mut() {
                visit.mode = Some(WolMode::MyInformation);
                visit.page = WolPage::Backdrop { wait: None };
            }
            super::apply_wol_preferences(owners.wol.as_mut(), owners.wol_preferences, rt.audio);
            service::begin_my_information(owners, rt, effects);
        }
        _ => {
            rt.session.leave_network();
            super::reopen_wol_welcome(owners, rt, effects);
        }
    }
}

/// `0x116`'s teardown has run with the button that ended it.
pub(crate) fn commit_close(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    control: u16,
) {
    match control {
        // 0x0079FB06: back to the lobby rejoins its lobby whatever its
        // population.
        BACK => {
            if let Some(visit) = owners.wol.as_mut()
                && visit.return_mode == Some(WolMode::CustomMatch)
            {
                visit.lobby_joined_before = false;
            }
            returned(owners, rt, effects);
        }
        CREATE => {
            dialog_ended(owners.chrome, owners.wol.as_mut(), owners.wol_art, rt.dialogs);
            super::lobby::begin_create(owners, rt);
        }
        JOIN => join_selected(owners, rt, effects),
        _ => {
            dialog_ended(owners.chrome, owners.wol.as_mut(), owners.wol_art, rt.dialogs);
            open_dialog(
                rt.shell_art,
                owners.chrome,
                owners.wol.as_mut(),
                owners.wol_art,
                owners.wol_buddies,
                owners.multiplayer_shell_runtime,
                rt.dialogs,
                rt.shell_layout,
                &rt.platform.window,
                rt.process_assets,
                rt.strings,
                rt.renderer,
                rt.settings,
            );
        }
    }
}

/// Join (`0x0079F566`) for `[0xB76E24]` with its record and status.
fn join_selected(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
) {
    dialog_ended(owners.chrome, owners.wol.as_mut(), owners.wol_art, rt.dialogs);
    let buddies = &*owners.wol_buddies;
    let name = buddies.selected().to_owned();
    let status = buddies.status(&name);
    let Some(channel) = buddies.channel(&name).cloned().filter(|_| !name.is_empty()) else {
        open_dialog(
            rt.shell_art,
            owners.chrome,
            owners.wol.as_mut(),
            owners.wol_art,
            owners.wol_buddies,
            owners.multiplayer_shell_runtime,
            rt.dialogs,
            rt.shell_layout,
            &rt.platform.window,
            rt.process_assets,
            rt.strings,
            rt.renderer,
            rt.settings,
        );
        return;
    };
    match status {
        // 0x0079FA75: mode 4 through the return mode; the buddy's chat
        // lobby, when listed, is the one the picker rejoins.
        Some(4) => {
            let listed = super::lobby::lobbies(owners.wol.as_ref())
                .iter()
                .any(|lobby| {
                    crate::util::native_string::crt_strcmpi(&lobby.name, &channel.name).is_eq()
                });
            if listed {
                owners.wol_lobby_globals.set_lobby_number(
                    channel
                        .name
                        .get(crate::ui::wol_lobby::LOBBY_PREFIX.len()..)
                        .map(crate::rules::ini_value::crt_atoi)
                        .unwrap_or_default(),
                );
            }
            if let Some(visit) = owners.wol.as_mut() {
                visit.return_mode = Some(WolMode::CustomMatch);
                if listed {
                    visit.lobby_joined_before = false;
                }
            }
            returned(owners, rt, effects);
        }
        Some(5) => game_listed(owners, rt, effects, &channel.name, false),
        _ => {
            open_dialog(
                rt.shell_art,
                owners.chrome,
                owners.wol.as_mut(),
                owners.wol_art,
                owners.wol_buddies,
                owners.multiplayer_shell_runtime,
                rt.dialogs,
                rt.shell_layout,
                &rt.platform.window,
                rt.process_assets,
                rt.strings,
                rt.renderer,
                rt.settings,
            );
        }
    }
}

/// A buddy's game is searched in the game list (`strcmpi`): found, the
/// lobby's Join runs; missing the first time, the list is asked again;
/// missing again (`again`), the loop goes on without a box.
pub(super) fn game_listed(
    owners: &mut WolShellOwners<'_>,
    rt: &mut WolRuntime<'_>,
    effects: &mut WolEffects,
    name: &str,
    again: bool,
) {
    let game = super::lobby::games(owners.wol.as_ref())
        .iter()
        .find(|game| crate::util::native_string::crt_strcmpi(&game.name, name).is_eq())
        .cloned();
    match (game, again) {
        (Some(game), _) => super::lobby::buddy_join(owners, rt, effects, game),
        (None, false) => {
            super::lobby::buddy_find_game(
                owners.wol.as_mut(),
                rt.dialogs,
                rt.strings,
                name.to_owned(),
            );
        }
        (None, true) => {
            log::debug!("WOL Buddy List Join: no game {name} (Find Channel by name failed)");
            open_dialog(
                rt.shell_art,
                owners.chrome,
                owners.wol.as_mut(),
                owners.wol_art,
                owners.wol_buddies,
                owners.multiplayer_shell_runtime,
                rt.dialogs,
                rt.shell_layout,
                &rt.platform.window,
                rt.process_assets,
                rt.strings,
                rt.renderer,
                rt.settings,
            );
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

fn local_nickname(account: &WolAccountOwner) -> String {
    account.nickname().to_owned()
}

fn apply(
    mut wol: Option<&mut WolVisit>,
    wol_account: &WolAccountOwner,
    wol_buddies: &mut super::buddies::WolBuddies,
    wol_lobby_globals: &super::lobby::WolLobbyGlobals,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
    effects: &mut WolEffects,
    action: WolBuddyAction,
) {
    match action {
        WolBuddyAction::End(control) => {
            effects.slide = Some(WolSlide::BuddyClose(control));
        }
        WolBuddyAction::Select(name) => {
            wol_buddies.set_selected(name);
            enables(
                wol.as_deref_mut(),
                wol_buddies,
                wol_lobby_globals,
                multiplayer_shell_runtime,
                strings,
            );
        }
        WolBuddyAction::Page => super::page::open_received_modal(
            wol.as_deref_mut(),
            wol_buddies,
            dialogs,
            window,
            renderer,
        ),
        WolBuddyAction::OpenAdd => {
            if let Some(dialog) = page_mut(wol.as_deref_mut()) {
                dialog.ui.add = Some(WolAddBuddy);
            }
            // 0x115 runs over 0x116, which keeps its list but loses the
            // pointer: no hover, so no status help, while the box is up.
            dialogs.drop_pointer_in(DIALOG);
            dialogs.push(ADD_DIALOG);
            if sync_add(dialogs, renderer).is_some() {
                leaf::focus(dialogs, ADD_DIALOG, Some(NAME));
            }
        }
        WolBuddyAction::Add(name) => {
            close_add(wol.as_deref_mut(), dialogs);
            let local = local_nickname(wol_account);
            if wol_buddies.valid_new(&name, &local) {
                super::buddies::add(wol.as_deref_mut(), wol_buddies, name);
            }
            rows(
                wol.as_deref_mut(),
                wol_buddies,
                wol_lobby_globals,
                multiplayer_shell_runtime,
                strings,
            );
        }
        WolBuddyAction::CloseAdd => {
            close_add(wol.as_deref_mut(), dialogs);
            rows(
                wol.as_deref_mut(),
                wol_buddies,
                wol_lobby_globals,
                multiplayer_shell_runtime,
                strings,
            );
        }
        WolBuddyAction::Remove(name) => {
            super::buddies::remove(wol.as_deref_mut(), wol_buddies, &name);
            wol_buddies.clear_selected();
            if let Some(dialog) = page_mut(wol.as_deref_mut()) {
                dialog.ui.delete_row(&name);
            }
            rows(
                wol.as_deref_mut(),
                wol_buddies,
                wol_lobby_globals,
                multiplayer_shell_runtime,
                strings,
            );
        }
        WolBuddyAction::Refresh => {
            super::buddies::refresh(wol.as_deref_mut(), wol_buddies);
            if let Some(dialog) = page_mut(wol.as_deref_mut()) {
                dialog.refresh_at = Some(Instant::now() + REFRESH_HOLD);
            }
        }
        WolBuddyAction::Observer(observer) => {
            multiplayer_shell_runtime.set_lan_observer(observer);
        }
    }
    present(wol.as_deref(), dialogs, strings, renderer);
    status_line.repaint();
    window.request_redraw();
}

/// `0x115`'s modal loop ends; `0x116` is current again.
fn close_add(wol: Option<&mut WolVisit>, dialogs: &mut DialogController) {
    if let Some(dialog) = page_mut(wol) {
        dialog.ui.add = None;
    }
    if dialogs.top_id() == Some(ADD_DIALOG) {
        dialogs.pop();
    }
    dialogs.ensure_active(DIALOG);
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
    wol: Option<&WolVisit>,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    cursor_px: (i32, i32),
    renderer: &RendererState,
    sounds: &mut UiSounds,
) {
    if add_open(wol) {
        sync_add(dialogs, renderer);
    } else {
        sync(wol, dialogs, renderer);
    }
    leaf::pointer(status_line, dialogs, window, cursor_px, sounds, Pointer::Move);
}

pub(super) fn mouse(
    mut wol: Option<&mut WolVisit>,
    wol_account: &WolAccountOwner,
    wol_buddies: &mut super::buddies::WolBuddies,
    wol_lobby_globals: &super::lobby::WolLobbyGlobals,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    cursor_px: (i32, i32),
    strings: &Strings,
    renderer: &RendererState,
    effects: &mut WolEffects,
    pressed: bool,
) {
    let at = if pressed { Pointer::Down } else { Pointer::Up };
    if add_open(wol.as_deref()) {
        sync_add(dialogs, renderer);
        let events = leaf::pointer(
            status_line,
            dialogs,
            window,
            cursor_px,
            &mut effects.sounds,
            at,
        );
        for event in events {
            if let PageEvent::Activated(id) = event
                && let Some(action) = WolAddBuddy::activate(dialogs, id)
            {
                apply(
                    wol.as_deref_mut(),
                    wol_account,
                    wol_buddies,
                    wol_lobby_globals,
                    multiplayer_shell_runtime,
                    status_line,
                    dialogs,
                    window,
                    strings,
                    renderer,
                    effects,
                    action,
                );
            }
        }
        return;
    }
    if sync(wol.as_deref(), dialogs, renderer).is_none() {
        return;
    }
    present(wol.as_deref(), dialogs, strings, renderer);
    let events = leaf::pointer(
        status_line,
        dialogs,
        window,
        cursor_px,
        &mut effects.sounds,
        at,
    );
    for event in events {
        let Some(ui) = page_mut(wol.as_deref_mut()).map(|dialog| &mut dialog.ui) else {
            return;
        };
        let (action, doubled) = match event {
            PageEvent::Cue(cue) => {
                effects.sounds.push(UiSound::from(cue));
                continue;
            }
            // LBN_SELCHANGE runs first, then LBN_DBLCLK.
            PageEvent::Selected(LIST, row) => (ui.select(row as usize), false),
            PageEvent::DoubleClicked(LIST, row) => (ui.select(row as usize), true),
            PageEvent::Toggled(id, _) | PageEvent::Activated(id) => (ui.activate(id), false),
            _ => continue,
        };
        if doubled {
            effects.sounds.push(UiSound::GenericClick);
        }
        if let Some(action) = action {
            apply(
                wol.as_deref_mut(),
                wol_account,
                wol_buddies,
                wol_lobby_globals,
                multiplayer_shell_runtime,
                status_line,
                dialogs,
                window,
                strings,
                renderer,
                effects,
                action,
            );
        }
        if doubled {
            double_click(
                wol.as_deref_mut(),
                wol_account,
                wol_buddies,
                wol_lobby_globals,
                multiplayer_shell_runtime,
                status_line,
                dialogs,
                window,
                strings,
                renderer,
                effects,
            );
        }
    }
    present(wol.as_deref(), dialogs, strings, renderer);
}

/// `LBN_DBLCLK` (`0x0079EB52`) after the selection.
fn double_click(
    mut wol: Option<&mut WolVisit>,
    wol_account: &WolAccountOwner,
    wol_buddies: &mut super::buddies::WolBuddies,
    wol_lobby_globals: &super::lobby::WolLobbyGlobals,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
    effects: &mut WolEffects,
) {
    let enabled = page(wol.as_deref())
        .map(|dialog| (dialog.ui.enabled(JOIN), dialog.ui.enabled(PAGE_BUTTON)));
    let Some((join, page_enabled)) = enabled else {
        return;
    };
    let action = page_mut(wol.as_deref_mut())
        .and_then(|dialog| dialog.ui.double_click(join, page_enabled));
    if let Some(action) = action {
        apply(
            wol,
            wol_account,
            wol_buddies,
            wol_lobby_globals,
            multiplayer_shell_runtime,
            status_line,
            dialogs,
            window,
            strings,
            renderer,
            effects,
            action,
        );
    }
}

/// Keys reach only `0x115`'s edit while it runs.
pub(super) fn key_press(
    wol: Option<&mut WolVisit>,
    wol_account: &WolAccountOwner,
    wol_buddies: &mut super::buddies::WolBuddies,
    wol_lobby_globals: &super::lobby::WolLobbyGlobals,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    shift: bool,
    strings: &Strings,
    renderer: &RendererState,
    effects: &mut WolEffects,
    code: Option<KeyCode>,
    text: Option<&str>,
) {
    let local = local_nickname(wol_account);
    let names = wol_buddies.names().to_vec();
    let valid = |name: &str| super::buddies::valid_new_buddy(&names, name, &local);
    let event = crate::ui::shell::controller::gui_input(code, shift, text);
    let Some(event) = event.filter(|_| add_open(wol.as_deref())) else {
        return;
    };
    if let Some(action) = WolAddBuddy::input(dialogs, event, &valid) {
        apply(
            wol,
            wol_account,
            wol_buddies,
            wol_lobby_globals,
            multiplayer_shell_runtime,
            status_line,
            dialogs,
            window,
            strings,
            renderer,
            effects,
            action,
        );
    }
    sync_add(dialogs, renderer);
}

/// `0x116`'s timers (the 1000 ms status refresh and Refresh's 3000 ms
/// hold) and the list's scroll repeats.
pub(super) fn poll(
    mut wol: Option<&mut WolVisit>,
    wol_buddies: &mut super::buddies::WolBuddies,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    strings: &Strings,
    renderer: &RendererState,
) -> Option<Instant> {
    let now = Instant::now();
    let dialog = page_mut(wol.as_deref_mut())?;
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
        super::buddies::timer(wol.as_deref_mut(), wol_buddies, now);
    }
    if reenabled {
        present(wol.as_deref(), dialogs, strings, renderer);
        window.request_redraw();
    }
    deadlines.into_iter().flatten().min()
}
