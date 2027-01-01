//! Pure match-layer simulation tick helpers: pass admission decisions,
//! exact-step receipts, replay recording/sealing, verdict/campaign score
//! models, pacing inputs, house colour lookups, and tactical world/cell
//! coordinate conversion.
//!
//! Full-client tick orchestration lives in [`super::sim_tick_driver`].

use std::path::Path;

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::match_diagnostics::MatchDiagnosticsState;
use crate::app::match_runtime::session::{MatchSession, SessionMode};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::startup::MatchStartup;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::strings::Strings;
use crate::app::types::SIM_TICK_MS;
use crate::map::terrain;
use crate::net::live_commands::LiveCommandSession;
use crate::sim::replay::{ReplayLog, ReplayStartup};
use crate::sim::world::{FrameEffects, SimFrameOutput, TickLane};

/// Directory for Rust-only deterministic diagnostic logs.
pub use crate::app::recent_replays::REPLAYS_DIR;

/// A score page only needs an early flush when it can offer Watch Replay.
/// Other diagnostic segments still flush when their match is retired.
pub fn offers_result_replay(external: bool, diagnostics: &MatchDiagnosticsState) -> bool {
    !external
        && diagnostics
            .replay_log()
            .and_then(|log| log.startup.as_deref())
            .and_then(recent_replay_map)
            .is_some()
}

pub fn recent_replay_map(startup: &ReplayStartup) -> Option<&str> {
    (!cfg!(all(target_arch = "wasm32", target_os = "unknown"))
        && crate::app::recent_replays::records_mode(startup.recorded_game_mode()))
    .then(|| startup.map_name())
}

pub fn write_replay_log(
    match_diagnostics: &mut MatchDiagnosticsState,
    session_tick: u64,
) -> Option<std::path::PathBuf> {
    match match_diagnostics.flush_to(session_tick, Path::new(REPLAYS_DIR), replay_flush_time()) {
        Ok(Some(flush)) => {
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            crate::util::crash::record_replay_reference(&flush.path);
            log::info!(
                "Deterministic diagnostic log flushed: {} ticks -> {}",
                flush.tick_count,
                flush.path.display()
            );
            Some(flush.path)
        }
        Ok(None) => None,
        Err(e) => {
            log::error!("Diagnostic-log flush failed: {e}");
            None
        }
    }
}

/// An offline match records what its bots and computer players do from its
/// first frame on, so its replay needs neither. Network peers keep the hashes
/// they agree on.
fn record_offline_actions(sim_runtime: &mut SimHost) {
    let starts_offline = sim_runtime.runtime().is_some_and(|rt| {
        let session = rt.simulation.session();
        session.is_offline_skirmish()
            && session.started()
            && session.tick() == 0
            && !rt.simulation.records_actions()
    });
    if starts_offline
        && let Some(rt) = sim_runtime.write_sim(super::sim_host::SimWrite::Lifecycle)
        && let Err(reason) = rt.simulation.begin_action_recording()
    {
        log::info!("This match's replay will run its computer players again: {reason:#}");
    }
}

/// Capture the initial world before either a frame or a skirmish cheat can change it.
#[allow(clippy::too_many_arguments)]
pub fn prepare_replay_recording(
    sim_runtime: &mut SimHost,
    session: &MatchSession,
    startup: &MatchStartup,
    match_diagnostics: &mut MatchDiagnosticsState,
    loaded_map_source: Option<&crate::map::source::LoadedMapSource>,
    loaded_map_hash: Option<u64>,
    every_frame_network: bool,
    process_assets: &ProcessAssets,
) {
    if startup.offline_launch().is_some() && match_diagnostics.replay_startup_needed() {
        record_offline_actions(sim_runtime);
    }
    if match_diagnostics.resumes_replay()
        && let Some(rt) = sim_runtime.write_sim(super::sim_host::SimWrite::Lifecycle)
    {
        match_diagnostics.resume_replay(rt, every_frame_network);
    }
    if let Some(rt) = sim_runtime.runtime() {
        let _ = match_diagnostics.get_or_begin_replay(rt);
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        match_diagnostics.begin_match_file(loaded_map_source, process_assets.manager());
        if !match_diagnostics.replay_startup_needed() {
            return;
        }
        use crate::sim::replay::ReplayLaunchInput;
        let campaign = session.network_authored_start();
        let launch = campaign
            .map(|campaign| ReplayLaunchInput::MapHouses(&campaign.authored))
            .or_else(|| {
                session
                    .network_setup()
                    .or_else(|| startup.offline_launch())
                    .map(ReplayLaunchInput::Slots)
            });
        match_diagnostics.retain_replay_startup(
            rt,
            launch,
            loaded_map_source,
            loaded_map_hash,
            crate::sim::replay::ReplayStartOptions {
                every_frame_network,
                quick_coop_starts: session
                    .network_wol_start()
                    .is_some_and(|start| start.quick_coop),
                personal_rules: process_assets
                    .native_rules()
                    .map(|owner| owner.personal_rules().clone())
                    .unwrap_or_default(),
                phobos_setting: Some(process_assets.active_phobos_setting()),
                campaign_carry_over: session.network_campaign_carry_over(),
                continuation_locals: session.network_continuation_locals(),
            },
            session,
        );
        #[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
        match_diagnostics.begin_match_file(loaded_map_source, process_assets.manager());
    }
}

/// Close and flush the active replay segment when the simulation is already
/// home (no threaded tick in flight).
pub fn close_home_replay_segment_for_new_timeline(
    sim_runtime: &SimHost,
    match_diagnostics: &mut MatchDiagnosticsState,
    frame_stopped: bool,
) {
    let session_tick = seal_replay_log(
        sim_runtime,
        match_diagnostics.replay_log_mut(),
        frame_stopped,
    );
    match match_diagnostics.close_segment_for_new_timeline(
        session_tick,
        Path::new(REPLAYS_DIR),
        replay_flush_time(),
    ) {
        Ok(Some(flush)) => {
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            crate::util::crash::record_replay_reference(&flush.path);
            log::info!(
                "Deterministic diagnostic log flushed: {} ticks -> {}",
                flush.tick_count,
                flush.path.display()
            )
        }
        Ok(None) => {}
        Err(e) => {
            log::error!("Diagnostic-log close failed at timeline boundary; segment discarded: {e}")
        }
    }
}

pub fn seal_replay_log(
    host: &SimHost,
    replay_log: Option<&mut ReplayLog>,
    frame_stopped: bool,
) -> u64 {
    let Some(rt) = host.home_runtime() else {
        return 0;
    };
    if !frame_stopped && let Some(log) = replay_log {
        log.finish(&rt.simulation);
    }
    rt.simulation.session().tick()
}

