//! Shared UI, setup, random-map, chat, and diplomacy helpers for LAN shell captures.

use super::*;

/// The retail Cooperative game type.
pub(super) fn cooperative_mode(
    skirmish_modes: &[SkirmishGameMode],
) -> Result<&crate::skirmish_modes::SkirmishGameMode> {
    skirmish_modes
        .iter()
        .find(|mode| mode.class == crate::skirmish_modes::MpModeClass::Cooperative)
        .context("retail Cooperative mode")
}

/// Click Cooperative in the open chooser's game types; `+0x4C` lists the
/// campaigns, whose labels this returns.
pub(super) fn click_cooperative_mode(host: &mut dyn ShellCaptureHost) -> Result<Vec<String>> {
    let (mode_id, point) = {
        let owners = host.owners();
        let layout = crate::app::frontend::shell_layout::choose_map_layout(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.frontend.chrome.shell_route(),
            owners.frontend.skirmish_shell_state,
        );
        let mode_id = cooperative_mode(owners.maps.modes())?.id;
        let modal = owners
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .context("chooser")?;
        let row = modal
            .mode_rows()
            .iter()
            .position(|mode| mode.id == mode_id)
            .context("Cooperative listed on the network")?;
        (
            mode_id,
            list_row_point(modal.mode_geometry(&layout), row, modal.mode_top_index),
        )
    };
    super::super::skirmish::click_chooser(host, point);
    let owners = host.owners();
    let modal = owners
        .frontend
        .skirmish_shell_state
        .choose_map_modal()
        .context("chooser")?;
    ensure!(
        modal.selected_mode.id == mode_id,
        "the game-type click missed Cooperative"
    );
    let labels = modal.row_labels.clone().context("Cooperative rows")?;
    ensure!(
        labels.first().is_some_and(|label| label.starts_with("1. ")),
        "Cooperative rows lack the first campaign: {labels:?}"
    );
    Ok(labels)
}

/// Select the Soviet campaign row, then Use Map.
pub(super) fn use_soviet_campaign_row(
    host: &mut dyn ShellCaptureHost,
    labels: &[String],
) -> Result<()> {
    let row = labels
        .iter()
        .position(|label| label.starts_with("2. "))
        .context("the Soviet campaign row")?;
    use_chooser_row(host, row)
}

/// Selects a Cooperative chooser row and presses Use Map.
pub(super) fn use_chooser_row(host: &mut dyn ShellCaptureHost, row: usize) -> Result<()> {
    let (point, button) = {
        let owners = host.owners();
        let layout = crate::app::frontend::shell_layout::choose_map_layout(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.frontend.chrome.shell_route(),
            owners.frontend.skirmish_shell_state,
        );
        let modal = owners
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .context("chooser")?;
        let point = list_row_point(modal.map_geometry(&layout), row, modal.map_top_index);
        (point, layout.rect(0x6C5))
    };
    super::super::skirmish::click_chooser(host, point);
    ensure!(
        host.owners()
            .frontend
            .skirmish_shell_state
            .choose_map_modal()
            .as_ref()
            .is_some_and(|modal| modal.highlighted_filtered_index == Some(row)),
        "chooser row {row} was not selected"
    );
    super::super::skirmish::click_chooser(host, (button.x + button.w / 2, button.y + button.h / 2));
    Ok(())
}

/// The middle of a chooser list's row.
pub(super) fn list_row_point(
    geometry: vera20k_gui::shell::list::ShellListGeometry,
    row: usize,
    top: usize,
) -> (i32, i32) {
    let row_h = geometry.metrics.row_h;
    (
        geometry.content.x + 4,
        geometry.content.y + (row.saturating_sub(top) as i32) * row_h + row_h / 2,
    )
}

