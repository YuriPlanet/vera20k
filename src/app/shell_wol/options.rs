//! WOL Options `0x2BC` (proc `0x0078EBC0`) and its nested Sound Options
//! `0xD6` (proc `0x006B6300`), run from lobby `0x113`'s Options button
//! (`0x0078B829..0x0078BA39`). The lobby stays alive and hidden under them:
//! its service sinks keep writing to it, its timers are gated off.
//!
//! The classic modal loop dispatches without `IsDialogMessage`, so Enter,
//! Escape and Tab do nothing. The modern page applies options live and
//! Escape closes its open translation list.

use super::{WolEffects, WolPage, WolSlide, WolVisit, apply_wol_preferences};
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::online_owners::{WolArtOwner, WolPreferencesOwner};
use crate::app::frontend::shell_layout::{self, ShellLayout};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::persistence::{options_profile::RetailOptionsProfile, profile_file};
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::UiSound;
use crate::render::gpu::GpuContext;
use crate::ui::chat_translation::ChatTranslation;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::page::{self, PageCue, PageEvent};
use crate::ui::shell::sound::{self, SHELL_SOUND_PAGE, ShellSoundLayout};
use crate::ui::shell::static_reveal::PresentedKind1Static;
use crate::ui::wol_options::{
    self, DIALOG, TRANSLATE, TRANSLATE_OFF_KEY, WolOptionsAction, WolOptionsLayout, WolPreferences,
};
use crate::util::config::GameConfig;
use crate::util::ini_writer::set_ini_values;
use vera20k_gui::shell::combobox::ComboPopup;
use vera20k_gui::{Gui, NodeId};

/// The open `0x2BC`, and `0xD6` while it runs over the hidden `0x2BC`. Their
/// widgets hold what they show; these are what each builds from.
#[derive(Debug, Clone)]
pub(crate) struct WolOptionsPage {
    /// What `0x2BC` shows when built: the live values (init `0x497`), or
    /// what it showed when it hid for Sound Options.
    pub(crate) shown: (WolPreferences, ChatTranslation),
    /// `0xD6`'s slider positions and whether they take a press.
    pub(crate) sound: Option<([u8; 3], bool)>,
}

pub(crate) fn layout(wol: Option<&WolVisit>, gpu: &GpuContext) -> WolOptionsLayout {
    if modern(wol) {
        let (w, h) = shell_layout::shell_screen_size(gpu);
        let (w, h) = (w as i32, h as i32);
        let wide = super::wide_pages(wol)
            .then(|| crate::ui::shell::menu_page::wide_scale(w, h));
        match wide.flatten() {
            Some(scale) => WolOptionsLayout::modern_on(w, h, scale).widened(),
            None => WolOptionsLayout::modern(w, h),
        }
    } else {
        shell_layout::on(gpu, WolOptionsLayout::new)
    }
}

fn modern(wol: Option<&WolVisit>) -> bool {
    wol.is_some_and(|visit| visit.modern_ui())
}

pub(crate) fn menu_spec(
    wol: Option<&WolVisit>,
) -> &'static crate::ui::shell::menu_page::MenuPageSpec {
    if modern(wol) {
        &wol_options::MODERN_PAGE
    } else {
        &wol_options::PAGE
    }
}

pub(crate) fn sound_layout(gpu: &GpuContext) -> ShellSoundLayout {
    shell_layout::on(gpu, ShellSoundLayout::new)
}

fn page_mut(wol: Option<&mut WolVisit>) -> Option<&mut WolOptionsPage> {
    match &mut wol?.page {
        WolPage::Options(page) => Some(page),
        _ => None,
    }
}

/// `0x113` has slid out (`0x006071E0`) over the empty backdrop: the art,
/// then `UI__BeginDialog(0x2BC)` and its init `0x497`.
pub(crate) fn commit_open(
    mut wol: Option<&mut WolVisit>,
    wol_art: &mut WolArtOwner,
    wol_preferences: &WolPreferencesOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
    audio: &AppAudioRuntime,
) {
    let shown = (wol_preferences.get(), options_profile.chat_translation());
    let Some(visit) = wol.as_deref_mut() else {
        return;
    };
    if let Some(lobby) = visit.lobby_mut() {
        lobby.shown = false;
        lobby.ui.release_buttons();
    }
    visit.page = WolPage::Options(Box::new(WolOptionsPage { shown, sound: None }));
    super::leaf::open_art(
        wol_art,
        shell_layout,
        process_assets,
        renderer,
        crate::ui::wol_options::DIALOG,
    );
    dialogs.reset_to(DIALOG);
    sync_gui(
        wol.as_deref(),
        dialogs,
        strings,
        &renderer.gpu,
        options_profile,
        audio,
    );
}