pub fn replay_flush_time() -> u64 {
    crate::util::time::SystemTime::now()
        .duration_since(crate::util::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// The local player's own `[EndGameScreens]` entry for the result just
/// admitted: its picture and music, or `None` when the rules set names nothing
/// for this country and half.
pub fn local_end_game_entry<'a>(
    sim_runtime: &'a SimHost,
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    outcome: crate::sim::house_state::HouseOutcomeKind,
) -> Option<crate::rules::end_game::EndGamePresentation<'a>> {
    let sim = &sim_runtime.runtime()?.simulation;
    // A mission owns its own result screens; the match card is a match's.
    // Someone who watched only AI play has no result of their own.
    if sim.session().uses_campaign_world()
        || crate::app::match_runtime::scenario_exit::watching_only_ai(sim)
    {
        return None;
    }
    let house = sim
        .session()
        .current_house()
        .and_then(|owner| sim.houses().get(&owner))?;
    let kind = match outcome {
        crate::sim::house_state::HouseOutcomeKind::Victory => {
            crate::rules::end_game::EndGameKind::Victory
        }
        crate::sim::house_state::HouseOutcomeKind::Defeat => {
            crate::rules::end_game::EndGameKind::Defeat
        }
    };
    let country = sim.resolve(house.country()?);
    rules?.end_game_screens().presentation(country, kind)
}

/// The battlefield's own theme for the result (`[EndGameScreens] *Music=`).
///
/// It runs when the verdict is taken, after any clip the result waited for,
/// one beat before the score page asks for its own `Score*` half.
pub fn start_verdict_theme(
    sim_runtime: &SimHost,
    rules: Option<&crate::rules::ruleset::RuleSet>,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    profile: &RetailOptionsProfile,
    outcome: crate::sim::house_state::HouseOutcomeKind,
    wall_ms: u64,
) {
    if !profile.custom_end_game_banner() {
        return;
    }
    let theme = local_end_game_entry(sim_runtime, rules, outcome)
        .and_then(|entry| entry.banner_music().map(str::to_owned));
    let Some(theme) = theme else {
        return;
    };
    let Some(assets) = process_assets.manager() else {
        return;
    };
    audio.play_theme(&theme, assets, wall_ms);
    log::info!("Match end: the battlefield theme switches to '{theme}'");
}

/// The result's own EVA line, spoken through the shared `VoxClass` owner.
///
/// `HouseClass::Flag_To_Win 0x004FCBA9` / `Flag_To_Lose 0x004FCDA1` say it with
/// `EDX = -1`; [`crate::app::match_runtime::sound_dispatch::outcome_eva_event`]
/// owns that selection for the simulation's event, and this replays the same
/// selection when the frame's delivery withheld the original for a clip.
pub fn play_outcome_eva(
    sim_runtime: &SimHost,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    outcome: crate::sim::house_state::HouseOutcomeKind,
) {
    let campaign = sim_runtime
        .runtime()
        .is_none_or(|runtime| runtime.simulation.session().uses_campaign_world());
    let event = crate::app::match_runtime::sound_dispatch::outcome_eva_event(outcome, campaign);
    let (Some(sfx), Some(catalog), Some(assets)) = (
        audio.sfx_player.as_mut(),
        process_assets.audio_catalog(),
        process_assets.manager(),
    ) else {
        return;
    };
    if sfx.play_eva(event, None, catalog.eva(), assets, catalog.index()) {
        log::info!("Match end: the verdict speaks '{event}'");
    } else {
        log::warn!("Match end: '{event}' was not admitted; the verdict stays silent");
    }
}

pub fn build_campaign_score_screen_model_from_sources(
    elapsed_score_ticks: i32,
    difficulty: i32,
    ranking: &crate::map::ranking::RankingSection,
    houses: impl IntoIterator<Item = (bool, u32)>,
    side: i32,
    mut resolve_label: impl FnMut(&str) -> String,
) -> crate::ui::campaign_score_shell::CampaignScoreScreenModel {
    let mut model = crate::ui::campaign_score_shell::CampaignScoreScreenModel {
        side,
        ..Default::default()
    };
    let elapsed_score_seconds = elapsed_score_ticks / 60;
    model.your_time = format_campaign_score_time(elapsed_score_seconds);
    let par_score_ticks = ranking.par_time_for_difficulty(difficulty);
    let par_score_seconds = par_score_ticks / 60;
    model.par_time = format_campaign_score_time(par_score_seconds);
    // Native `0x6C9231..33` divides both Scenario+0x61C and ParTime by 60,
    // then selects the over-par strings only when elapsed is strictly greater.
    model.over_par = elapsed_score_seconds > par_score_seconds;
    let (rank_key, commendation_key) = if elapsed_score_seconds <= par_score_seconds {
        (&ranking.under_par_title, &ranking.under_par_message)
    } else {
        (&ranking.over_par_title, &ranking.over_par_message)
    };
    model.rank = resolve_label(rank_key);
    model.commendation = resolve_label(commendation_key);
    // Native 0x6C92C1 sums all four Killed*Types arrays for every HouseClass
    // with PlayerControl set. MatchStatistics is the existing per-house total
    // owner; `player_control` is the matching +0x1ED bit.
    let enemies_destroyed = houses
        .into_iter()
        .fold(0u32, |sum, (player_control, kills)| {
            if player_control {
                sum.wrapping_add(kills)
            } else {
                sum
            }
        });
    model.enemies_destroyed = enemies_destroyed.to_string();
    model
}

pub fn resolve_campaign_score_label(strings: &Strings, native_key: &str) -> String {
    strings.text(native_key)
}

fn format_campaign_score_time(total_seconds: i32) -> String {
    let hours = total_seconds / 3_600;
    let minutes = (total_seconds % 3_600) / 60;
    let seconds = total_seconds % 60;
    format!("{hours:02}:{minutes:02}:{seconds:02}")
}

#[cfg(all(test, tests_app_match))]
mod campaign_score_model_tests {
    use super::build_campaign_score_screen_model_from_sources;
    use crate::assets::csf_file::test_csf;
    use crate::map::ranking::parse_ranking_section;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::MatchStatistics;

