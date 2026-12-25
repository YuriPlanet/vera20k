//! Active-YR launcher Options parent projection and transaction ordering.
//!
//! The retained `RetailOptionsProfile` stays authoritative. This module owns
//! the projection into the dialog, the live preview's effects and the
//! accepted parent transaction; UI drawing, concrete audio, persistence I/O
//! and child routing remain with their established owners.

use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::ui::main_menu_dialogs::options::{
    LauncherCheckboxId as C, LauncherOptionsLabels, LauncherOptionsValues,
    LauncherTrackbarId as S, OptionsDialogState, ROWS, Setting, admitted_initial_position,
    admitted_volume_position,
};

/// Project the retained signed profile into the fresh native-shaped controls.
///
/// gamemd-derived: launcher primary-proc setup at
/// `0x0055FDB0..0x0056047A`. Trackbar set-position rejects an out-of-range
/// request and leaves the fresh position at zero; it does not clamp. VERA's
/// Full Screen and FPS boxes start unticked; the opener sets them from the
/// window and the readout.
pub fn launcher_values_from_profile(
    profile: &RetailOptionsProfile,
) -> LauncherOptionsValues {
    let mut values = LauncherOptionsValues {
        sidebar: profile.sidebar(),
        sidebar_columns: profile.sidebar_columns(),
        health_bars: profile.health_bars(),
        ares: profile.ares(),
        kratos: profile.kratos(),
        npatch: profile.npatch(),
        phobos: profile.phobos(),
        graphics_api: profile.graphics_api(),
        color_vision: profile.color_vision(),
        font: profile.font(),
        left_support_power_layout: profile.left_support_power_layout(),
        left_support_power_scale: profile.left_support_power_scale(),
        chat_box_top_left: profile.chat_box_top_left(),
        // Without an HD art pack the list shows Off whatever was saved.
        hd_look: crate::ui::main_menu_dialogs::options::HdLook::from_on(
            profile.hd_art_on() && crate::render::hd_art::pack_available(),
        ),
        hd_look_available: crate::render::hd_art::pack_available(),
        ..Default::default()
    };
    for row in ROWS {
        if let Setting::Checkbox(id) = row.setting {
            values[id] = profile.box_ticked(id);
        }
    }
    // Off at the left end, then 2 at the first notch.
    values[S::Detail] = u8::from(profile.detail_level() != 0);
    values[S::Scroll] = admitted_initial_position(6_i64 - i64::from(profile.scroll_rate()), 6);
    // The slider's position is the stored level less the retail strength,
    // so gamemd's own bands sit at the left end.
    values[S::HouseColorStrength] = profile
        .house_color_strength()
        .saturating_sub(crate::rules::house_colors::STRENGTH_RETAIL);
    values[S::WheelZoomStep] = profile
        .wheel_zoom_step()
        .saturating_sub(crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_STEP_MIN);
    values[S::WheelZoomSmoothness] = profile
        .wheel_zoom_smoothness()
        .saturating_sub(crate::ui::main_menu_dialogs::options::WHEEL_ZOOM_SMOOTHNESS_MIN);
    values[S::EvaNotificationCompensation] = profile.eva_notification_compensation();
    values[S::Score] = admitted_volume_position(profile.score_volume());
    values[S::Sound] = admitted_volume_position(profile.sound_volume());
    values[S::Voice] = admitted_volume_position(profile.voice_volume());
    #[cfg(target_os = "android")]
    for (axis, value) in S::OFFSET_AXES.into_iter().zip(profile.placement_offset()) {
        values[axis] =
            (value + crate::ui::main_menu_dialogs::options::PLACEMENT_OFFSET_LIMIT) as u8;
    }
    values[S::GameSpeed] = 0;
    values
}

/// Build one fresh primary snapshot from already-owned platform and text facts.
/// Child return and initial open both use this same constructor path.
/// The Full Screen box shows `full_screen`, the window's own state: the
/// player can also change it with the window's title-bar button. The FPS
/// Counter box shows `performance_stats`, the readout's live state.
pub fn launcher_dialog_from_profile(
    profile: &RetailOptionsProfile,
    labels: LauncherOptionsLabels,
    full_screen: bool,
    performance_stats: bool,
    launcher_audio_available: bool,
    displays: Vec<crate::ui::main_menu_dialogs::options::DisplayChoice>,
) -> OptionsDialogState {
    let mut values = launcher_values_from_profile(profile);
    values[C::FullScreen] = full_screen;
    values[C::PerformanceStats] = performance_stats;
    OptionsDialogState::new(
        labels,
        values,
        profile.zoom(),
        launcher_audio_available,
        displays,
        profile.display().clone(),
    )
}

/// The value to write: `now`, unless the in-game page opened with it (`opened`).
pub fn moved<T: PartialEq>(opened: Option<T>, now: T) -> Option<T> {
    (opened.as_ref() != Some(&now)).then_some(now)
}

