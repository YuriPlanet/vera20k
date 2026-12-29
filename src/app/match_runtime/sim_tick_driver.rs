//! Entry-layer simulation tick driver: advances fixed-step simulation,
//! threaded worker frames, outcome/score routing, replay flushing, trigger
//! effects, and presentation/audio synchronization.

#[cfg(feature = "telemetry-dashboard")]
use crate::util::time::Instant;

use super::movie_owns_the_audio_pump;
use super::sim_tick::{
    self, ExactStepError, ExactStepReceipt, FoundationCentre, FrameResume, InterruptedFrame,
    RuntimePassDecision, RuntimePassInputs, audio_pump_follows_main_tick,
    build_campaign_score_screen_model_from_sources, debug_speed_allowed, decide_runtime_pass,
    frame_ticks_inline, house_laser_rgb, house_rgb, local_end_game_entry, local_pacing_inputs,
    pending_network_wait, pending_trigger_movie, play_hash_interval, play_outcome_eva,
    record_replay_frame, resolve_campaign_score_label, score_title_key, seal_replay_log,
    start_verdict_theme, stop_failed_frame, validate_exact_step_receipt, write_replay_log,
};
#[cfg(test)]
use super::sim_tick::{
    WallClockServiceAdmission, should_record_replay_tick, wall_clock_service_admission,
};
use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::fullscreen_movie::MoviePlayer;
use crate::app::frontend::state::FrontendState;
use crate::app::input::camera::{ZoomClock, update_building_placement_preview};
use crate::app::input::commands::preferred_local_owner_name;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::entity_atlases::{
    atlas_check_finds_miss, refresh_cell_lighting, refresh_entity_atlases,
    upsert_occupied_overlay_render_entries,
};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::spawn_frame_cost::Sample;
use crate::app::strings::Strings;
#[cfg(test)]
use crate::app::types::SIM_TICK_MS;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::assets::asset_manager::AssetManager;
use crate::sim::production;
use crate::sim::replay::ReplayLog;
use crate::sim::trigger_runtime::TriggerEffect;
use crate::sim::world::{FrameEffects, LifecycleOutput, SimFrameOutput, TickLane};
use crate::ui::game_screen::GameScreen;

/// Persist and consume the in-memory deterministic diagnostic log.
///
/// The log lives on the app-owned diagnostics owner (F10) and is appended
/// every recorded tick. Call this at every segment-closing lifecycle point —
/// match teardown, new match install, in-scenario load before commit, and app
/// exit — so every timeline leaves a rich command+hash trace for desync
/// diagnosis. This artifact is separate from the fixed native recording
/// stream in `sim::replay`. No-op when nothing was recorded. A successful
/// write consumes the log so repeated teardown hooks do not duplicate it; any
/// failure restores it for a later retry. Writes
/// `replays/replay_tick{tick}_{unix_secs}.vrep`, or `.json` for a match that
/// cannot be played back, taking an incrementing
/// `_n` suffix instead of replacing a segment already published under the
/// same `(tick, unix second)`.
pub(crate) fn flush_replay_log(state: &mut AppState) -> Option<std::path::PathBuf> {
    let can_finish_queue = state.match_state.live_network.is_some();
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let can_finish_queue = can_finish_queue && !state.device_loss.is_lost();
    let active = &mut state.match_state;
    let session_tick = match replay_flush_facts(
        &mut active.sim_runtime,
        active.match_diagnostics.replay_log_mut(),
        active.control.frame_stopped(),
        can_finish_queue,
    ) {
        ReplayFlush::Sealed(tick) => tick,
        ReplayFlush::QueueHandoff(pending) => {
            // The worker stopped before the network queue. Use the same
            // live completion as an ordinary pass before sealing.
            finish_threaded_output(state, pending, None);
            let active = &mut state.match_state;
            seal_replay_log(
                &active.sim_runtime,
                active.match_diagnostics.replay_log_mut(),
                active.control.frame_stopped(),
            )
        }
    };
    let active = &mut state.match_state;
    // Only a replay the player can watch is offered to the caller.
    write_replay_log(&mut active.match_diagnostics, session_tick)
        .filter(|path| crate::app::recent_replays::is_packed(path))
}

/// A panicked frame may have written only a prefix. Keep the recorded
/// diagnostic journal without resuming that frame or sealing its world.
pub(crate) fn preserve_replay_after_panic(match_state: &mut MatchState) {
    let session_tick = match_state
        .sim_runtime
        .runtime()
        .map_or(0, |rt| rt.simulation.session().tick());
    let _ = write_replay_log(&mut match_state.match_diagnostics, session_tick);
}

/// Timeline-boundary close (new match install, in-scenario load): a write
/// failure discards the segment instead of retaining it, so the next
/// timeline can never append under the previous timeline's header.
pub(crate) fn close_replay_segment_for_new_timeline(state: &mut AppState) {
    // The client can continue in this scenario after a developer closes its
    // replay. Deliver the frame's presentation and network tail as usual.
    finish_threaded_tick(state, None);
    let active = &mut state.match_state;
    sim_tick::close_home_replay_segment_for_new_timeline(
        &active.sim_runtime,
        &mut active.match_diagnostics,
        active.control.frame_stopped(),
    );
}

enum ReplayFlush {
    Sealed(u64),
    QueueHandoff(ThreadedTick),
}

fn replay_flush_facts(
    host: &mut super::sim_host::SimHost,
    mut replay_log: Option<&mut ReplayLog>,
    mut frame_stopped: bool,
    can_finish_queue: bool,
) -> ReplayFlush {
    // A lifecycle write may already have reclaimed the world. The result
    // still belongs in the journal before the endpoint is read from it.
    if let Some(pending) = take_threaded_tick(host, replay_log.as_deref_mut()) {
        if can_finish_queue
            && pending
                .output
                .as_ref()
                .is_ok_and(|output| output.network_waiting)
        {
            return ReplayFlush::QueueHandoff(pending);
        }
        frame_stopped |= pending.output.is_err();
    }
    ReplayFlush::Sealed(seal_replay_log(host, replay_log, frame_stopped))
}

/// Route an admitted native result after its in-House Vox wait and callbacks.
/// The pending wait is serviced through the suspended frame's client boundary.
pub(crate) fn drive_local_player_outcome_exit(state: &mut AppState, wall_ms: u64) {
    if !matches!(state.frontend.chrome.screen(), GameScreen::InGame)
        || state.match_state.scenario_exit.is_some()
        || state
            .match_state
            .match_presentation
            .effects()
            .narrative_sync()
            .pending()
    {
        return;
    }
    let Some(owner) = state.match_state.local_player_owner().map(str::to_owned) else {
        return;
    };
    let outcome = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .filter(|sim| sim.pending_outcome_wait().is_none())
        .and_then(|sim| {
            sim.interner()
                .get(&owner)
                .and_then(|owner| sim.ready_outcome_for_owner(owner))
        });
    let Some(outcome) = outcome.map(|outcome| outcome.kind) else {
        return;
    };
    // A watcher is none of the players (whether launched from the Desktop
    // Launcher or joined from the in-game lobby), so when the match is decided
    // it leaves cleanly without a player's verdict, score screen, or result.
    if state.match_state.is_watching() {
        log::info!("The watched match is decided; the watcher leaves it");
        if !state.external_launch.is_external() {
            crate::app::shell_wol::hold_problem_line(
                state.frontend.wol.as_mut(),
                crate::i18n::tr("VERA:WatchedMatchOver"),
            );
        }
        crate::app::App::leave_network_wait_to_main_menu(state);
        return;
    }
    // The loser gets the last word. The simulation published this result on
    // its own frame, the same one a headless or replay run publishes, and no
    // further frame runs while it waits. With `Custom End Game Movie` on, only
    // what follows here waits for the losing commander's clip: the card, the
    // teardown and the score page.
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    if crate::app::commander_feedback::owe_the_verdict_a_clip(
        state.frontend.chrome.screen(),
        &mut state.match_state.presentation_mut(),
        rules_source,
        &state.shell_rules,
        &state.settings,
        wall_ms,
    ) {
        return;
    }
    log::info!(
        "Match end ready for local player '{owner}': {}",
        crate::app::match_runtime::scenario_exit::outcome_title(outcome)
    );
    crate::app::App::record_match_result(
        &mut state.external_launch,
        &state.match_state,
        match outcome {
            crate::sim::house_state::HouseOutcomeKind::Victory => {
                crate::app::external_launch::ExternalMatchResult::Won
            }
            crate::sim::house_state::HouseOutcomeKind::Defeat => {
                crate::app::external_launch::ExternalMatchResult::Lost
            }
        },
    );
    //685670/685DC0 clear5BF450 before either outcome fade. With `Custom End
    // Game Movie` on, this route waited for the losing commander's clip, so
    // the verdict below is the first thing said after the loser. With the
    // switch off, this cuts a clip still playing.
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let frontend_view = state
        .frontend
        .presentation_view(state.match_state.session_mode());
    crate::app::radar_movie::retire(
        &state.platform,
        &state.renderer,
        &state.diag,
        frontend_view,
        &mut state.match_state.presentation_mut(),
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
        wall_ms,
    );
    crate::app::chrono_screen::retire(
        state.frontend.chrome.screen(),
        &mut state.match_state.presentation_mut(),
        &mut state.audio,
        wall_ms,
    );
    // The result's own line, when a clip was still in its way.
    //
    // The simulation emitted it on the kill frame (`Flag_To_Win 0x004FCBA9` /
    // `Flag_To_Lose 0x004FCDA1`). With `Custom End Game Movie` on it was not
    // delivered there, because the clip that kill earns would have cleared it
    // (`RadarMovieCommand::Announce` -> `clear_eva_queues` + `suspend_eva`).
    // The clip layer says it as soon as no clip is in the way; one still
    // playing when the result was published leaves it to here. Either way it
    // is said once. A clip retired in its prelude leaves its EVA suspend for
    // RadarClass::AI's next pass, so that pass's resume is taken first.
    if crate::app::commander_feedback::take_withheld_verdict_line(
        &mut state.match_state.match_presentation,
    ) {
        crate::app::radar_movie::resume_eva_outside_prelude(&mut state.audio);
        play_outcome_eva(
            &state.match_state.sim_runtime,
            &state.process_assets,
            &mut state.audio,
            outcome,
        );
    }
    state.match_state.session.finish_game();
    let elapsed_score_ticks = state
        .match_state
        .scenario_elapsed_clock
        .stop_buckets(wall_ms);
    let elapsed_seconds = elapsed_score_ticks / 60;
    // 0x0055D0C5: the router runs the mode's +0xA0 before GameExit.
    let cooperative = crate::app::cooperative_round::applies(
        &state.match_state.session,
        state.match_state.session_mode(),
        &state.match_state.sim_runtime,
    );
    if cooperative {
        let mut sounds = UiSounds::default();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let rules = crate::app::shell_rules::active_rules(
            rules_source,
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        if let Some(saved) = crate::app::cooperative_round::mission_ended(
            &mut state.frontend.multiplayer_shell_runtime,
            &state.maps,
            &state.match_state.session,
            &state.match_state.sim_runtime,
            rules,
            &state.strings,
            elapsed_score_ticks,
        ) {
            let mut ctx = state.match_state.message_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
            crate::app::input::messages::post_cooperative_save_result(
                &mut ctx,
                &state.strings,
                &mut sounds,
                saved,
            );
        }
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
    }
    // The match's own verdict presentation (`[EndGameScreens]`): the country's
    // banner picture on the battlefield and its banner music start together,
    // and both answer to `[VERA] CustomEndGameBanner=`. This reads the banner
    // half only; the score page reads its own `Score*` half
    // (`build_score_screen_model`).

    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let entry = local_end_game_entry(&state.match_state.sim_runtime, rules, outcome);
    let banner = entry.as_ref().and_then(|entry| entry.banner_art());
    // Tactical SetScreenText (6D4DB0) precedes the wait and GameExit.
    // VERA can service both before drawing. Hold a visible skirmish on the
    // battlefield if the last presented picture omitted this verdict.
    // A custom country's entry still holds even if it has no picture.
    let custom_banner = state.settings.custom_end_game_banner() && entry.is_some();
    let visible_skirmish = state.match_state.session_mode() == SessionMode::Skirmish
        && !state.platform.focus.window_hidden()
        && crate::app::presentation::outcome_banner::visible_verdict(
            state.match_state.presentation_view(),
        ) == Some(outcome);
    let hold_banner = state
        .match_state
        .match_presentation
        .effects_mut()
        .outcome_banner_presentation_mut()
        .hold_on_exit(outcome, custom_banner, visible_skirmish);
    log::info!(
        "Match end: verdict entry={} card={} hold_banner={hold_banner}",
        entry.is_some(),
        banner.is_some(),
    );
    // The theme belongs to the verdict, not to the card. It starts here, after
    // any clip the result waited for: a playing clip holds the music, and a
    // held stream refuses a new song (`PlayFile @ 0x00407B60`). One beat later
    // the score page asks for its own `Score*` half, which is a no-op when
    // this name is already playing.
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    start_verdict_theme(
        &state.match_state.sim_runtime,
        rules,
        &state.process_assets,
        &mut state.audio,
        &state.settings,
        outcome,
        wall_ms,
    );
    let title = crate::app::match_runtime::scenario_exit::outcome_title(outcome);
    let detail = crate::app::match_runtime::scenario_exit::outcome_detail(outcome);
    let destination = if state.match_state.session.network_authored_start().is_some() {
        super::scenario_exit::ScenarioExitDestination::AuthoredCampaignResult(outcome)
    } else {
        super::scenario_exit::scenario_exit_destination(
            state.match_state.session_mode(),
            outcome,
            state
                .match_state
                .map_meta
                .basic()
                .skip_score
                .unwrap_or(false),
            cooperative,
            title,
            detail,
            || {
                build_campaign_score_screen_model(
                    &state.match_state,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    elapsed_score_ticks,
                )
            },
            || {
                let rules = crate::app::shell_rules::active_rules(
                    crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    ),
                    &state.shell_rules,
                    state.match_state.sim_runtime.rules(),
                );
                build_score_screen_model(
                    &state.match_state,
                    rules,
                    &state.process_assets,
                    &state.strings,
                    &state.settings,
                    elapsed_seconds,
                    false,
                )
            },
        )
    };
    // Native campaign victories enter the standalone dialog `0x103`; campaign
    // defeats take a separate prompt path. Only GameMode!=0 takes the generic
    // `ScoreDialog__Run 0x5C9720` / SCORE-theme handoff.
    let cascade =
        crate::app::match_runtime::scenario_exit::ScenarioExitCascade::start_holding_banner(
            wall_ms,
            destination,
            hold_banner,
        )
        // The half the beat draws is decided here, once, and never re-derived:
        // `complete_outcome` clears the House's Won flag the moment the sim's
        // own Vox wait ends, which is long before this router runs. Native
        // keeps the choice in its screen text object for the same reason.
        .with_verdict(outcome);
    // The card has been up since the result was published. If a clip played
    // under it, that beat is already spent and the fade may start as soon as
    // the clip ends; a verdict with no clip still gets the full beat from
    // here.
    let cascade = if custom_banner
        && let Some(card_at) = crate::app::commander_feedback::verdict_card_shown_at_ms(
            &state.match_state.match_presentation,
        ) {
        cascade.with_banner_hold_until(
            card_at.saturating_add(crate::app::match_runtime::scenario_exit::BANNER_HOLD_MS),
        )
    } else {
        cascade
    };
    state.match_state.scenario_exit = Some(cascade);
}

fn build_campaign_score_screen_model(
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    strings: &Strings,
    profile: &RetailOptionsProfile,
    elapsed_score_ticks: i32,
) -> crate::ui::campaign_score_shell::CampaignScoreScreenModel {
    let difficulty = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            runtime
                .simulation
                .session()
                .campaign_house_difficulties()
                // Retain the raw campaign selector index: GameExit copies
                // OptionsClass::Difficulty into Scenario+0x60C (0=Easy,
                // 1=Medium, 2=Hard) before the standalone score lookup.
                .map(|(player, _)| player as i32)
        })
        .unwrap_or(profile.difficulty());
    let houses = match_state.sim_runtime.runtime().map(|runtime| {
        runtime
            .simulation
            .houses()
            .values()
            .map(|house| (house.player_control(), house.stats().kills()))
            .collect::<Vec<_>>()
    });
    let side = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            runtime
                .simulation
                .session()
                .current_house()
                .and_then(|owner| runtime.simulation.houses().get(&owner))
                .map(|house| house.side_index())
        })
        .unwrap_or(0);
    let mut model = build_campaign_score_screen_model_from_sources(
        elapsed_score_ticks,
        difficulty,
        match_state.map_meta.ranking(),
        houses.unwrap_or_default(),
        side,
        |key| resolve_campaign_score_label(strings, key),
    );
    model.theme = process_assets
        .side_score_theme(
            side,
            crate::rules::ruleset::ScoreTheme::Campaign {
                over_par: model.over_par,
            },
        )
        .map(str::to_owned);
    model
}

/// The dialog's rows from the sim's snapshot, in its order (`0x005C9D7A`).
fn resolve_score_rows(
    sim: &crate::sim::world::Simulation,
    snapshot: &crate::sim::score::TerminalScoreSnapshot,
    sources: &crate::app::presentation::house_ui::HouseUiSources<'_>,
    country_name: impl Fn(crate::sim::intern::InternedId) -> Option<String>,
) -> Vec<crate::ui::score_shell::ScoreRow> {
    let mut rows: Vec<_> = snapshot
        .rows
        .iter()
        .map(|raw| crate::ui::score_shell::ScoreRow {
            name: sources.ui_name(sim, raw.owner, raw.country, &country_name),
            rgb: sources.text_rgb(sim, raw.owner),
            kills: raw.kills,
            losses: raw.losses,
            built: raw.built,
            score: raw.score,
        })
        .collect();
    crate::ui::score_shell::sort_rows(&mut rows);
    rows
}