    #[test]
    fn campaign_score_model_uses_ranking_difficulty_native_buckets_csf_and_player_control_kills() {
        let ranking = parse_ranking_section(&IniFile::from_str(
            "[Ranking]\nParTimeEasy=00:00:01\nParTimeMedium=00:00:02\nParTimeHard=00:00:15\nUnderParTitle=GUI:FastRank\nUnderParMessage=GUI:FastMessage\nOverParTitle=GUI:SlowRank\nOverParMessage=GUI:SlowMessage\n",
        ));
        let csf = test_csf(&[
            ("GUI:FastRank", "Gold"),
            ("GUI:FastMessage", "Under par"),
            ("GUI:SlowRank", "Silver"),
            ("GUI:SlowMessage", "Over par"),
        ]);
        // Production supplies the existing per-house MatchStatistics::kills()
        // projection; these represent two PlayerControl houses plus an AI.
        let player_a = MatchStatistics::from_totals_for_test(3, 2, 0, 0, 0);
        let player_b = MatchStatistics::from_totals_for_test(4, 1, 0, 0, 0);
        let computer = MatchStatistics::from_totals_for_test(90, 10, 0, 0, 0);
        let houses = [
            (true, player_a.kills()),
            (true, player_b.kills()),
            (false, computer.kills()),
        ];
        let resolve = |key: &str| csf.text(key).into_owned();

        // Scenario+0x60C raw 2 selects ParTimeHard. Elapsed=959 and Par=900
        // both divide to the same native 60-tick bucket, so this is UnderPar.
        let equal_bucket =
            build_campaign_score_screen_model_from_sources(959, 2, &ranking, houses, 0, resolve);
        assert_eq!(equal_bucket.par_time, "00:00:15");
        assert_eq!(equal_bucket.your_time, "00:00:15");
        assert_eq!(equal_bucket.rank, "Gold");
        assert_eq!(equal_bucket.commendation, "Under par");
        assert_eq!(equal_bucket.enemies_destroyed, "10");

        let over_bucket =
            build_campaign_score_screen_model_from_sources(960, 2, &ranking, houses, 0, |key| {
                csf.text(key).into_owned()
            });
        assert_eq!(over_bucket.your_time, "00:00:16");
        assert_eq!(over_bucket.rank, "Silver");
        assert_eq!(over_bucket.commendation, "Over par");
        assert_eq!(over_bucket.enemies_destroyed, "10");
    }
}

/// The 0x108 title: the proc writes `GUI:SkirmishScore` for GameMode 5 and
/// `GUI:MultiplayerScore` otherwise (`0x005C9BDF..0x005C9C34`).
pub fn score_title_key(mode: SessionMode) -> &'static str {
    if mode == SessionMode::Skirmish {
        "GUI:SkirmishScore"
    } else {
        "GUI:MultiplayerScore"
    }
}

/// App-local evidence that one tactical diagnostic pump advanced exactly one
/// gameplay frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ExactStepReceipt {
    pub tick_before: u64,
    pub tick_after: u64,
    pub binary_frame_before: u32,
    pub binary_frame_after: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ExactStepError {
    #[error(
        "exact tactical step requires an accepted match, installed campaign or committed saved world"
    )]
    MissingAdmittedWorld,
    #[error("exact tactical step requires the InGame screen")]
    ScreenNotInGame,
    #[error("exact tactical step requires a live simulation")]
    SimulationMissing,
    #[error("exact tactical step advanced {actual} ticks instead of exactly one")]
    TickDelta { actual: u64 },
    #[error("exact tactical step advanced gameplay frame by {actual} instead of exactly one")]
    FrameDelta { actual: u32 },
}

pub fn validate_exact_step_receipt(receipt: ExactStepReceipt) -> Result<(), ExactStepError> {
    let tick_delta = receipt.tick_after.saturating_sub(receipt.tick_before);
    if tick_delta != 1 {
        return Err(ExactStepError::TickDelta { actual: tick_delta });
    }
    let frame_delta = receipt
        .binary_frame_after
        .wrapping_sub(receipt.binary_frame_before);
    if frame_delta != 1 {
        return Err(ExactStepError::FrameDelta {
            actual: frame_delta,
        });
    }
    Ok(())
}

/// `main_tick_owns_audio_pump`'s decision: an admitted match in
/// `g_GameMode` 0 or 5, on a pass no loop of its own pumps.
pub fn audio_pump_follows_main_tick(
    mode: SessionMode,
    match_admitted: bool,
    own_loop: bool,
) -> bool {
    mode.is_single_player() && match_admitted && !own_loop
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WallClockServiceAdmission {
    pub simulation: bool,
    pub tactical_mutation: bool,
}

/// Map the app's two pause sources onto their distinct production effects.
/// A real in-scenario modal follows the native service pump for both simulation
/// and tactical-view mutation. VERA's developer pause has no native modal, so
/// it stops simulation only and leaves ordinary per-render camera/placement
/// updates admitted.
///
/// `ProcessModalServicePump @ 0x00623120` runs Main_Tick behind a modal only
/// outside `g_GameMode` 0 and 5; offline, it services messages and repaints
/// with the world frozen. Its other blockers, the lobby byte `0x00A8D60E`,
/// the counter `0x00A8DAB4` and Main_Tick's reentrancy byte `0x00ABCD58`
/// (read by `0x0055CBF0`), stay clear here: VERA's in-game modal pass never
/// runs inside Main_Tick, event execution or the lobby.
pub fn wall_clock_service_admission(
    paused: bool,
    modal_open: bool,
    mode: SessionMode,
) -> WallClockServiceAdmission {
    let tactical_mutation = !modal_open || mode.is_network();
    WallClockServiceAdmission {
        simulation: if modal_open {
            tactical_mutation
        } else {
            !paused
        },
        tactical_mutation,
    }
}

/// Raw per-pass predicates for one in-game runtime advance. The wall-clock and
/// exact-step entries fill every field from live state, so the freeze matrix
/// can be exercised from the same predicates production consults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimePassInputs {
    pub exact_step: bool,
    /// The window owns the foreground; gates input polling.
    pub window_active: bool,
    /// The deactivated window freezes the world
    /// (`app::state::focus_freeze_active`).
    pub focus_frozen: bool,
    pub startup_admitted: bool,
    pub frame_stepping: bool,
    pub paused: bool,
    pub scenario_paused: bool,
    pub menu_open: bool,
    pub session_mode: SessionMode,
    /// The frame pacer's pure timing answer (`should_admit` with no pause
    /// block). Pause/menu service blocking is applied by the decision, not by
    /// the pacer consult.
    pub pacer_timing_admits: bool,
    /// `Wait_For_Players` is waiting for a peer's frames: no frame commits.
    pub network_wait: bool,
    /// Its dialog 0xEA is open: the wait loop stops servicing tactical input
    /// and drawing (`0x006497EC` needs `!bVar2`).
    pub network_dialog_open: bool,
}

