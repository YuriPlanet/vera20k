use std::path::{Path, PathBuf};
use std::sync::Arc;

use crate::app::frontend::shell_layout;
use crate::app::frontend::shell_transition::ShellSlideKind;
use crate::app::loading::pump::LoadingRequest;
use crate::app::recent_replays;
use crate::app::shell_route::ShellRoute;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::sim::replay::ReplayLog;
use crate::ui::movies_credits_shell::{family_list_selected, find_family_list};
use crate::ui::replays_shell::{self, DIALOG, WATCH};

use super::{App, AppState};

impl App {
    pub(super) fn open_replays(state: &mut AppState) {
        Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
        state.frontend.recent_replays =
            recent_replays::list(Path::new(super::match_runtime::sim_tick::REPLAYS_DIR));
        Self::show_shell_page(
            &mut state.frontend,
            &mut state.dialogs,
            ShellRoute::Replays,
            DIALOG,
        );
        Self::sync_replays_list(state);
    }

    fn sync_replays_list(state: &mut AppState) -> crate::ui::movies_credits_shell::MovieListLayout {
        let layout = shell_layout::replays_layout(&state.renderer.gpu, state.shell_layout.wide());
        let rows = state.frontend.recent_replays.len();
        Self::sync_family_list(
            &mut state.dialogs,
            DIALOG,
            &layout,
            replays_shell::nodes,
            (rows, (rows != 0).then_some(0), 0),
        );
        layout
    }

    pub(super) fn close_replays(state: &mut AppState) {
        Self::leave_shell_dialog(state, ShellSlideKind::Replays, |state| {
            Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
            state.frontend.recent_replays.clear();
            state.frontend.shell_route = ShellRoute::MainMenu;
        });
    }

    pub(super) fn handle_replays_mouse(state: &mut AppState, down: Option<bool>) {
        let layout = Self::sync_replays_list(state);
        let has_selection = family_list_selected(&state.dialogs, DIALOG).is_some();
        let mut sounds = UiSounds::default();
        let pressed = Self::screen_page_pointer(
            &mut state.frontend,
            &mut state.dialogs,
            &state.match_state,
            &mut sounds,
            DIALOG,
            replays_shell::nodes,
            |id| layout.rect_of(id),
            &[(WATCH, has_selection)],
            down,
        );
        play_ui_sounds(
            state.shell_rules.rules(),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
        match pressed {
            Some(WATCH) => Self::watch_selected_replay(state),
            Some(replays_shell::BACK) => Self::close_replays(state),
            _ => {}
        }
    }

    pub(super) fn handle_replays_wheel(state: &mut AppState, lines: f32) {
        Self::sync_replays_list(state);
        if let Some(node) = find_family_list(&state.dialogs, DIALOG) {
            let now = state.dialogs.now();
            let gui = state.dialogs.gui_mut();
            gui.wheel_list(node, (lines * 3.0) as i32, now);
            gui.drain_events();
        }
    }

    pub(super) fn watch_selected_replay(state: &mut AppState) {
        if let Some(path) = family_list_selected(&state.dialogs, DIALOG)
            .and_then(|row| state.frontend.recent_replays.get(row))
            .map(|entry| entry.path.clone())
        {
            Self::watch_saved_replay(state, path, ShellSlideKind::Replays);
        }
    }

    pub(super) fn watch_result_replay(state: &mut AppState) {
        if let Some(path) = state.frontend.result_replay.clone() {
            Self::watch_saved_replay(state, path, ShellSlideKind::Score);
        }
    }

    fn watch_saved_replay(state: &mut AppState, path: PathBuf, from: ShellSlideKind) {
        let loaded = (|| {
            let (replay, sha256) = ReplayLog::load_bound(&path)?;
            let startup = replay.standalone_startup()?;
            let map = super::frontend::launch::map_beside_replay(
                &path,
                startup.map_name(),
                startup.map_sha256(),
            )?;
            let loading = LoadingRequest::replay(startup, map.as_deref())?;
            Ok::<_, anyhow::Error>((replay, sha256, loading))
        })();
        let (replay, sha256, loading) = match loaded {
            Ok(loaded) => loaded,
            Err(error) => {
                Self::replay_error(state, &error);
                return;
            }
        };
        Self::leave_shell_dialog(state, from, move |state| {
            if from == ShellSlideKind::Score {
                Self::close_finished_scenario(state);
                super::shell_network_setup::leave_match_for_replay(state);
            }
            Self::destroy_current_shell_dialog(&mut state.frontend, &mut state.dialogs);
            state.frontend.shell_route = ShellRoute::Replays;
            state.frontend.replay_from_shell = true;
            state
                .match_state
                .match_diagnostics
                .begin_playback(Arc::new(replay), None, sha256);
            super::loading::pump::begin_loading(state, loading);
        });
    }

    pub(crate) fn leave_shell_replay(state: &mut AppState) {
        state.frontend.replay_from_shell = false;
        super::loading::pump::clear_loading_state(
            &mut state.renderer,
            &mut state.loading,
            &mut state.process_assets,
        );
        Self::return_to_main_menu(state);
        state.match_state.match_diagnostics.end_playback();
        if let Some(runtime) = state
            .match_state
            .sim_runtime
            .write_sim(super::match_runtime::sim_host::SimWrite::Presentation)
        {
            runtime.simulation.set_replay_observer(false);
        }
        state.match_state.sandbox_full_visibility = false;
        state
            .match_state
            .session
            .begin_offline(super::match_runtime::session::SessionMode::Campaign, None);
        state.process_assets.use_own_personal_rules();
        state.shell_art.release_in_game_pictures();
        Self::open_replays(state);
    }

    pub(crate) fn replay_error(state: &mut AppState, error: &anyhow::Error) {
        log::warn!("Could not watch replay: {error:#}");
        let detail: String = format!("{error:#}").chars().take(240).collect();
        let text = crate::i18n::tr_fill("VERA:ReplayUnavailable", &[("error", &detail)]);
        Self::open_shell_notice(
            &state.platform.window,
            &state.renderer,
            &mut state.shell_art,
            &mut state.frontend,
            &mut state.dialogs,
            &state.process_assets,
            &state.strings,
            &state.settings,
            text,
        );
    }
}
