//! Entry-layer apply and dispatch for the launcher Options parent dialog.
//!
//! Pure profile-to-dialog projections live in `persistence::options::launcher`
//! (Leaf); this module applies live preview effects and accepted parent
//! transactions across platform, renderer, frontend, match, audio, and rules.

use crate::app::App;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::ShellLayout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options::audio::{AudioVolume, apply_volume, set_volume};
use crate::app::persistence::options::launcher::moved;
use crate::app::persistence::options::persist_options_profile;
use crate::app::persistence::options::persist_options_profile_mut;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::ui::main_menu_dialogs::options::{
    LauncherCheckboxId as C, LauncherOptionsEvent, LauncherOptionsPacked, LauncherParentResult,
    OptionsDialogState,
};
use crate::ui::shell::controller::DialogController;

/// Dispatch one already-ordered UI event without an INI write.
pub(crate) fn dispatch_launcher_preview_event(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &mut Strings,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    event: LauncherOptionsEvent,
) {
    use LauncherOptionsEvent as E;
    // A preview's beep, played as its event ends.
    let mut sounds = UiSounds::default();
    match event {
        E::ZoomSelected(zoom) => {
            settings.choose_zoom(zoom);
            App::sync_zoom_pass(platform, renderer, settings);
        }
        E::SidebarSelected(size) => settings.choose_sidebar(size),
        E::SidebarColumnsSelected(columns) => settings.choose_sidebar_columns(columns),
        E::HealthBarModeSelected(mode) => settings.choose_health_bars(mode),
        // Read at start, as the mod is: this launch keeps the setting it
        // opened its files with.
        E::AresSelected(setting) => settings.choose_ares(setting),
        E::KratosSelected(setting) => settings.choose_kratos(setting),
        E::PhobosSelected(setting) => settings.choose_phobos(setting),
        E::NpatchSelected(setting) => settings.choose_npatch(setting),
        // Read at the next start (`startup_backend`): this launch keeps the
        // API it draws through.
        E::GraphicsApiSelected(api) => settings.choose_graphics_api(api),
        // The final-frame pass reads the profile every frame; no atlas or
        // ramp has to be rebuilt.
        E::ColorVisionModeSelected(mode) => settings.choose_color_vision(mode),
        // The frame reads the switch every frame.
        E::HdLookSelected(look) => settings.show_hd_art(look.is_on()),
        E::FontSelected(font) => {
            settings.choose_font(font);
            renderer.bit_font.set_noto(font.uses_noto());
        }
        E::LeftSupportPowerLayoutSelected(layout) => {
            settings.choose_left_support_power_layout(layout);
        }
        E::LeftSupportPowerScaleSelected(scale) => {
            settings.choose_left_support_power_scale(scale);
        }
        E::ChatBoxTopLeftSelected(choice) => {
            settings.choose_chat_box_top_left(choice);
        }
        // Applied at once, like Full Screen: the window moves to the picked
        // screen (or back to the system's choice) before the page is accepted.
        E::DisplaySelected(display) => {
            settings.choose_display(display.clone());
            let displays = crate::app::display_target::current_displays(&platform.window);
            crate::app::display_target::apply(&platform.window, &displays, &display);
        }
        // Both outputs move at their next service pass; the pick is kept even
        // for a device unplugged later, which plays on the default meanwhile.
        E::AudioOutputSelected(id) => {
            audio.set_output_device(&id);
            settings.choose_audio_output(id);
        }
        // The open Options page reads its captions again once the events
        // have run.
        E::LanguageSelected(tag) => {
            if crate::app::shell_driver::use_language(
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                strings,
                &tag,
            ) {
                settings.choose_language(tag);
                // Android can kill a backgrounded app without delivering a
                // window close event, so keep the chosen language on disk at
                // once instead of waiting for Options to close back to the
                // main menu.
                #[cfg(target_os = "android")]
                persist_options_profile(config, settings);
            }
        }
        // Loaded when the next match installs client modules (`ui_modules::install`).
        E::CopilotSelected(file) => {
            settings.choose_copilot(file);
            frontend
                .skirmish_shell_state
                .set_selected_copilot(settings.copilot().to_owned());
            persist_options_profile(config, settings);
        }
        E::SetWindowSizeRequested => platform.restore_launch_window(),
        // Profile changes need the complete dialog, including pending slider edits.
        // The launcher driver commits them before changing the active profile.
        E::ProfileSelected(_) => {}
        // The in-game menu opens these dialogs, and starts the layout edit
        // mode, itself (`app::input::pause_menu`).
        E::InGameKeyboardRequested | E::InGameSoundRequested | E::EditLayoutRequested => {}
        // Retail's three boxes apply with the accepted pack and publish
        // nothing. The custom end-game stages are read when a match ends, so
        // a match on screen keeps what it started with; the clip layer reads
        // Commander Clips every pass.
        E::Toggled(id, on) => {
            settings.tick_box(id, on);
            apply_box(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                settings,
                id,
                on,
            );
        }
        // Baked into a battle's colour tables when it loads, like the sprite
        // atlas that reads them.
        E::HouseColorStrengthChanged(strength) => settings.choose_house_color_strength(strength),
        E::WheelZoomStepChanged(step) => settings.choose_wheel_zoom_step(step),
        E::WheelZoomSmoothnessChanged(smoothness) => {
            settings.choose_wheel_zoom_smoothness(smoothness)
        }
        E::EvaNotificationCompensationChanged(level) => {
            settings.choose_eva_notification_compensation(level)
        }
        #[cfg(target_os = "android")]
        E::PlacementOffsetChanged(offset) => settings.choose_placement_offset(offset),
        E::ScorePreview(volume) => {
            apply_volume(audio, &mut sounds, settings, AudioVolume::Score, volume)
        }
        E::SoundPreview(volume) => {
            apply_volume(audio, &mut sounds, settings, AudioVolume::Sound, volume)
        }
        E::VoicePreview(volume) => {
            apply_volume(audio, &mut sounds, settings, AudioVolume::Voice, volume)
        }
    }
    play_ui_sounds(
        crate::app::shell_rules::active_rules(rules_source, shell_rules, match_state.sim_runtime.rules()),
        process_assets.audio_catalog(),
        &mut audio.sfx_player,
        sounds,
    );
}