/// Resolve the Options dialog captions from the active string table and language.
pub fn launcher_options_labels(
    shell_route: crate::app::shell_route::ShellRoute,
    strings: &crate::app::strings::Strings,
) -> LauncherOptionsLabels {
    let mut labels = LauncherOptionsLabels::resolve(&|key| {
        // Built-in fallback labels stand in while no string table is loaded.
        strings.table().is_some().then(|| strings.text(key))
    });
    // Opening Options over a non-main-menu page labels the return button Back.
    if shell_route != crate::app::shell_route::ShellRoute::MainMenu {
        labels.set("GUI:MainMenu", strings.label("GUI:Back", "Back"));
    }
    labels
}

/// Fill `dialog`'s Output Device list with the playback devices the system has
/// now, `saved` being the pick it shows.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub fn read_audio_outputs(dialog: &mut OptionsDialogState, saved: String) {
    use crate::ui::main_menu_dialogs::options::AudioOutputChoice;
    let (outputs, default) = crate::audio::output_health::list_outputs();
    let choice = |output: crate::audio::output_health::OutputDevice| AudioOutputChoice {
        id: output.id,
        name: output.name,
        short: output.short,
    };
    dialog.set_audio_outputs(
        outputs.into_iter().map(choice).collect(),
        default.map(choice),
        saved,
    );
}