pub(super) fn session_receipt(screen: &GameScreen, match_state: &ShellMatchView<'_>) -> Value {
    json!({"mode":format!("{:?}",match_state.session_mode()),"host":match_state.session.host(),
        "setup":match_state.session.network_setup(),"seed":match_state.session.network_start_seed(),
        "max_ahead_frames":match_state.session.network_max_ahead_frames(),
        "setup_capacity":match_state.session.network_setup_capacity(),"observer_row":match_state.session.network_observer_row(),
        "screen":format!("{:?}",*screen)})
}
pub(super) fn lobby_settled(frontend: &ShellFrontendView<'_>) -> bool {
    MoviesCapture::slide_settled(frontend, ShellSlideKind::LanLobby)
        && frontend.chrome.page_title().is_terminal()
}
/// Shared production input sequence for both native LAN movies and real
/// network runs. The generator and its accepted artifacts remain app-owned.
pub(super) struct RandomMapInput {
    phase: u8,
    players: Option<usize>,
}
impl RandomMapInput {
    pub(super) fn new(players: Option<usize>) -> Self {
        Self { phase: 0, players }
    }
    pub(super) fn after_present(
        &mut self,
        host: &mut dyn ShellCaptureHost,
        frame: u32,
        route: &mut Vec<Value>,
    ) -> Result<bool> {
        match self.phase {
            0 if {
                let owners = host.owners();
                MoviesCapture::slide_settled(&owners.frontend, ShellSlideKind::ChooseMap)
                    && owners
                        .frontend
                        .skirmish_shell_state
                        .choose_map_modal()
                        .as_ref()
                        .is_some_and(|modal| modal.statics.is_terminal())
            } =>
            {
                random_map_click(host, super::super::skirmish::CREATE_RANDOM_MAP_POINT, true);
                ensure!(
                    host.owners().frontend.shell_exit.is_some(),
                    "Create Random Map did not close chooser"
                );
                route.push(json!({"frame":frame,"action":"chooser Create Random Map"}));
                self.phase = 1;
            }
            1 | 2
                if {
                    let owners = host.owners();
                    owners.frontend.chrome.first_paint_slide().is_none()
                        && owners.frontend.shell_exit.is_none()
                        && owners.frontend.chrome.slide_active_shell()
                            == Some(ShellSlideKind::RandomMap)
                        && owners
                            .frontend
                            .skirmish_shell_state
                            .random_map_setup_modal()
                            .as_ref()
                            .is_some_and(|modal| modal.statics.is_terminal())
                } =>
            {
                if self.phase == 1 {
                    if let Some(players) = self.players {
                        ensure!(
                            (2..=crate::map::rmg::MAX_PLAYERS as usize).contains(&players),
                            "random maps support two to thirty starts"
                        );
                        let point = {
                            let owners = host.owners();
                            let layout =
                                crate::app::frontend::shell_layout::random_map_setup_layout(
                                    owners.renderer,
                                    owners.frontend.chrome.screen(),
                                    owners.frontend.chrome.shell_route(),
                                    owners.frontend.skirmish_shell_state,
                                );
                            let slider = layout.control_rects[5];
                            let x = (slider.x..slider.x + slider.w)
                                .find(|&x| {
                                    crate::ui::skirmish_shell::PLAYERS_RANGE.value_at_in(
                                        x,
                                        slider,
                                        layout.scale,
                                    ) == players as i32
                                })
                                .context("random map player slider position")?;
                            (x, slider.y + slider.h / 2)
                        };
                        random_map_click(host, point, false);
                        ensure!(
                            host.owners()
                                .frontend
                                .skirmish_shell_state
                                .random_map_setup_modal()
                                .as_ref()
                                .is_some_and(|modal| modal.options.num_players == players as i32),
                            "Players slider did not select the configured count"
                        );
                    }
                    random_map_click(
                        host,
                        super::super::skirmish::RANDOM_MAP_GENERATE_POINT,
                        false,
                    );
                    route.push(json!({"frame":frame,"action":"0x105 Generate Map"}));
                    self.phase = 2;
                } else if host
                    .owners()
                    .frontend
                    .skirmish_shell_state
                    .random_map_setup_modal()
                    .as_ref()
                    .is_some_and(|modal| modal.generated && !modal.generating)
                {
                    random_map_click(
                        host,
                        super::super::skirmish::RANDOM_MAP_USE_MAP_POINT,
                        false,
                    );
                    route.push(json!({"frame":frame,"action":"0x105 Use Map"}));
                    self.phase = 3;
                }
            }
            3 if {
                let owners = host.owners();
                matches!(
                    owners.frontend.chrome.slide_active_shell(),
                    Some(ShellSlideKind::NetworkSetup(_))
                ) && owners
                    .frontend
                    .skirmish_shell_state
                    .random_map_setup_modal()
                    .is_none()
                    && owners.frontend.shell_exit.is_none()
                    && owners.frontend.chrome.first_paint_slide().is_none()
                    && owners
                        .frontend
                        .multiplayer_setup
                        .as_ref()
                        .is_some_and(|ui| ui.statics.is_terminal())
            } =>
            {
                ensure!(
                    host.owners()
                        .match_state
                        .session
                        .network_setup()
                        .and_then(|launch| launch.selected_map_file.as_deref())
                        .is_some_and(|file| file
                            .eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)),
                    "Use Map did not select RandMap.Sed"
                );
                self.phase = 4;
            }
            _ => {}
        }
        Ok(self.phase == 4)
    }
}