/// A VERA box's change beyond the profile value it stores.
fn apply_box(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    maps: &mut Maps,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &mut ProcessAssets,
    strings: &mut Strings,
    settings: &RetailOptionsProfile,
    id: C,
    on: bool,
) {
    let zoom_option = id == C::MouseWheelZoom;
    #[cfg(target_os = "android")]
    let zoom_option = zoom_option || id == C::PinchZoom;
    match id {
        C::FullScreen => App::set_full_screen(platform, settings, on),
        C::OriginalShape => App::sync_zoom_pass(platform, renderer, settings),
        // The menu movie's session identity carries the choice, so its next
        // paint loads the selected game copy; the splash follows next launch.
        // The shell atlas carries the same profile value; it is rebuilt (or
        // built) now, before another shell screen can paint.
        C::YrOriginalStyle => {
            let _ =
                crate::app::shell_skirmish::ensure_skirmish_shell_chrome(renderer, shell_art, process_assets, settings);
        }
        _ if zoom_option && !on && !crate::app::input::camera::player_zooms(settings) => {
            crate::app::input::camera::reset_view_distance(
                platform,
                renderer,
                frontend.chrome.screen(),
                &mut match_state.input,
                match_state.match_presentation.sidebar_layout_spec(),
                settings,
            )
        }
        #[cfg(target_os = "android")]
        C::ShiftQueue if !on => {
            // The drawer can no longer show the repeat toggle.
            *match_state.input.build_repeat_mut() = Default::default();
        }
        C::LockCursor => platform.choose_cursor_lock(on),
        C::VeraIcon => show_vera_icon(platform, config, settings, on),
        // Privacy choices survive even if the game exits before the dialog closes.
        #[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
        C::DiscordPresence => persist_options_profile(config, settings),
        C::VSync => App::sync_present_mode(platform, &mut renderer.gpu, settings),
        // Live state only; no profile stores it, so each launch starts hidden.
        C::PerformanceStats => renderer.performance_overlay.set_visible(on),
        #[cfg(target_os = "horizon")]
        C::DiagnosticLogs => crate::util::logging::set_horizon_diagnostic_logs(on),
        // The box arms the hotkey but leaves the texts showing, so ticking it
        // never swaps the page under the pointer. The loaded table and the
        // language catalog both answer with keys once the hotkey asks; map
        // titles follow, as on a language change.
        C::ShowStringKeys => {
            crate::i18n::set_show_string_keys(on);
            crate::app::shell_driver::refresh_string_key_labels(
                frontend,
                maps,
                match_state,
                rules_source,
                shell_rules,
                strings,
            );
        }
        // A rule switch, as Terrain Deformation is: the next offline
        // scenario's rules read it, so a running match keeps what it started
        // with and every peer, save and replay plays the same rules.
        C::BuildingProductionQueue => process_assets.set_building_production_queue(on),
        // Allow Wasm client automation in offline skirmish; online rooms decide
        // this per room (`HostRules::automation_allowed`).
        // Saved at once: a permission taken back must not return after a crash.
        C::AutomationAllowed => {
            process_assets.set_automation_allowed(on);
            persist_options_profile(config, settings);
        }
        // Experimental rule switch. The next offline
        // scenario reads it, and only while its master switch is on.
        C::ExperimentalMaster | C::PerFactoryQueues => {
            process_assets.set_per_factory_queues(settings.effective_per_factory_queues());
        }
        _ => {}
    }
}