/// The admission outcome of one runtime pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuntimePassDecision {
    pub run_sim: bool,
    pub tick_lane: TickLane,
    pub admitted_by_pacer: bool,
    pub tactical_mutation: bool,
    /// Main_Tick's input poll, which writes the right-drag latch.
    pub scroll_input: bool,
    /// The camera may take the scroll steps its own clock owes this pass
    /// (`input::camera`): `scroll_input`'s lifecycle without the pacer's timing.
    pub camera_scroll: bool,
    /// Game frames are running, whatever this pass's timing. Only then do
    /// Follow and a cinematic pan rewrite the view.
    pub frames_running: bool,
    /// Sidebar Action 6A7780 visits this pass, driving the credits counter,
    /// strip scroll, tab flash and power-bar animation. VERA runs these UI
    /// clocks with the world: a deactivated window keeps them going unless the
    /// configured focus freeze holds, so they follow production progress
    /// instead of gamemd's unconditional `A8ED80` input poll (55D8AB). The
    /// menu (A8EDA0), scenario pause (55D82E..55D877) and Wait_For_Players
    /// dialog (6497EC) still stop them.
    pub sidebar_action: bool,
}

/// Decide one in-game runtime pass from raw predicates. This is the single
/// freeze contract for simulation admission and Sidebar Action's visits:
/// paused/menu redraws, focus-frozen windows, missing startup receipts, and
/// closed pacer windows all resolve to `run_sim: false`, and a committed
/// network-modal frame keeps its non-`Ordinary` lane. `sidebar_action_gate_matrix`
/// pins the matrix through this function.
pub fn decide_runtime_pass(inputs: RuntimePassInputs) -> RuntimePassDecision {
    if inputs.exact_step && !inputs.network_wait {
        // Exact diagnostic stepping is an explicit request, not a wall-clock
        // modal pump: it advances exactly one Ordinary frame even while the
        // app is paused, and never records pacer admission.
        return RuntimePassDecision {
            run_sim: true,
            tick_lane: TickLane::Ordinary,
            admitted_by_pacer: false,
            tactical_mutation: true,
            scroll_input: true,
            camera_scroll: true,
            frames_running: true,
            sidebar_action: true,
        };
    }
    let service =
        wall_clock_service_admission(inputs.paused, inputs.menu_open, inputs.session_mode);
    let pacer_admitted = service.simulation && inputs.pacer_timing_admits;
    let scenario_blocks =
        super::scenario_pause::blocks_main_tick(inputs.session_mode, inputs.scenario_paused);
    let frame_gate =
        !inputs.focus_frozen && !scenario_blocks && inputs.startup_admitted && !inputs.network_wait;
    let run_sim = frame_gate && (inputs.frame_stepping || pacer_admitted);
    let tick_lane = if inputs.paused && inputs.session_mode.is_network() {
        TickLane::NetworkModal
    } else {
        TickLane::Ordinary
    };
    let input_gate = inputs.window_active
        && inputs.startup_admitted
        && service.tactical_mutation
        && !inputs.network_dialog_open;
    // VERA's developer-pause camera and the existing network policy.
    let input_between_frames =
        (inputs.paused && !inputs.menu_open) || inputs.session_mode.is_network();
    let scroll_input = input_gate && (run_sim || input_between_frames);
    RuntimePassDecision {
        run_sim,
        tick_lane,
        admitted_by_pacer: run_sim && !inputs.frame_stepping && pacer_admitted,
        tactical_mutation: service.tactical_mutation && !inputs.network_dialog_open,
        // Main_Tick polls GScreen input at 0x55D8AB. ThrottleFrame's offline
        // modes 0/5 skip its extra poll at 0x55E253, so a redraw during that
        // wait must not latch a right drag. Native executions:
        // tools/input_oracle/fast_scroll.json (throttle_cases).
        scroll_input,
        // Scroll steps run between game frames too. A scenario pause is the
        // stop that remains: Main_Tick returns before input (0x55D830..0x55D859).
        camera_scroll: input_gate && (!scenario_blocks || input_between_frames),
        frames_running: frame_gate && !inputs.paused,
        // The Sidebar Action UI clocks run with the world, not with input
        // focus: only a configured focus freeze stops them on deactivation
        // (the same gate as `frame_gate`). Production progress keeps counting
        // in a visible background window, so credits must not stand still.
        sidebar_action: !inputs.focus_frozen
            && inputs.startup_admitted
            && !inputs.menu_open
            && !inputs.network_dialog_open
            && !scenario_blocks,
    }
}

/// Whether an admitted frame ticks on this thread instead of going to the
/// simulation thread (docs/en/sim-thread.md). A frame goes only when that saves
/// this thread time: one expected to cost less here than the last lent one
/// did (`lend_cost`: its copy, drop and any wait) ticks inline. A frame that
/// another pass of the service follows (`another_pass_follows`) ticks inline
/// too unless lending it is measured cheaper. An online frame that another
/// must run after, before the next picture (`online_frame_first`,
/// [`LocalFramePacer::another_online_frame_first`]), ticks inline even then:
/// lending it saves this thread the tick but costs the match a draw, and
/// with VSync a wait for the screen. A frame that hashes its state
/// for the replay log always goes: it costs far more than the frames around
/// it, whose cost the estimate follows, and its tick is known before it runs.
///
/// [`LocalFramePacer::another_online_frame_first`]: super::frame_pacer::LocalFramePacer::another_online_frame_first
pub fn frame_ticks_inline(
    must_tick_inline: bool,
    always_lend: bool,
    hashes_state: bool,
    another_pass_follows: bool,
    online_frame_first: bool,
    lend_cost: Option<std::time::Duration>,
    expected_cost: std::time::Duration,
) -> bool {
    let lending_is_cheaper = lend_cost.is_some_and(|lent| expected_cost > lent);
    let worth_lending = always_lend || hashes_state || lend_cost.is_none() || lending_is_cheaper;
    must_tick_inline
        || !worth_lending
        || (online_frame_first && !hashes_state)
        || (another_pass_follows && !(lending_is_cheaper || hashes_state))
}

/// How many frames a pass of the match service completed, from the world's
/// tick and frame before and after it: two when it finished the tick lent
/// before it and ran another here. Zero for a frame still blocked, whose two
/// counts part.
pub fn frames_completed(before: (u64, u32), after: (u64, u32)) -> u32 {
    let frames = after.1.wrapping_sub(before.1);
    if after.0.wrapping_sub(before.0) == u64::from(frames) {
        frames
    } else {
        0
    }
}

/// How often an offline match hashes its state for the replay log: every
/// 300th tick, about five seconds at GameSpeed 1, and after the frame that
/// ends the match. Only the replay log's diagnostic checks read it, and
/// replay verification compares only the ticks the log recorded; on a large
/// map with many houses one hash costs more than a frame's budget. Network
/// matches keep [`crate::sim::replay::PLAY_HASH_INTERVAL`].
pub const OFFLINE_REPLAY_HASH_INTERVAL: std::num::NonZeroU64 =
    std::num::NonZeroU64::new(300).unwrap();

