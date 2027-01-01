//! Successful saved-world adoption and its route-specific presentation state.

use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::{AppState, PlatformState};
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};

/// Install saved LaserTrail history after `install_world_presentation` clears
/// the loaded match's effects. Shared with the GPU-free app load regression.
pub(crate) fn restore_saved_laser_trail_effects(
    effects: &mut crate::app::presentation::state_owners::MatchEffectsPresentation,
    saved: Option<&crate::sim::snapshot::SavedLaserTrails>,
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if let Some(saved) = saved {
        effects.restore_saved_laser_trails(saved, sim, rules);
    }
}

/// A seek restores the verified simulation and keeps the camera, zoom,
/// immutable assets and the match's original replay controller.
#[expect(
    clippy::too_many_arguments,
    reason = "the client owners a restored world resets"
)]
pub(crate) fn pump_replay_seek(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    game: &mut MatchState,
    process_assets: &ProcessAssets,
    shell_rules: &crate::app::shell_rules::ShellRules,
    strings: &crate::app::strings::Strings,
    audio: &mut AppAudioRuntime,
    settings: &RetailOptionsProfile,
) {
    let Some(current) = game.sim_runtime.home_runtime() else { return };
    let Some(runtime) = game.match_diagnostics.pump_replay_seek(current) else { return };
    if let Some(sfx) = audio.sfx_player.as_mut() {
        sfx.stop_all();
    }
    game.match_audio.reset_for_new_match();
    crate::app::input::dispatch::selection_navigation::reset_for_world_replacement(&mut game.input);
    game.input.reset_targeting_for_new_world();
    game.sim_runtime.install_viewer_frame(runtime);
    // A paused viewer draws before the next frame prepares the fog again.
    let owner = game.local_player_owner().map(|owner| owner.to_string());
    if let Some(owner) = owner
        && let Some(runtime) = game.sim_runtime.write_sim(SimWrite::Presentation)
        && runtime.simulation.session().uses_match_fog()
    {
        runtime
            .simulation
            .prepare_match_fog_view(&owner, &runtime.resources.rules);
    }
    let presentation = &mut game.match_presentation;
    presentation.retire_frame();
    presentation.reset_for_world_load(None);
    presentation.reset_beacons();
    if let Some(runtime) = game.sim_runtime.runtime() {
        presentation.draw_replaced_world(&runtime.simulation);
    }
    if !platform.capture.world_only_preview() {
        let minimap = crate::app::loading::transitions::build_minimap(renderer, game);
        game.match_presentation.radar_mut().set_minimap(minimap);
    }
    let presentation = &mut game.match_presentation;
    let effects = presentation.effects_mut();
    effects.screen_shake_mut().reset_for_scenario();
    effects.reset_outcome_banner_presentation();
    effects.reset_pause_and_narrative();
    presentation.sidebar_mut().reset_projection();
    let width = crate::app::input::camera::tactical_viewport_size(
        platform, renderer, frontend.chrome.screen(), presentation.sidebar_layout_spec(), settings,
    ).0 as i32;
    game.messages.reset_for_restore(width);
    platform.frame_pacer.reset_for_new_world();
    let rules_source = frontend.chrome.rules_source();
    let frontend_view = frontend.presentation_view(game.session_mode());
    crate::app::presentation::sidebar_render::refresh_sidebar_projection(
        platform, renderer, diag, frontend_view, &mut game.presentation_mut(), rules_source,
        shell_rules, process_assets, strings, audio, settings,
    );
}

