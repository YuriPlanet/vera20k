//! In-game Sound Options dialog state, live volume/music control, and input (`Layer::Menus`).

use super::dialog_page::InGameDialog;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::input::menus_state::MatchMenusState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::persistence::options::audio::{AudioVolume, apply_volume, set_volume};
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSounds, play_ui_sounds};
use crate::audio::theme::ThemeRuntime;
use crate::rules::ruleset::RuleSet;
use crate::ui::game_screen::GameScreen;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::page::PageEvent;
use crate::ui::shell::sound::{
    self, SoundButton, SoundControl, SoundLayout, SoundSlider, SoundState, SoundTrackRow,
};
use crate::util::time::Instant;

fn channel(id: SoundSlider) -> AudioVolume {
    match id {
        SoundSlider::Music => AudioVolume::Score,
        SoundSlider::Sound => AudioVolume::Sound,
        SoundSlider::Voice => AudioVolume::Voice,
    }
}

/// Sound Options dialog descriptor: title and Back as the lower right button.
pub const DIALOG: InGameDialog = InGameDialog {
    id: sound::DIALOG,
    title: Some(("VERA:Themes", "Themes")),
    lower: (0x686, ("GUI:Back", "Back")),
    label: "Active Sound B8",
    controller: super::dialog_page::InGameDialogController::Sound,
    own_checkbox_sound: false,
    // Update status help for the control under the pointer even during trackbar drags.
    help_under_held: true,
    help_fallback: |key| {
        let mut helps = SoundControl::ALL.into_iter().map(SoundControl::help);
        helps
            .find(|(of, _)| *of == key)
            .map_or("", |(_, fallback)| fallback)
    },
};

/// Build and install the Sound dialog state into `menus` after entering
/// `InGameMenuState::Sound`.
pub fn install_dialog(
    menus: &mut MatchMenusState,
    audio: &AppAudioRuntime,
    strings: &Strings,
    settings: &RetailOptionsProfile,
) {
    let positions = volume_positions(settings);
    let rows = audio
        .theme
        .selectable_tracks()
        .enumerate()
        .map(|(row, (index, entry))| {
            let text = if entry.name_key.is_empty() {
                // Custom tracks use their filename stem directly.
                entry.key.clone()
            } else {
                strings.text(&entry.name_key)
            };
            // Retail localized track name buffer holds up to 63 UTF-16 code units.
            let name = String::from_utf16_lossy(&text.encode_utf16().take(63).collect::<Vec<_>>());
            SoundTrackRow {
                theme_index: index,
                text: format!(
                    "{:02} - {} [{}:{:02}]",
                    row + 1,
                    name,
                    entry.duration_seconds / 60,
                    entry.duration_seconds % 60
                ),
            }
        })
        .collect();
    menus.set_sound_dialog(Some(SoundState::new(
        positions,
        rows,
        audio.theme.current_song(),
    )));
}

/// Re-apply the three volume sliders on Back (stopping music cleanly when score
/// volume is zero); does not write settings to disk.
pub fn apply_back_volumes(
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    positions: [u8; 3],
) {
    for id in SoundSlider::ALL {
        set_volume(
            audio,
            settings,
            channel(id),
            (f64::from(positions[id as usize]) * 0.1) as f32,
        );
        if id == SoundSlider::Music && positions[0] == 0 {
            let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
            audio.queue_then_stop_score_zero(now);
        }
    }
}

/// Initial slider positions rounded from the three audio volumes.
pub fn volume_positions(options_profile: &RetailOptionsProfile) -> [u8; 3] {
    let p = options_profile;
    [p.score_volume(), p.sound_volume(), p.voice_volume()]
        .map(crate::ui::main_menu_dialogs::options::admitted_volume_position)
}

/// Apply a live slider movement and push its feedback beep into `sounds`.
pub fn apply_slider_volume(
    audio: &mut AppAudioRuntime,
    sounds: &mut UiSounds,
    settings: &mut RetailOptionsProfile,
    id: SoundSlider,
    volume: f32,
) {
    apply_volume(audio, sounds, settings, channel(id), volume);
}

fn activate(
    menus: &mut MatchMenusState,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    id: SoundButton,
) -> bool {
    let now = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    match id {
        SoundButton::Back => {
            if let Some(dialog) = menus.take_sound_dialog() {
                apply_back_volumes(audio, settings, dialog.positions());
                return true;
            }
            false
        }
        SoundButton::Play => {
            if let Some(index) = menus.sound_dialog().and_then(SoundState::selected_theme) {
                settings.choose_in_game_music(true);
                audio.play_sound_selection(index, now);
            }
            false
        }
        SoundButton::Stop => {
            audio.stop_sound_selection(now);
            settings.choose_in_game_music(false);
            false
        }
    }
}

/// Poll the captured list scroll-repeat gesture and return its next wake deadline.
pub fn poll_scroll_repeat(
    window: &crate::app::state::PlatformWindow,
    menus: &mut MatchMenusState,
) -> Option<Instant> {
    if menus.in_game_menu() != InGameMenuState::Sound {
        return None;
    }
    let dialog = menus.sound_dialog_mut()?;
    dialog.ui.poll_then(|| window.request_redraw())
}

fn toggle_score_option(
    theme: &mut ThemeRuntime,
    settings: &mut RetailOptionsProfile,
    shuffle: bool,
) {
    let (repeat, shuffle) = settings.toggle_score_option(shuffle);
    theme.set_score_options(repeat, shuffle);
}

fn nodes() -> vera20k_gui::NodeSpec {
    vera20k_gui::NodeSpec::new(vera20k_gui::NodeKind::Dialog)
}