/// The replay-log hash interval of normal play: offline or `network`.
pub fn play_hash_interval(network: bool) -> std::num::NonZeroU64 {
    if network {
        crate::sim::replay::PLAY_HASH_INTERVAL
    } else {
        OFFLINE_REPLAY_HASH_INTERVAL
    }
}

/// Game speed and network FPS for the local frame timer.
/// Relay-sequenced play uses the online pacer.
pub fn local_pacing_inputs(
    sim_runtime: &SimHost,
    live_network: Option<&LiveCommandSession>,
    fallback_game_speed: i32,
) -> (u8, Option<u16>) {
    let game_speed = sim_runtime.runtime().map(|rt| &rt.simulation).map_or_else(
        || crate::sim::game_options::clamp_game_speed(fallback_game_speed),
        |sim| crate::sim::game_options::clamp_game_speed(sim.session().game_options().game_speed),
    );
    (
        game_speed,
        super::network_match::frame_budget(live_network, sim_runtime),
    )
}

/// Debug speed is limited to an offline Skirmish; online, LAN and campaign
/// play keep one frame per paced interval.
pub fn debug_speed_allowed(mode: SessionMode, has_live_network: bool) -> bool {
    mode == SessionMode::Skirmish && !has_live_network
}

pub fn should_record_replay_tick(tick_result: &crate::sim::world::TickResult) -> bool {
    // The frame tail always emits a hash on a completed terminal frame,
    // including Cooperative's result without a score snapshot. Suspended
    // prefixes leave both the frame commit and hash for the resumed tail.
    tick_result.frame_committed || tick_result.state_hash.is_some()
}

pub fn record_replay_frame(log: Option<&mut ReplayLog>, output: &mut SimFrameOutput) {
    if let Some(log) = log
        && should_record_replay_tick(&output.tick)
    {
        log.record_frame(output);
    }
}

/// Client boundaries that return to an interrupted simulation frame.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InterruptedFrame {
    ChecksumModal,
    NetworkLeave,
    TriggerMovie,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum FrameResume {
    None,
    Client(InterruptedFrame),
    NetworkWait,
    OutcomeWait,
    /// Queue_AI of a network frame whose Logic ran on the simulation thread
    /// (`DeferredClientEffects::hands_off_queue`). It resumes as a network
    /// wait does; the thread's part already counted the frame's cost.
    QueueHandoff,
}

impl FrameResume {
    /// Run the frame this resume names with the caller's effects.
    pub fn run(
        self,
        rt: &mut crate::sim::runtime::SimRuntime,
        due_commands: &[crate::sim::command::CommandEnvelope],
        tick_lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, crate::sim::world::FrameAdvanceError> {
        match self {
            Self::Client(InterruptedFrame::ChecksumModal) => {
                rt.resume_after_network_failure(effects)
            }
            Self::NetworkWait | Self::QueueHandoff => rt.resume_network_wait(effects),
            Self::Client(InterruptedFrame::NetworkLeave) => rt.leave_network_wait(effects),
            Self::OutcomeWait => rt.resume_outcome_wait(effects),
            Self::Client(InterruptedFrame::TriggerMovie) => rt.resume_after_trigger_movie(effects),
            Self::None => rt.advance_frame(due_commands, SIM_TICK_MS, tick_lane, effects),
        }
    }
}

/// House+56F9, the House colour an Ares `Beam.IsHouseColor` birth keeps
/// (TechnoClass_FireRadBeam1, Ares.dll 10056010), through the shared
/// colour-map lookup the other House+56F9 readers use.
pub fn house_rgb(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    colors: &crate::map::houses::HouseColorMap,
    owner: crate::sim::intern::InternedId,
) -> [u8; 3] {
    let Some(runtime) = runtime else {
        return [0; 3];
    };
    let name = runtime.simulation.interner().resolve(owner);
    let index = colors
        .get(name)
        .copied()
        .unwrap_or(crate::rules::house_colors::NO_REMAP);
    crate::render::palette_light::house_color_rgb(&runtime.resources.rules.house_color_ramps, index)
}

/// House+56FC, the laser color a `LaserColor::House` or `Beam.IsHouseColor`
/// birth resolves through.
pub fn house_laser_rgb(
    runtime: Option<&crate::sim::runtime::SimRuntime>,
    colors: &crate::map::houses::HouseColorMap,
    owner: crate::sim::intern::InternedId,
) -> [u8; 3] {
    let Some(runtime) = runtime else {
        return [0; 3];
    };
    let name = runtime.simulation.interner().resolve(owner);
    // CreateHouses gives the two literal special houses InitColor
    // (0x688320/0x688373, which writes +56F9 only) but no ComputeRemap, so
    // the constructor's white +56FC..+56FE (0x4F5C2E..0x4F5C54) stays.
    if !runtime.simulation.session().uses_campaign_world()
        && (name.eq_ignore_ascii_case("Neutral") || name.eq_ignore_ascii_case("Special"))
    {
        return [0xFF; 3];
    }
    let index = colors.get(name).copied().or_else(|| {
        colors
            .iter()
            .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))
            .map(|(_, &color)| color)
    });
    index.map_or([0; 3], |index| {
        crate::render::palette_light::house_laser_rgb(
            &runtime.resources.rules.house_color_ramps,
            index,
        )
    })
}

/// VERA-only: a failed frame must not crash the game. A peer's malformed
/// event reaches here in a LAN/online match, and mod or map data the
/// simulation refuses (an unknown `MovementZone=`, say) reaches here in any
/// match. The frame did not commit, so this timeline never runs again; the
/// box's Stop returns to the shell, which saves the replay. A checksum
/// mismatch never arrives here (it suspends the frame instead), so neither
/// the log nor the box (`network_failure::vera_body`) calls this a desync.
pub fn stop_failed_frame(frame_stopped: &mut bool, network: bool, error: &dyn std::fmt::Display) {
    if network {
        log::error!("Network match stopped by an error, not a desync: {error}");
    } else {
        log::error!("Match stopped by a simulation error: {error}");
    }
    *frame_stopped = true;
}

pub fn pending_network_wait(sim_runtime: &SimHost) -> bool {
    sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.pending_network_wait())
}

pub fn pending_trigger_movie(sim_runtime: &SimHost) -> bool {
    sim_runtime
        .runtime()
        .is_some_and(|rt| rt.simulation.trigger_movie_waiting())
}

/// Whether the running match is blocked on a network failure, interruption, or
/// fatal frame stop (`network_failure::pending` delegates here).
pub fn network_failure_pending(
    screen: &crate::ui::game_screen::GameScreen,
    frame_stopped: bool,
    sim_runtime: &SimHost,
) -> bool {
    *screen == crate::ui::game_screen::GameScreen::InGame
        && (frame_stopped
            || sim_runtime.runtime().is_some_and(|rt| {
                rt.simulation.pending_network_failure().is_some()
                    || rt.simulation.pending_network_interruption().is_some()
            }))
}