/// Apply the validated world/resources and the already-prepared asset bundle.
/// Recoverable preparation has finished before any outgoing state is cleared.
/// Menu and in-game loading share this commit; fresh startup admission is not run.
pub(crate) fn commit_prepared_load(
    state: &mut AppState,
    path: &std::path::Path,
    prepared: crate::app::persistence::PreparedSavedGame,
    from_menu: bool,
) {
    // Complete the outgoing frame with its live transport and before the
    // radar FIFO publishes a service input between frames.
    crate::app::match_runtime::sim_tick_driver::finish_threaded_frame(state);
    // The outgoing match's loadout screen shows picks of its own.
    state.match_state.dropship_screen = None;
    let wall_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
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
    let native_tiberium_stats = prepared.native_tiberium_stats();
    log::info!(
        "Load: rebuilt native tiberium queues ({} growth, {} spread)",
        native_tiberium_stats.growth_entries,
        native_tiberium_stats.spread_entries,
    );

    // Ordinary native Load67F76C->751710->751765->406E80 clears outgoing
    // SoundEvents; UI69BB82->7535D0 resets EVA. TechnoLoad70C231..70C240
    // reconstructs each voice handle/latch. Do this only after preparation
    // succeeded; the new FootLoad state starts silent until its next AI visit.
    // Ordinary Vox.Save7533B0 emits tags only, no nodes or selected voice;
    // incoming announcements start empty. Saved static Voc returns below.
    if let Some(sfx) = state.audio.sfx_player.as_mut() {
        sfx.stop_all();
    }
    state.match_state.match_audio.reset_for_new_match();
    crate::app::input::dispatch::selection_navigation::reset_for_world_replacement(
        &mut state.match_state.input,
    );
    // The outgoing replay closes before the process dummy and runtime change.
    crate::app::match_runtime::sim_tick_driver::close_replay_segment_for_new_timeline(state);
    // VERA improvement (`[General] ResetScenarioScreenShake=`, default true)
    // and NPatch (#2931): clear residual screen shake on scenario transitions.
    let reset_screen_shake = crate::app::should_reset_scenario_screen_shake(
        crate::app::shell_rules::active_rules(
            crate::app::shell_rules::RulesSource::of(
                state.frontend.chrome.shell_route(),
                state.frontend.chrome.screen(),
            ),
            &state.shell_rules,
            state.match_state.sim_runtime.rules(),
        ),
    );
    crate::app::reset_scenario_exit_runtime(
        &mut state.frontend,
        &mut state.match_state,
        &mut state.audio,
        reset_screen_shake,
    );
    let committed = prepared.commit_into(
        &mut state.process_assets,
        state.random.main(),
        &mut state.match_state.sim_runtime,
    );
    crate::app::audio_runtime::bind_match_eva_context(
        state.match_state.sim_runtime.runtime(),
        &mut state.audio,
    );
    // All preparation has succeeded. Surface allocation and saved camera
    // conversion now use the tactical upscaler dimensions on either route.
    state.frontend.chrome.set_screen(crate::ui::game_screen::GameScreen::InGame);
    // A validated saved timeline replaces the outgoing fresh-L0 evidence and
    // remains available to the ordinary pump and exact diagnostic stepping.
    state.process_assets.refresh_campaigns_if_available();
    // The outgoing campaign's external folder stays a map folder for the save.
    let launch_dir = state
        .match_state
        .startup
        .installed_campaign()
        .and_then(|campaign| campaign.scenario_directory());
    let campaign = state.process_assets.campaigns().and_then(|campaigns| {
        crate::app::match_bootstrap::PreparedCampaignStartup::from_saved_scenario(
            campaigns,
            &state
                .match_state
                .sim_runtime
                .runtime()
                .expect("prepared saved game installs a runtime")
                .simulation,
            committed.map.source(),
            state
                .config
                .game_config()
                .map(|config| config.paths.ra2_dir.as_path()),
            launch_dir,
            state.process_assets.manager(),
        )
    });
    // The client modules look for the saved map's file there too.
    let launch_dir = launch_dir.map(std::path::Path::to_path_buf);
    state.match_state.startup.acknowledge_saved_load(campaign);
    if from_menu {
        // Main_Game sets State_Machine's admission latch at 0x0048CE7E
        // after shell admission, including a successful Load Saved Game.
        // The previous match's Abort may have cleared it at 0x0048CAA1.
        state.match_state.menus.set_modal_latch(true);
        crate::app::loading::pump::present_game_mode_blank(
            &state.platform,
            &state.renderer,
            &state.match_state,
        );
    }

    // Load_Game 0x0067E4E8 restores GameMode from the save header; VERA's
    // persisted classification rides on the restored ScenarioSession.
    let game_mode = state
        .match_state
        .sim_runtime
        .runtime()
        .expect("prepared saved game installs a runtime")
        .simulation
        .session()
        .game_mode();
    if game_mode == crate::sim::scenario_session::ScenarioGameMode::Campaign {
        // Successful ContentLoad67F7C1 suppresses a new initial save.
        state.persistence.loaded_campaign();
    }
    state
        .match_state
        .session
        .restore_from_save(game_mode, committed.map.local_player_name());
    state.match_state.scenario_elapsed_clock = committed.elapsed_clock;
    #[cfg(feature = "telemetry-dashboard")]
    crate::app::telemetry_capture::reset_observation(&mut state.diag, &mut state.match_state);
    state
        .match_state
        .match_presentation
        .effects_mut()
        .set_scenario_pause(super::scenario_pause::ScenarioPauseClock::after_load(wall_ms));
    let pause_effects = state
        .match_state
        .sim_runtime
        .write_sim(SimWrite::Lifecycle)
        .map_or_else(Vec::new, |rt| {
            crate::app::radar_movie::release_saved_scenario_hold(
                &mut rt.simulation,
                committed.map.radar_pause_credit(),
            )
        });
    // Load rearms614; reapply physical audio without a new pause acquisition.
    state
        .match_state
        .resume_pause(state.frontend.chrome.screen(), &mut state.audio, wall_ms);
    state.match_state.control.set_sandbox_full_visibility(false);
    let runtime = state
        .match_state
        .sim_runtime
        .runtime()
        .expect("prepared saved game installs a runtime");
    let theater_name = runtime.simulation.session().theater().to_owned();
    let theater_ext = crate::app::loading::init_helpers::theater_ext_for(&theater_name).to_owned();
    let binary_frame = runtime.simulation.session().binary_frame();
    let map = crate::app::loading::transitions::MapPresentationInputs {
        campaign_names: Some(committed.map.campaign_names().clone()),
        basic: committed.map.basic().clone(),
        ranking: committed.map.ranking().clone(),
        source: committed.map.source().clone(),
        map_hash: Some(committed.map.map_hash()),
        terrain_grid: committed.terrain_grid,
        overlays: committed.details.occupied_overlays,
        terrain_objects: committed.map.terrain_objects().to_vec(),
        house_roster: committed.map.house_roster().clone(),
        lighting_config: committed.map.lighting().clone(),
        lighting_events: None,
        theater_name,
        theater_ext,
    };
    let rules_source = crate::app::shell_rules::RulesSource::of(
        state.frontend.chrome.shell_route(),
        state.frontend.chrome.screen(),
    );
    let saved_laser_trails = committed.saved_laser_trails;
    crate::app::loading::transitions::install_world_presentation(
        &state.platform,
        &state.config,
        &mut state.renderer,
        &mut state.shell_art,
        &mut state.frontend,
        &mut state.match_state,
        rules_source,
        &mut state.shell_rules,
        &state.process_assets,
        &mut state.strings,
        &state.settings,
        map,
        committed.presentation,
    );
    // Phobos `TechnoExt`/`BulletExt`/`VoxelAnimExt` saves restore their
    // `LaserTrailClass` vectors (including `LastLocation`) beside the loaded
    // objects; install that history after the load reset cleared effects.
    if let Some(runtime) = state.match_state.sim_runtime.runtime() {
        restore_saved_laser_trail_effects(
            state.match_state.match_presentation.effects_mut(),
            saved_laser_trails.as_ref(),
            &runtime.simulation,
            &runtime.resources.rules,
        );
    }
    // MouseLoad5BE092 restores the radar as saved, TacticalMapAvailable
    // included, so the rebuilt radar starts from the loaded House's radar.
    let rules = crate::app::shell_rules::active_rules(
        crate::app::shell_rules::RulesSource::of(
            state.frontend.chrome.shell_route(),
            state.frontend.chrome.screen(),
        ),
        &state.shell_rules,
        state.match_state.sim_runtime.rules(),
    );
    let has_radar = crate::app::presentation::building_anim::local_has_radar(
        state.match_state.presentation_view(),
        rules,
    );
    let radar = state.match_state.match_presentation.radar_mut();
    radar.set_has_radar(has_radar);
    radar.set_loaded_radar_housing(committed.radar_housing);
    // Load_Game's Set_View_Dimensions (`0x0067E7F9`): Init `0x005D3A60`
    // deletes every row and an open edit, and SetWidth `0x005D4AD0` leaves
    // the list tactical_w − 8 wide.
    let tactical_w = crate::app::input::camera::tactical_viewport_size(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        state.match_state.match_presentation.sidebar_layout_spec(),
        &state.settings,
    )
    .0 as i32;
    state.match_state.messages.reset_for_restore(tactical_w);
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
    crate::app::input::messages::post_art_problems(&mut ctx, &mut sounds);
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
    state.renderer.unit_frame.load_game();

    // MouseLoad5BE092 restores incoming Power; SidebarNoInit6A4F89/94
    // rearms only slide. Sample after world adoption so diagnostic time uses
    // the incoming tick too. Rejected preparation never reaches this commit.
    let power_ms = crate::app::diagnostics::state::radar_presentation_ms(
        &state.diag,
        state.match_state.sim_runtime.committed_tick(),
    );
    let mut power = committed.power_bar_anim;
    power.reanchor_after_load(power_ms);
    state
        .match_state
        .match_presentation
        .sidebar_mut()
        .set_power_bar_anim(power);
    // The loaded world's next frame is its first Sidebar Action visit: the
    // jump to the saved tick is not a run of missed visits.
    if let Some(tick) = state
        .match_state
        .sim_runtime
        .presentation()
        .map(|rt| rt.simulation.session().tick())
    {
        state
            .match_state
            .match_presentation
            .sidebar_mut()
            .gadgets_mut()
            .last_sim_tick = tick;
    }

    // VocClass::LoadStaticSounds (`0x00751710`) restarts the saved loopable
    // coordinate sounds after its clear, which `stop_all` above performed.
    if let (Some(sfx), Some(catalog)) = (
        state.audio.sfx_player.as_mut(),
        state.process_assets.audio_catalog(),
    ) {
        sfx.restore_static_sounds(committed.map.static_sounds(), catalog.sounds());
    }

    crate::app::audio_runtime::bind_match_theme_context(
        state.match_state.sim_runtime.runtime(),
        state.match_state.local_player_owner(),
        &state.process_assets,
        &mut state.audio,
    );
    let music_now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    if let Some(assets) = state.process_assets.manager() {
        state.audio.restore_saved_theme(
            committed.map.theme_slots(),
            state.settings.in_game_music(),
            assets,
            music_now_ms,
        );
    }

    // Successful-load685167..6851A1 reduces the retained action-line timer
    // against the restored binary frame, then reanchors that remainder.
    // The ordinary globals streams67F7E0/67F9C0 exclude this process timer.
    // Executed reanchor controls: tools/procedural_drawing_oracle/action_lines.
    state
        .match_state
        .match_presentation
        .effects_mut().target_lines_mut()
        .reanchor_after_load(binary_frame);
    state
        .match_state
        .match_presentation
        .restore_waterlines(committed.details.sinking_waterlines);
    state
        .match_state
        .match_presentation
        .effects_mut().lighting_mut()
        .restore_anim_intensities(committed.details.anim_intensities);
    // MouseLoad5BDF70->no-init5BE9B0 preserves the saved entry lists and the
    // open tab; their display keys refresh below against incoming rules/CSF
    // without reordering.
    let loaded_tab =
        crate::app::sidebar_projection::loaded_active_tab(committed.details.sidebar_order.as_ref());
    state
        .match_state
        .match_presentation
        .sidebar_mut()
        .set_active_tab(loaded_tab);
    state
        .match_state
        .match_presentation
        .sidebar_mut().projection_mut()
        .model
        .restore_order(committed.details.sidebar_order);

    let owner = state.match_state.local_player_owner().map(str::to_owned);
    state
        .match_state
        .match_presentation
        .sidebar_mut().projection_mut()
        .model
        .restore_credits_counter(owner.as_deref(), committed.credits_counter);
    if let Some(owner) = owner {
        let runtime = state
            .match_state
            .sim_runtime
            .write_sim(SimWrite::Lifecycle)
            .expect("prepared saved game installs a runtime");
        runtime
            .simulation
            .prepare_match_fog_view(&owner, &runtime.resources.rules);
    }
    if let Some(shroud) = state.match_state.match_presentation.atlases_mut().shroud_buffer_mut() {
        shroud.mark_stale();
    }
    if let Some(minimap) = state.match_state.match_presentation.radar_mut().minimap_mut() {
        minimap.mark_stale();
        minimap.restore_radar_events(committed.radar_events);
    }
    // Replaces every outgoing cursor mode, including the targeting and
    // Repair/Sell modes, with the saved Display's.
    committed.local_view.commit_into(
        &mut state.match_state.input,
        state.match_state.match_presentation.sidebar_mut().gadgets_mut(),
    );
    let (input, world) = state.match_state.camera_mut();
    crate::app::input::camera::restore_tactical_view(
        &state.platform,
        &mut state.renderer,
        state.frontend.chrome.screen(),
        input,
        world,
        &state.settings,
        committed.details.tactical_view,
    );

    // Reset pacing, not saved simulation input delay or elapsed score time.
    state.platform.frame_pacer.reset_for_new_world();
    state
        .match_state
        .network_quality
        .reset(state.platform.frame_pacer.total_render_deferrals());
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
    // The incoming chrome owns the footer allowance; refresh its layout
    // before initializing derived geometry, including on a cold/different-side
    // load. No Power AI visit or retained-band clamp belongs in this phase.
    let power_budget = crate::app::presentation::building_anim::power_bar_budget_px(
        &state.platform,
        &state.renderer,
        state.frontend.chrome.screen(),
        &state.match_state.match_presentation,
        &state.settings,
    );
    state
        .match_state
        .match_presentation
        .sidebar_mut().power_bar_anim_mut()
        .set_max_segments(power_budget);
    log::debug!(
        "Load: restored Power at {power_ms}ms: {:?}",
        state.match_state.match_presentation.sidebar_mut().power_bar_anim_mut(),
    );
    // Apply after the incoming local view, so lock cleanup cannot be undone
    // by the saved targeting/cursor projection.
    super::sim_tick_driver::apply_trigger_effects(state, &pause_effects, false);
    // A save carries no client module (RFC 0001 section 10): the restored
    // match reads the mod's and the map's again and installs them as a new
    // match does; `client_on_start` comes with its first frame.
    let ui_sources = match (
        state.process_assets.manager(),
        state.match_state.map_meta.source(),
    ) {
        (Some(assets), Some(map_source)) => crate::app::ui_modules::UiModuleSources::read_restored(
            assets,
            map_source,
            state
                .config
                .game_config()
                .map(|config| config.paths.ra2_dir.as_path()),
            launch_dir.as_deref(),
        ),
        _ => Default::default(),
    };
    let mod_key = state
        .frontend
        .mods
        .active()
        .map(|active| crate::app::mods::name_and_version(active.dir.path(), &active.folder).0)
        .unwrap_or_else(|| "RA2".to_owned());
    let frontend = state
        .frontend
        .presentation_view(state.match_state.session_mode());
    let mut ui_ctx = crate::app::ui_modules::UiModuleCtx {
        platform: &state.platform,
        config: &state.config,
        renderer: &state.renderer,
        diag: &state.diag,
        frontend,
        match_state: state.match_state.presentation_mut(),
        shell_rules: &state.shell_rules,
        process_assets: &state.process_assets,
        strings: &state.strings,
        sfx_player: &mut state.audio.sfx_player,
        settings: &state.settings,
    };
    crate::app::ui_modules::install(&mut ui_ctx, &mod_key, ui_sources, true);
    if from_menu {
        // Main-menu loads have no in-game State_Machine exit to reconcile a
        // negative client cursor depth left by the previous scenario.
        let locked = state.match_state.is_input_locked();
        state
            .match_state
            .input
            .cursor_visibility_mut()
            .reconcile_for_loaded_scenario(locked);
    }
    let game = &mut state.match_state;
    if from_menu {
        let runtime = game
            .sim_runtime
            .write_sim(SimWrite::Lifecycle)
            .expect("saved world committed");
        crate::app::persistence::commands::resume_menu_saved_game_rng(
            &mut runtime.simulation,
            &mut crate::app::match_bootstrap::OrdinaryMatchSeedClock,
        );
    }
    // The loaded match records from here on, as a new one does from its start.
    // Nothing after this may change the world outside a recorded input.
    game.match_diagnostics
        .resume_from_save(committed.map.replay_start());
    super::sim_tick::prepare_replay_recording(
        &mut game.sim_runtime,
        &game.session,
        &game.startup,
        &mut game.match_diagnostics,
        game.map_meta.source(),
        game.map_meta.hash(),
        false,
        &state.process_assets,
    );
    crate::app::loading::transitions::open_dropship_screen(
        &state.platform,
        &state.frontend.replays,
        &state.renderer,
        &state.process_assets,
        &mut state.audio,
        &mut state.match_state,
        true,
    );
    log::info!("Load: restored simulation from {}", path.display());
}