/// `0x2BC`'s teardown has run (`CloseAndPop`). The caller re-shows the
/// lobby (it slides in on its first paint), frees the art and focuses the
/// chat edit (`0x0078BF1F`). OK commits the staged values and writes them
/// with ObserverMode (`0x0077DFD0`); both results then apply (`0x0077E110`).
/// Changed translation settings are saved too.
pub(crate) fn commit_close(
    mut wol: Option<&mut WolVisit>,
    wol_art: &mut WolArtOwner,
    wol_preferences: &mut WolPreferencesOwner,
    multiplayer_shell_runtime: &mut MultiplayerShellRuntime,
    dialogs: &mut DialogController,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
    staged: Option<(WolPreferences, ChatTranslation)>,
) {
    super::leaf::free_art(wol_art, crate::ui::wol_options::DIALOG);
    super::leaf::free_art(wol_art, SHELL_SOUND_PAGE.dialog);
    let Some(visit) = wol.as_deref_mut() else {
        return;
    };
    visit.page = WolPage::Lobby;
    if let Some(lobby) = visit.lobby_mut() {
        lobby.shown = true;
        lobby.ui.refocus_chat();
    }
    dialogs.reset_to(super::WOL_LOBBY_DIALOG);
    if let Some((staged, translate)) = staged {
        wol_preferences.set(staged);
        let translate_changed = settings.accept_wol_options(staged, translate);
        if let Some(config) = game_config {
            let dir = config.paths.settings_dir();
            if let Err(error) = settings.commit_wol_preferences(dir) {
                log::warn!("Could not save the WOL options: {error}");
            }
            if translate_changed && let Err(error) = settings.commit_chat_translation(dir) {
                log::warn!("Could not save the chat translation settings: {error}");
            }
        }
        multiplayer_shell_runtime.persist_observer_mode();
    }
    if !modern(wol.as_deref()) {
        apply_wol_preferences(wol, wol_preferences, audio);
    }
}

/// `0x2BC` has slid out for Sound Options: the art, then `0x6B6230` runs
/// `0xD6` because the handler cleared `g_GameActive` (`0x0078EEAD`).
pub(crate) fn commit_open_sound(
    mut wol: Option<&mut WolVisit>,
    wol_art: &mut WolArtOwner,
    dialogs: &mut DialogController,
    shell_layout: &ShellLayout,
    process_assets: &ProcessAssets,
    strings: &Strings,
    renderer: &RendererState,
    options_profile: &RetailOptionsProfile,
    audio: &AppAudioRuntime,
) {
    let positions = crate::app::input::sound::volume_positions(options_profile);
    let sliders_enabled = audio.launcher_audio_available();
    let Some(page) = page_mut(wol.as_deref_mut()) else {
        return;
    };
    // GameActive 0 skips the track list init (0x006B6485).
    page.sound = Some((positions, sliders_enabled));
    super::leaf::open_art(
        wol_art,
        shell_layout,
        process_assets,
        renderer,
        SHELL_SOUND_PAGE.dialog,
    );
    dialogs.reset_to(SHELL_SOUND_PAGE.dialog);
    sync_gui(
        wol.as_deref(),
        dialogs,
        strings,
        &renderer.gpu,
        options_profile,
        audio,
    );
}

/// `0xD6`'s teardown has run: `ShowWindow(0x2BC, 5)` (it slides in again)
/// and `0x0072B930` frees the Sound Options art.
pub(crate) fn commit_sound_back(
    mut wol: Option<&mut WolVisit>,
    wol_art: &mut WolArtOwner,
    dialogs: &mut DialogController,
    strings: &Strings,
    gpu: &GpuContext,
    options_profile: &RetailOptionsProfile,
    audio: &AppAudioRuntime,
) {
    super::leaf::free_art(wol_art, SHELL_SOUND_PAGE.dialog);
    if let Some(page) = page_mut(wol.as_deref_mut()) {
        page.sound = None;
    }
    dialogs.reset_to(DIALOG);
    sync_gui(wol.as_deref(), dialogs, strings, gpu, options_profile, audio);
}