/// Resolve the end-of-match score presentation from a sim-owned raw snapshot.
///
/// Simulation owns contender admission, raw statistics, displayed-score bonus
/// calculation, and its Scenario RNG draws. This app helper resolves names,
/// colours, the local side, the title, elapsed wall time, and display order;
/// the traversal itself is `sim::score`'s.
fn build_score_screen_model(
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    elapsed_seconds: i32,
    aborted: bool,
) -> crate::ui::score_shell::ScoreScreenModel {
    use crate::ui::score_shell::ScoreScreenModel;

    let Some(sim) = match_state.sim_runtime.runtime().map(|rt| &rt.simulation) else {
        return ScoreScreenModel::default();
    };
    // A natural exit reads the snapshot the terminal edge latched. An aborted
    // match never reached that edge, so it reads the live rows instead: the
    // page still shows what the player earned, and leaving consumes none of
    // the Scenario RNG draws the latch owns.
    let snapshot = if aborted {
        sim.live_score_snapshot()
    } else {
        let Some(snapshot) = sim.terminal_score_snapshot() else {
            log::error!("Natural match exit reached the score screen without a sim snapshot");
            return ScoreScreenModel::default();
        };
        snapshot.clone()
    };
    let raw_snapshot = &snapshot;
    let computer = strings.text("TXT_COMPUTER");
    let rows = resolve_score_rows(
        sim,
        raw_snapshot,
        &crate::app::match_protocol::house_ui::HouseUiSources::new(
            match_state.match_presentation.house_color_map(),
            rules,
            strings.table(),
            &computer,
        ),
        |country| {
            crate::app::presentation::house_ui::country_display_name(
                rules,
                strings.table(),
                sim,
                country,
            )
        },
    );
    // Scenario +0x34B8: the side of session player 0's country, the local
    // player in a skirmish (0x0068779A..0x0068782D).
    let local_owner =
        crate::app::input::commands::preferred_local_owner_name(&match_state.sim_runtime)
            .as_deref()
            .and_then(|owner| sim.interner().get(owner));
    let local_house = local_owner.and_then(|owner| sim.houses().get(&owner));
    let side = local_house.map_or(0, |house| house.side_index());
    // Leaving the match is a defeat: the player ended it, so the lose half of
    // the side's theme and of `[EndGameScreens]` is the one that fits. A match
    // that ended by itself keeps its own flag.
    let defeated = aborted || local_house.is_some_and(|house| house.is_defeated());
    // `Global_DrawScoreScreen_ScoreTheme` (0x1002F4B0, patch site 0x5C9B75)
    // selects the side's win or lose theme on the local player's
    // HouseClass+0x1F5 defeated flag; the literal it otherwise pushes is
    // 0x0082FEBC "SCORE". It keeps that literal when the local player is the
    // Observer house (`Player [0xA83D4C] == Observer [0xAC1198]`,
    // 0x1002F4B8..0x1002F4C7).
    let observing = local_owner.is_some_and(|owner| sim.session().is_observer_house(owner))
        || sim.session().watcher_observes();
    let theme = (!observing)
        .then(|| {
            process_assets.side_score_theme(
                side,
                crate::rules::ruleset::ScoreTheme::Multiplayer { defeated },
            )
        })
        .flatten()
        .map(str::to_owned);
    // `[EndGameScreens]`: the local country's own music and picture, when the
    // rules set names one. The music replaces the side's theme; the picture
    // replaces the side art in `open_score_page`. The defeat flag that picks
    // the half is the same one the native theme selection reads, so an observer
    // — which has no result of its own — keeps the retail page.
    //
    // This is the *score page's* switch (`[VERA] CustomEndGameScore=`): its
    // background and its theme move together. The battlefield verdict — a
    // picture over the tactical view a beat earlier — answers to its own switch
    // and its own keys
    // (`VictoryArt=`/`VictoryMusic=`), resolved in
    // `drive_local_player_outcome_exit`, so a player can keep one and drop the
    // other.
    //
    // The score page reads the `Score*` half of the same entry, and borrows
    // nothing from the banner half: that half is a *battlefield* picture (the
    // RA3 end-game cards are banners there too), so showing it behind the
    // score columns is exactly the mix-up this split undoes. A rules set that
    // wrote only the banner half therefore leaves `background` empty and
    // `theme` on the side's, which is the retail page.
    let custom_score = options_profile.custom_end_game_score();
    let (country_music, background) = (!observing)
        .then(|| {
            let house = local_house?;
            let kind = if defeated {
                crate::rules::end_game::EndGameKind::Defeat
            } else {
                crate::rules::end_game::EndGameKind::Victory
            };
            let country = sim.resolve(house.country()?);
            let presentation = rules?.end_game_screens().presentation(country, kind)?;
            let background = if custom_score {
                presentation
                    .score_art()
                    .map(|art| crate::ui::score_shell::ScoreBackground {
                        shape: art.shape,
                        palette: art.palette,
                    })
            } else {
                None
            };
            let music = if custom_score {
                presentation.score_music().map(str::to_owned)
            } else {
                None
            };
            Some((music, background))
        })
        .flatten()
        .unwrap_or_default();

    ScoreScreenModel {
        title_key: score_title_key(match_state.session_mode()),
        game_number: match_state.session.finished_games(),
        // The clock performs native's signed division first. The existing UI
        // model is unsigned and applies the native 99:59:59 ceiling, so keep
        // the pathological rollover representation local to this boundary.
        elapsed_seconds: elapsed_seconds as u32,
        side,
        // The country's own music outranks the side's theme; the country's
        // picture replaces the side art in `open_score_page`.
        theme: country_music.or(theme),
        background,
        rows,
    }
}

/// The score page for a match the player left on purpose.
///
/// Retail returns to the shell; the score a skirmish has earned up to that
/// point is still meaningful, and the games this mode follows (RA3, SC2, AoE2)
/// show it after a resign. The rows come from [`Simulation::live_score_snapshot`]
/// — the raw counters, no survivor bonus — because an abandoned match has no
/// terminal edge to latch and leaving must not advance the Scenario RNG.
pub(crate) fn build_aborted_score_screen_model(
    match_state: &MatchState,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    strings: &Strings,
    options_profile: &RetailOptionsProfile,
    elapsed_seconds: i32,
) -> crate::ui::score_shell::ScoreScreenModel {
    build_score_screen_model(
        match_state,
        rules,
        process_assets,
        strings,
        options_profile,
        elapsed_seconds,
        true,
    )
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RuntimeAdvanceMode {
    WallClock { now_ms: u64 },
    ExactOneStep,
}

/// One `AudioSystem::Pump @ 0x00406F70` service pass. It runs once per pass
/// on the shell, menu, wait and network paths, and at Main_Tick's own points
/// in a running offline match ([`main_tick_owns_audio_pump`]).
///
/// Native reaches the pump from `Network_ServiceLoop @ 0x0048D080`, not from
/// the game frame, so `SoundSystem::UpdateTick @ 0x004041D0` keeps reaping
/// finished events, enforcing `Limit=`, ranking and servicing the EVA queue
/// during a pause, an open menu, a modal dialog and a loading screen. The
/// `> 33 ms` gate lives inside `SfxPlayer::pump`, as it does in native. The
/// EVA *dequeue* is the one part a pause does stop: `VoxClass::PlayNextQueued
/// @ 0x00752780` gates its whole body on `DAT_00b1d428 == 0`, which
/// `VoxClass::PauseEVA @ 0x007535B0` raises.
///
/// Pause is the explicit `GamePause::Enter @ 0x00406F00` path: suspend every
/// event, stop the playing channels, and pause the EVA/speech stream.
///
/// `MatchState::paused` includes VERA's in-game-menu state, the developer
/// pause and the synchronized online pause. The menu uses gamemd's pause:
/// `State_Machine @ 0x0048C8B0` brackets its entire
/// dialog switch — case 5 `OptionsClass::ShowInGameDialog`, case 8
/// `Show_Diplomacy_Menu`, case 9 `ScenarioClass::ShowMissionRestateBriefing`
/// — between `StateMachine::EnterPause @ 0x00683EB0`, whose first statement
/// is `GamePause::Enter`, and `StateMachine::ExitPause @ 0x00683FB0`, whose
/// last is `GamePause::Exit`. `get_function_callers` on `0x00683EB0` returns
/// only `State_Machine`, and on `0x00406F00` only that path plus
/// `ScenarioPause::Enter @ 0x00684060` (the nuke-flash / in-game-movie /
/// trigger route, not a menu).
///
/// So opening the in-game menu in gamemd is a full game pause: the SFX
/// channels stop and the EVA stream is cut mid-word. Passing `paused`
/// straight into `set_paused` is the correct behaviour — do **not** add a
/// "menu open is not really a pause" carve-out here; that would be a
/// regression against the binary.
///
/// Movies are separate owners: every movie takes the hold of
/// `Audio__PauseForMovie @ 0x005BF580` (guard `0x00ABF35C`: EVA and the
/// stream players pause, the masters halve), and only full-screen
/// `Play_Movie @ 0x005BED40` also suspends the sound events (`0x00406EA0`,
/// resumed by `0x00406EC0`). The movie routes apply both through
/// `AppAudioRuntime`; the SFX player combines their reasons with this pause.
///
/// `tick_ms` is the paced start of the Main_Tick whose pump this is, when the
/// pacer admitted that tick (`LocalFramePacer::record_admitted_frame`). The
/// `> 33 ms` gate measures it, not `now_ms`, because the pass that runs the
/// pump follows the display, not the tick. `Main::ThrottleFrame @ 0x0055E160`
/// starts each offline Main_Tick on a 16 ms bucket, so at Fast (two buckets,
/// 32 ms) `AudioSystem::Pump` passes its gate on every other tick, and a cue
/// requested on every draw restarts only there: `[AudioVisual]
/// MessageCharTyped` (`TextBleep`, `Limit=1`, `Control=interrupt`), requested
/// by `TextLabelClass::Draw_Me @ 0x0072A4A0`, beeps 15.6 times a second while
/// a message types.
///
/// Residuals: gamemd reads its clock when the pump runs, after the tick's
/// input, render and Logic, so its gate also sees their time and the
/// throttle's wake-up, which the paced start leaves out. VERA's service, and
/// a sound it restarts, still runs on the pass, so the beeps keep their rate
/// but each lands up to a display refresh from its tick. When the pump
/// changes hands between Main_Tick and a pump outside the match frame, the
/// gate compares a tick's start with the wall clock, and the first pump after
/// the change can pass up to that pass's lateness early or late (a start
/// before the last pump wraps, as the unsigned native gate does, and passes
/// once). `None` measures `now_ms`, as every pump outside the match frame and
/// a frame step's do.
pub(crate) fn pump_audio_service<R>(
    platform: &crate::app::PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    loading_assets: Option<&AssetManager>,
    audio: &mut AppAudioRuntime,
    settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
    random: &crate::app::process_random::ProcessRandom,
    now_ms: u64,
    tick_ms: Option<u64>,
) {
    // `Play_Movie @ 0x005BED40`'s Bink loop (`0x00432C70`) never reaches
    // `Network_ServiceLoop`, so a full-screen movie runs no pump: Theme AI
    // does not move on past the held song, and only the outputs run.
    if movie_owns_the_audio_pump(movie_player.is_playing(), frontend.chrome.screen()) {
        service_audio_outputs(frontend.chrome.screen(), match_state, audio, now_ms);
        return;
    }
    if !audio.is_restore_muted() {
        crate::app::presentation::building_anim::refresh_coordinate_sound_gains(
            platform,
            renderer,
            frontend.chrome.screen(),
            match_state.presentation_view(),
            process_assets,
            &mut audio.sfx_player,
            settings,
        );
    }
    // The process audio service remains live while the loading job holds the
    // asset-manager lease. Retained simulations still own Main on the shell;
    // only the process before its first scenario uses the frontend cursor.
    //Full-screen5BED40 acquires its own shared movie hold synchronously.
    //It does not also call the scenario/menu pause path684140.
    let paused = match_state.presentation_paused(frontend.chrome.screen());
    let assets =
        crate::app::loading::pump::audio_service_asset_manager(process_assets, loading_assets);
    // VERA: each edition plays only its own songs unless the player mixes
    // the playlists; read each pass, so ticking the box takes effect at once.
    audio
        .theme
        .set_edition_songs_only(!settings.mixes_edition_playlists());
    let mut main = crate::app::state::process_main_draws(random.main());
    audio.service_audio(
        now_ms,
        tick_ms,
        paused,
        assets,
        process_assets.audio_catalog(),
        &mut main,
    );
}

/// The per-pass audio work outside the pump, for the passes whose pump belongs
/// to Main_Tick: the pause state, the master fades and the device queues.
/// Native applies the pause synchronously (`GamePause::Enter @ 0x00406F00` /
/// `Exit`) and ticks the master InterpGroups on its own audio thread
/// (`0x004095B0`), neither through the pump.
pub(crate) fn service_audio_outputs(
    screen: &GameScreen,
    match_state: &MatchState,
    audio: &mut AppAudioRuntime,
    now_ms: u64,
) {
    let paused = match_state.presentation_paused(screen);
    audio.service_audio_outputs(now_ms, paused);
}

/// Whether this pass's audio pump belongs to Main_Tick. In campaign and
/// skirmish (`g_GameMode` 0 and 5) `Main::ThrottleFrame @ 0x0055E160` only
/// sleeps, so `Network_ServiceLoop @ 0x0048D080`, and with it
/// `AudioSystem::Pump`, runs once per `Main_Tick @ 0x0055D360`: after Logic
/// (`0x0055DE4A`) or on the scenario-pause path (`0x0055D835`). An offline
/// window parked by focus loss (`0x0055D39B..0x0055D3AE`: `Sleep(500)` and
/// the Win32 message pump `0x005D4D50`) runs neither, so it is not pumped.
/// Network modes also pump in the throttle spin, and the in-game menu's
/// modal pump (`0x00623120`) and the exit and outcome waits pump from their
/// own loops, so those passes keep the per-pass pump. So does a published
/// result the exit router leaves waiting for a commander clip: no Main_Tick
/// runs while it waits (`App::service_match_runtime_once`).
pub(crate) fn main_tick_owns_audio_pump(
    screen: &GameScreen,
    match_state: &MatchState,
    simulation_allowed: bool,
) -> bool {
    if match_state.sim_runtime.spatial_preview_active() { return false; }
    audio_pump_follows_main_tick(
        match_state.session_mode(),
        *screen == GameScreen::InGame
            && simulation_allowed
            && match_state.startup.admits_ordinary_tick(),
        match_state.menus.is_open()
            || match_state.control.debug_pause()
            || match_state.scenario_exit.is_some()
            || match_state.scenario_outcome.is_some()
            || crate::app::App::local_outcome_exit_ready(match_state),
    )
}

/// `main_tick_pumps_audio` ([`main_tick_owns_audio_pump`]) runs the audio
/// service at Main_Tick's own points instead of once per pass.
pub(crate) fn advance_in_game_runtime(
    state: &mut AppState,
    now_ms: u64,
    main_tick_pumps_audio: bool,
) -> bool {
    let startup_admitted = state.match_state.startup.admits_ordinary_tick();
    if !startup_admitted {
        log::error!("Accepted match tick blocked: matching Rust L0 receipt is absent");
        // The whole pass is skipped: nothing below may run un-receipted. The
        // runtime decision re-checks the same predicate so the freeze contract
        // stays complete even without this call-site return.
        return false;
    }

    advance_in_game_runtime_mode(
        state,
        RuntimeAdvanceMode::WallClock { now_ms },
        startup_admitted,
        main_tick_pumps_audio,
    )
}

/// Advance exactly one production simulation step for the hidden tactical
/// checkpoint.
///
/// This is stricter than the ordinary app pump: sandbox admission is not
/// sufficient, the screen must be `InGame`, and the live simulation clock must
/// move by exactly one gameplay frame. The local pacer is re-anchored after
/// the step so a prior wall-clock interval cannot leak into normal admission.
pub(crate) fn advance_in_game_runtime_exact_step(
    state: &mut AppState,
) -> Result<ExactStepReceipt, ExactStepError> {
    let admitted = state.match_state.startup.admits_exact_step();
    if !admitted {
        return Err(ExactStepError::MissingAdmittedWorld);
    }
    if *state.frontend.chrome.screen() != GameScreen::InGame {
        return Err(ExactStepError::ScreenNotInGame);
    }
    // A tick an earlier pass sent to the simulation thread finishes first,
    // so the step is counted on the live world, not the published frame.
    finish_threaded_frame(state);
    let (tick_before, binary_frame_before) = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map(|sim| (sim.session().tick(), sim.session().binary_frame()))
        .ok_or(ExactStepError::SimulationMissing)?;

    advance_in_game_runtime_mode(state, RuntimeAdvanceMode::ExactOneStep, admitted, false);
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    state.platform.frame_pacer.reanchor(now_ms);

    let (tick_after, binary_frame_after) = state
        .match_state
        .sim_runtime
        .runtime()
        .map(|rt| &rt.simulation)
        .map(|sim| (sim.session().tick(), sim.session().binary_frame()))
        .ok_or(ExactStepError::SimulationMissing)?;
    let receipt = ExactStepReceipt {
        tick_before,
        tick_after,
        binary_frame_before,
        binary_frame_after,
    };
    validate_exact_step_receipt(receipt)?;
    Ok(receipt)
}

// Opt-in developer preview, not the Federation playable client. The local
// scenario only supplies native terrain/rules/art. Even a failed attach
// cannot return to the ordinary simulation path during this scenario.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
fn service_spatial_preview(state: &mut AppState) -> bool {
    use crate::app::match_runtime::{spatial_connection::Connection, spatial_replica::{ExpectedWorld, Rect}};
    let active = state.match_state.sim_runtime.spatial_preview_active();
    if !active {
        let addr = std::env::var_os("VERA20K_SPATIAL_PREVIEW_ADDR");
        let token = std::env::var_os("VERA20K_SPATIAL_PREVIEW_TOKEN");
        if addr.is_none() && token.is_none() { return false; }
        if !matches!(state.match_state.session_mode(), crate::app::match_runtime::session::SessionMode::Skirmish)
            || state.match_state.live_network.is_some() || state.match_state.match_diagnostics.is_replay_playback() {
            return false;
        }
        if !state.match_state.sim_runtime.is_installed() { return true; }
        let connection = (|| -> Result<Connection, String> {
            let address = addr.and_then(|a| a.into_string().ok()).ok_or("missing preview address")?
                .parse().map_err(|_| "invalid preview address")?;
            let token = token.and_then(|a| a.into_string().ok()).ok_or("missing preview token")?;
            let source = match state.match_state.map_meta.source() {
                Some(crate::map::source::LoadedMapSource::Loose { source_sha256, .. })
                | Some(crate::map::source::LoadedMapSource::Mix { source_sha256, .. })
                | Some(crate::map::source::LoadedMapSource::Bundled { source_sha256, .. }) => source_sha256.clone(),
                _ => return Err("preview requires a locally identified authored map".into()),
            };
            let rt = state.match_state.sim_runtime.home_runtime().ok_or("missing preview world")?;
            let terrain = rt.simulation.resolved_terrain().ok_or("missing preview terrain")?;
            let mut connection = Connection::new(address, &token, ExpectedWorld { map_source_sha256: source,
                rules_hash: format!("{:016x}", rt.resources.rules.simulation_config_hash()),
                width: terrain.width(), height: terrain.height() })?;
            let viewer = rt.simulation.session().current_house().ok_or("missing preview viewer house")?;
            let (roster, seat) = super::spatial_replica::local_roster(&rt.simulation, viewer)?;
            connection.require_local_roster(roster, seat)?;
            if let Some(session) = std::env::var_os("VERA20K_SPATIAL_PREVIEW_SESSION")
                .and_then(|value| value.into_string().ok())
                .filter(|value| !value.is_empty())
            {
                connection.require_session(&session)?;
            }
            Ok(connection)
        })();
        state.match_state.control.set_sandbox_full_visibility(false);
        if let Err(error) = state.match_state.sim_runtime.begin_spatial_preview(connection) {
            log::error!("spatial preview start failed: {error}");
            crate::app::system_dialog::report_spatial_preview_failure(&error);
        }
    }
    let dims = state.match_state.sim_runtime.runtime().and_then(|rt| rt.simulation.resolved_terrain())
        .map(|terrain| (terrain.width(), terrain.height()));
    if let Some((w,h)) = dims {
        let screen = state.frontend.chrome.screen();
        let (x,y) = crate::app::input::camera::screen_point_to_world_cell(&state.match_state.input,
            &state.match_state.sim_runtime, state.renderer.render_width(screen) as f32 * 0.5,
            state.renderer.render_height(screen) as f32 * 0.5);
        // Spatial mode returns before the ordinary Logic driver. Refresh the
        // latest cursor desire here as well, then consume any completed query
        // into the existing native foundation drawing input.
        let refresh_hover = |state: &mut AppState| {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(), state.frontend.chrome.screen());
            let (input, world) = state.match_state.camera_mut();
            update_building_placement_preview(
                &state.platform, &state.renderer, state.frontend.chrome.screen(),
                input, world, rules_source, &state.shell_rules, &state.settings,
                FoundationCentre::Tactical,
            );
        };
        let had_preview = state.match_state.input.building_placement_preview().is_some();
        refresh_hover(state);
        if had_preview && state.match_state.input.building_placement_preview().is_none() {
            state.platform.window.request_redraw();
        }
        match state.match_state.sim_runtime.service_spatial_preview(Rect::centered(x,y,w,h)) {
            Ok(true) => {
                refresh_hover(state);
                state.platform.window.request_redraw();
            }
            Ok(false) => {},
            Err(error) => {
                state.match_state.input.clear_building_placement_preview();
                log::error!("spatial preview stopped: {error}");
                crate::app::system_dialog::report_spatial_preview_failure(&error);
            },
        }
    }
    true
}