pub(super) fn centre(rect: RectPx) -> (i32, i32) {
    (rect.x + rect.w / 2, rect.y + rect.h / 2)
}

/// A press and release at `point` through the chooser's (or `0x105`'s)
/// production handlers, with the pointer moved there first; each step they
/// return is applied at the call, as the routing applies it.
pub(super) fn random_map_click(host: &mut dyn ShellCaptureHost, point: (i32, i32), chooser: bool) {
    host.owners_mut()
        .match_state
        .input
        .set_cursor_position(point.0 as f32, point.1 as f32);
    entry::handle_skirmish_shell_mouse_move(host);
    if chooser {
        let leave = {
            let owners = host.owners_mut();
            let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                owners.frontend.network_setup_protocol.as_ref(),
            );
            let mut sounds = UiSounds::default();
            let (_, leave) = crate::app::shell_skirmish::handle_choose_map_modal_mouse_down(
                owners.platform,
                owners.config,
                owners.renderer,
                owners.shell_art,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.frontend.multiplayer_shell_runtime,
                owners.dialogs,
                owners.maps,
                owners.match_state.input,
                owners.match_state.session,
                setup_open,
                owners.strings,
                &mut sounds,
            );
            play_ui_sounds(
                active_rules(
                    RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                ),
                owners.process_assets.audio_catalog(),
                &mut owners.audio.sfx_player,
                sounds,
            );
            leave
        };
        if let Some(leave) = leave {
            entry::apply_choose_map_leave(host, leave);
        }
        let leave = {
            let owners = host.owners_mut();
            let setup_open = crate::app::shell_network_setup::setup_dialog_open(
                owners.frontend.network_setup_protocol.as_ref(),
            );
            let mut sounds = UiSounds::default();
            let leave = crate::app::shell_skirmish::handle_choose_map_modal_mouse_up(
                owners.platform,
                owners.config,
                owners.renderer,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.frontend.multiplayer_shell_runtime,
                owners.dialogs,
                owners.maps,
                owners.match_state.input,
                owners.match_state.session,
                setup_open,
                owners.strings,
                &mut sounds,
            );
            play_ui_sounds(
                active_rules(
                    RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                ),
                owners.process_assets.audio_catalog(),
                &mut owners.audio.sfx_player,
                sounds,
            );
            leave
        };
        if let Some(leave) = leave {
            entry::apply_choose_map_leave(host, leave);
        }
    } else {
        let leave = {
            let owners = host.owners_mut();
            let mut sounds = UiSounds::default();
            crate::app::shell_random_map::handle_random_map_setup_mouse_down(
                &owners.platform.window,
                owners.renderer,
                owners.shell_art,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.dialogs,
                owners.match_state.input,
                &mut sounds,
            );
            let leave = crate::app::shell_random_map::handle_random_map_setup_mouse_up(
                owners.platform,
                owners.config,
                owners.renderer,
                owners.shell_art,
                owners.frontend.chrome,
                owners.frontend.skirmish_shell_state,
                owners.frontend.skirmish_aux,
                owners.frontend.multiplayer_shell_runtime,
                owners.frontend.scores.coop_score_page_mut(),
                owners.dialogs,
                owners.maps,
                owners.match_state.input,
                owners.match_state.session,
                owners.match_state.sim_runtime,
                owners.process_assets,
                owners.strings,
                owners.random,
                &mut sounds,
            );
            play_ui_sounds(
                active_rules(
                    RulesSource::of(
                        owners.frontend.chrome.shell_route(),
                        owners.frontend.chrome.screen(),
                    ),
                    owners.shell_rules,
                    owners.match_state.sim_runtime.rules(),
                ),
                owners.process_assets.audio_catalog(),
                &mut owners.audio.sfx_player,
                sounds,
            );
            leave
        };
        if let Some(leave) = leave {
            entry::apply_random_map_leave(host, leave);
        }
    }
}