/// A control's action; a close or Sound Options' slide is recorded in
/// `effects`.
fn dispatch(
    wol: Option<&mut WolVisit>,
    wol_preferences: &mut WolPreferencesOwner,
    dialogs: &DialogController,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
    action: WolOptionsAction,
    effects: &mut WolEffects,
) {
    match action {
        WolOptionsAction::Ok(staged, translate) => {
            effects.slide = Some(WolSlide::OptionsClose(Some((staged, translate))));
        }
        WolOptionsAction::Cancel | WolOptionsAction::Back => {
            effects.slide = Some(WolSlide::OptionsClose(None));
        }
        WolOptionsAction::SoundOptions => {
            // 0x2BC only hides under 0xD6: it shows the same states again.
            if let Some(shown) = shown(wol.as_deref(), dialogs)
                && let Some(page) = page_mut(wol)
            {
                page.shown = shown;
            }
            effects.slide = Some(WolSlide::OptionsOpenSound);
        }
        WolOptionsAction::MusicPreview(checked) => apply_lobby_music(audio, checked),
        WolOptionsAction::LobbyMusic(checked) => {
            let lobby_music = i32::from(checked);
            wol_preferences.set_lobby_music(lobby_music);
            settings.choose_lobby_music(lobby_music);
            apply_lobby_music(audio, checked);
            if let Some(config) = game_config
                && let Err(error) = settings.commit_wol_preferences(config.paths.settings_dir())
            {
                log::warn!("Could not save the WOL options: {error}");
            }
        }
        WolOptionsAction::Translation(translate) => {
            if settings.choose_chat_translation(translate)
                && let Some(config) = game_config
                && let Err(error) = settings.commit_chat_translation(config.paths.settings_dir())
            {
                log::warn!("Could not save the chat translation settings: {error}");
            }
        }
    }
}

fn apply_lobby_music(audio: &mut AppAudioRuntime, enabled: bool) {
    let now_ms = crate::app::match_runtime::frame_pacer::wall_clock_ms();
    audio.apply_wol_lobby_music_rule(enabled, now_ms);
}

/// The shown page's dialog root, and whether it is `0xD6`'s.
fn shown_root(wol: Option<&WolVisit>, dialogs: &DialogController) -> Option<(NodeId, bool)> {
    let WolPage::Options(page) = &wol?.page else {
        return None;
    };
    let dialog = match page.sound {
        Some(_) => SHELL_SOUND_PAGE.dialog,
        None => DIALOG,
    };
    let controller = dialogs;
    let root = controller.root_in(dialog)?;
    Some((root, page.sound.is_some())).filter(|_| controller.top_id() == Some(dialog))
}

/// `read` of the shown page's tree, when that is `0xD6` (`sound`) or `0x2BC`.
fn read<'a, T>(
    wol: Option<&WolVisit>,
    dialogs: &'a DialogController,
    sound: bool,
    read: impl FnOnce(&'a Gui, NodeId) -> T,
) -> Option<T> {
    let (root, on_sound) = shown_root(wol, dialogs)?;
    (on_sound == sound).then(|| read(dialogs.gui(), root))
}

/// What the shown `0x2BC`'s boxes and list hold.
pub(crate) fn shown(
    wol: Option<&WolVisit>,
    dialogs: &DialogController,
) -> Option<(WolPreferences, ChatTranslation)> {
    read(wol, dialogs, false, wol_options::shown)
}

/// The visible volume controls' positions.
pub(crate) fn sound_positions(
    wol: Option<&WolVisit>,
    dialogs: &DialogController,
) -> Option<[u8; 3]> {
    read(wol, dialogs, !modern(wol), sound::shell_sound_positions)
}