fn advance_in_game_runtime_mode(
    state: &mut AppState,
    mode: RuntimeAdvanceMode,
    startup_admitted: bool,
    main_tick_pumps_audio: bool,
) -> bool {
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    if service_spatial_preview(state) { return false; }
    let replaying = state.match_state.match_diagnostics.is_replay_playback();
    state
        .match_state
        .sync_multiplayer_pause_clock(crate::app::match_runtime::frame_pacer::wall_clock_ms());
    // ExecuteDoList64CD0C is a blocking message box inside this frame. Even
    // exact-step diagnostics must not admit another Logic pass while it waits.
    if super::network_failure::pending(
        state.frontend.chrome.screen(),
        state.match_state.control.frame_stopped(),
        &state.match_state.sim_runtime,
    ) {
        super::network_failure::show(
            &state.platform,
            &mut state.dialogs,
            &state.match_state.sim_runtime,
            &mut state.match_state.input,
            &mut state.match_state.match_presentation,
            &mut state.match_state.network_failure,
        );
        return false;
    }
    if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime) {
        // House4F8649/4F8772 services48D080 inside this Main_Tick;
        // it never re-enters55D7C2's timed-pause/Chrono/input prelude.
        let completed = advance_one_simulation_frame(
            state,
            TickLane::Ordinary,
            None,
            FrameResume::OutcomeWait,
            false,
            CatchUpPass::None,
        );
        state
            .match_state
            .sync_multiplayer_pause_clock(crate::app::match_runtime::frame_pacer::wall_clock_ms());
        return completed;
    }
    if let Some(committed) = resume_interrupted_frame(state, InterruptedFrame::TriggerMovie) {
        return committed;
    }
    crate::app::input::commands::reconcile_paid_super_weapon_cursor(
        &state.match_state.input,
        &mut state.match_state.sim_runtime,
        &state.match_state.match_diagnostics,
        state.match_state.live_network.as_ref(),
    );
    // VERA's canonical pause barrier is authoritative even for diagnostic
    // exact stepping. The derived predicate becomes true only after the
    // entire barrier frame, including a retained network transaction, finishes.
    // Transport and UI continue in the outer service loop.
    if state.match_state.multiplayer_paused()
        || state
            .match_state
            .match_presentation
            .effects()
            .narrative_sync()
            .pending()
    {
        return false;
    }
    if !replaying && !state.match_state.is_watching() {
        crate::app::input_driver::issue_flight_orders(&mut state.match_state);
        let mut sounds = UiSounds::default();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let (input, _, mut bus) = state.match_state.input_command_bus(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            rules_source,
            &state.shell_rules,
            &state.settings,
        );
        crate::app::input::build_repeat::top_up(input, &mut bus, &mut sounds);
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
    }
    let frame_stepping =
        matches!(mode, RuntimeAdvanceMode::WallClock { .. }) && state.diag.frame_step.requested();
    let resume_wait = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.pending_network_wait());
    // Locally paced frames keep their due time; see `admitted_frame_start_ms`.
    let mut paced_frame_start_ms = None;
    let pacer_timing_admits = match mode {
        RuntimeAdvanceMode::WallClock { now_ms } => {
            // Pure timing consult; pause/menu blocking belongs to the decision.
            let (game_speed, network_fps) = local_pacing_inputs(
                &state.match_state.sim_runtime,
                state.match_state.live_network.as_ref(),
                state
                    .match_state
                    .match_presentation
                    .in_game_options()
                    .game_speed as i32,
            );
            if let Some(live) = state
                .match_state
                .live_network
                .as_ref()
                .filter(|live| live.uses_sequenced_lockstep())
            {
                if live.has_terminal_network_error() {
                    true
                } else if let Some(runtime) = state.match_state.sim_runtime.runtime() {
                    let frame = runtime.simulation.session().binary_frame();
                    let inputs = online_pacing_inputs(
                        &state.platform,
                        &state.diag.frame_step,
                        &state.match_state,
                        frame,
                        now_ms,
                    );
                    state.platform.frame_pacer.admits_online_frame(
                        crate::util::time::Instant::now(),
                        frame,
                        live.committed_frontier(),
                        inputs,
                        resume_wait,
                    )
                } else {
                    false
                }
            } else {
                let pacer = &state.platform.frame_pacer;
                paced_frame_start_ms =
                    Some(pacer.admitted_frame_start_ms(now_ms, game_speed, network_fps));
                pacer.should_admit(now_ms, game_speed, network_fps, false)
            }
        }
        RuntimeAdvanceMode::ExactOneStep => false,
    };
    let wall_ms = match mode {
        RuntimeAdvanceMode::WallClock { now_ms } => now_ms,
        RuntimeAdvanceMode::ExactOneStep => crate::app::match_runtime::frame_pacer::wall_clock_ms(),
    };
    let frame_start_ms = paced_frame_start_ms.unwrap_or(wall_ms);
    let service_live = matches!(mode, RuntimeAdvanceMode::WallClock { .. })
        && !replaying
        && !state.match_state.menus.is_open()
        && !state.match_state.control.debug_pause()
        && !crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
    if service_live {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        state.match_state.poll_pause(
            &state.platform,
            &state.renderer,
            &state.diag,
            &state.frontend,
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
            wall_ms,
        );
    }
    let scenario_paused = state
        .match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().scenario_paused());
    if service_live
        && super::scenario_pause::blocks_main_tick(
            state.match_state.session_mode(),
            scenario_paused,
        )
        && pacer_timing_admits
    {
        // Main_Tick55D830..55D859 services53B560 and returns without Logic.
        // A Finish here admits the world only on the following pass. Its
        // Network_ServiceLoop (`0x0055D835`) comes first.
        if main_tick_pumps_audio {
            pump_audio_service(
                &state.platform,
                &state.renderer,
                &state.frontend,
                &state.movie_player,
                &state.match_state,
                &state.process_assets,
                state.loading.leased_assets(),
                &mut state.audio,
                &state.settings,
                &state.random,
                wall_ms,
                Some(frame_start_ms),
            );
        }
        apply_chrono_screen_step(state);
        state
            .platform
            .frame_pacer
            .record_admitted_frame(frame_start_ms);
        // The early return still draws the tactical view (0x0055D84F).
        state
            .match_state
            .match_presentation
            .effects_mut()
            .tactical_composite_mut()
            .note_main_tick();
    }
    let (paused, menu_open) = state.match_state.frame_pause_inputs();
    let mut decision = decide_runtime_pass(RuntimePassInputs {
        exact_step: matches!(mode, RuntimeAdvanceMode::ExactOneStep),
        window_active: state.platform.focus.window_active(),
        focus_frozen: crate::app::state::focus_freeze_active(&state.platform, &state.match_state),
        startup_admitted,
        frame_stepping,
        paused,
        scenario_paused: scenario_paused && !replaying,
        menu_open,
        session_mode: state.match_state.session_mode(),
        pacer_timing_admits,
        network_wait: state.match_state.network_wait.waiting(),
        network_dialog_open: state.match_state.network_wait.dialog_open(),
    });
    // The loadout screen issues gameplay records. Keep command admission and
    // dispatch active while players choose, also with the menu over it, unlike
    // the ordinary network menu.
    if state.match_state.session_mode().is_network() && state.match_state.dropship_screen.is_some()
    {
        decision.tick_lane = TickLane::Ordinary;
    }
    if resume_wait {
        // Native Wait_For_Players is inside the already admitted MainTick.
        // Pacing and pause cannot re-admit that frame. Before0xEA opens,
        // Wait_For_Players6497F1..64984D still services tactical input; the
        // existing dialog gate alone suppresses that presentation work.
        decision.run_sim = !state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.uses_sequenced_lockstep())
            || pacer_timing_admits;
        decision.tick_lane = TickLane::Ordinary;
        decision.admitted_by_pacer = matches!(mode, RuntimeAdvanceMode::WallClock { .. });
    }
    let mut replay_steps = 1;
    if replaying {
        let can_advance = state.match_state.match_diagnostics.playback_can_advance();
        decision.run_sim &= can_advance;
        if decision.run_sim
            && decision.admitted_by_pacer
            && !frame_stepping
            && !resume_wait
            && matches!(mode, RuntimeAdvanceMode::WallClock { .. })
        {
            replay_steps = state.match_state.match_diagnostics.replay_frames_due();
            if replay_steps == 0 {
                state
                    .platform
                    .frame_pacer
                    .record_admitted_frame(frame_start_ms);
                decision.run_sim = false;
            }
        }
        decision.frames_running &= can_advance;
        decision.tactical_mutation = false;
        // Camera remains available when the last recorded frame is frozen.
        decision.scroll_input = state.platform.focus.window_active()
            && !crate::app::state::focus_freeze_active(&state.platform, &state.match_state);
        decision.camera_scroll = decision.scroll_input;
    }
    if frame_stepping {
        state.diag.frame_step.consume();
        if let RuntimeAdvanceMode::WallClock { now_ms } = mode {
            state.platform.frame_pacer.reanchor(now_ms);
        }
    }

    let watcher_catching_up =
        decision.run_sim && !replaying && state.match_state.watcher_catching_up(wall_ms as u32);
    // Defer the per-picture presentation/camera tail only inside a watcher's
    // active `service_match_runtime_pass` slice, where `finish_watcher_catch_up_burst`
    // is guaranteed to run once after the slice exits.
    let defer_visual_tail =
        watcher_catching_up && state.platform.frame_pacer.in_watcher_service_slice();
    if defer_visual_tail {
        state.platform.frame_pacer.mark_watcher_tail_deferred();
    }

    // Scrolling runs on the camera's own clock so its speed never follows the
    // game speed. A diagnostic step is one exact poll and reads no wall clock.
    // On intermediate watcher catch-up ticks, leave the scroll clock unstamped
    // so `finish_watcher_catch_up_burst` applies the full slice's arrow-key,
    // edge-scroll and wheel-zoom movement once per presented picture.
    let scroll_steps = if defer_visual_tail {
        crate::app::input::camera::ScrollSteps::None
    } else {
        match mode {
            RuntimeAdvanceMode::WallClock { .. } => crate::app::input::camera::take_scroll_steps(
                &mut state.match_state.input,
                decision.camera_scroll,
                decision.frames_running,
                decision.run_sim,
            ),
            RuntimeAdvanceMode::ExactOneStep if decision.scroll_input => {
                crate::app::input::camera::ScrollSteps::Whole
            }
            RuntimeAdvanceMode::ExactOneStep => crate::app::input::camera::ScrollSteps::None,
        }
    };
    // Sample the gesture once, before simulation. Apply its request at the
    // native Tactical__AI/pre-follow seam, after this frame's bounds writers.
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let mouse_scroll = if defer_visual_tail {
        None
    } else {
        #[cfg(target_os = "horizon")]
        let shell_input_blocked = crate::app::frontend::shell_transition::blocks_shell_input(
            &state.frontend.slide_context(),
            &state.exit,
        );
        #[cfg(target_os = "horizon")]
        let stick_blocked = state.match_state.paused()
            || state.match_state.network_wait.dialog_open()
            || shell_input_blocked;
        let (input, world) = state.match_state.camera_mut();
        let sampled = crate::app::input::camera::sample_mouse_scroll(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            input,
            world,
            rules_source,
            &state.shell_rules,
            &state.settings,
            decision.scroll_input,
            scroll_steps,
        );
        #[cfg(target_os = "horizon")]
        let sampled = sampled.map(|mouse| {
            if matches!(mode, RuntimeAdvanceMode::WallClock { .. }) {
                let stick = crate::app::input::camera::sample_horizon_stick_scroll(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    input,
                    world,
                    scroll_steps,
                    stick_blocked,
                );
                (mouse.0 + stick.0, mouse.1 + stick.1)
            } else {
                mouse
            }
        });
        sampled
    };
    if decision.run_sim {
        let tick_lane = decision.tick_lane;
        let resume = if resume_wait {
            FrameResume::NetworkWait
        } else {
            FrameResume::None
        };
        if decision.admitted_by_pacer && !resume_wait {
            // MainTick arms its timer before Logic; time already spent in
            // Wait_For_Players must not restart that interval on completion.
            state
                .platform
                .frame_pacer
                .record_admitted_frame(frame_start_ms);
        }
        // Which frames go to the simulation thread: [`frame_ticks_inline`]
        // (docs/en/sim-thread.md).
        let (game_speed, network_fps) = local_pacing_inputs(
            &state.match_state.sim_runtime,
            state.match_state.live_network.as_ref(),
            state
                .match_state
                .match_presentation
                .in_game_options()
                .game_speed as i32,
        );
        let pacer = &state.platform.frame_pacer;
        let hashes_state = !replaying
            && state
                .match_state
                .sim_runtime
                .runtime()
                .is_some_and(|rt| rt.simulation.next_frame_hashes_state());
        let now = crate::util::time::Instant::now();
        // Online, the relay's frontier and the online pacer admit the next
        // frame (the catch-up loop in `App::service_match_runtime`).
        let (another_pass_follows, online_frame_first) = match state
            .match_state
            .live_network
            .as_ref()
            .filter(|live| live.uses_sequenced_lockstep() && !live.has_terminal_network_error())
        {
            // A frame step has cleared its request above; it ticks inline
            // whatever this answers.
            Some(live) => (
                false,
                state.match_state.sim_runtime.runtime().is_some_and(|rt| {
                    let next_frame = rt.simulation.session().binary_frame().wrapping_add(1);
                    pacer.another_online_frame_first(
                        now,
                        next_frame,
                        live.committed_frontier(),
                        online_pacing_inputs(
                            &state.platform,
                            &state.diag.frame_step,
                            &state.match_state,
                            next_frame,
                            wall_ms,
                        ),
                    )
                }),
            ),
            None => (
                pacer.another_pass_follows(
                    now,
                    crate::app::match_runtime::frame_pacer::wall_clock_ms(),
                    game_speed,
                    network_fps,
                ),
                false,
            ),
        };
        let inline = frame_ticks_inline(
            frame_stepping
                || matches!(mode, RuntimeAdvanceMode::ExactOneStep)
                || watcher_catching_up,
            super::sim_host::sim_thread_always(),
            hashes_state,
            another_pass_follows,
            online_frame_first,
            state.match_state.sim_runtime.lend_cost(),
            pacer.expected_frame_cost(),
        );
        let catch_up_pass = if watcher_catching_up {
            if defer_visual_tail {
                CatchUpPass::Intermediate
            } else {
                CatchUpPass::Final
            }
        } else {
            CatchUpPass::None
        };
        let debug_frames = if replaying {
            replay_steps.saturating_sub(1)
        } else if !frame_stepping
            && debug_speed_allowed(
                state.match_state.session_mode(),
                state.match_state.live_network.is_some(),
            ) {
            state.platform.frame_pacer.debug_speed().saturating_sub(1)
        } else {
            0
        };
        let mut frame_committed = advance_one_simulation_frame(
            state,
            tick_lane,
            mouse_scroll,
            resume,
            inline || debug_frames > 0,
            catch_up_pass,
        );
        // Debug speed runs further frames in this paced pass, each through
        // the same frame transaction; the pacer interval is unchanged.
        for frame in 1..=debug_frames {
            if replaying
                && !state
                    .match_state
                    .match_diagnostics
                    .playback_can_advance()
            {
                break;
            }
            // A stopped frame's world must not run again.
            if state.match_state.control.frame_stopped()
                || state.match_state.scenario_outcome.is_some()
                || state.match_state.scenario_exit.is_some()
                || crate::app::App::local_outcome_exit_ready(&state.match_state)
                || crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
                || pending_trigger_movie(&state.match_state.sim_runtime)
            {
                break;
            }
            frame_committed |= advance_one_simulation_frame(
                state,
                tick_lane,
                None,
                FrameResume::None,
                inline || frame < debug_frames,
                CatchUpPass::None,
            );
        }
        if pending_trigger_movie(&state.match_state.sim_runtime) {
            return false;
        }
        // One Main_Tick, one tactical composite (RenderFrame 0x0055D8F2),
        // however many frames debug speed runs in this pass. A frame on the
        // simulation thread has nothing to show yet: its composite is noted
        // when it finishes ([`finish_threaded_frame`]), so its picture is
        // drawn once, not once now and again then.
        if !state.match_state.sim_runtime.is_lent() {
            state
                .match_state
                .match_presentation
                .effects_mut()
                .tactical_composite_mut()
                .note_main_tick();
        }
        state
            .match_state
            .sync_multiplayer_pause_clock(crate::app::match_runtime::frame_pacer::wall_clock_ms());
        if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime) {
            return false;
        }
        if super::network_failure::pending(
            state.frontend.chrome.screen(),
            state.match_state.control.frame_stopped(),
            &state.match_state.sim_runtime,
        ) {
            super::network_failure::show(
                &state.platform,
                &mut state.dialogs,
                &state.match_state.sim_runtime,
                &mut state.match_state.input,
                &mut state.match_state.match_presentation,
                &mut state.match_state.network_failure,
            );
            return false;
        }
        // A frame sent to the simulation thread has no result yet: the pass
        // that finishes it does this ([`finish_threaded_frame`]).
        if frame_committed || !state.match_state.sim_runtime.is_lent() {
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            after_frame(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                &mut state.match_state,
                rules_source,
                &state.shell_rules,
                &state.process_assets,
                &state.strings,
                &mut state.audio,
                &state.settings,
                frame_committed,
                defer_visual_tail,
            );
        }
    } else if let Some(request) = mouse_scroll {
        let (input, world) = state.match_state.camera_mut();
        crate::app::input::camera::commit_camera_scroll(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            input,
            world,
            &state.settings,
            request,
        );
    }
    if defer_visual_tail {
        // Intermediate ticks of a watcher's fast-forward slice skip the
        // per-picture presentation/UI/audio pass (which captures a full
        // presentation frame via `ensure_frame`); `finish_watcher_catch_up_burst`
        // refreshes presentation once right before the next presented picture.
        let _ = state.match_state.match_audio.sound_events_mut().drain();
        return decision.run_sim;
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    // The start recorded above for a frame the pacer admitted.
    let tick_start_ms =
        (decision.run_sim && decision.admitted_by_pacer && !resume_wait).then_some(frame_start_ms);
    after_simulation_pass(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &state.movie_player,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        state.loading.leased_assets(),
        &state.strings,
        &mut state.audio,
        &state.settings,
        &state.random,
        decision,
        main_tick_pumps_audio,
        tick_start_ms,
        scroll_steps,
        match mode {
            RuntimeAdvanceMode::WallClock { .. } => ZoomClock::Live,
            RuntimeAdvanceMode::ExactOneStep => ZoomClock::ExactStep,
        },
        replaying,
    )
}