/// Where `DisplayClass::UpdateFoundationCenter @ 0x004A91B0` takes an armed
/// building's foundation centre from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FoundationCentre {
    /// The Cell under the cursor wherever it is. The Home view
    /// (`0x0073181A`), the four view bookmarks (`0x005373C3`, `0x005374B3`,
    /// `0x005375A3`, `0x00537693`) and the radar event jump (`0x00734200`)
    /// pass the null centre, which means it (`0x004A91E2..0x004A92B1`); a
    /// placement retry passes the cursor's `ProcessClickCoords` Cell
    /// (`0x004FB3F8..0x004FB484`).
    Cursor,
    /// The tactical gadget's call each frame (`DisplayClass::Action @
    /// 0x004AAC10`, at `0x004AAD04`), which only the battlefield's region
    /// reaches: off it, over the sidebar or the radar, the centre stays.
    Tactical,
    /// A given Cell: placement start's factory Cell
    /// (`HouseClass::Begin_Building_Placement @ 0x004FB840`, at `0x004FB8FE`).
    Cell((u16, u16)),
}

impl FoundationCentre {
    /// The centre Cell this call takes, or `None` where the latched centre
    /// (`has_centre`) stays; `cursor` answers the Cell under the cursor.
    pub fn cell(
        self,
        has_centre: bool,
        over_battlefield: bool,
        cursor: impl FnOnce() -> (u16, u16),
    ) -> Option<(u16, u16)> {
        match self {
            Self::Cell(cell) => Some(cell),
            Self::Tactical if has_centre && !over_battlefield => None,
            Self::Cursor | Self::Tactical => Some(cursor()),
        }
    }
}

/// Undo the current view transform before resolving a tactical click. Keep
/// subpixels here: the shared tactical inverse owns pixel quantization.
pub fn screen_point_to_world_with_camera(
    screen: (f32, f32),
    camera: (f32, f32),
    zoom: f32,
) -> (f32, f32) {
    // Screen pixel / zoom = world offset from camera top-left.
    (screen.0 / zoom + camera.0, screen.1 / zoom + camera.1)
}

/// Borrow current real-cell levels and flags for the inverse. There is no app
/// projection to invalidate after collapse, tile changes or world replacement.
/// Native 6D674C resolves the current cell before reading level/0x100/0x800; see
/// tools/bridge_click_state_oracle/README.md.
pub fn tactical_cells(
    sim: &crate::sim::world::Simulation,
) -> Option<&dyn terrain::TacticalCellLookup> {
    sim.resolved_terrain()
        .map(|terrain| terrain as &dyn terrain::TacticalCellLookup)
}