/// Builds the shown page's widgets (`0x2BC`'s or `0xD6`'s) under its dialog
/// once, and puts them on the current layout.
pub(crate) fn sync_gui(
    wol: Option<&WolVisit>,
    dialogs: &mut DialogController,
    strings: &Strings,
    gpu: &GpuContext,
    options_profile: &RetailOptionsProfile,
    audio: &AppAudioRuntime,
) {
    let options = layout(wol, gpu);
    let sound = sound_layout(gpu);
    let off = strings.table().map_or_else(
        || TRANSLATE_OFF_KEY.to_owned(),
        |csf| csf.text(TRANSLATE_OFF_KEY).into_owned(),
    );
    let Some((root, _)) = shown_root(wol, dialogs) else {
        return;
    };
    let audio = modern(wol).then(|| {
        (
            crate::app::input::sound::volume_positions(options_profile),
            audio.launcher_audio_available(),
        )
    });
    let Some(WolPage::Options(page)) = wol.map(|visit| &visit.page) else {
        return;
    };
    let controller = dialogs;
    match page.sound {
        Some((positions, enabled)) => {
            controller.set_scale(sound.page.scale);
            let gui = controller.gui_mut();
            page::ensure_built(gui, root, || sound::shell_sound_spec(positions, enabled));
            page::sync_rects(gui, root, |id| sound.rect(id));
        }
        None => {
            controller.set_scale(options.page.scale);
            let gui = controller.gui_mut();
            page::ensure_built(gui, root, || wol_options::spec(page.shown, &off, audio));
            page::sync_rects(gui, root, |id| options.rect(id));
        }
    }
}

/// Keep the shared profile's canonical formatting, but apply only the volume
/// keys this page owns. Lobby sliders must not commit the complete profile.
fn transform_lobby_volumes(input: &[u8], profile: &RetailOptionsProfile) -> Vec<u8> {
    let audio = profile.formatted_sections().audio;
    let volumes: Vec<_> = audio
        .iter()
        .filter(|(key, _)| matches!(*key, "SoundVolume" | "VoiceVolume" | "ScoreVolume"))
        .map(|(key, value)| (*key, value.as_str()))
        .collect();
    set_ini_values(input, "Audio", &volumes)
}

/// The widget events of the last input, in order: each control's cue, then
/// what it does. `0x6B6300` on `0xD6`: the sliders apply live and Back
/// re-applies all three (shared with B8). The rail press plays nothing
/// (`0x006B6382`/`0x006B63EA`/`0x006B6444`).
fn handle_events(
    mut wol: Option<&mut WolVisit>,
    wol_preferences: &mut WolPreferencesOwner,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
    effects: &mut WolEffects,
) {
    let raw = dialogs.drain_events();
    let Some((root, on_sound)) = shown_root(wol.as_deref(), dialogs) else {
        return;
    };
    let modern = modern(wol.as_deref());
    for event in page::page_events(dialogs.gui(), raw) {
        let gui = dialogs.gui();
        match event {
            PageEvent::Cue(cue) => {
                effects.sounds.push(UiSound::from(cue));
                if matches!(cue, PageCue::ComboOpen | PageCue::ComboClose) {
                    status_line.repaint();
                }
            }
            PageEvent::Activated(id) if on_sound && id == SHELL_SOUND_PAGE.back.id => {
                let positions = sound::shell_sound_positions(gui, root);
                crate::app::input::sound::apply_back_volumes(audio, settings, positions);
                effects.slide = Some(WolSlide::SoundBack);
            }
            _ if on_sound => {
                if let Some((id, volume)) = sound::shell_sound_volume(&event) {
                    crate::app::input::sound::apply_slider_volume(
                        audio,
                        &mut effects.sounds,
                        settings,
                        id,
                        volume,
                    );
                }
            }
            _ => {
                if matches!(
                    event,
                    PageEvent::Picked(TRANSLATE, _) | PageEvent::Scrolled(TRANSLATE)
                ) {
                    status_line.repaint();
                }
                if let Some(action) = wol_options::action(dialogs.gui(), root, &event, modern) {
                    dispatch(
                        wol.as_deref_mut(),
                        wol_preferences,
                        dialogs,
                        game_config,
                        settings,
                        audio,
                        action,
                        effects,
                    );
                } else if modern && let Some((id, volume)) = sound::shell_sound_volume(&event) {
                    crate::app::input::sound::apply_slider_volume(
                        audio,
                        &mut effects.sounds,
                        settings,
                        id,
                        volume,
                    );
                    if let Some(config) = game_config
                        && let Err(error) =
                            profile_file::update(config.paths.settings_dir(), |input| {
                                transform_lobby_volumes(input, settings)
                            })
                    {
                        log::warn!("Could not save the audio volumes: {error}");
                    }
                }
            }
        }
    }
}