/// The client work that follows one frame's result, committed or not.
fn after_frame(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    frame_committed: bool,
    defer_visual_tail: bool,
) {
    // What the frame sent client modules waits for the next render frame
    // (`ui_modules`); taken first, before a draw captures the frame again.
    if frame_committed {
        let mut view = match_state.presentation_mut();
        crate::app::ui_modules::collect_sim_outbox(&mut view);
    }
    #[cfg(feature = "telemetry-dashboard")]
    if frame_committed && diag.telemetry_active() {
        match_state.telemetry_tick_rate.record(Instant::now());
    }
    if frame_committed {
        // House4F92E2's strip pass reaches this frame as a pending
        // recheck; membership must not wait for the next player input. Keep
        // pending membership rechecks live even on deferred watcher catch-up
        // ticks so `ProductionFactoryLinked` for a newly unlocked cameo is
        // never dropped when following a player across a 200 ms burst.
        let recheck = match_state
            .match_presentation
            .sidebar()
            .projection()
            .model
            .cameo_recheck_pending();
        if defer_visual_tail {
            if recheck {
                let frontend_view = frontend.presentation_view(match_state.session_mode());
                crate::app::presentation::sidebar_render::refresh_sidebar_projection(
                    platform,
                    renderer,
                    diag,
                    frontend_view,
                    &mut match_state.presentation_mut(),
                    rules_source,
                    shell_rules,
                    process_assets,
                    strings,
                    audio,
                    settings,
                );
            }
            return;
        }
        // Native Strip AI6A8CF3 requests redraw throughout the authored
        // flash window, even with no input. Reuse the one projection owner
        // only in these windows; ordinary idle ticks do not enumerate cameos.
        let flashing = match_state.sim_runtime.runtime().is_some_and(|runtime| {
            match_state
                .match_presentation
                .sidebar_mut()
                .projection_mut()
                .model
                .cameo_redraw_requested(runtime.simulation.session().binary_frame() as i32)
        });
        // StripDraw6A9540 asks each entry's availability and reads its
        // Factory while drawing, so the drawn state follows the simulation
        // even when no pass, input or flash window rebuilt the projection
        // this frame.
        if recheck || flashing {
            // The rebuilt view takes the same drawn state.
            let frontend_view = frontend.presentation_view(match_state.session_mode());
            crate::app::presentation::sidebar_render::refresh_sidebar_projection(
                platform,
                renderer,
                diag,
                frontend_view,
                &mut match_state.presentation_mut(),
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                settings,
            );
        } else {
            crate::app::presentation::sidebar_render::refresh_sidebar_cameo_draw_state(
                &mut match_state.presentation_mut(),
            );
        }
        crate::app::presentation::sw_sidebar::refresh_draw_state(
            &mut match_state.presentation_mut(),
        );
    }
}

/// Finish the frame the simulation thread ran since the last pass: its tail,
/// then the client work that follows a frame. Every pass starts with it, so
/// pause service, exit routing, menus and saves read a world whose last tick
/// the client has fully taken. Nothing happens when no tick is out.
pub(crate) fn finish_threaded_frame(state: &mut AppState) {
    let Some(frame_committed) = finish_threaded_tick(state, None) else {
        return;
    };
    finish_frame_pass(state, frame_committed);
}

fn finish_frame_pass(state: &mut AppState, frame_committed: bool) {
    if crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
        || super::network_failure::pending(
            state.frontend.chrome.screen(),
            state.match_state.control.frame_stopped(),
            &state.match_state.sim_runtime,
        )
        || pending_trigger_movie(&state.match_state.sim_runtime)
    {
        return;
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    after_frame(
        &state.platform,
        &state.renderer,
        &state.diag,
        &state.frontend,
        &mut state.match_state,
        rules_source,
        &state.shell_rules,
        &state.process_assets,
        &state.strings,
        &mut state.audio,
        &state.settings,
        frame_committed,
        false,
    );
    // What the pass that admitted the frame left to its result: the
    // Main_Tick's tactical composite, and its audio pump after Logic
    // (`0x0055DE4A`), so the tick's sounds start now and not when the next
    // frame is admitted.
    state
        .match_state
        .match_presentation
        .effects_mut()
        .tactical_composite_mut()
        .note_main_tick();
    crate::app::presentation::building_anim::drain_sound_events(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        &mut state.match_state.presentation_mut(),
        &state.process_assets,
        &mut state.audio.sfx_player,
        &state.settings,
    );
    if main_tick_owns_audio_pump(state.frontend.chrome.screen(), &state.match_state, true) {
        // No frame is admitted while a tick is out, so the pacer's last start
        // is this tick's: the frame the pacer admitted, or the movie resume's
        // reanchor.
        let now_ms = super::frame_pacer::wall_clock_ms();
        pump_audio_service(
            &state.platform,
            &state.renderer,
            &state.frontend,
            &state.movie_player,
            &state.match_state,
            &state.process_assets,
            state.loading.leased_assets(),
            &mut state.audio,
            &state.settings,
            &state.random,
            now_ms,
            state.platform.frame_pacer.last_frame_start(now_ms),
        );
    }
}

/// A pass that finds a tick still on the simulation thread
/// (docs/en/sim-thread.md): it admits no frame, as a pass the pacer does not
/// admit, and takes nothing from the world, reading the frame published for
/// the tick. The camera takes the steps its own clock owes, so scrolling
/// keeps the picture rate however long the tick takes, and the per-pass
/// presentation services run.
pub(crate) fn service_beside_tick<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    loading_assets: Option<&AssetManager>,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    random: &crate::app::process_random::ProcessRandom,
) {
    if *frontend.chrome.screen() != GameScreen::InGame {
        return;
    }
    let replaying = match_state.match_diagnostics.is_replay_playback();
    let scenario_paused = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().scenario_paused());
    let decision = decide_runtime_pass(RuntimePassInputs {
        exact_step: false,
        window_active: platform.focus.window_active(),
        focus_frozen: crate::app::state::focus_freeze_active(platform, match_state),
        startup_admitted: match_state.startup.admits_ordinary_tick(),
        frame_stepping: false,
        paused: match_state.paused(),
        scenario_paused: scenario_paused && !replaying,
        menu_open: match_state.menus.is_open(),
        session_mode: match_state.session_mode(),
        pacer_timing_admits: false,
        network_wait: match_state.network_wait.waiting(),
        network_dialog_open: match_state.network_wait.dialog_open(),
    });
    let scroll_steps = crate::app::input::camera::take_scroll_steps(
        &mut match_state.input,
        decision.camera_scroll,
        decision.frames_running,
        false,
    );
    let sampled = {
        #[cfg(target_os = "horizon")]
        let stick_blocked = match_state.paused()
            || match_state.network_wait.dialog_open()
            || frontend.shell_exit.is_some();
        let (input, world) = match_state.camera_mut();
        let sampled = crate::app::input::camera::sample_mouse_scroll(
            platform,
            renderer,
            frontend.chrome.screen(),
            input,
            world,
            rules_source,
            shell_rules,
            settings,
            decision.scroll_input,
            scroll_steps,
        );
        #[cfg(target_os = "horizon")]
        let sampled = sampled.map(|mouse| {
            let stick = crate::app::input::camera::sample_horizon_stick_scroll(
                platform,
                renderer,
                frontend.chrome.screen(),
                input,
                world,
                scroll_steps,
                stick_blocked,
            );
            (mouse.0 + stick.0, mouse.1 + stick.1)
        });
        sampled
    };
    if let Some(request) = sampled {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::commit_camera_scroll(
            platform,
            renderer,
            frontend.chrome.screen(),
            input,
            world,
            settings,
            request,
        );
    }
    // A held key release has not reached the keys yet: an arrow it lets go
    // must not keep scrolling until the tick is back.
    let keyboard_steps = if platform.window_events_held() {
        crate::app::input::camera::ScrollSteps::None
    } else {
        scroll_steps
    };
    after_simulation_pass(
        platform,
        renderer,
        diag,
        frontend,
        movie_player,
        match_state,
        rules_source,
        shell_rules,
        process_assets,
        loading_assets,
        strings,
        audio,
        settings,
        random,
        decision,
        false,
        None,
        keyboard_steps,
        ZoomClock::Live,
        replaying,
    );
}

/// Move the simulation's pending radar marks into the minimap's
/// backlog. Without a minimap they stay with the simulation.
pub(crate) fn drain_radar_marks(match_state: &mut super::state::MatchState) {
    let Some(minimap) = match_state.match_presentation.radar_mut().minimap_mut() else {
        return;
    };
    if let Some((terrain, visibility)) = match_state.sim_runtime.take_radar_marks() {
        minimap.queue_radar_terrain_cells(terrain);
        minimap.queue_radar_visibility_marks(visibility);
    }
}

/// What every pass does after its simulation step, whether or not a frame
/// ran. `tick_start_ms` is the start the pass recorded for a frame the pacer
/// admitted, from which that Main_Tick's audio pump measures its gate
/// ([`pump_audio_service`]).
fn after_simulation_pass<R>(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    movie_player: &MoviePlayer<R>,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    loading_assets: Option<&AssetManager>,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    random: &crate::app::process_random::ProcessRandom,
    decision: RuntimePassDecision,
    main_tick_pumps_audio: bool,
    tick_start_ms: Option<u64>,
    scroll_steps: crate::app::input::camera::ScrollSteps,
    zoom_clock: ZoomClock,
    replaying: bool,
) -> bool {
    // MainThrottle55E33B publishes Logic visits per60 wall-clock buckets,
    // including the path where the pacer admitted no simulation frame.
    let wall_ms = crate::app::diagnostics::state::radar_presentation_ms(
        diag,
        match_state.sim_runtime.committed_tick(),
    );
    match_state
        .match_presentation
        .detail_mut()
        .throttle_tail(wall_ms);

    // Ordered native source/global operations were applied with the frame
    // output; they alone relight cells. Follow the detail option.
    refresh_cell_lighting(
        &match_state.sim_runtime,
        &mut match_state.match_presentation,
    );

    let sidebar_visits = crate::app::presentation::sidebar_gadgets::current_sidebar_action_visits(
        match_state.presentation_view(),
        decision.sidebar_action,
    );
    crate::app::presentation::building_anim::update_power_bar_anim(
        platform,
        renderer,
        frontend.chrome.screen(),
        &mut match_state.presentation_mut(),
        settings,
        wall_ms,
        sidebar_visits,
    );
    crate::app::presentation::sidebar_render::advance_sidebar_credits(
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        sidebar_visits,
    );
    let left_sw_active = !platform.capture.map_picture()
        && !platform.capture.running()
        && settings.effective_left_sw_bar();
    crate::app::presentation::sidebar_gadgets::update_sidebar_gadget_state(
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        sidebar_visits,
        left_sw_active,
    );
    // Every unlocked pass republishes the complete sidebar projection,
    // including the retained House power pair the tooltip driver reads.
    if match_state
        .match_presentation
        .sidebar()
        .projection()
        .view()
        .is_some()
        && !match_state.is_input_locked()
    {
        let frontend_view = frontend.presentation_view(match_state.session_mode());
        crate::app::presentation::sidebar_render::republish_sidebar_projection(
            platform,
            renderer,
            diag,
            frontend_view,
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
        crate::app::input::chrome_input::refresh_pointer(
            platform,
            renderer,
            frontend_view,
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            settings,
        );
    }
    // The audio service is NOT gated on the simulation. gamemd's
    // `AudioSystem::Pump @ 0x00406F70` hangs off `Network_ServiceLoop @
    // 0x0048D080`, whose callers include `Main_Tick` itself (offline, the
    // running match's: `main_tick_owns_audio_pump`), the network modes'
    // `Main::ThrottleFrame @ 0x0055E160`, `ProcessModalServicePump @
    // 0x00623120`, the House and GameExit waits and `ShellDialog::RunUntilResult
    // @ 0x0060D380`, so the sound arbiter, the EVA queue and `ThemeClass::AI`
    // keep running behind a pause, an open menu and a loading screen alike.
    // Pause is expressed separately, by suspending the events and stopping the
    // playing channels (`GamePause::Enter @ 0x00406F00`).
    // `ThemeClass::AI` itself runs from `pump_audio_service` on every screen;
    // only `Main_Tick @ 0x0055D360`'s scenario-running head rule (retained ==
    // -1 -> `Queue_Song(-2)`; `InGameMusic == 0` -> `Stop(1)` + `Queue(-3)`)
    // belongs to the in-game frame.
    #[cfg(feature = "video")]
    let music_now_ms = renderer
        .video
        .audio_clock_ms()
        .unwrap_or_else(crate::app::match_runtime::frame_pacer::wall_clock_ms);
    #[cfg(not(feature = "video"))]
    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    if audio.is_restore_muted() {
        let _ = match_state.match_audio.sound_events_mut().drain();
    } else {
        crate::app::presentation::building_anim::drain_sound_events(
            platform,
            renderer,
            frontend.chrome.screen(),
            &mut match_state.presentation_mut(),
            process_assets,
            &mut audio.sfx_player,
            settings,
        );
    }
    let in_game_music = settings.in_game_music();
    audio.main_tick_theme(in_game_music, music_now_ms);
    // Main_Tick's Network_ServiceLoop after Logic (`0x0055DE4A`). Logic's
    // sounds reach the arbiter in the drain above, so they start in this
    // same Main_Tick, as native's direct submissions do. A frame on the
    // simulation thread has delivered none yet: its pump runs when it
    // finishes ([`finish_threaded_frame`]).
    if decision.run_sim && main_tick_pumps_audio && !match_state.sim_runtime.is_lent() {
        pump_audio_service(
            platform,
            renderer,
            frontend,
            movie_player,
            match_state,
            process_assets,
            loading_assets,
            audio,
            settings,
            random,
            music_now_ms,
            tick_start_ms,
        );
    }
    let messages_editing = match_state.messages.editing();
    {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::queue_keyboard_scroll(
            input,
            world,
            messages_editing,
            scroll_steps,
        );
    }
    if decision.tactical_mutation || replaying {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::animate_zoom(
            platform,
            renderer,
            frontend.chrome.screen(),
            input,
            world,
            settings,
            zoom_clock,
        );
    }
    if decision.tactical_mutation {
        let (input, world) = match_state.camera_mut();
        update_building_placement_preview(
            platform,
            renderer,
            frontend.chrome.screen(),
            input,
            world,
            rules_source,
            shell_rules,
            settings,
            FoundationCentre::Tactical,
        );
    }
    decision.run_sim
}

/// The online pacer's inputs for canonical `frame`: the relay's timing and
/// whether `frame` is being recovered. `None` while the match is held
/// (paused, focus-frozen, scenario-paused, replaying or frame-stepping) or
/// before the relay's timing arrives; the committed frontier alone then
/// admits frames (`LocalFramePacer::admits_canonical_frame`). The pass, the
/// lend decision, the catch-up service and the render continuation all ask
/// this; each keeps its own policy for a terminal network error.
pub(crate) fn online_pacing_inputs(
    platform: &crate::app::PlatformState,
    frame_step: &crate::app::diagnostics::state::DebugFrameStep,
    match_state: &MatchState,
    frame: u32,
    now_ms: u64,
) -> Option<super::frame_pacer::OnlinePacingInputs> {
    let live = match_state.live_network.as_ref()?;
    let session = match_state.sim_runtime.runtime()?.simulation.session();
    if match_state.paused_besides_menus()
        || crate::app::state::focus_freeze_active(platform, match_state)
        || session.scenario_paused()
        || match_state.match_diagnostics.is_replay_playback()
        || frame_step.requested()
    {
        return None;
    }
    Some(super::frame_pacer::OnlinePacingInputs {
        timing: live.sequenced_timing()?,
        recovery: live.recovery_status(now_ms as u32, frame),
        frame_received_at: live.frame_received_at(frame),
    })
}

/// Whether the current tick is part of a watcher's fast-forward catch-up slice.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CatchUpPass {
    None,
    /// More catch-up ticks will follow before the next drawn picture.
    Intermediate,
    /// Catching up, and this tick may be followed by a drawn picture.
    Final,
}

impl CatchUpPass {
    fn is_catching_up(self) -> bool {
        !matches!(self, Self::None)
    }

    fn defer_visual_tail(self) -> bool {
        matches!(self, Self::Intermediate)
    }
}