/// Build an Options dialog snapshot from live platform, display, audio and profile state.
pub fn launcher_options_from_state(
    platform: &crate::app::state::PlatformState,
    performance_overlay: &crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    shell_route: crate::app::shell_route::ShellRoute,
    strings: &crate::app::strings::Strings,
    launcher_audio_available: bool,
    options_profile: &RetailOptionsProfile,
    copilots_dirs: &[std::path::PathBuf],
) -> OptionsDialogState {
    let labels = launcher_options_labels(shell_route, strings);
    // Read currently attached displays so newly connected/removed screens appear accurately.
    let displays = crate::app::display_target::current_displays(&platform.window)
        .iter()
        .map(|display| display.choice().clone())
        .collect();
    let mut dialog = launcher_dialog_from_profile(
        options_profile,
        labels,
        platform.window.fullscreen().is_some(),
        performance_overlay.is_visible(),
        launcher_audio_available,
        displays,
    );
    dialog.set_languages(crate::i18n::choices(), crate::i18n::selected_language());
    let copilots = crate::bot_files::list_wasm_files_in_dirs(copilots_dirs);
    dialog.set_copilots(copilots, options_profile.copilot().to_owned());
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    read_audio_outputs(&mut dialog, options_profile.audio_output().to_owned());
    let launch = platform.launch_window.size();
    dialog.set_launch_window_size((launch.width, launch.height));
    dialog
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    /// The Health Bars list starts on the retained profile's mode, so the page
    /// never shows a different strip policy from the one the battle draws.
    #[test]
    fn health_bar_mode_reaches_the_dialog_from_the_profile() {
        use crate::ui::main_menu_dialogs::options::HealthBarMode;
        for mode in [
            HealthBarMode::Vanilla,
            HealthBarMode::Always,
            HealthBarMode::AlwaysExceptFull,
        ] {
            let mut profile = RetailOptionsProfile::default();
            profile.choose_health_bars(mode);
            assert_eq!(launcher_values_from_profile(&profile).health_bars, mode);
        }
    }

    /// The Build Perimeter box starts on the retained profile's tick, so the
    /// page shows the same perimeter behavior the battle uses.
    #[test]
    fn build_perimeter_tick_reaches_the_dialog_from_the_profile() {
        for on in [false, true] {
            let mut profile = RetailOptionsProfile::default();
            profile.tick_box(C::BuildPerimeter, on);
            assert_eq!(launcher_values_from_profile(&profile)[C::BuildPerimeter], on);
        }
    }

    /// The chat box tick and its top-left list start on the retained
    /// profile's values.
    #[test]
    fn chat_box_settings_reach_the_dialog_from_the_profile() {
        use crate::ui::main_menu_dialogs::options::ChatBoxTopLeft;
        for (on, choice) in [
            (false, ChatBoxTopLeft::SystemOnly),
            (true, ChatBoxTopLeft::Classic),
            (true, ChatBoxTopLeft::Hidden),
        ] {
            let mut profile = RetailOptionsProfile::default();
            profile.tick_box(C::ChatBox, on);
            profile.choose_chat_box_top_left(choice);
            let values = launcher_values_from_profile(&profile);
            assert_eq!(values[C::ChatBox], on);
            assert_eq!(values.chat_box_top_left, choice);
        }
    }

    /// The Placement Preview box starts on the retained profile's tick, so the
    /// page matches the preview behavior the battle uses.
    #[test]
    fn placement_preview_tick_reaches_the_dialog_from_the_profile() {
        for on in [false, true] {
            let mut profile = RetailOptionsProfile::default();
            profile.tick_box(C::PlacementPreview, on);
            assert_eq!(
                launcher_values_from_profile(&profile)[C::PlacementPreview],
                on
            );
        }
    }

    /// The Extensions page starts on the retained profile's Phobos value, so
    /// opening Options never shows Auto for a game whose next start reads On
    /// or Off.
    #[test]
    fn phobos_setting_reaches_the_dialog_from_the_profile() {
        use crate::util::extension_setting::ExtensionSetting;

        let mut profile = RetailOptionsProfile::default();
        for setting in [ExtensionSetting::On, ExtensionSetting::Off] {
            profile.choose_phobos(setting);
            assert_eq!(
                launcher_values_from_profile(&profile).phobos,
                setting,
                "Phobos={}",
                setting.ini_value()
            );
        }
    }

    /// Game Controls' Medium Detail shows as High on the page's two-step
    /// slider, so closing the page must not write a slider nobody moved, even
    /// when another control changed. The main menu's accept still writes all.
    #[test]
    fn the_in_game_page_writes_only_what_the_player_moved() {
        let mut profile = RetailOptionsProfile::default();
        profile.choose_detail_level(1);
        let opened = launcher_dialog_from_profile(
            &profile,
            LauncherOptionsLabels::resolve(&|_| None),
            false,
            false,
            true,
            Vec::new(),
        )
        .pack();
        assert_eq!(opened.detail_level, 2);
        assert_eq!(moved(Some(opened.detail_level), opened.detail_level), None);
        assert_eq!(
            moved(Some(opened.tooltips), !opened.tooltips),
            Some(!opened.tooltips)
        );
        assert_eq!(moved(None, opened.detail_level), Some(2));
    }

    #[test]
    fn campaign_difficulty_never_enters_the_options_dialog_or_its_save_data() {
        let mut profile = RetailOptionsProfile::default();
        let initial = launcher_values_from_profile(&profile);
        for difficulty in 0..=4 {
            profile.choose_difficulty(difficulty);
            let projected = launcher_values_from_profile(&profile);
            assert_eq!(projected, initial);
            assert_eq!(projected.pack(), initial.pack());
            assert_eq!(profile.difficulty(), difficulty);
        }
    }

    #[test]
    fn profile_projection_uses_reject_to_zero_edges() {
        let default = launcher_values_from_profile(&RetailOptionsProfile::default());
        assert_eq!(default, LauncherOptionsValues::default());

        for (input, expected) in [(-1, 0), (0, 6), (6, 0), (7, 0)] {
            let mut profile = RetailOptionsProfile::default();
            profile.choose_scroll_rate(input);
            assert_eq!(
                launcher_values_from_profile(&profile)[S::Scroll],
                expected,
                "ScrollRate={input}"
            );
        }
        for input in [i32::MIN, -2, -1, 1, 2, i32::MAX] {
            let mut profile = RetailOptionsProfile::default();
            profile.choose_detail_level(input);
            assert_eq!(launcher_values_from_profile(&profile)[S::Detail], 1);
        }
        let mut profile = RetailOptionsProfile::default();
        profile.choose_detail_level(0);
        assert_eq!(launcher_values_from_profile(&profile)[S::Detail], 0);

        for (input, expected) in [
            (-2.0, 0),
            (-0.05, 0),
            (0.0, 0),
            (0.04, 0),
            // Stored f32 0.95 promotes slightly below 0.95, so the native
            // x87 truncation of `v * 10 + 0.5` yields 9, not 10.
            (0.95, 9),
            (1.0, 10),
            (f32::NAN, 0),
            (f32::INFINITY, 0),
        ] {
            let profile = RetailOptionsProfile::with_raw_volumes(input);
            let values = launcher_values_from_profile(&profile);
            assert_eq!(values[S::Score], expected, "volume={input:?}");
            assert_eq!(values[S::Sound], expected, "volume={input:?}");
            assert_eq!(values[S::Voice], expected, "volume={input:?}");
        }

        let mut profile = RetailOptionsProfile::default();
        for (id, on) in [
            (C::Tooltips, false),
            (C::TargetLines, false),
            (C::ShowHidden, true),
            (C::YrOriginalStyle, true),
            (C::SkipIntro, true),
            (C::MouseWheelZoom, true),
            (C::ScrollWheelQueue, true),
            (C::ShiftQueue, true),
        ] {
            profile.tick_box(id, on);
        }
        let booleans = launcher_values_from_profile(&profile);
        assert!(!booleans[C::Tooltips]);
        assert!(!booleans[C::TargetLines]);
        assert!(booleans[C::ShowHidden]);
        assert!(booleans[C::YrOriginalStyle]);
        assert!(booleans[C::SkipIntro]);
        assert!(booleans[C::MouseWheelZoom]);
        assert!(booleans[C::ScrollWheelQueue]);
        assert!(booleans[C::ShiftQueue]);
    }
}