pub(super) fn cursor_moved(
    wol: Option<&mut WolVisit>,
    wol_preferences: &mut WolPreferencesOwner,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    game_config: Option<&GameConfig>,
    strings: &Strings,
    gpu: &GpuContext,
    settings: &mut RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
    cursor_px: (i32, i32),
    effects: &mut WolEffects,
) {
    let (x, y) = cursor_px;
    sync_gui(wol.as_deref(), dialogs, strings, gpu, settings, audio);
    dialogs.on_pointer_move(x, y);
    handle_events(
        wol,
        wol_preferences,
        status_line,
        dialogs,
        game_config,
        settings,
        audio,
        effects,
    );
    status_line.repaint();
}

pub(super) fn mouse(
    wol: Option<&mut WolVisit>,
    wol_preferences: &mut WolPreferencesOwner,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    game_config: Option<&GameConfig>,
    strings: &Strings,
    gpu: &GpuContext,
    settings: &mut RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
    cursor_px: (i32, i32),
    effects: &mut WolEffects,
    pressed: bool,
) {
    let (x, y) = cursor_px;
    sync_gui(wol.as_deref(), dialogs, strings, gpu, settings, audio);
    if pressed {
        dialogs.on_pointer_down(x, y);
    } else {
        dialogs.on_pointer_up(x, y);
    }
    handle_events(
        wol,
        wol_preferences,
        status_line,
        dialogs,
        game_config,
        settings,
        audio,
        effects,
    );
}

/// Escape dismisses the translation list without changing its selection.
pub(super) fn key_press(
    wol: Option<&mut WolVisit>,
    wol_preferences: &mut WolPreferencesOwner,
    status_line: &mut PresentedKind1Static,
    dialogs: &mut DialogController,
    window: &crate::app::state::PlatformWindow,
    game_config: Option<&GameConfig>,
    settings: &mut RetailOptionsProfile,
    audio: &mut AppAudioRuntime,
    effects: &mut WolEffects,
    code: Option<winit::keyboard::KeyCode>,
) {
    if code == Some(winit::keyboard::KeyCode::Escape)
        && translate_popup(wol.as_deref(), dialogs).is_some()
    {
        let event = vera20k_gui::InputEvent::Key(vera20k_gui::Key::Escape);
        dialogs.on_input(event);
        handle_events(
            wol,
            wol_preferences,
            status_line,
            dialogs,
            game_config,
            settings,
            audio,
            effects,
        );
        status_line.repaint();
        window.request_redraw();
    }
}

/// The open translation list, where it hits.
pub(crate) fn translate_popup(
    wol: Option<&WolVisit>,
    dialogs: &DialogController,
) -> Option<ComboPopup> {
    read(wol, dialogs, false, |gui, root| {
        Some(
            gui.combo_drop_down(gui.find_id(root, TRANSLATE.into())?)?
                .popup,
        )
    })?
}

/// The status help under the pointer: the hovered `0x2BC` control's
/// `0x006040B0` row; `0xD6` has none.
pub(crate) fn status_key<'a>(
    wol: Option<&WolVisit>,
    dialogs: &'a DialogController,
) -> Option<&'a str> {
    read(wol, dialogs, false, |gui, _| page::hovered_key(gui))?
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn live_lobby_audio_write_preserves_every_non_volume_key() {
        use crate::app::persistence::options::audio::AudioVolume;
        let mut profile = RetailOptionsProfile::default();
        profile.store_volume(AudioVolume::Sound, 0.6);
        profile.store_volume(AudioVolume::Voice, 0.9);
        profile.store_volume(AudioVolume::Score, 0.2);
        let input = b"[Audio]\r\nSoundVolume=0.1\r\nVoiceVolume=0.1\r\nScoreVolume=0.1\r\n\
                      IsScoreRepeat=yes\r\nOpaque=\xE9\r\n[Video]\r\nScreenWidth=641\r\n[WOnline]\r\nLobMusic=0\r\n";
        let expected = b"[Audio]\r\nSoundVolume=0.600000\r\nVoiceVolume=0.900000\r\nScoreVolume=0.200000\r\n\
                         IsScoreRepeat=yes\r\nOpaque=\xE9\r\n[Video]\r\nScreenWidth=641\r\n[WOnline]\r\nLobMusic=0\r\n";
        assert_eq!(transform_lobby_volumes(input, &profile), expected);
    }
}