/// Complete presentation, camera and audio refreshes deferred during a
/// watcher's fast-forward catch-up slice so the picture about to be drawn has
/// fresh atlases, fog generation, cell lighting, relation colours, sidebar
/// projection, pointer, arrow-key/mouse-scroll camera motion and wheel zoom.
#[allow(clippy::too_many_arguments)]
pub(crate) fn finish_watcher_catch_up_burst(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
    frame_committed: bool,
) {
    if *frontend.chrome.screen() != GameScreen::InGame
        || match_state.sim_runtime.is_lent()
        || !match_state.sim_runtime.is_installed()
    {
        return;
    }
    // Keep off-map cell lookups during the watcher's deferred presentation and
    // camera refresh private so they never stamp the simulation fallback cell.
    let _burst = process_assets.shared_cell_dummy.detach();
    if let Some(owner) = preferred_local_owner_name(&match_state.sim_runtime)
        && let Some((rt, _)) = match_state.sim_runtime.tick_parts()
    {
        rt.simulation
            .prepare_match_fog_view(&owner, &rt.resources.rules);
    }
    let asked = match_state
        .match_presentation
        .sidebar()
        .projection()
        .model
        .asked_types(&[]);
    match_state
        .match_presentation
        .effects_mut()
        .frame_cache_mut()
        .ask_sidebar_types(&match_state.sim_runtime, &asked);
    refresh_cell_lighting(
        &match_state.sim_runtime,
        &mut match_state.match_presentation,
    );
    if match_state.match_presentation.colors().recolor_active() {
        match_state.refresh_relation_colors();
    }
    if match_state
        .match_presentation
        .atlases()
        .atlas_refresh_owed()
        || atlas_check_finds_miss(
            &match_state.sim_runtime,
            &mut match_state.match_presentation,
        )
    {
        refresh_entity_atlases(
            renderer,
            &match_state.sim_runtime,
            &mut match_state.match_presentation,
            process_assets,
        );
    }
    let rules_source = crate::app::shell_rules::RulesSource::of(
        frontend.chrome.shell_route(),
        frontend.chrome.screen(),
    );
    let modal_holding_frame = crate::app::App::house_outcome_wait_pending(&match_state.sim_runtime)
        || super::network_failure::pending(
            frontend.chrome.screen(),
            match_state.control.frame_stopped(),
            &match_state.sim_runtime,
        )
        || pending_trigger_movie(&match_state.sim_runtime);
    if !modal_holding_frame {
        after_frame(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
            frame_committed,
            false,
        );
    }
    let wall_ms = crate::app::diagnostics::state::radar_presentation_ms(
        diag,
        match_state.sim_runtime.committed_tick(),
    );
    match_state
        .match_presentation
        .detail_mut()
        .throttle_tail(wall_ms);
    let replaying = match_state.match_diagnostics.is_replay_playback();
    let scenario_paused = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.session().scenario_paused());
    let camera_decision = decide_runtime_pass(RuntimePassInputs {
        exact_step: false,
        window_active: platform.focus.window_active(),
        focus_frozen: crate::app::state::focus_freeze_active(platform, match_state),
        startup_admitted: match_state.startup.admits_ordinary_tick(),
        frame_stepping: false,
        paused: match_state.paused(),
        scenario_paused: scenario_paused && !replaying,
        menu_open: match_state.menus.is_open(),
        session_mode: match_state.session_mode(),
        pacer_timing_admits: false,
        network_wait: match_state.network_wait.waiting(),
        network_dialog_open: match_state.network_wait.dialog_open(),
    });
    let sidebar_visits = crate::app::presentation::sidebar_gadgets::current_sidebar_action_visits(
        match_state.presentation_view(),
        camera_decision.sidebar_action,
    );
    crate::app::presentation::building_anim::update_power_bar_anim(
        platform,
        renderer,
        frontend.chrome.screen(),
        &mut match_state.presentation_mut(),
        settings,
        wall_ms,
        sidebar_visits,
    );
    crate::app::presentation::sidebar_render::advance_sidebar_credits(
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        sidebar_visits,
    );
    let left_sw_active = !platform.capture.map_picture()
        && !platform.capture.running()
        && settings.effective_left_sw_bar();
    crate::app::presentation::sidebar_gadgets::update_sidebar_gadget_state(
        &mut match_state.presentation_mut(),
        rules_source,
        shell_rules,
        sidebar_visits,
        left_sw_active,
    );
    if match_state
        .match_presentation
        .sidebar()
        .projection()
        .view()
        .is_some()
        && !match_state.is_input_locked()
    {
        let frontend_view = frontend.presentation_view(match_state.session_mode());
        crate::app::presentation::sidebar_render::republish_sidebar_projection(
            platform,
            renderer,
            diag,
            frontend_view,
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            process_assets,
            strings,
            audio,
            settings,
        );
        crate::app::input::chrome_input::refresh_pointer(
            platform,
            renderer,
            frontend_view,
            &mut match_state.presentation_mut(),
            rules_source,
            shell_rules,
            strings,
            settings,
        );
    }
    // Apply arrow-key scrolling, edge scrolling, right-drag scrolling and
    // wheel zoom once per slice so watcher camera controls stay responsive
    // throughout catch-up without wasting per-tick work.
    let messages_editing = match_state.messages.editing();
    apply_watcher_catch_up_camera(
        platform,
        renderer,
        frontend.chrome.screen(),
        match_state,
        rules_source,
        shell_rules,
        settings,
        messages_editing,
        camera_decision.camera_scroll,
        camera_decision.scroll_input,
        camera_decision.frames_running,
        camera_decision.tactical_mutation || replaying,
    );
    let _ = match_state.match_audio.sound_events_mut().drain();
    #[cfg(feature = "video")]
    let music_now_ms = renderer
        .video
        .audio_clock_ms()
        .unwrap_or_else(crate::app::match_runtime::frame_pacer::wall_clock_ms);
    #[cfg(not(feature = "video"))]
    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    audio.main_tick_theme(settings.in_game_music(), music_now_ms);
}

/// Apply one fast-forward slice's camera movement (arrow keys, edge/right-drag
/// scroll and smooth wheel zoom) onto the live camera state.
#[allow(clippy::too_many_arguments)]
fn apply_watcher_catch_up_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    settings: &RetailOptionsProfile,
    messages_editing: bool,
    camera_scroll: bool,
    scroll_input: bool,
    frames_running: bool,
    zoom_allowed: bool,
) {
    // 16 steps x 16 ms = 256 ms covers a full 200 ms watcher catch-up slice
    // without truncating scroll distance at the normal 8-step (128 ms) cap.
    const WATCHER_SLICE_MAX_SCROLL_STEPS: u32 = 16;
    let scroll_steps = crate::app::input::camera::take_scroll_steps_capped(
        &mut match_state.input,
        camera_scroll,
        frames_running,
        true,
        WATCHER_SLICE_MAX_SCROLL_STEPS,
    );
    let mouse_scroll = {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::sample_mouse_scroll(
            platform,
            renderer,
            screen,
            input,
            world,
            rules_source,
            shell_rules,
            settings,
            scroll_input,
            scroll_steps,
        )
    };
    {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::queue_keyboard_scroll(
            input,
            world,
            messages_editing,
            scroll_steps,
        );
    }
    if mouse_scroll.is_some() || scroll_steps != crate::app::input::camera::ScrollSteps::None {
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::commit_camera_scroll(
            platform,
            renderer,
            screen,
            input,
            world,
            settings,
            mouse_scroll.unwrap_or((0.0, 0.0)),
        );
    }
    if zoom_allowed {
        // The spring covers the entire elapsed slice in one update.
        let (input, world) = match_state.camera_mut();
        crate::app::input::camera::animate_zoom(
            platform,
            renderer,
            screen,
            input,
            world,
            settings,
            ZoomClock::Live,
        );
    }
}

fn advance_one_simulation_frame(
    state: &mut AppState,
    tick_lane: TickLane,
    mouse_scroll: Option<(f32, f32)>,
    resume: FrameResume,
    // Whether the frame must end inside the call: an exact step or a debug
    // frame step never goes to the simulation thread.
    inline: bool,
    catch_up_pass: CatchUpPass,
) -> bool {
    // docs/en/sim-thread.md phase 4: the tick the simulation thread ran since
    // the last pass finishes first, so this frame starts from its results.
    // That tail takes this pass's camera scroll.
    let threaded_finished = finish_threaded_tick(state, mouse_scroll);
    let mouse_scroll = if threaded_finished.is_some() {
        None
    } else {
        mouse_scroll
    };
    if threaded_finished.is_some()
        && (crate::app::App::house_outcome_wait_pending(&state.match_state.sim_runtime)
            || super::network_failure::pending(
                state.frontend.chrome.screen(),
                state.match_state.control.frame_stopped(),
                &state.match_state.sim_runtime,
            )
            || state.match_state.control.frame_stopped()
            || pending_trigger_movie(&state.match_state.sim_runtime)
            || pending_network_wait(&state.match_state.sim_runtime))
    {
        // The next pass resumes that frame inline.
        return threaded_finished.unwrap_or(false);
    }
    let replaying = state.match_state.match_diagnostics.is_replay_playback();
    let resuming = resume != FrameResume::None;
    // MainTick55D3DA..55DE3A: a House outcome modal can suspend Logic before
    // Queue_AI. Keep its start with the live channel until that boundary, then
    // take it once; subsequent network-wait polls do not add samples.
    if !resuming && let Some(live) = state.match_state.live_network.as_mut() {
        live.begin_processing(super::frame_pacer::wall_clock_ms() as u32);
    }
    // With `Custom End Game Movie` on, the result's own EVA line waits until
    // no commander clip is in its way. See
    // [`super::FrameClientBoundary::with_deferred_verdict`].
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let defer_verdict_to_clip = crate::app::commander_feedback::withholds_verdict_line(
        state.frontend.chrome.screen(),
        &mut state.match_state.presentation_mut(),
        rules_source,
        &state.shell_rules,
        &state.settings,
    );
    // Trigger definitions are runtime-bound (F07), so a live runtime is the
    // only activity source; the old trigger-only fixture mode is unrepresentable.
    let runtime_active = state.match_state.sim_runtime.is_installed();
    if !runtime_active {
        return threaded_finished.unwrap_or(false);
    }
    // Input QueueVoice requests precede this Logic pass. This shared consumer
    // only admits queued requests; positional redrive/EVA service remain at
    // their existing owners, and voices wait for actual Techno-head markers.
    // While a watcher catches up, audio is muted and intermediate frames are
    // not drawn: drop queued sound events instead of capturing a full
    // presentation frame (`ensure_frame`) and decoding silent WAVs every tick.
    let watcher_catching_up = catch_up_pass.is_catching_up();
    if !resuming {
        if watcher_catching_up {
            let _ = state.match_state.match_audio.sound_events_mut().drain();
        } else {
            crate::app::presentation::building_anim::drain_pending_sound_events(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                &mut state.match_state.presentation_mut(),
                &state.process_assets,
                &mut state.audio.sfx_player,
                &state.settings,
            );
        }
    }

    sim_tick::prepare_replay_recording(
        &mut state.match_state.sim_runtime,
        &state.match_state.session,
        &state.match_state.startup,
        &mut state.match_state.match_diagnostics,
        state.match_state.map_meta.source(),
        state.match_state.map_meta.hash(),
        state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.dispatches_every_frame()),
        &state.process_assets,
    );

    let unit_voice_owners = if watcher_catching_up {
        Default::default()
    } else {
        state
            .audio
            .sfx_player
            .as_ref()
            .map(|sfx| sfx.pending_unit_voice_owners())
            .unwrap_or_default()
    };
    // Compute local owner before mutable borrow of simulation.
    let local_owner_for_fog = preferred_local_owner_name(&state.match_state.sim_runtime);
    // Cache local owner name before mutable sim borrow (avoids borrow conflict).
    let local_owner_name =
        crate::app::input::commands::preferred_local_owner_name(&state.match_state.sim_runtime);
    let sound_listener = crate::app::presentation::building_anim::sound_listener(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        state.match_state.presentation_view(),
        &state.settings,
    );
    let session_mode = state.match_state.session_mode();
    let other_local_pause = state.match_state.local_paused();
    // Tell the player that the Copilot stopped by itself: the last message
    // on the screen would otherwise still say it is on.
    if let Some(reason) = state.match_state.sim_runtime.take_copilot_fault() {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let mut sounds = crate::app::ui_sound::UiSounds::default();
        crate::app::input::messages::post_module_message(
            &mut state.match_state.message_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.settings,
            ),
            &state.strings,
            &mut sounds,
            &format!("Copilot OFF: {reason} — manual control"),
            None,
        );
        crate::app::ui_sound::play_ui_sounds(
            crate::app::shell_rules::active_rules(
                rules_source,
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            state.process_assets.audio_catalog(),
            &mut state.audio.sfx_player,
            sounds,
        );
    }
    let rules_owner = state.process_assets.native_rules();
    let initial_save = if !resuming && tick_lane == TickLane::Ordinary {
        crate::app::persistence::commands::prepare_initial_campaign_save(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            &state.match_state,
            &state.persistence,
            &state.settings,
            &state.audio,
            &state.diag,
            rules_owner,
        )
    } else {
        None
    };
    // VERA-only accessibility rows. The frame's synchronously delivered
    // sound prefix is played by FrameClientBoundary, whose pass also fills
    // this sink; the frame tail handles the suffix. Both must be merged so
    // an EVA row is never lost just because its voice played early.
    let detailed_eva_text = state.settings.effective_detailed_eva_text();
    let eva_compensation = state.settings.eva_notification_compensation();
    let eva_now_ms = state
        .match_state
        .match_diagnostics
        .presentation_now_ms(&state.diag, &state.match_state.sim_runtime);
    state
        .match_state
        .match_audio
        .begin_frame_eva_audio(eva_compensation, eva_now_ms);
    let prefix_eva_text = Vec::new();
    let fps_panel_shown = state.renderer.performance_overlay.is_visible();
    let certified_lan = state.match_state.live_network.as_ref().is_some_and(|live|
        live.automation_policy().is_some() && !live.restoring_match() && !live.watching());
    if replaying || watcher_catching_up || (state.match_state.live_network.is_some() && !certified_lan) {
        state.match_state.sim_runtime.stop_copilot();
        if let Some(live)=state.match_state.live_network.as_mut().filter(|live|live.automation_policy().is_some()) {
            live.retire_automation_authority();
        }
    }
    let copilot_active = state.match_state.sim_runtime.copilot_active();
    let observing_commands = state.match_state.match_diagnostics.observes_commands() || copilot_active;
    // docs/en/sim-thread.md: a network frame lent to the simulation thread runs
    // there up to Queue_AI. Restoring players and catching-up watchers replay
    // many frames per pass inline without lending or copying the world.
    let queue_handoff = state.match_state.sim_runtime.thread_enabled()
        && !inline
        && !watcher_catching_up
        && resume == FrameResume::None
        && tick_lane == TickLane::Ordinary
        && !replaying
        && !observing_commands
        && initial_save.is_none()
        && state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| !live.restoring_match());
    // docs/en/sim-thread.md: a frame that can run without the lent client
    // owners takes what it reads from them now and records its writes.
    let deferred = (!copilot_active && (queue_handoff
        || super::deferred_effects::DeferredClientEffects::applies(
            &state.match_state.sim_runtime,
            state.match_state.live_network.is_some(),
            replaying,
            observing_commands,
            initial_save.is_some(),
        )))
    .then(|| {
        super::deferred_effects::DeferredClientEffects::take(
            state.match_state.input.planning().active(),
            state.audio.sfx_player.as_mut(),
            &state.process_assets,
            &state.match_state.scenario_outcome,
            defer_verdict_to_clip,
            queue_handoff,
        )
    });
    // An ordinary frame runs on the simulation thread; drawing reads its last
    // published frame.
    let threaded = deferred.is_some()
        && !inline
        && resume == FrameResume::None
        && tick_lane == TickLane::Ordinary
        && state.match_state.sim_runtime.thread_enabled();
    if threaded {
        // The frame published for this tick shows every cell ticked so far;
        // their radar marks go to the minimap with it, since no draw
        // takes them while the tick is out (`App::drain_radar_marks`).
        drain_radar_marks(&mut state.match_state);
    }
    let hash_interval = play_hash_interval(state.match_state.live_network.is_some());
    let slow = crate::app::spawn_launch::SpawnSlowPc::of(&state.external_launch);
    // A spawn test switch counts a tick this thread runs itself apart from
    // the service around it (`spawn_frame_cost`).
    let inline_cost = state.external_launch.cost_span();
    // A lent tick publishes the frame the last read captured: until `lend`
    // below, this dispatch writes nothing a frame records.
    let local_tactical_view = crate::app::input::camera::local_tactical_view(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.match_state.input,
        state.match_state.match_presentation.sidebar_layout_spec(),
        &state.settings,
    );
    let parts = state.match_state.sim_runtime.frame_parts_with_copilot(threaded);
    let Some((rt, frame_checksums, copilot)) = parts else {
        return threaded_finished.unwrap_or(false);
    };
    let sim = &mut rt.simulation;
    #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
    if !resuming && !replaying {
        state
            .match_state
            .match_diagnostics
            .before_recorded_frame(sim, frame_checksums);
    }
    sim.publish_local_tactical_view(Some(local_tactical_view));
    let native_frame = sim.session().binary_frame();
    if !resuming {
        sim.prepare_unit_voice_visits(unit_voice_owners);
    }
    // Normal play hashes its state once every `play_hash_interval` frames
    // and on the frame that ends the match, for the replay log. While a
    // watcher catches up, skip periodic full-world replay hashing; watcher
    // sync still checks every agreed multiplayer checksum (`check_watch_samples`).
    if replaying {
        sim.hash_state_every(std::num::NonZeroU64::MIN);
    } else if watcher_catching_up {
        sim.skip_periodic_state_hashing();
    } else {
        sim.hash_state_every(hash_interval);
    }
    // Report points need the ledger whether or not a dashboard is
    // attached; `publish_if_due` only runs with a client. Elsewhere
    // the performance panel's Most CPU row reads it while the panel shows.
    sim.set_frame_profiling(
        cfg!(feature = "telemetry-dashboard") || cfg!(feature = "perf") || fps_panel_shown,
    );
    // Delay-zero AnimClass construction can emit StartSound during the
    // final map-load sweep. Keep it until this first tactical drain;
    // `drain(..)` below still consumes every event exactly once.
    // The local Copilot's orders follow the player's own input of this frame.
    if copilot.active() && !threaded && !replaying && !resuming && tick_lane == TickLane::Ordinary {
        let selected = crate::app::input::dispatch::selected_stable_ids_in_order(
            Some(sim), Some(&rt.resources.rules), state.match_state.input.selection_order(),
            state.match_state.input.selection_order_pending()).into_iter().collect();
        let manual_busy=other_local_pause || state.match_state.input.planning().active();
        copilot.before_frame(sim, &rt.resources.rules, selected, manual_busy);
    }
    // A lent frame takes its due commands on the simulation thread, after
    // its frame is published: taken here, the published world would have a
    // selection or control group neither queued nor applied.
    let due_commands = if !threaded && !replaying && !resuming && tick_lane == TickLane::Ordinary {
        sim.take_due_commands()
    } else {
        Vec::new()
    };
    // Recorded whether or not a client is attached: the history ring
    // backfills a dashboard that connects mid-match.
    // A lent tick spends them on the simulation thread, the unreported
    // part before its cost is timed and the rest inside it. A resumed one
    // spent them before it stopped.
    let spends_here = !threaded && !resuming;
    if spends_here {
        crate::app::spawn_launch::SpawnSlowPc::spend(slow.unreported);
    }
    let advance_started = crate::util::time::Instant::now();
    if spends_here {
        crate::app::spawn_launch::SpawnSlowPc::spend(slow.tick);
    }
    let production_sidebar = state
        .match_state
        .match_presentation
        .sidebar()
        .projection()
        .model
        .production_sidebar(&rt.simulation);
    let mut finish = FrameFinish {
        native_frame,
        local_owner_for_fog,
        local_owner_name,
        defer_verdict_to_clip,
        detailed_eva_text: detailed_eva_text && !watcher_catching_up,
        eva_now_ms,
        prefix_eva_text,
        deferred,
        catch_up_pass,
    };
    if threaded {
        let job = move |rt: &mut crate::sim::runtime::SimRuntime| -> super::sim_host::SimJobResult {
            crate::app::spawn_launch::SpawnSlowPc::spend(slow.unreported);
            let started = crate::util::time::Instant::now();
            crate::app::spawn_launch::SpawnSlowPc::spend(slow.tick);
            let logic_started_ms = super::frame_pacer::wall_clock_ms();
            let deferred = finish
                .deferred
                .as_mut()
                .expect("a threaded tick defers its client effects");
            let due_commands = rt.simulation.take_due_commands();
            let output = run_deferred_tick(
                rt,
                deferred,
                production_sidebar.as_ref(),
                &due_commands,
                tick_lane,
                FrameResume::None,
            );
            Box::new(ThreadedTick {
                finish,
                output,
                tick_cost: started.elapsed(),
                logic_ms: (logic_started_ms, super::frame_pacer::wall_clock_ms()),
            })
        };
        // The passes and draws beside the tick show the placement preview and
        // the cursor's kept answers, which ask the live world. Answered now,
        // with the world home, they are one tick late at most however many
        // ticks in a row are lent; no draw may find the world home between.
        // As in the draw (`render_game`), a lookup they make that misses
        // stamps a private word, never the process's Dummy, until the world
        // is lent.
        let asking = state.process_assets.shared_cell_dummy.detach();
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let (input, world) = state.match_state.camera_mut();
        update_building_placement_preview(
            &state.platform,
            &state.renderer,
            state.frontend.chrome.screen(),
            input,
            world,
            rules_source,
            &state.shell_rules,
            &state.settings,
            FoundationCentre::Tactical,
        );
        let rules = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        );
        let selected = state.match_state.answer_kept_questions(
            &state.platform,
            &state.config,
            &state.renderer,
            &state.frontend,
            rules,
            crate::app::shell_rules::active_overlays(
                &state.shell_rules,
                state.match_state.sim_runtime.rules(),
            ),
            &state.strings,
            &state.settings,
        );
        state
            .match_state
            .match_presentation
            .effects_mut()
            .electric_bolts_mut()
            .capture_owner_sources(&state.match_state.sim_runtime);
        state.match_state.match_presentation.request_frame_data(
            &state.match_state.sim_runtime,
            &state.match_state.input,
            &state.settings,
            state.match_state.match_diagnostics.traced_actor(),
        );
        let prep = state
            .match_state
            .match_presentation
            .prepare_lend(&mut state.match_state.sim_runtime);
        if state.config.unit_command_panel_enabled() {
            state.match_state.match_presentation.capture_unit_selection(
                &state.match_state.sim_runtime,
                &state.strings,
                &selected,
            );
        }
        drop(asking);
        state
            .match_state
            .sim_runtime
            .lend_prepared(Box::new(job), prep);
        if let Some(request) = mouse_scroll {
            let (input, world) = state.match_state.camera_mut();
            crate::app::input::camera::commit_camera_scroll(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                input,
                world,
                &state.settings,
                request,
            );
        }
        return threaded_finished.unwrap_or(false);
    }
    // F07: the runtime is the one production frame API — bound
    // resources, no caller-substitutable inputs.
    let mut output = if let Some(deferred) = &mut finish.deferred {
        match run_deferred_tick(
            rt,
            deferred,
            production_sidebar.as_ref(),
            &due_commands,
            tick_lane,
            resume,
        ) {
            Ok(output) => output,
            Err(error) => {
                stop_failed_frame(state.match_state.control.frame_stopped_mut(), false, &error);
                return threaded_finished.unwrap_or(false);
            }
        }
    } else {
        let (replay_playback, observations) = state
            .match_state
            .match_diagnostics
            .playback_and_observations_mut();
        let mut observations = observations;
        let observing_commands = observations.is_some() || copilot.active();
        let mut command_applied = |sim: &crate::sim::world::Simulation,
                                   record: &crate::sim::command::CommandRecord,
                                   applied: bool| {
            if let Some(log) = observations.as_deref_mut() {
                log.record(sim, record, applied);
            }
            copilot.observe_native(sim, record, applied);
        };
        let active_tab = crate::app::persistence::commands::saved_active_tab(
            state.match_state.match_presentation.sidebar().active_tab(),
        );
        let mut prepared = initial_save;
        let persistence = &mut state.persistence;
        let mut campaign_save =
            |sim: &crate::sim::world::Simulation,
             sidebar: &mut crate::app::sidebar_projection::SidebarModel,
             elapsed_clock: &mut super::frame_pacer::ScenarioElapsedClock| {
                if let Some(Ok(prepared)) = prepared.as_mut() {
                    // Strip6A8F42 clears requests before MainTick55DBCD.
                    // Preparation preceded the input prefix; snapshot the
                    // same sidebar owner again at the actual save boundary.
                    if let Some(owner) = sim.session().current_house() {
                        sidebar.reconcile_factory_links(sim, owner);
                    }
                    let order = sidebar
                        .saved_order()
                        .map(|order| order.with_active_tab(active_tab));
                    prepared.refresh_sidebar_order(order);
                }
                crate::app::persistence::commands::initial_campaign_save(
                    prepared.take(),
                    sim,
                    persistence,
                    elapsed_clock,
                );
            };
        let catch_up_audio_muted = watcher_catching_up || state.audio.is_restore_muted();
        let playback = if catch_up_audio_muted {
            None
        } else {
            match (
                state.audio.sfx_player.as_mut(),
                state.process_assets.manager(),
                state.process_assets.audio_catalog(),
            ) {
                (Some(sfx), Some(assets), Some(catalog)) => Some((
                    sfx,
                    crate::app::presentation::building_anim::SoundPlaybackInputs {
                        assets,
                        catalog,
                        listener: sound_listener,
                    },
                )),
                _ => None,
            }
        };
        let tick_parts = state
            .match_state
            .match_presentation
            .tick_boundary_parts_mut();
        let mut minimap = tick_parts.minimap;
        let mut admit_radar = |request, tick, rules: &crate::rules::ruleset::RuleSet| {
            minimap
                .as_deref_mut()
                .is_some_and(|minimap| minimap.admit_radar_event(request, tick, Some(rules)))
        };
        let has_radar = tick_parts.has_radar;
        let mut radar_anim = tick_parts.radar_anim;
        let observer_radar =
            rt.simulation.session().replay_observer() || rt.simulation.session().watcher_observes();
        let mut set_tactical_radar =
            |available: bool,
             sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
             rules: &crate::rules::ruleset::RuleSet| {
                crate::app::presentation::building_anim::set_tactical_radar(
                    has_radar,
                    radar_anim.as_deref_mut(),
                    sfx,
                    rules,
                    available || observer_radar,
                )
            };
        // Only Ares bounty or ProduceCashDisplay sums emit text, so this runs in every game.
        let flying_credits = tick_parts.flying_credits;
        let mut queue_bounty =
            |sim: crate::sim::world::ClientWorld<'_>,
             rules: &crate::rules::ruleset::RuleSet,
             text: crate::sim::bounty::BountyText| {
                if !watcher_catching_up {
                    flying_credits.admit(sim, rules, text);
                }
            };
        let damage_text = tick_parts.kratos_damage_text;
        let mut queue_damage_text =
            |sim: crate::sim::world::ClientWorld<'_>,
             rules: &crate::rules::ruleset::RuleSet,
             notice: crate::sim::combat::damage_text::DamageTextNotice| {
                if !watcher_catching_up {
                    damage_text.admit(sim, rules, notice);
                }
            };
        let (sound_events, quiet_sounds, eva_gate) =
            state.match_state.match_audio.dispatch_parts_mut();
        let (planning, selection_state) = state.match_state.input.planning_and_selection_mut();
        let mut boundary = super::frame_effects::FrameClientBoundary::new(
            playback,
            finish.local_owner_name.as_deref(),
            sound_events,
            &mut admit_radar,
        )
        .with_tactical_radar(&mut set_tactical_radar)
        .with_planning(planning, selection_state)
        .with_latency_fudge(state.match_state.session.latency_fudge())
        .with_frame_checksums(frame_checksums)
        .with_live_network(state.match_state.live_network.as_mut())
        .with_scenario_pause(
            tick_parts.scenario_pause,
            &mut state.match_state.scenario_elapsed_clock,
            session_mode,
            other_local_pause,
        )
        .with_sidebar(
            &mut tick_parts.sidebar_projection.model,
            Some(&mut campaign_save),
        )
        .with_outcome_wait(&mut state.match_state.scenario_outcome)
        .with_replay_playback(replaying)
        .with_deferred_verdict(defer_verdict_to_clip)
        .with_eva_text(detailed_eva_text.then_some(&mut finish.prefix_eva_text))
        .with_quiet_sounds(quiet_sounds)
        .with_eva_throttle(eva_gate)
        .with_catch_up_muted(catch_up_audio_muted);
        let effects = FrameEffects::for_client(&mut boundary)
            .with_trigger_movie_hold(!replaying)
            .with_production_sidebar(production_sidebar.as_ref())
            .with_bounty_text(&mut queue_bounty)
            .with_damage_text(&mut queue_damage_text);
        let mut effects = if observing_commands {
            effects.with_command_applied(&mut command_applied)
        } else {
            effects
        };
        if let Some(playback) = replay_playback {
            match playback.advance(rt, &mut effects) {
                Ok(Some(output)) => output,
                Ok(None) => return false,
                Err(error) => {
                    let message = format!("Replay failed: {error:#}");
                    log::error!("{message}");
                    if !state.frontend.replays.playing() {
                        state.external_launch.replace_failure(message);
                    }
                    return false;
                }
            }
        } else {
            let network = rt.simulation.session().game_mode().is_network();
            match resume.run(rt, &due_commands, tick_lane, &mut effects) {
                Ok(advanced) => advanced,
                Err(error) => {
                    stop_failed_frame(
                        state.match_state.control.frame_stopped_mut(),
                        network,
                        &error,
                    );
                    return false;
                }
            }
        }
    };
    copilot.finish_frame(output.tick.frame_committed);
    // The thread's part of a handed-off frame counted its cost; the exchange
    // adds no second sample.
    let tick_cost = (resume != FrameResume::QueueHandoff).then(|| advance_started.elapsed());
    state
        .external_launch
        .count_cost(Sample::InlineTick(inline_cost));
    if let Some(tick_cost) = tick_cost {
        state
            .platform
            .frame_pacer
            .record_frame_cost(tick_cost, false);
        state.external_launch.count_cost(Sample::Tick {
            took: tick_cost,
            lent: false,
        });
    }
    record_replay_frame(
        state.match_state.match_diagnostics.replay_log_mut(),
        &mut output,
    );
    let committed = finish_simulation_frame(state, finish, output, tick_cost, mouse_scroll);
    threaded_finished.unwrap_or(false) | committed
}