fn score_boxes(options_profile: &RetailOptionsProfile) -> [(SoundControl, bool); 2] {
    [
        (SoundControl::Shuffle, options_profile.is_score_shuffle()),
        (SoundControl::Repeat, options_profile.is_score_repeat()),
    ]
}

fn put_boxes(
    gui: &mut vera20k_gui::Gui,
    root: vera20k_gui::NodeId,
    boxes: [(SoundControl, bool); 2],
) {
    for (control, on) in boxes {
        let value = vera20k_gui::Value::Bool(on);
        crate::ui::shell::page::set(gui, root, control.id(), vera20k_gui::Prop::Checked, value);
    }
}

/// Synchronize the Sound dialog's nodes before painting.
pub fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    settings: &RetailOptionsProfile,
) -> Option<SoundLayout> {
    let layout = super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        SoundLayout::new,
    )?;
    let boxes = score_boxes(settings);
    let sync = move |gui: &mut vera20k_gui::Gui, root| put_boxes(gui, root, boxes);
    DIALOG.sync(presentation, menus, nodes, |id| layout.rect(id), sync);
    Some(layout)
}

/// Route one pointer message (`down`: `None` for move) on the Sound dialog.
/// Returns `true` when Back was pressed and the in-game menu should return.
pub fn pointer(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    sim_runtime: &SimHost,
    input: &MatchInputState,
    presentation: &mut MatchPresentationState,
    menus: &mut MatchMenusState,
    rules: Option<&RuleSet>,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    settings: &mut RetailOptionsProfile,
    down: Option<bool>,
) -> bool {
    let Some(layout) = super::dialog_page::layout(
        platform,
        renderer,
        screen,
        sim_runtime,
        presentation,
        menus,
        rules,
        settings,
        SoundLayout::new,
    ) else {
        return false;
    };
    let boxes = score_boxes(settings);
    let sync = move |gui: &mut vera20k_gui::Gui, root| put_boxes(gui, root, boxes);
    let mut sounds = UiSounds::default();
    let events = DIALOG.route(
        platform,
        renderer,
        screen,
        input,
        presentation,
        menus,
        &mut sounds,
        settings,
        down,
        nodes,
        |id| layout.rect(id),
        sync,
    );
    play_ui_sounds(rules, process_assets.audio_catalog(), &mut audio.sfx_player, sounds);
    platform.window.request_redraw();
    let mut return_to_menu = false;
    for event in events {
        if let Some((id, volume)) = sound::shell_sound_volume(&event) {
            let mut sounds = UiSounds::default();
            apply_volume(audio, &mut sounds, settings, channel(id), volume);
            play_ui_sounds(rules, process_assets.audio_catalog(), &mut audio.sfx_player, sounds);
            continue;
        }
        let (PageEvent::Activated(id) | PageEvent::Toggled(id, _)) = event else {
            continue;
        };
        match SoundControl::from_id(id) {
            Some(SoundControl::Button(button)) => {
                if activate(menus, audio, settings, button) {
                    return_to_menu = true;
                }
            }
            Some(SoundControl::Shuffle) => toggle_score_option(&mut audio.theme, settings, true),
            Some(SoundControl::Repeat) => toggle_score_option(&mut audio.theme, settings, false),
            _ => {}
        }
    }
    return_to_menu
}

#[cfg(all(test, tests_app_menus))]
mod tests {
    use super::*;
    use crate::audio::theme::THEME_HOLD;
    use crate::rules::{ini_parser::IniFile, theme_ini::catalog_from_ini};

    #[test]
    fn themes_play_uses_the_filtered_track_and_stop_holds_music() {
        let ini = IniFile::from_str(
            "[Themes]\n1=Intro\n2=Song\n3=Missing\n[Intro]\nNormal=no\n[Song]\nName=Song",
        );
        let mut entries = catalog_from_ini(&ini);
        entries[0].available = true;
        entries[1].available = true;
        entries[1].duration_seconds = 245;
        let mut audio = AppAudioRuntime::new_for_test();
        audio.theme = ThemeRuntime::with_entries(entries);
        let mut menus = MatchMenusState::default();
        let mut settings = RetailOptionsProfile::default();
        settings.choose_in_game_music(false);
        install_dialog(&mut menus, &audio, &Strings::new(None), &settings);
        let dialog = menus.sound_dialog().unwrap();
        assert_eq!(dialog.rows.len(), 1);
        assert_eq!(dialog.rows[0].text, "01 - Song [4:05]");
        assert_eq!(dialog.selected_theme(), Some(1));

        assert!(!activate(
            &mut menus,
            &mut audio,
            &mut settings,
            SoundButton::Play
        ));
        assert!(settings.in_game_music());
        assert_eq!(audio.theme.current_song(), 1);
        assert!(!activate(
            &mut menus,
            &mut audio,
            &mut settings,
            SoundButton::Stop
        ));
        assert!(!settings.in_game_music());
        assert_eq!(audio.theme.current_song(), THEME_HOLD);

        if !settings.is_score_shuffle() {
            toggle_score_option(&mut audio.theme, &mut settings, true);
        }
        toggle_score_option(&mut audio.theme, &mut settings, false);
        assert!(settings.is_score_repeat() && !settings.is_score_shuffle());
        toggle_score_option(&mut audio.theme, &mut settings, true);
        assert!(settings.is_score_shuffle() && !settings.is_score_repeat());

        assert!(activate(
            &mut menus,
            &mut audio,
            &mut settings,
            SoundButton::Back
        ));
        assert!(menus.sound_dialog().is_none());
    }
}