/// Shown at once, once the profile holds it. Unticked in an install without
/// the red star, the window keeps VERA's icon until the next launch, which
/// starts with the program's own.
fn show_vera_icon(
    platform: &PlatformState,
    config: &crate::app::config::Config,
    profile: &RetailOptionsProfile,
    vera_icon: bool,
) {
    // Android's launcher icon is a compiled resource carried by the two
    // activity aliases, and changing it closes the app, so the choice has to
    // be on disk first. Every other platform applies the icon to the live
    // window below and keeps its own write timing.
    #[cfg(target_os = "android")]
    {
        persist_options_profile(config, profile);
        crate::util::app_icon::apply(vera_icon);
    }
    #[cfg(not(target_os = "android"))]
    let _ = profile;
    if platform.window.is_visible() == Some(false) {
        return;
    }
    let ra2_dir = config
        .game_config()
        .map(|config| config.paths.ra2_dir.as_path());
    if let Some(icon) = crate::app::window_icon::WindowIcon::chosen(vera_icon, ra2_dir) {
        icon.show_on(&platform.window);
    }
}

/// Apply the packed parent subset in the literal native order.
///
/// gamemd-derived: `OptionsClass__ApplyFromLauncherDialog @ 0x0055FAA0`.
fn apply_launcher_parent(
    platform: &PlatformState,
    match_state: &mut MatchState,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    packed: LauncherOptionsPacked,
    opened: Option<LauncherOptionsPacked>,
) {
    if let Some(detail) = moved(opened.map(|o| o.detail_level), packed.detail_level) {
        let changed = settings.choose_detail_level(detail);
        let presentation = &mut match_state.match_presentation;
        presentation.in_game_options_mut().detail_level = detail.max(0) as u32;
        // Display4AE450 resamples synchronously, before the next Logic visit
        // can copy a Cell's light into a grapple anim. This local operation
        // never enters Simulation's replay/sync hash.
        if changed {
            if let Some(runtime) = match_state.sim_runtime.runtime()
                && let Some(terrain) = runtime.simulation.resolved_terrain()
            {
                let detail = presentation.in_game_options().detail_level;
                presentation
                    .effects_mut().lighting_mut()
                    .set_detail_level(terrain, &runtime.simulation, detail);
            }
            platform.window.request_redraw();
        }
    }
    let presentation = &mut match_state.match_presentation;
    if let Some(lines) = moved(
        opened.map(|o| o.unit_action_lines),
        packed.unit_action_lines,
    ) {
        settings.tick_box(C::TargetLines, lines);
        presentation.in_game_options_mut().unit_action_lines = lines;
        presentation
            .effects_mut().target_lines_mut()
            .set_unit_action_lines_enabled(lines);
    }
    if let Some(hidden) = moved(opened.map(|o| o.show_hidden), packed.show_hidden) {
        settings.tick_box(C::ShowHidden, hidden);
        presentation.in_game_options_mut().show_hidden = hidden;
    }
    if let Some(tooltips) = moved(opened.map(|o| o.tooltips), packed.tooltips) {
        settings.tick_box(C::Tooltips, tooltips);
        presentation.in_game_options_mut().tooltips = tooltips;
        presentation.tooltips_mut().set_enabled(tooltips);
    }
    if let Some(rate) = moved(opened.map(|o| o.scroll_rate), packed.scroll_rate) {
        settings.choose_scroll_rate(rate);
        presentation.in_game_options_mut().scroll_rate = rate.max(0) as u32;
    }
    if let Some(volume) = moved(opened.map(|o| o.score_volume), packed.score_volume) {
        set_volume(audio, settings, AudioVolume::Score, volume);
        if volume == 0.0 {
            let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            audio.queue_then_stop_score_zero(now_ms);
        }
    }
    if let Some(volume) = moved(opened.map(|o| o.sound_volume), packed.sound_volume) {
        set_volume(audio, settings, AudioVolume::Sound, volume);
    }
    if let Some(volume) = moved(opened.map(|o| o.voice_volume), packed.voice_volume) {
        set_volume(audio, settings, AudioVolume::Voice, volume);
    }
}