/// What a frame's tail needs from before its tick.
struct FrameFinish {
    native_frame: u32,
    local_owner_for_fog: Option<String>,
    local_owner_name: Option<String>,
    defer_verdict_to_clip: bool,
    detailed_eva_text: bool,
    eva_now_ms: u64,
    /// VERA-only EVA rows the frame's synchronous sound prefix posted.
    prefix_eva_text: Vec<super::hud_message::HudMessage>,
    deferred: Option<super::deferred_effects::DeferredClientEffects>,
    catch_up_pass: CatchUpPass,
}

/// A tick the simulation thread ran, back with what its tail needs.
struct ThreadedTick {
    finish: FrameFinish,
    output: Result<SimFrameOutput, crate::sim::world::FrameAdvanceError>,
    tick_cost: crate::util::time::Duration,
    /// When the job started and ended (`wall_clock_ms`): for a network
    /// frame, the Logic visit that Queue_AI measures.
    logic_ms: (u64, u64),
}

fn take_threaded_tick(
    host: &mut super::sim_host::SimHost,
    replay_log: Option<&mut ReplayLog>,
) -> Option<ThreadedTick> {
    let result = host.take_job_result()?;
    let mut tick = *result
        .downcast::<ThreadedTick>()
        .expect("the simulation thread runs only frame ticks");
    if let Ok(output) = &mut tick.output {
        record_replay_frame(replay_log, output);
    }
    Some(tick)
}

/// Finish the tick the simulation thread ran, waiting for it if it still
/// runs. `None` when no tick was out; else whether it committed.
fn finish_threaded_tick(state: &mut AppState, mouse_scroll: Option<(f32, f32)>) -> Option<bool> {
    let active = &mut state.match_state;
    let tick = take_threaded_tick(
        &mut active.sim_runtime,
        active.match_diagnostics.replay_log_mut(),
    )?;
    Some(finish_threaded_output(state, tick, mouse_scroll))
}

fn finish_threaded_output(
    state: &mut AppState,
    tick: ThreadedTick,
    mouse_scroll: Option<(f32, f32)>,
) -> bool {
    let ThreadedTick {
        finish,
        output,
        tick_cost,
        logic_ms: (logic_started_ms, logic_finished_ms),
    } = tick;
    let network = finish
        .deferred
        .as_ref()
        .is_some_and(|deferred| deferred.hands_off_queue());
    let output = match output {
        Ok(output) => output,
        Err(error) => {
            stop_failed_frame(
                state.match_state.control.frame_stopped_mut(),
                network,
                &error,
            );
            return false;
        }
    };
    // MainTick55D3DA/55DE0D times the Logic visit up to Queue_AI. It ran on
    // the simulation thread, not until this thread resumes the exchange,
    // whose own finish then finds the sample taken.
    if output.network_waiting
        && let Some(live) = state.match_state.live_network.as_mut()
    {
        live.begin_processing(logic_started_ms as u32);
        live.finish_processing(logic_finished_ms as u32);
    }
    state
        .platform
        .frame_pacer
        .record_frame_cost(tick_cost, true);
    state
        .match_state
        .network_quality
        .record_lent_tick(tick_cost);
    state.external_launch.count_cost(Sample::Tick {
        took: tick_cost,
        lent: true,
    });
    let committed = finish_simulation_frame(state, finish, output, Some(tick_cost), mouse_scroll);
    // The draw left this tick's radar marks with it
    // (`App::drain_radar_marks`); they go to the minimap now.
    drain_radar_marks(&mut state.match_state);
    // A network frame stopped at Queue_AI on the simulation thread; its
    // exchange, dispatch and commit continue here, with the live session.
    if !pending_network_wait(&state.match_state.sim_runtime) {
        return committed;
    }
    advance_one_simulation_frame(
        state,
        TickLane::Ordinary,
        None,
        FrameResume::QueueHandoff,
        true,
        CatchUpPass::None,
    ) | committed
}

/// Resume the interrupted frame through its ordinary output consumers. A movie
/// finishes its presentation pass here, once the fullscreen player has returned.
pub(crate) fn resume_interrupted_frame(
    state: &mut AppState,
    source: InterruptedFrame,
) -> Option<bool> {
    let movie = source == InterruptedFrame::TriggerMovie;
    if movie {
        if !pending_trigger_movie(&state.match_state.sim_runtime) {
            return None;
        }
        if state.movie_player.is_playing() || *state.frontend.chrome.screen() != GameScreen::InGame
        {
            return Some(false);
        }
        state
            .platform
            .frame_pacer
            .reanchor(super::frame_pacer::wall_clock_ms());
    }
    let committed = advance_one_simulation_frame(
        state,
        TickLane::Ordinary,
        None,
        FrameResume::Client(source),
        movie,
        CatchUpPass::None,
    );
    if movie {
        finish_frame_pass(state, committed);
    }
    Some(committed)
}

/// A frame whose client writes are recorded ([`super::deferred_effects`]):
/// it borrows no app state, so it can run on the simulation thread.
fn run_deferred_tick(
    rt: &mut crate::sim::runtime::SimRuntime,
    deferred: &mut super::deferred_effects::DeferredClientEffects,
    production_sidebar: Option<&production::ProductionSidebar>,
    due_commands: &[crate::sim::command::CommandEnvelope],
    tick_lane: TickLane,
    resume: FrameResume,
) -> Result<SimFrameOutput, crate::sim::world::FrameAdvanceError> {
    // Sound plays from the frame tail; replay, the initial save and command
    // logs never reach this path, and a network frame stops at Queue_AI.
    let mut effects = FrameEffects::for_client(deferred)
        .with_trigger_movie_hold(true)
        .with_production_sidebar(production_sidebar);
    resume.run(rt, due_commands, tick_lane, &mut effects)
}

/// Collect the HUD facts carried by this visit's sound batch, independently
/// of whether its audio was already delivered by the synchronous boundary.
fn frame_hud_messages(
    output: &SimFrameOutput,
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    local_owner: Option<&str>,
) -> Vec<super::hud_message::HudMessage> {
    let local_owner = (!sim.session().is_observer_view())
        .then_some(local_owner)
        .flatten();
    let events = &output.sound_events;
    let mut messages = super::sound_dispatch::hud_messages(events, sim.interner(), local_owner);
    if rules.ares_form() {
        messages.extend(super::sound_dispatch::ares_superweapon_messages(
            events,
            sim,
            rules,
            local_owner,
        ));
    }
    // The sim fills these labels only when Ares plays.
    messages.extend(super::sound_dispatch::ares_tech_capture_messages(
        events,
        sim,
        local_owner,
    ));
    messages
}