pub(super) fn setup_settled(
    frontend: &ShellFrontendView<'_>,
    shell_layout: &crate::app::frontend::shell_layout::ShellLayout,
    host: bool,
) -> bool {
    MoviesCapture::slide_settled(
        frontend,
        ShellSlideKind::NetworkSetup(crate::app::shell_network_setup::setup_dialog(
            frontend.wol,
            shell_layout,
            host,
            crate::ui::multiplayer_setup::SetupFlavor::Lan,
        )),
    ) && frontend
        .multiplayer_setup
        .as_ref()
        .is_some_and(|ui| ui.statics.is_terminal())
}
pub(super) fn lobby_click(host: &mut dyn ShellCaptureHost, rect: RectPx) {
    {
        let owners = host.owners_mut();
        set_window_pointer_to_rect_center(
            owners.renderer,
            owners.frontend.chrome.screen(),
            owners.match_state.input,
            rect,
        );
    }
    entry::lan_cursor_moved(host);
    entry::lan_mouse(host, MouseButton::Left, true);
    entry::lan_mouse(host, MouseButton::Left, false);
}
/// New, then OK in VERA's Create Game box, keeping the host's last limits.
pub(super) fn create_lan_game(host: &mut dyn ShellCaptureHost) -> Result<()> {
    lobby_button(host, crate::ui::lan_shell::CREATE)?;
    let ok = {
        let owners = host.owners();
        owners
            .frontend
            .lan
            .is_some_and(|runtime| runtime.creating())
            .then(|| lobby::create_box_layout(&owners.renderer.gpu).ok)
    };
    if let Some(ok) = ok {
        lobby_click(host, ok);
    }
    Ok(())
}
pub(super) fn lobby_button(host: &mut dyn ShellCaptureHost, id: u16) -> Result<()> {
    let rect = {
        let owners = host.owners();
        lobby::layout(&owners.renderer.gpu, owners.shell_layout.wide())
            .page
            .buttons
            .into_iter()
            .find(|b| b.id == id)
            .context("BB button")?
            .rect
    };
    lobby_click(host, rect);
    Ok(())
}
pub(super) fn setup_button(host: &mut dyn ShellCaptureHost, id: u16) -> Result<()> {
    let rect = {
        let owners = host.owners();
        let rules = active_rules(
            RulesSource::of(
                owners.frontend.chrome.shell_route(),
                owners.frontend.chrome.screen(),
            ),
            owners.shell_rules,
            owners.match_state.sim_runtime.rules(),
        );
        setup_input::layout(
            owners.renderer,
            &owners.frontend.setup_view_ctx(
                owners.match_state.session,
                owners.match_state.session_mode(),
            ),
            owners.dialogs,
            owners.shell_layout,
            owners.maps,
            rules,
            owners.process_assets,
            owners.strings,
        )
        .control_rect(id)
        .context("setup button")?
    };
    setup_click(host, rect);
    Ok(())
}

pub(super) fn offline_selection(skirmish_shell_state: &SkirmishShellState) -> (i32, usize) {
    let dialog = skirmish_shell_state;
    (dialog.selected_mode().id, dialog.selected_map_idx())
}

/// One pressed and released key through the in-game key owner.
pub(super) fn chat_key(
    host: &mut dyn ShellCaptureHost,
    physical: KeyCode,
    logical: &winit::keyboard::Key,
    text: Option<&str>,
) {
    for edge in [
        winit::event::ElementState::Pressed,
        winit::event::ElementState::Released,
    ] {
        entry::in_game_key_edge(
            host,
            physical,
            logical,
            logical,
            winit::keyboard::KeyLocation::Standard,
            edge,
            false,
            text.filter(|_| edge.is_pressed()),
            false,
        );
    }
}

pub(super) fn diplomacy_view_of(
    frontend: &ShellFrontendView<'_>,
    maps: &crate::app::maps::Maps,
    match_state: &ShellMatchView<'_>,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &crate::app::strings::Strings,
) -> crate::ui::shell::diplomacy::DiplomacyView {
    let rules = active_rules(
        RulesSource::of(frontend.chrome.shell_route(), frontend.chrome.screen()),
        shell_rules,
        match_state.sim_runtime.rules(),
    );
    let mode = match_state.session_mode();
    let taunts_on = frontend.multiplayer_shell_runtime.taunts_on(mode);
    let skirmish_map = crate::app::frontend::skirmish_shell_render::skirmish_selected_map_name(
        frontend.skirmish_shell_state,
        maps,
    );
    crate::app::input::diplomacy::view(
        match_state.session,
        match_state.sim_runtime,
        match_state.messages,
        match_state.match_presentation,
        match_state.menus,
        maps,
        rules,
        strings,
        taunts_on,
        skirmish_map,
    )
}

pub(super) fn sim_tick(sim_runtime: &SimHost) -> Result<u64> {
    Ok(sim_runtime
        .runtime()
        .context("installed LAN runtime")?
        .simulation
        .session()
        .tick())
}