/// Shared owner for world-space point -> map-cell resolution in the app layer.
///
/// Any app code that already has world coordinates should use this instead of
/// re-calling the tactical inverse inline.
pub fn world_point_to_cell(
    world_x: f32,
    world_y: f32,
    cells: Option<&dyn terrain::TacticalCellLookup>,
) -> (u16, u16) {
    let inverse = terrain::screen_to_cell_tactical_inverse(
        world_x,
        world_y,
        terrain::TacticalInverseContext {
            cells,
            viewport_offset_x: 0.0,
            viewport_offset_y: 0.0,
        },
    );
    let (iso_rx, iso_ry) = match inverse {
        terrain::TacticalInverseResult::Cell { rx, ry }
        | terrain::TacticalInverseResult::Fallback { rx, ry } => (rx, ry),
    };
    (
        // Current Rust app callers expect a concrete in-map cell. Keep this
        // clamp isolated here until off-map sentinel behavior is modeled.
        iso_rx.round().max(0.0) as u16,
        iso_ry.round().max(0.0) as u16,
    )
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::{
        ExactStepError, ExactStepReceipt, frame_ticks_inline, frames_completed,
        validate_exact_step_receipt, world_point_to_cell,
    };
    use crate::app::match_runtime::frame_pacer::{LocalFramePacer, OnlinePacingInputs};
    use crate::app::match_runtime::redraw_gate::{
        DrawLimits, NextPass, ProbeVerdict, RedrawGate, screen_picture_interval,
    };
    use crate::app::persistence::options_profile::RetailOptionsProfile;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
    use crate::net::live_commands::{SequencedTiming, turn_frames};
    use crate::util::time::{Duration, Instant};
    use std::collections::BTreeMap;
    use vera20k_app_leaf::app::spawn_screen::SpawnScreen;

    #[test]
    fn only_a_fresh_offline_skirmish_records_its_controllers() {
        use crate::app::match_runtime::sim_host::SimHost;
        use crate::sim::scenario_session::ScenarioGameMode;
        let records = |mode, started: bool, frames: u32| {
            let mut sim = crate::sim::world::Simulation::with_seed(5);
            sim.install_session_mode(mode);
            if started {
                sim.session_mut_for_test().publish_started();
            }
            let mut runtime = crate::sim::runtime::SimRuntime::from_simulation(sim);
            for _ in 0..frames {
                let lane = crate::sim::world::TickLane::Ordinary;
                let mut effects = crate::sim::world::FrameEffects::empty();
                runtime.advance_frame(&[], 66, lane, &mut effects).unwrap();
            }
            let mut host = SimHost::without_drivers_for_test();
            host.install(Some(runtime));
            super::record_offline_actions(&mut host);
            host.runtime().unwrap().simulation.records_actions()
        };
        assert!(records(ScenarioGameMode::Skirmish, true, 0));
        assert!(!records(ScenarioGameMode::Skirmish, false, 0));
        assert!(!records(ScenarioGameMode::Skirmish, true, 1));
        assert!(!records(ScenarioGameMode::Lan, true, 0));
        assert!(!records(ScenarioGameMode::Campaign, true, 0));
    }

    #[test]
    fn exact_receipt_accepts_one_wrapping_gameplay_frame() {
        let receipt = ExactStepReceipt {
            tick_before: 9,
            tick_after: 10,
            binary_frame_before: u32::MAX,
            binary_frame_after: 0,
        };
        assert_eq!(validate_exact_step_receipt(receipt), Ok(()));
    }

    #[test]
    fn exact_receipt_rejects_zero_or_multiple_frame_advances() {
        let receipt = |tick_after, binary_frame_after| ExactStepReceipt {
            tick_before: 10,
            tick_after,
            binary_frame_before: 20,
            binary_frame_after,
        };

        assert_eq!(
            validate_exact_step_receipt(receipt(10, 21)),
            Err(ExactStepError::TickDelta { actual: 0 })
        );
        assert_eq!(
            validate_exact_step_receipt(receipt(11, 20)),
            Err(ExactStepError::FrameDelta { actual: 0 })
        );
        assert_eq!(
            validate_exact_step_receipt(receipt(11, 22)),
            Err(ExactStepError::FrameDelta { actual: 2 })
        );
    }

    /// An online player on a simulated clock whose frames take `tick` each.
    /// The real pacer decides.
    struct OnlinePlayer {
        rate: u16,
        tick: Duration,
        start: Instant,
        now: Instant,
        pacer: LocalFramePacer,
        /// The next frame to run.
        frame: u32,
        /// When the frame on the simulation thread ends.
        lent: Option<Instant>,
    }

    impl OnlinePlayer {
        /// What lending a frame costs the main thread.
        const LEND: Duration = Duration::from_micros(1200);

        fn span(&self, frames: u32) -> Duration {
            Duration::from_secs(frames.into()) / self.rate.into()
        }

        /// The frames the relay has sent, a turn's when its last is due.
        fn relay(&self) -> (u32, OnlinePacingInputs) {
            let turn = turn_frames(self.rate);
            let turns = (self.now - self.start).as_nanos() / self.span(turn).as_nanos();
            let frame = turns as u32 * turn;
            let timing = SequencedTiming {
                frame,
                received_at: self.start + self.span(frame),
                frames_per_second: self.rate,
                clock_epoch: 0,
                turn_frames: turn,
            };
            let inputs = OnlinePacingInputs {
                timing,
                recovery: None,
                frame_received_at: None,
            };
            (frame, inputs)
        }

        fn waiting(&self) -> u32 {
            (self.relay().0 + 1).saturating_sub(self.frame)
        }

        /// `App::service_match_runtime`: returns the frames completed.
        fn service(&mut self) -> u32 {
            let (started, mut completed, mut passes) = (self.now, 0, 0);
            while self.lent.is_none_or(|ends| self.now >= ends) {
                let before = self.frame;
                if self.lent.take().is_some() {
                    self.pacer.record_frame_cost(self.tick, true);
                    self.frame += 1;
                }
                self.pacer.begin_service_pass(started, passes, false);
                let (now, frame, (frontier, inputs)) = (self.now, self.frame, self.relay());
                if !self
                    .pacer
                    .admits_online_frame(now, frame, frontier, Some(inputs), false)
                {
                    break;
                }
                let inline = frame_ticks_inline(
                    false,
                    false,
                    frame.is_multiple_of(15),
                    false,
                    self.pacer
                        .another_online_frame_first(now, frame + 1, frontier, Some(inputs)),
                    Some(Self::LEND),
                    self.pacer.expected_frame_cost(),
                );
                if inline {
                    self.now += self.tick;
                    self.pacer.record_frame_cost(self.tick, false);
                    self.frame += 1;
                } else {
                    self.now += Self::LEND;
                    self.lent = Some(self.now + self.tick);
                }
                completed += self.frame - before;
                passes += 1;
                if !LocalFramePacer::permits_catch_up(passes, self.now - started, false) {
                    break;
                }
            }
            self.pacer.end_service();
            completed
        }

        /// Whether the next frame runs before a draw (`App::render_frame`).
        fn defers_draw(&mut self, completed: u32) -> bool {
            let (now, frame, (frontier, inputs)) = (self.now, self.frame, self.relay());
            let due = self.lent.is_none()
                && self
                    .pacer
                    .online_frame_due(now, frame, frontier, inputs.timing, false);
            let next = due.then_some((frame, frontier));
            self.pacer
                .defer_online_render(now, completed, completed > 0, next)
        }
    }

    /// One second of [`play`]: the frames waiting at its end, and the frames
    /// and pictures in it.
    #[derive(Debug, Clone, Copy)]
    struct Second {
        waiting: u32,
        frames: u32,
        pictures: u32,
    }

    /// Twenty seconds of an [`OnlinePlayer`] in a battle whose picture always
    /// changes and takes 4 ms to draw. With VSync the screen refreshes `hz`
    /// times a second, and a view that scrolls is drawn as often; without,
    /// draws wait for nothing. The first draw after five seconds takes a
    /// second longer.
    fn play(rate: u16, tick: Duration, hz: Option<f64>, scrolls: bool) -> Vec<Second> {
        const DRAW: Duration = Duration::from_millis(4);
        let profile = RetailOptionsProfile::default();
        let start = Instant::now();
        let mut screen = hz.map(|hz| SpawnScreen::refreshing(hz, start).unwrap());
        let mut gate = RedrawGate::default();
        let mut pacer = LocalFramePacer::new();
        pacer.follow_screen(start, screen.is_some(), || {
            Some(screen.as_ref()?.millihertz())
        });
        let mut player = OnlinePlayer {
            rate,
            tick,
            start,
            now: start,
            pacer,
            frame: 1,
            lent: None,
        };
        let mut stall = Some(Duration::from_secs(1));
        let (mut seconds, mut pictures, mut frame) = (Vec::new(), 0, player.frame);
        while seconds.len() < 20 {
            // A frame that ended on the simulation thread wakes the service.
            if player.lent.is_some_and(|ends| player.now >= ends) {
                let completed = player.service();
                player.pacer.count_frames_without_present(completed);
            }
            let probe =
                !player.pacer.render_deferred() && gate.next_pass(player.now) == NextPass::Probe;
            let completed = if probe && !gate.probe_due(player.now) {
                0
            } else {
                player.service()
            };
            if probe && gate.probe_verdict(None, player.now, false) == ProbeVerdict::DrawWaits {
                let wake = gate.probe_wake(player.now, None);
                let wake = player.lent.map_or(wake, |ends| ends.min(wake));
                player.now = player.now.max(wake);
            } else if !player.defers_draw(completed) {
                let asked = player.now;
                let free = screen
                    .as_mut()
                    .map_or(asked, |screen| screen.picture_free(asked));
                player.now = free + DRAW;
                if asked - start >= Duration::from_secs(5) {
                    player.now += stall.take().unwrap_or_default();
                }
                if let Some(screen) = &mut screen {
                    screen.present(player.now);
                }
                player
                    .pacer
                    .record_presented(player.now, Some(asked), free - asked);
                let picture =
                    screen_picture_interval(&profile, scrolls, player.pacer.draw_work(), || {
                        Some(screen.as_ref()?.millihertz())
                    });
                let limits = DrawLimits {
                    picture,
                    pointer: None,
                };
                gate.record_presented(None, asked, limits);
                pictures += 1;
            }
            while player.now - start >= Duration::from_secs(seconds.len() as u64 + 1) {
                seconds.push(Second {
                    waiting: player.waiting(),
                    frames: player.frame - std::mem::replace(&mut frame, player.frame),
                    pictures: std::mem::take(&mut pictures),
                });
            }
        }
        seconds
    }

    /// One frame beside each draw is one a refresh with VSync: a player whose
    /// match runs as fast as the screen or faster never made up a stall, and
    /// the relay slowed the match for everyone.
    #[test]
    fn an_online_player_catches_up_after_a_stall_and_keeps_showing_the_match() {
        for (rate, tick) in [
            (30, 13),
            (30, 21),
            (45, 6),
            (45, 13),
            (60, 3),
            (60, 9),
            (90, 3),
            (90, 6),
        ] {
            for hz in [Some(59.94), Some(60.0), Some(144.0), None] {
                let seconds = play(rate, Duration::from_millis(tick), hz, false);
                let case = format!("{rate} FPS, {tick} ms, {hz:?} Hz: {seconds:?}");
                let on_time = |seconds: &[Second]| {
                    seconds
                        .iter()
                        .all(|second| second.waiting <= turn_frames(rate) + 2)
                };
                let shown = |seconds: &[Second], pictures| {
                    seconds.iter().all(|second| second.pictures >= pictures)
                };
                assert!(on_time(&seconds[..5]), "behind before the stall, {case}");
                // The stall ends with the sixth second. The relay may slow a
                // match whose player is still behind two seconds later.
                assert!(seconds[5].waiting >= u32::from(rate), "no stall, {case}");
                assert!(on_time(&seconds[7..]), "still behind, {case}");
                assert!(shown(&seconds[6..8], 28), "{case}");
                assert!(shown(&seconds[8..], 55), "{case}");
            }
        }
    }

    /// A frame can outlast two refreshes of a fast screen, and a view that
    /// scrolls is drawn at every one. With only one frame beside each draw, a
    /// player whose frames take 17 ms falls behind a 45 FPS match even without
    /// a stall.
    #[test]
    fn an_online_player_whose_view_scrolls_on_a_fast_screen_catches_up() {
        for (rate, tick) in [(30, 24), (45, 17), (60, 12), (90, 6)] {
            let seconds = play(rate, Duration::from_millis(tick), Some(120.0), true);
            let case = format!("{rate} FPS, {tick} ms: {seconds:?}");
            let on_time = |second: &Second| second.waiting <= turn_frames(rate) + 2;
            assert!(seconds[..5].iter().all(on_time), "before the stall, {case}");
            // The relay slows no match for a player who gains on it.
            assert!(
                seconds[6..]
                    .iter()
                    .all(|second| on_time(second) || second.frames > u32::from(rate)),
                "{case}"
            );
            assert!(seconds[13..].iter().all(on_time), "still behind, {case}");
            assert!(
                seconds[6..].iter().all(|second| second.pictures >= 55),
                "{case}"
            );
        }
    }

    /// A PC too slow for its match stays behind: it spends its time on the
    /// frames and still shows them, on any screen.
    #[test]
    fn an_online_player_who_stays_behind_keeps_showing_the_match() {
        for tick in [18, 25, 40] {
            for hz in [Some(59.94), Some(144.0), None] {
                let seconds = play(60, Duration::from_millis(tick), hz, false);
                let case = format!("{tick} ms, {hz:?} Hz: {seconds:?}");
                for second in &seconds[6..] {
                    assert!(second.waiting > 8, "{case}");
                    assert!(second.frames * tick as u32 >= 850, "{case}");
                    assert!(second.pictures >= 45, "{case}");
                }
            }
        }
    }

    /// Only the frame a draw goes beside is lent, and a hashing one always.
    #[test]
    fn an_overdue_online_frame_ticks_here_even_where_lending_is_cheaper() {
        let ms = Duration::from_millis;
        let inline = |hashes, first| {
            frame_ticks_inline(false, false, hashes, false, first, Some(ms(1)), ms(9))
        };
        assert!(!inline(false, false));
        assert!(inline(false, true));
        assert!(!inline(true, true));
        // The first frame of a match is lent to learn what lending costs.
        assert!(!frame_ticks_inline(
            false,
            false,
            false,
            false,
            false,
            None,
            ms(9)
        ));
        assert!(frame_ticks_inline(
            false,
            false,
            false,
            false,
            true,
            None,
            ms(9)
        ));
    }

    #[test]
    fn a_pass_counts_the_lent_frame_it_finished_and_the_one_it_ran() {
        assert_eq!(frames_completed((9, 20), (9, 20)), 0);
        assert_eq!(frames_completed((9, 20), (10, 21)), 1);
        assert_eq!(frames_completed((9, u32::MAX), (11, 1)), 2);
        // A frame blocked on the network leaves the two counts apart.
        assert_eq!(frames_completed((9, 20), (10, 20)), 0);
        assert_eq!(frames_completed((9, 20), (9, 21)), 0);
    }

    #[test]
    fn world_point_to_cell_round_trips_ground_iso_anchor() {
        let (rx, ry, z) = (10_u16, 5_u16, 4_u8);
        let (world_x, world_y) = (150.0, 180.0);
        let mut height_map = BTreeMap::new();
        for hx in 8..=12 {
            for hy in 3..=7 {
                height_map.insert((hx, hy), z);
            }
        }

        assert_eq!(
            world_point_to_cell(
                world_x,
                world_y,
                Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: None
                })
            ),
            (rx, ry)
        );
    }

    #[test]
    fn high_terrain_picking_round_trips_camera_and_zoom() {
        let cells = (0..32)
            .flat_map(|ry| {
                (0..32).map(move |rx| {
                    let mut cell = ResolvedTerrainCell::clear_for_test(rx, ry);
                    cell.level = 16;
                    cell
                })
            })
            .collect();
        let terrain = ResolvedTerrainGrid::from_cells(32, 32, cells);
        let camera = (-93.5, 80.25);
        let zoom = 1.5;
        let (x, y) = crate::map::terrain::iso_to_screen(16, 16, 16);
        let screen = ((x + 30.0 - camera.0) * zoom, (y + 15.0 - camera.1) * zoom);
        let world = super::screen_point_to_world_with_camera(screen, camera, zoom);
        assert_eq!(
            world_point_to_cell(world.0, world.1, Some(&terrain)),
            (16, 16)
        );
    }

    #[test]
    fn world_point_to_cell_clamps_negative_results_to_zero() {
        let height_map = BTreeMap::new();
        assert_eq!(
            world_point_to_cell(
                -500.0,
                -500.0,
                Some(&crate::map::terrain::TacticalCellFixture {
                    levels: &height_map,
                    bridges: None
                })
            ),
            (0, 0)
        );
    }
}