/// The frame tail on the main thread: the client takes the tick's output.
fn finish_simulation_frame(
    state: &mut AppState,
    finish: FrameFinish,
    mut output: SimFrameOutput,
    tick_cost: Option<crate::util::time::Duration>,
    mouse_scroll: Option<(f32, f32)>,
) -> bool {
    let FrameFinish {
        native_frame,
        local_owner_for_fog,
        local_owner_name,
        defer_verdict_to_clip,
        detailed_eva_text,
        eva_now_ms,
        mut prefix_eva_text,
        deferred,
        catch_up_pass,
    } = finish;
    let watcher_catching_up = catch_up_pass.is_catching_up();
    let defer_visual_tail = catch_up_pass.defer_visual_tail();
    let mut frame_committed = false;
    let mut drained_lifecycle_outputs: Vec<LifecycleOutput> = Vec::new();
    let mut drained_combat_lights = Vec::new();
    let mut frame_overlay_updates = Vec::new();
    let mut frame_overlay_removals: Vec<(u16, u16)> = Vec::new();
    let mut trigger_effects: Vec<TriggerEffect> = Vec::new();
    let mut camera_logic_frame: Option<u32> = None;
    let mut hud_messages = Vec::new();
    // Carried out of the sim borrow so the census can read `state` freely below.
    let mut census_tick: Option<u64> = None;
    // Read before the world is borrowed for writing below.
    #[cfg(feature = "telemetry-dashboard")]
    let telemetry_budget_ms = super::network_match::game_frame_ms(
        &state.platform.frame_pacer,
        state.match_state.live_network.as_ref(),
        &state.match_state.sim_runtime,
    );
    {
        if let Some((rt, _)) = state.match_state.sim_runtime.tick_parts() {
            state
                .match_state
                .match_presentation
                .effects_mut()
                .screen_shake_mut()
                .apply_updates(&output.screen_shake_updates);
            if !watcher_catching_up || output.outcome_waiting || output.trigger_movie_waiting {
                hud_messages = frame_hud_messages(
                    &output,
                    &rt.simulation,
                    &rt.resources.rules,
                    local_owner_name.as_deref(),
                );
            }
            if output.outcome_waiting || output.trigger_movie_waiting {
                // House4F860B/4F8732 pauses after MPlayer_Defeated has
                // already posted its text (4FC271/4FC34F). The sim handed
                // off this sound batch, which the resumed House won't return.
                hud_messages.extend(prefix_eva_text.drain(..));
                if deferred.is_some() || output.trigger_movie_waiting {
                    // Deliver the sound prefix before starting the movie or
                    // waiting for the House voice to finish.
                    let sim = &rt.simulation;
                    let rules = &rt.resources.rules;
                    let radar_frame = sim.session().tick();
                    let minimap = state
                        .match_state
                        .match_presentation
                        .radar_mut()
                        .minimap_slot_mut();
                    let mut admit_radar = |request: crate::sim::radar::RadarEventRequest| {
                        minimap.as_mut().is_some_and(|minimap| {
                            minimap.admit_radar_event(request, radar_frame, Some(rules))
                        })
                    };
                    let delivered = output.sound_events_delivered;
                    let (sound_events, quiet, eva_gate) =
                        state.match_state.match_audio.dispatch_parts_mut();
                    let eva_gate = eva_gate.map(|(throttle, _)| (throttle, eva_now_ms));
                    super::sound_dispatch::dispatch_sim_sound_events_gated(
                        std::mem::take(&mut output.sound_events)
                            .into_iter()
                            .skip(delivered)
                            .filter(|event| {
                                !(defer_verdict_to_clip
                                    && matches!(
                                        event,
                                        crate::sim::world::SimSoundEvent::MatchOutcome { .. }
                                    ))
                                    && quiet.admit(event, radar_frame)
                            }),
                        sim.client_world(),
                        rules,
                        local_owner_name.as_deref(),
                        &mut admit_radar,
                        sound_events,
                        detailed_eva_text.then_some(&mut hud_messages),
                        eva_gate,
                    );
                }
                if let Some(deferred) = deferred {
                    super::frame_effects::apply_deferred_effects(
                        deferred,
                        &mut state.match_state,
                        &mut state.audio.sfx_player,
                    );
                }
                for message in hud_messages {
                    let mut sounds = UiSounds::default();
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    let mut ctx = state.match_state.message_ctx(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        rules_source,
                        &state.shell_rules,
                        &state.settings,
                    );
                    crate::app::input::messages::post_hud_message(
                        &mut ctx,
                        &state.strings,
                        &mut sounds,
                        message,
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
                }
                if output.trigger_movie_waiting {
                    apply_trigger_effects(state, &output.trigger_effects, false);
                    state.platform.window.request_redraw();
                }
                return false;
            }
            // A network frame resumed after the simulation thread's Logic has
            // its cost from that thread's part; the exchange adds no sample.
            if let Some(tick_cost) = tick_cost {
                let tick_ms = tick_cost.as_secs_f32() * 1000.0;
                // Capture the committed tick's SIM snapshot while the runtime
                // is home (this is the tick tail). The perf recorder reads this
                // at present time, when the runtime may be lent to the SIM
                // thread and `home_runtime()` is None.
                #[cfg(feature = "perf")]
                state.diag.perf_recorder.note_committed_tick(&rt.simulation);
                state
                    .match_state
                    .network_quality
                    .record_tick(tick_ms, &rt.simulation);
                // The relay's pace reports carry the simulation's own cost.
                if let Some(live) = state.match_state.live_network.as_mut() {
                    live.record_tick_cost(tick_cost);
                }
                #[cfg(feature = "telemetry-dashboard")]
                {
                    let tick = rt.simulation.session().tick();
                    let entities = rt.simulation.entities().len();
                    let houses = rt.simulation.houses().len();
                    let batch = rt.simulation.path_batch_stats();
                    state.match_state.telemetry_timing.push(tick_ms);
                    state
                        .match_state
                        .telemetry_history
                        .record_tick(tick, tick_ms, entities, houses, batch);
                    // A report point closes the profiling window, so it covers the
                    // five seconds since the previous point rather than the whole
                    // match.
                    if crate::app::match_runtime::telemetry::ReportHistory::due(tick) {
                        let mut timing = state
                            .match_state
                            .telemetry_timing
                            .summarize(telemetry_budget_ms);
                        timing.fps = state.diag.frame_timer.fps();
                        timing.tick_hz = state
                            .match_state
                            .telemetry_tick_rate
                            .rate(crate::util::time::Instant::now());
                        let mut point = rt.simulation.report_point();
                        point.timing = Some(timing);
                        point.render = state.diag.telemetry_publisher.close_report_window();
                        state.match_state.report_history.push(point);
                        rt.simulation.reset_frame_profile();
                    }
                }
            }
            let SimFrameOutput {
                tick: tick_result,
                trigger_effects: frame_trigger_effects,
                lifecycle_outputs: frame_lifecycle_outputs,
                overlay_updates,
                overlay_removals,
                sound_events: frame_sound_events,
                sound_events_delivered,
                combat_lights,
                lighting_events,
                multiplayer_checksum,
                ..
            } = output;
            // Queue_AI already published this checksum to the process session
            // before in-frame FRAMEINFO comparisons. Keep the output for other
            // consumers without recording it a second time here.
            let _ = multiplayer_checksum;
            camera_logic_frame = frame_lifecycle_outputs
                .iter()
                .any(|output| matches!(output, LifecycleOutput::LogicVisit))
                .then_some(native_frame);
            let resources = &rt.resources;
            if let Some(terrain) = resources.terrain_template.as_ref() {
                state
                    .match_state
                    .match_presentation
                    .effects_mut()
                    .lighting_mut()
                    .apply_events(terrain, &lighting_events);
            }
            let sim = &mut rt.simulation;
            // The objects whose look the tick changed, for the atlas check at
            // the tail.
            state
                .match_state
                .match_presentation
                .atlases_mut()
                .atlas_check_mut()
                .note(sim.take_looks());
            trigger_effects = frame_trigger_effects;
            frame_overlay_updates = overlay_updates;
            frame_overlay_removals = overlay_removals;
            frame_committed = tick_result.frame_committed;
            if tick_result.frame_committed && !defer_visual_tail {
                drained_combat_lights =
                    crate::app::presentation::combat_lights::materialize_combat_lights(
                        combat_lights,
                        Some(&resources.rules),
                        sim.interner(),
                        state
                            .match_state
                            .match_presentation
                            .in_game_options()
                            .detail_level,
                        sim.session().game_options().game_speed,
                        &mut state.match_state.match_presentation.detail_mut(),
                    );
            }
            // Parity capture, if requested. The sim has already finalized all
            // authoritative animation and particle work, so this observes the
            // exact state covered by the returned frame hash.
            if tick_result.frame_committed {
                state.diag.capture_parity_digest(|| sim.parity_digest());
            }
            census_tick = tick_result.frame_committed.then_some(tick_result.tick);
            drained_lifecycle_outputs = frame_lifecycle_outputs;
            // Catch-up refreshes the same view at the end of its burst.
            if !defer_visual_tail && let Some(owner) = &local_owner_for_fog {
                if sim.session().tick() == 1 {
                    log::info!("Fog view prepared for local owner: '{}'", owner);
                }
                sim.prepare_match_fog_view(owner, &resources.rules);
            }
            // The radar event array is the local client's (RadarClass). A
            // match without a minimap renderer has no such client, so nothing
            // is admitted and the radar-gated EVA lines stay silent.
            let radar_frame = sim.session().tick();
            if !watcher_catching_up {
                state.match_state.input.follow_super_selection_writes(
                    &frame_sound_events,
                    sim,
                    &resources.rules,
                    local_owner_name.as_deref(),
                );
            }
            assert!(
                sound_events_delivered <= frame_sound_events.len(),
                "frame delivered more sound facts than it produced"
            );
            if watcher_catching_up || state.audio.is_restore_muted() {
                crate::app::presentation::building_anim::sync_catch_up_looping_sounds(
                    &frame_sound_events,
                    sim.client_world(),
                    &resources.rules,
                    &state.process_assets,
                    &mut state.audio.sfx_player,
                );
            } else {
                let minimap = state
                    .match_state
                    .match_presentation
                    .radar_mut()
                    .minimap_slot_mut();
                let mut admit_radar = |request: crate::sim::radar::RadarEventRequest| {
                    minimap.as_mut().is_some_and(|minimap| {
                        minimap.admit_radar_event(request, radar_frame, Some(&resources.rules))
                    })
                };
                // VERA-only accessibility text: collect the EVA rows only when the
                // option is on. A disabled switch passes None, so the dispatch
                // never builds a fact and no rules/CSF lookup follows.
                let mut eva_text_messages = Vec::new();
                let (sound_events, quiet, eva_gate) =
                    state.match_state.match_audio.dispatch_parts_mut();
                let eva_gate = eva_gate.map(|(throttle, _)| (throttle, eva_now_ms));
                super::sound_dispatch::dispatch_sim_sound_events_gated(
                    frame_sound_events
                        .into_iter()
                        .skip(sound_events_delivered)
                        // The same rules as the frame boundary's, for the facts
                        // that arrived after that boundary's last pass.
                        .filter(|event| {
                            !(defer_verdict_to_clip
                                && matches!(
                                    event,
                                    crate::sim::world::SimSoundEvent::MatchOutcome { .. }
                                ))
                                && quiet.admit(event, radar_frame)
                        }),
                    sim.client_world(),
                    &resources.rules,
                    local_owner_name.as_deref(),
                    &mut admit_radar,
                    sound_events,
                    detailed_eva_text.then_some(&mut eva_text_messages),
                    eva_gate,
                );
                // Frame order: the synchronously delivered prefix precedes the
                // frame-tail suffix. Both passes follow the same voice gates.
                hud_messages.extend(prefix_eva_text.drain(..));
                hud_messages.extend(eva_text_messages);
                super::super_selection::hide_placement_anims(
                    state
                        .match_state
                        .match_presentation
                        .super_timers_mut()
                        .hidden_super_anims_mut(),
                    sim,
                    super::super_selection::chrono_warp_selected(
                        state.match_state.input.targeting_mode(),
                        &resources.rules,
                    ),
                    local_owner_name.as_deref(),
                    state.match_state.match_audio.sound_events_mut(),
                );
            }
        }
        // The client writes a deferred frame recorded, in order, now that the
        // world is no longer borrowed.
        if let Some(deferred) = deferred {
            super::frame_effects::apply_deferred_effects(
                deferred,
                &mut state.match_state,
                &mut state.audio.sfx_player,
            );
        }
        if frame_committed
            && !watcher_catching_up
            && let Some(rt) = state.match_state.sim_runtime.runtime()
        {
            // The damage hooks ran on the pre-commit native frame; `binary_frame`
            // has already advanced to the next frame at this point.
            let frame = rt.simulation.session().binary_frame().saturating_sub(1) as i32;
            state
                .match_state
                .match_presentation
                .damage_text_mut()
                .flush(rt.simulation.client_world(), frame);
        }
        if frame_committed {
            let combat_lights = state
                .match_state
                .match_presentation
                .effects_mut()
                .combat_lights_mut();
            if defer_visual_tail {
                combat_lights.commit_frame(std::iter::empty());
            } else {
                combat_lights.commit_frame(drained_combat_lights);
            }
        }
        crate::app::input::dispatch::reconcile_selection_order_after_sim(
            &mut state.match_state.input,
            &mut state.match_state.sim_runtime,
            state
                .match_state
                .match_presentation
                .show_flash_on_selecting(),
            &drained_lifecycle_outputs,
        );
        // Authored Team/trigger Focus and lock effects precede TacticalAI in this Logic visit.
        // Coordinates were resolved by simulation before its final hash.
        apply_trigger_effects(state, &trigger_effects, defer_visual_tail);
        // Scroll_Map (0x4A9840 -> 0x6D8530) accumulates mouse requests;
        // Tactical__AI commits/clamps them at 0x6D26F9..0x6D2770, before
        // follow's SetView (0x55B6F3) overwrites both requested/current view.
        // Applying here also uses any LocalSize changes from this frame.
        if let Some(frame) = camera_logic_frame {
            let briefing_open = state.match_state.menus.in_game_menu()
                == crate::ui::pause_menu::InGameMenuState::MissionBriefing;
            let (input, world) = state.match_state.camera_mut();
            crate::app::input::camera::advance_camera_ai(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                input,
                world,
                &state.settings,
                briefing_open,
                mouse_scroll.unwrap_or((0.0, 0.0)),
                frame,
            );
        } else if let Some(request) = mouse_scroll {
            let (input, world) = state.match_state.camera_mut();
            crate::app::input::camera::commit_camera_scroll(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                input,
                world,
                &state.settings,
                request,
            );
        }
        // Native drives the follow camera from the tail of
        // LogicClass__PerTickUpdate 0x0055B6B8, after every object has updated,
        // so the view lands on this tick's position rather than the last one's.
        {
            let (input, world) = state.match_state.camera_mut();
            crate::app::input::camera::update_follow_camera(
                &state.platform,
                &state.renderer,
                state.frontend.chrome.screen(),
                input,
                world,
                &state.settings,
                &drained_lifecycle_outputs,
            );
        }
        // Rendering is rebuilt from lifecycle facts every frame. Replay the
        // app-owned transactions in native emission order for state that has a
        // direct attachment or retained audio handle.
        let local_house =
            preferred_local_owner_name(&state.match_state.sim_runtime).and_then(|owner| {
                state
                    .match_state
                    .sim_runtime
                    .runtime()?
                    .simulation
                    .interner()
                    .get(&owner)
            });
        // House4F8B08..4F8B2B: this frame's House rung is the native caller.
        let placement_armed = state.match_state.input.armed_building_type().is_some();
        if let Some(rt) = state.match_state.sim_runtime.runtime() {
            crate::app::presentation::sidebar_gadgets::exit_sell_mode_without_buildings(
                state
                    .match_state
                    .match_presentation
                    .sidebar_mut()
                    .gadgets_mut(),
                &rt.simulation,
                local_house,
                placement_armed,
            );
        }
        let ares = crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        )
        .is_some_and(crate::rules::ruleset::RuleSet::ares);
        let viewer_only = state.match_state.is_watching()
            || state.match_state.match_diagnostics.is_replay_playback();
        for output in drained_lifecycle_outputs {
            if let Some(cursor_clear) = state
                .match_state
                .match_presentation
                .sidebar_mut()
                .projection_mut()
                .model
                .apply_lifecycle_output(&output, local_house, ares)
            {
                state
                    .match_state
                    .input
                    .apply_lifecycle_output(&cursor_clear, local_house);
            }
            if state
                .match_state
                .input
                .apply_lifecycle_output(&output, local_house)
            {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let (input, world) = state.match_state.camera_mut();
                update_building_placement_preview(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    input,
                    world,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                    FoundationCentre::Cursor,
                );
            }
            match output {
                LifecycleOutput::OptionsRequested => {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    crate::app::App::enter_in_game_menu_state(
                        &mut state.platform,
                        &state.config,
                        &state.renderer,
                        &mut state.shell_art,
                        &mut state.frontend,
                        &mut state.dialogs,
                        &state.shell_layout,
                        &mut state.match_state,
                        rules_source,
                        &state.shell_rules,
                        &state.process_assets,
                        &state.strings,
                        &mut state.audio,
                        &state.persistence,
                        &mut state.settings,
                        crate::ui::pause_menu::InGameMenuState::Menu,
                    );
                }
                LifecycleOutput::LatencyFudgeChanged { value, .. } => {
                    state.match_state.session.set_latency_fudge(value);
                }
                LifecycleOutput::PlanningNodeDeleted {
                    owner,
                    node_id,
                    next_node,
                } => {
                    state.match_state.input.planning_mut().node_deleted(
                        node_id,
                        if !viewer_only && Some(owner) == local_house {
                            next_node
                        } else {
                            None
                        },
                    );
                }
                LifecycleOutput::PlanningAppendRefused { owner, message } => {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    let (input, mut bus, match_audio, _) = state.match_state.planning_ctx(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        rules_source,
                        &state.shell_rules,
                        &state.settings,
                    );
                    let mut msg_ctx = bus.message_ctx();
                    crate::app::input::planning_mode::append_output(
                        input,
                        &mut msg_ctx,
                        match_audio,
                        &state.strings,
                        !viewer_only && Some(owner) == local_house,
                        message,
                        false,
                    );
                }
                LifecycleOutput::PlanningFramePassQueued { owner, message } => {
                    let rules_source = crate::app::shell_rules::RulesSource::of(
                        state.frontend.chrome.shell_route(),
                        state.frontend.chrome.screen(),
                    );
                    let (input, mut bus, match_audio, _) = state.match_state.planning_ctx(
                        &state.platform,
                        &state.renderer,
                        &state.diag,
                        &state.frontend,
                        rules_source,
                        &state.shell_rules,
                        &state.settings,
                    );
                    let mut msg_ctx = bus.message_ctx();
                    crate::app::input::planning_mode::append_output(
                        input,
                        &mut msg_ctx,
                        match_audio,
                        &state.strings,
                        !viewer_only && Some(owner) == local_house,
                        message,
                        true,
                    );
                }
                // Local defeat cleanup only applies to an actual playing client,
                // never a live watcher or replay viewer.
                LifecycleOutput::MultiplayerHouseDefeated {
                    owner,
                    match_decided,
                } => {
                    if !viewer_only && Some(owner) == local_house {
                        let mut sounds = UiSounds::default();
                        let rules_source = crate::app::shell_rules::RulesSource::of(
                            state.frontend.chrome.shell_route(),
                            state.frontend.chrome.screen(),
                        );
                        {
                            let mode = state.match_state.session_mode();
                            let (beacons, beacon_art, minimap) =
                                state.match_state.match_presentation.beacon_ping_parts_mut();
                            let erased = super::beacons::delete_all_for_local(
                                beacons,
                                &state.match_state.sim_runtime,
                                &mut state.match_state.session,
                                mode,
                            );
                            if let (Some(art), Some(minimap)) = (beacon_art, minimap.as_mut()) {
                                for coord in erased {
                                    minimap.erase_beacon(art, coord);
                                }
                            }
                            let (mut ctx, gadgets, _) =
                                state.match_state.selection_and_gadgets_ctx(
                                    &state.platform,
                                    &state.renderer,
                                    &state.diag,
                                    &state.frontend,
                                    rules_source,
                                    &state.shell_rules,
                                    &state.settings,
                                );
                            crate::app::input::beacon::set_place_beacon_mode(
                                &mut ctx,
                                gadgets,
                                &mut sounds,
                                crate::app::input::beacon::BeaconModeRequest::Off,
                                None,
                            );
                        }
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
                        state
                            .match_state
                            .match_presentation
                            .sidebar_mut()
                            .gadgets_mut()
                            .close_command_bar_at_local_defeat();
                        state
                            .match_state
                            .messages
                            .chat_mut()
                            .local_player_defeated();
                    }
                    state
                        .match_state
                        .match_presentation
                        .sidebar_mut()
                        .gadgets_mut()
                        .reopen_command_bar_at_match_end(match_decided);
                }
                LifecycleOutput::SidebarConstructionOption { .. }
                | LifecycleOutput::SidebarRecalculated { .. }
                | LifecycleOutput::ProductionBeginAttempted { .. }
                | LifecycleOutput::ProductionFactoryLinked { .. }
                | LifecycleOutput::ProductionBuildingReady { .. }
                | LifecycleOutput::ProductionFactoryAbandoning { .. }
                | LifecycleOutput::ProductionFactoryUnlinked { .. }
                | LifecycleOutput::BuildingPlacementRetry { .. }
                | LifecycleOutput::BuildingPlacementSucceeded { .. }
                | LifecycleOutput::BuildingPlacementRefused { .. }
                | LifecycleOutput::BuildingProductionAbandoned { .. }
                | LifecycleOutput::ConstructionYardCaptured { .. }
                | LifecycleOutput::FollowReleased { .. }
                | LifecycleOutput::GestureSelected { .. }
                | LifecycleOutput::ObjectSelected { .. } => {}
                LifecycleOutput::ObjectPointerExpired { stable_id } => {
                    state
                        .match_state
                        .input
                        .category_navigation_mut()
                        .pointer_expired(stable_id);
                }
                LifecycleOutput::LogicVisit => {
                    state
                        .match_state
                        .match_presentation
                        .detail_mut()
                        .record_logic_visit();
                }
                LifecycleOutput::LaserUpdate { frame } => {
                    let _laser = state.process_assets.shared_cell_dummy.detach();
                    let runtime = state.match_state.sim_runtime.runtime();
                    let lasers = state
                        .match_state
                        .match_presentation
                        .effects_mut()
                        .lasers_mut();
                    if let Some(runtime) = runtime {
                        let rules = &runtime.resources.rules;
                        let sim = &runtime.simulation;
                        let dummy = sim.effective_shared_cell_dummy();
                        lasers.update_tracking(frame, |follow| {
                            crate::sim::combat::laser::laser_tracking_update(
                                sim.entities(),
                                sim.interner(),
                                sim.terrain_objects(),
                                sim.resolved_terrain(),
                                &dummy,
                                sim.session().binary_frame(),
                                rules,
                                follow,
                            )
                        });
                    } else {
                        lasers.update(frame);
                    }
                }
                LifecycleOutput::LaserCreated(birth) => {
                    let runtime = state.match_state.sim_runtime.runtime();
                    let (effects, colors) = state
                        .match_state
                        .match_presentation
                        .effects_and_colors_mut();
                    let colors = colors.house_color_map();
                    effects
                        .lasers_mut()
                        .create(birth, |owner| house_laser_rgb(runtime, colors, owner));
                }
                LifecycleOutput::ElectricBoltCreated(birth) => {
                    if !defer_visual_tail {
                        state
                            .match_state
                            .match_presentation
                            .effects_mut()
                            .electric_bolts_mut()
                            .create(birth);
                    }
                }
                LifecycleOutput::RadiationBeamCreated(birth) => {
                    if !defer_visual_tail {
                        let runtime = state.match_state.sim_runtime.runtime();
                        let (effects, colors) = state
                            .match_state
                            .match_presentation
                            .effects_and_colors_mut();
                        let colors = colors.house_color_map();
                        effects
                            .radiation_beams_mut()
                            .create(birth, |owner, kind| match kind {
                                // Only a birth fired while Ares plays asks for House.
                                crate::sim::combat::radiation_beam::BeamHouseColor::House => {
                                    house_rgb(runtime, colors, owner)
                                }
                                _ => house_laser_rgb(runtime, colors, owner),
                            });
                    }
                }
                LifecycleOutput::LineTrailConstructed { stable_id, style } => {
                    if !defer_visual_tail {
                        let detail = state
                            .match_state
                            .match_presentation
                            .in_game_options()
                            .detail_level as i32;
                        state
                            .match_state
                            .match_presentation
                            .effects_mut()
                            .line_trails_mut()
                            .attach(stable_id, style.color, style.decrement, detail);
                    }
                }
                LifecycleOutput::LineTrailDetached { stable_id } => {
                    state
                        .match_state
                        .match_presentation
                        .effects_mut()
                        .line_trails_mut()
                        .detach(stable_id);
                }
                // Attached anims are simulation objects; the store detaches
                // them itself.
                LifecycleOutput::DetachAttachedAnims { .. } => {}
                LifecycleOutput::DirtyTacticalRect { .. }
                | LifecycleOutput::ClearDrawnState { .. }
                | LifecycleOutput::ClearRedraw { .. } => {}
            }
        }
        // The sidebar's next membership pass reads the House pass's AddCameo
        // attempts from the frame: ask them before it is captured, also when
        // the next tick is lent with it.
        if !defer_visual_tail {
            let asked = state
                .match_state
                .match_presentation
                .sidebar()
                .projection()
                .model
                .asked_types(&[]);
            state
                .match_state
                .match_presentation
                .effects_mut()
                .frame_cache_mut()
                .ask_sidebar_types(&state.match_state.sim_runtime, &asked);
        }
        // Main_Tick runs PlanMgr_Process_Frame after the frame's events
        // (0x0055DEA4); its input tail follows their lifecycle outputs.
        if frame_committed {
            // Local post-tick input policies (planning, ferry, guard zone,
            // auto repair, primary rotation) read the live world and queue
            // ordinary commands; keep off-map lookups private to this pass.
            let _input = state.process_assets.shared_cell_dummy.detach();
            if !state.match_state.is_watching() {
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let planning_point = crate::app::input::planning_mode::hover_native_screen(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    &state.match_state.input,
                    state.match_state.match_presentation.sidebar_layout_spec(),
                    &state.settings,
                );
                let mut ctx = state.match_state.selection_ctx(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                );
                crate::app::input::planning_mode::frame_pass(
                    &mut ctx,
                    &state.strings,
                    &mut sounds,
                    planning_point,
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
                // VERA ferry: the routes' orders, as ordinary input for a later
                // frame.
                crate::app::input::ferry::frame_pass(
                    &mut state.match_state.input,
                    &mut state.match_state.sim_runtime,
                    &state.match_state.match_diagnostics,
                    state.match_state.live_network.as_ref(),
                );
                // VERA guard zone: ground area defense and air patrol/rearm orders.
                crate::app::input::guard_zone::frame_pass(
                    &mut state.match_state.input,
                    &mut state.match_state.sim_runtime,
                    &state.match_state.match_diagnostics,
                    state.match_state.live_network.as_ref(),
                );
                // VERA Auto Repair: Repair orders for damaged buildings, the same
                // way.
                crate::app::input::auto_repair::frame_pass(
                    &mut state.match_state.input,
                    &mut state.match_state.sim_runtime,
                    &mut state.match_state.match_audio,
                    &state.match_state.match_diagnostics,
                    state.match_state.live_network.as_ref(),
                    &state.settings,
                );
                // VERA primary rotation: the factory groups' turns.
                crate::app::input::primary_rotation::frame_pass(
                    &mut state.match_state.input,
                    &mut state.match_state.sim_runtime,
                    &state.match_state.match_diagnostics,
                    state.match_state.live_network.as_ref(),
                    &mut state.match_state.match_audio,
                );
            }
        }
        // Black-cell census, on a schedule rather than a keypress: nobody hits a debug key
        // at the exact moment they notice the artifact. Spread-out ticks give a time series,
        // which separates "still exploring" from "these cells will never be revealed" — a
        // shrinking count is normal, a count that plateaus with a stubborn remainder is the
        // bug. Runs after the sim borrow ends so it can read the atlas and terrain grid.
        // Early sample, then once a minute for as long as the match runs. A fixed set of
        // early ticks missed the symptom entirely: the interesting state is a mostly-explored
        // map with holes left in it, which only appears well into a session.
        if !watcher_catching_up
            && census_tick.is_some_and(|tick| tick == 150 || (tick > 150 && tick % 900 == 0))
        {
            crate::app::input::dispatch::report_black_cell_causes(
                state
                    .match_state
                    .match_presentation
                    .map_view()
                    .terrain_grid(),
                state.match_state.match_presentation.atlases().tile_atlas(),
                &state.match_state.sim_runtime,
                state.match_state.control.sandbox_full_visibility(),
            );
        }

        for message in hud_messages {
            let mut sounds = UiSounds::default();
            let rules_source = crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            );
            let mut ctx = state.match_state.message_ctx(
                &state.platform,
                &state.renderer,
                &state.diag,
                &state.frontend,
                rules_source,
                &state.shell_rules,
                &state.settings,
            );
            crate::app::input::messages::post_hud_message(
                &mut ctx,
                &state.strings,
                &mut sounds,
                message,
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
        }

        // Simulation has already finalized identity, passability, navigation,
        // and the returned hash. The app only updates its render-side list.
        // Removals first: a cell can be erased and re-marked in one frame, and
        // the upsert must win.
        if !frame_overlay_removals.is_empty() {
            let dropped = state
                .match_state
                .match_presentation
                .map_view_mut()
                .overlays_mut()
                .remove_cells(&frame_overlay_removals);
            if dropped != 0 {
                log::trace!("Dropped {dropped} erased overlay cells from state.overlays");
            }
        }
        if !frame_overlay_updates.is_empty() {
            if let Some(minimap) = state
                .match_state
                .match_presentation
                .radar_mut()
                .minimap_mut()
                && let Some(rules) = state.match_state.sim_runtime.rules()
            {
                minimap.queue_fog_overlays(&frame_overlay_updates, rules);
            }
            upsert_occupied_overlay_render_entries(
                &mut state.match_state.match_presentation,
                frame_overlay_updates,
            );
        }
    }

    if frame_committed && !watcher_catching_up && state.settings.render_interpolation() {
        let (speed, network_fps) = local_pacing_inputs(
            &state.match_state.sim_runtime,
            state.match_state.live_network.as_ref(),
            state
                .match_state
                .match_presentation
                .in_game_options()
                .game_speed as i32,
        );
        let sequenced = state
            .match_state
            .live_network
            .as_ref()
            .is_some_and(|live| live.uses_sequenced_lockstep());
        state.platform.frame_pacer.commit_motion_frame(
            native_frame,
            speed,
            network_fps,
            sequenced,
            state.platform.redraw_gate.picture_interval(),
            crate::util::time::Instant::now(),
            super::frame_pacer::wall_clock_ms(),
            state.match_state.match_diagnostics.motion_ticks(),
        );
    }
    // VERA relation colours follow the frame's alliances: an alliance made or
    // broken recolours that house before the atlas check below. Team colours
    // are fixed for the match, but sharing this refresh keeps one path.
    if frame_committed
        && !defer_visual_tail
        && state
            .match_state
            .match_presentation
            .colors()
            .recolor_active()
    {
        state.match_state.refresh_relation_colors();
    }
    // The atlases are checked against what the tick changed, before its first
    // draw: a new object, owner, type or disguise, an anim's new colour remap
    // (Unit deploy Anim+D4, 739C1A/739DFE, installs one after construction),
    // a new FoggedObject record. A miss, or a refresh asked beside a lent
    // tick (`refresh_entity_atlases`), runs the full refresh here. During a
    // watcher's fast-forward catch-up slice, `finish_watcher_catch_up_burst`
    // runs this once at the end of the slice instead of rebuilding atlases
    // for transient intermediate frames.
    if !defer_visual_tail
        && (state
            .match_state
            .match_presentation
            .atlases()
            .atlas_refresh_owed()
            || atlas_check_finds_miss(
                &state.match_state.sim_runtime,
                &mut state.match_state.match_presentation,
            ))
    {
        refresh_entity_atlases(
            &state.renderer,
            &state.match_state.sim_runtime,
            &mut state.match_state.match_presentation,
            &state.process_assets,
        );
    }
    frame_committed
}

// Local viewer. Replay Bot diagnostics already have a file sink. Keep
// scenario messages, load warnings, and ExtModuleStopped on the HUD.
fn replay_bot_trace(text: &str, playback: bool) -> bool {
    if !playback {
        return false;
    }
    let Some((file, rest)) = text.split_once(" (seat ") else {
        return false;
    };
    let Some((seat, _)) = rest.split_once("): ") else {
        return false;
    };
    file.rsplit_once('.')
        .is_some_and(|(name, ext)| !name.is_empty() && ext.eq_ignore_ascii_case("wasm"))
        && seat.parse::<u16>().is_ok_and(|n| n > 0)
}

pub(crate) fn apply_trigger_effects(
    state: &mut AppState,
    effects: &[TriggerEffect],
    catching_up: bool,
) {
    let mut refresh_sidebar = false;
    for effect in effects {
        match effect {
            TriggerEffect::ScenarioPause {
                duration,
                outermost,
            } => {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                state
                    .match_state
                    .enter_pause(&mut state.audio, *duration, *outermost, now);
            }
            TriggerEffect::ScenarioResume => {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                state.match_state.resume_pause(
                    state.frontend.chrome.screen(),
                    &mut state.audio,
                    now,
                );
            }
            TriggerEffect::TalkBubble { .. }
            | TriggerEffect::RadarMovie { .. }
            | TriggerEffect::FullscreenMovie { .. }
            | TriggerEffect::HomeCamera { .. }
            | TriggerEffect::CameraAtCoord { .. }
            | TriggerEffect::LocalizedMessage { .. }
            | TriggerEffect::ExtModuleNotice { .. }
                if catching_up => {}
            TriggerEffect::ChronoScreen { command } if catching_up => {
                if matches!(
                    command,
                    crate::sim::superweapon::chrono_screen::ChronoScreenCommand::Finish
                ) && state
                    .match_state
                    .match_presentation
                    .effects()
                    .chrono_screen()
                    .active()
                {
                    crate::app::chrono_screen::apply(
                        state.frontend.chrome.screen(),
                        &mut state.match_state.presentation_mut(),
                        &state.process_assets,
                        &mut state.audio,
                        *command,
                    );
                }
            }
            TriggerEffect::TalkBubble {
                actor,
                value,
                duration,
            } => {
                let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                state
                    .match_state
                    .match_presentation
                    .effects_mut()
                    .talk_bubble_mut()
                    .set(*actor, *value, *duration, now);
            }
            TriggerEffect::MusicTheme { request } => {
                let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
                state.audio.queue_theme(request, wall_ms);
            }
            TriggerEffect::ChronoScreen { command } => {
                crate::app::chrono_screen::apply(
                    state.frontend.chrome.screen(),
                    &mut state.match_state.presentation_mut(),
                    &state.process_assets,
                    &mut state.audio,
                    *command,
                );
            }
            TriggerEffect::RadarMovie {
                index,
                pause_simulation,
            } => {
                if !(*pause_simulation
                    && super::narrative_driver::queue(
                        &mut state.match_state,
                        super::narrative_sync::Clip::Radar(*index),
                    ))
                {
                    crate::app::radar_movie::enqueue(
                        &mut state.match_state.presentation_mut(),
                        &mut state.settings,
                        &state.process_assets,
                        &state.renderer,
                        *index,
                        *pause_simulation,
                    );
                }
            }
            TriggerEffect::FullscreenMovie { index } => {
                if super::narrative_driver::queue(
                    &mut state.match_state,
                    super::narrative_sync::Clip::Fullscreen(*index),
                ) {
                    continue;
                }
                let name = state
                    .process_assets
                    .native_rules()
                    .and_then(|rules| rules.movies().name(*index))
                    .map(str::to_owned);
                if let Some(name) = name {
                    crate::app::App::fullscreen_movie(
                        state,
                        crate::app::shell_driver::MovieStep::Start(
                            &name,
                            crate::app::shell_driver::MovieReturn::RunningScenario,
                        ),
                    );
                }
            }
            // Consumed by the frame's existing bridge/terrain refresh.
            TriggerEffect::BridgeStateChanged => {}
            TriggerEffect::EvaVoice { index } => {
                if let (Some(sfx), Some(catalog)) = (
                    state.audio.sfx_player.as_mut(),
                    state.process_assets.audio_catalog(),
                ) {
                    sfx.set_trigger_eva_voice(*index, catalog.eva());
                }
            }
            TriggerEffect::HomeCamera { coord } => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let (input, world) = state.match_state.camera_mut();
                crate::app::input::camera::apply_home_camera(
                    &state.platform,
                    &mut state.renderer,
                    state.frontend.chrome.screen(),
                    input,
                    world,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                    *coord,
                );
            }
            TriggerEffect::CameraAtCoord { coord, velocity } => {
                let (input, world) = state.match_state.camera_mut();
                crate::app::input::camera::apply_trigger_camera(
                    &state.platform,
                    &state.renderer,
                    state.frontend.chrome.screen(),
                    input,
                    world,
                    &state.settings,
                    *coord,
                    *velocity,
                );
            }
            TriggerEffect::InputLockChanged { locked, was_locked } => {
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                state.match_state.apply_lock_effect(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    rules_source,
                    &state.shell_rules,
                    &state.process_assets,
                    &state.strings,
                    &mut state.audio,
                    &state.settings,
                    *locked,
                    *was_locked,
                );
            }
            TriggerEffect::CancelPlacementModes => {
                // Main_Tick runs Logic, where action 46 fires (0x0055DC9E),
                // before the frame's events (0x00647260 at 0x0055DE40 ->
                // Execute_DoList 0x0064C380). A PLACE that fails in that frame
                // restores its placement (HousePlace 0x004FB395..0x004FB49A)
                // after this clear; the BuildingPlacementRetry outputs, applied
                // after these effects, keep that order.
                crate::app::input::campaign_input::cancel_placement_modes(
                    &mut state.match_state.input,
                    state
                        .match_state
                        .match_presentation
                        .sidebar_mut()
                        .gadgets_mut(),
                );
            }
            TriggerEffect::RecentEventCell { cell } => {
                if let Some(minimap) = state
                    .match_state
                    .match_presentation
                    .radar_mut()
                    .minimap_mut()
                {
                    minimap.remember_event_cell(*cell);
                }
            }
            TriggerEffect::LocalizedMessage { csf_label } => {
                let mut sounds = UiSounds::default();
                let mut ctx = state.match_state.message_ctx_match_rules(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    &state.settings,
                );
                crate::app::input::messages::post_trigger_message(
                    &mut ctx,
                    &state.strings,
                    &mut sounds,
                    csf_label,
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
            }
            TriggerEffect::ExtModuleStopped { reason } => {
                let text = crate::i18n::tr_fill("VERA:ModuleStopped", &[("reason", reason)]);
                let name = crate::i18n::tr("VERA:ModuleSender");
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let mut ctx = state.match_state.message_ctx(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                );
                crate::app::input::messages::post_chat_line(
                    &mut ctx,
                    &mut sounds,
                    &name,
                    &text,
                    [1.0, 0.4, 0.4],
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
            }
            TriggerEffect::ExtModuleNotice { text } => {
                if replay_bot_trace(
                    text,
                    state.match_state.match_diagnostics.is_replay_playback(),
                ) {
                    continue;
                }
                let name = crate::i18n::tr("VERA:ModuleSender");
                let mut sounds = UiSounds::default();
                let rules_source = crate::app::shell_rules::RulesSource::of(
                    state.frontend.chrome.shell_route(),
                    state.frontend.chrome.screen(),
                );
                let mut ctx = state.match_state.message_ctx(
                    &state.platform,
                    &state.renderer,
                    &state.diag,
                    &state.frontend,
                    rules_source,
                    &state.shell_rules,
                    &state.settings,
                );
                crate::app::input::messages::post_chat_line(
                    &mut ctx,
                    &mut sounds,
                    &name,
                    text,
                    [1.0, 0.8, 0.4],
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
            }
            TriggerEffect::SelectSidebarTab { index } => {
                refresh_sidebar = true;
                let sidebar = state.match_state.match_presentation.sidebar_mut();
                if let Some(tab) = sidebar.projection().model.selectable_tab(*index) {
                    // Trigger6E4100 bypasses the player-input lock, retaining
                    // each strip's independent scroll state.
                    sidebar.set_active_tab(tab);
                }
            }
            TriggerEffect::FlashSidebarCameo {
                category,
                type_index,
                duration,
                frame,
            } => {
                refresh_sidebar = true;
                if let Some(runtime) = state.match_state.sim_runtime.runtime() {
                    state
                        .match_state
                        .match_presentation
                        .sidebar_mut()
                        .projection_mut()
                        .model
                        .flash_cameo(
                            *category,
                            *type_index,
                            *duration,
                            *frame,
                            runtime.simulation.interner(),
                            &runtime.resources.rules,
                        );
                }
            }
        }
    }
    // Publish the tab and initial flash phase in this same ordered batch;
    // input events are not required to expose trigger-authored UI changes.
    // During catch-up slices, `finish_watcher_catch_up_burst` republishes once
    // after the slice instead of rebuilding per tick.
    if refresh_sidebar && !catching_up {
        let rules_source = crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        );
        let frontend_view = state
            .frontend
            .presentation_view(state.match_state.session_mode());
        crate::app::presentation::sidebar_render::refresh_sidebar_projection(
            &state.platform,
            &state.renderer,
            &state.diag,
            frontend_view,
            &mut state.match_state.presentation_mut(),
            rules_source,
            &state.shell_rules,
            &state.process_assets,
            &state.strings,
            &mut state.audio,
            &state.settings,
        );
    }
}

/// Step one chrono-screen tick during a narrative barrier or scenario pause
/// and apply the resulting trigger effects.
pub(crate) fn apply_chrono_screen_step(state: &mut AppState) {
    let effects = super::scenario_pause::step_chrono_screen_service(
        &mut state.match_state.sim_runtime,
        &mut state.match_state.match_diagnostics,
    );
    apply_trigger_effects(state, &effects, false);
}

#[cfg(all(test, tests_app_match_host))]
#[path = "camera_cadence_tests.rs"]
mod camera_cadence_tests;

#[cfg(all(test, tests_app_match_host))]
#[path = "modal_pump_tests.rs"]
mod modal_pump_tests;