/// Accept edits on the current profile, then rebuild the Options page in place.
pub(crate) fn switch_play_profile(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &mut RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &mut ShellLayout,
    match_state: &mut MatchState,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    packed: LauncherOptionsPacked,
    id: &str,
) {
    // Comparing against the displayed positions keeps unedited preferences
    // such as medium detail or an intermediate volume at their saved values.
    let opened = crate::app::persistence::options::launcher::launcher_values_from_profile(settings);
    apply_launcher_parent(
        platform,
        match_state,
        audio,
        settings,
        packed,
        Some(opened.pack()),
    );
    if let Some(cfg) = config.game_config() {
        crate::app::persistence::play_profiles::sync_options_edits_into_active_profile_mut(
            cfg.paths.settings_dir(),
            config.active_mod_profile(),
            settings,
        );
    }
    // The player may have gone straight to Options without visiting Skirmish.
    if let Some(saved) = frontend
        .multiplayer_shell_runtime
        .effective_skirmish_session()
    {
        frontend.skirmish_shell_state.set_session(saved);
    }
    let result = crate::app::shell_play_profiles::switch_profile_by_id(
        platform,
        config,
        renderer,
        shell_art,
        shell_layout,
        &mut frontend.skirmish_shell_state,
        &mut frontend.multiplayer_shell_runtime,
        &mut match_state.match_presentation,
        &frontend.play_profiles,
        dialogs,
        process_assets,
        settings,
        id,
    );
    crate::app::shell_main_menu::open_launcher_options_dialog(
        platform,
        config,
        renderer,
        shell_art,
        &mut frontend.chrome,
        &mut frontend.main_menu,
        dialogs,
        process_assets,
        strings,
        audio,
        settings,
    );
    if let Err(message) = result {
        crate::app::shell_main_menu::open_shell_notice(
            &platform.window,
            renderer,
            shell_art,
            &mut frontend.main_menu,
            dialogs,
            process_assets,
            strings,
            settings,
            message,
        );
    }
    platform.window.request_redraw();
}

/// Consume one completed parent pass: Pack -> Apply -> physical dialog drop ->
/// result-specific continuation. See [`apply_launcher_parent`] for `opened`.
pub(crate) fn dispatch_launcher_parent_result(
    platform: &mut PlatformState,
    config: &crate::app::config::Config,
    renderer: &RendererState,
    shell_art: &mut ShellArt,
    frontend: &mut FrontendState,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    match_state: &mut MatchState,
    rules_source: crate::app::shell_rules::RulesSource,
    shell_rules: &crate::app::shell_rules::ShellRules,
    process_assets: &ProcessAssets,
    strings: &Strings,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    settings: &mut RetailOptionsProfile,
    dialog: OptionsDialogState,
    result: LauncherParentResult,
    opened: Option<LauncherOptionsPacked>,
) {
    apply_launcher_parent(
        platform,
        match_state,
        audio,
        settings,
        dialog.pack(),
        opened,
    );
    drop(dialog);
    match result {
        LauncherParentResult::Back | LauncherParentResult::Terminal => {
            persist_options_profile_mut(config, settings);
            crate::app::persistence::play_profiles::refresh_skirmish_profile_choices(
                config.game_config().map(|cfg| cfg.paths.settings_dir()),
                config.active_mod_profile(),
                &mut frontend.skirmish_shell_state,
                settings,
            );
            crate::app::shell_skirmish::refresh_skirmish_copilots(
                config,
                &mut frontend.skirmish_shell_state,
                settings,
            );
        }
        LauncherParentResult::Keyboard => {
            use crate::ui::shell::keyboard::KeyboardParent;
            crate::app::menus_driver::open_keyboard(
                platform,
                config,
                renderer,
                shell_art,
                frontend,
                dialogs,
                shell_layout,
                match_state,
                rules_source,
                shell_rules,
                process_assets,
                strings,
                audio,
                persistence,
                settings,
                KeyboardParent::Launcher,
            );
            // Native caller blocks in A3. Our asynchronous child resumes this
            // continuation when it closes (after its teardown slide).
            if frontend.main_menu.keyboard_dialog().is_none() {
                crate::app::shell_main_menu::open_launcher_options_dialog(
                    platform,
                    config,
                    renderer,
                    shell_art,
                    &mut frontend.chrome,
                    &mut frontend.main_menu,
                    dialogs,
                    process_assets,
                    strings,
                    audio,
                    settings,
                );
            }
        }
        // VERA's own. Written first: Play leaves the game from the
        // Mods page, whose Back builds the parent again.
        LauncherParentResult::Mods => {
            persist_options_profile_mut(config, settings);
            crate::app::shell_mods::open_mods_page(
                config.game_config(),
                &renderer.gpu,
                &mut frontend.chrome,
                &mut frontend.main_menu,
                &mut frontend.mods,
                dialogs,
                shell_layout,
            );
        }
        LauncherParentResult::Profiles => {
            persist_options_profile_mut(config, settings);
            crate::app::shell_play_profiles::open_play_profiles_page(
                config,
                &renderer.gpu,
                &mut frontend.chrome,
                &mut frontend.main_menu,
                &mut frontend.skirmish_shell_state,
                &frontend.multiplayer_shell_runtime,
                &mut frontend.play_profiles,
                dialogs,
                shell_layout,
                settings,
                crate::app::play_profiles::PlayProfilesReturn::Options,
            );
        }
    }
}
