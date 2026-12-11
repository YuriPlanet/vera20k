//! VERA's Skirmish Setups page: the player saves the page under a name, with
//! its map and game mode, and loads or deletes a saved setup later. gamemd's
//! `0x102` has no counterpart. The page is the saved-file browser's Save
//! dialog (driver `0x00558DD0`: list, name field, message boxes) with Load and
//! Delete under its Save; `MultiplayerShellRuntime` owns the setups.

use super::shell_saved_seeds::saved_browser_rows;
use super::*;
use crate::app::frontend::shell_art::ShellArt;
use crate::app::frontend::shell_layout::setups_layout;
use crate::app::frontend::state::FrontendState;
use crate::app::maps::Maps;
use crate::app::match_runtime::state::MatchState;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::map::rmg::{SeedDescription, saved_seeds};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::saved_file_input::{self, BrowserInputResult};
use crate::ui::skirmish_shell::SkirmishShellState;
use crate::ui::skirmish_shell::{
    SavedSeedBrowserRow, SavedSeedBrowserState, SavedSeedOutcome, SavedSeedPromptPurpose,
};

type SetupOutcome = SavedSeedOutcome<String>;
type SetupPurpose = SavedSeedPromptPurpose<String>;

fn description(text: &str) -> SeedDescription {
    SeedDescription::from_units(text.encode_utf16())
}

impl App {
    /// The Setups button: open the page on the saved setups, newest first,
    /// with a new row whose name is the selected map's.
    pub(super) fn open_skirmish_setups(
        renderer: &RendererState,
        frontend: &mut FrontendState,
        dialogs: &mut DialogController,
        maps: &Maps,
        strings: &Strings,
    ) {
        let rows = frontend
            .multiplayer_shell_runtime
            .named_setups()
            .map(|(name, saved)| SavedSeedBrowserRow {
                file_name: Some(name.to_owned()),
                description: description(name),
                last_write_time: saved,
                visible: true,
                loadable: true,
                migratable: false,
            })
            .collect();
        let entries = maps.catalog().shell_maps();
        let map = entries.get(frontend.skirmish_shell_state.selected_map_idx());
        let map_name = map.map(|map| map.display_name.trim()).unwrap_or_default();
        let empty = strings.label("TXT_EMPTY_SLOT", "[EMPTY SLOT]");
        let visible_rows = saved_browser_rows(&setups_layout(
            renderer,
            frontend.chrome.screen(),
            frontend.chrome.shell_route(),
            &frontend.skirmish_shell_state,
        ));
        let mut browser = SavedSeedBrowserState::open_rows(
            SavedSeedMode::Save,
            rows,
            description(map_name),
            description(&empty),
            saved_seeds::new_slot_file_time(crate::util::time::SystemTime::now()),
            visible_rows,
        );
        // VERA: Back takes Escape (the base browser ignores IDCANCEL); a
        // message box over the page takes it first.
        use crate::ui::skirmish_shell::saved_seed_browser::{BACK, BROWSER_DIALOG};
        let cancel = vera20k_gui::Value::Bool(true);
        browser
            .ui
            .set_prop(BROWSER_DIALOG, BACK, vera20k_gui::Prop::Cancel, cancel);
        Self::blur_player_name(dialogs);
        frontend.skirmish_shell_state.set_setups_browser(Some(browser));
    }

    fn close_skirmish_setups(skirmish_shell: &mut SkirmishShellState) {
        skirmish_shell.set_setups_browser(None);
    }

    /// Android: BACK on a setup prompt dismisses the box and stays on the page.
    /// The box's own button keeps its flow (the Saved notice leaves there); a
    /// confirmation answers No, so BACK never saves or deletes by itself.
    #[cfg(target_os = "android")]
    pub(super) fn dismiss_skirmish_setups_prompt(state: &mut AppState) {
        if let Some(browser) = state.frontend.skirmish_shell_state.setups_browser_mut() {
            let _ = browser.take_prompt();
        }
        state.platform.window.request_redraw();
    }

    fn show_setups_prompt(
        skirmish_shell: &mut SkirmishShellState,
        strings: &Strings,
        purpose: SetupPurpose,
        body: String,
        confirm: bool,
    ) {
        let prompt = Self::saved_browser_prompt(strings, purpose, body, confirm);
        if let Some(browser) = skirmish_shell.setups_browser_mut() {
            browser.show_prompt(prompt);
        }
    }

    fn save_skirmish_setup(
        frontend: &mut FrontendState,
        maps: &Maps,
        strings: &Strings,
        name: &str,
    ) {
        frontend.multiplayer_shell_runtime.save_named_setup(
            name,
            saved_seeds::new_slot_file_time(crate::util::time::SystemTime::now()),
            &frontend.skirmish_shell_state,
            maps.catalog().shell_maps(),
        );
        let body = crate::i18n::tr_fill("VERA:SetupSaved", &[("name", &name)]);
        Self::show_setups_prompt(
            &mut frontend.skirmish_shell_state,
            strings,
            SetupPurpose::Saved,
            body,
            false,
        );
    }

    fn load_skirmish_setup(
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &Maps,
        strings: &Strings,
        name: &str,
    ) {
        let loaded = frontend.multiplayer_shell_runtime.load_named_setup(
            name,
            &mut frontend.skirmish_shell_state,
            maps.catalog(),
            maps.modes(),
        );
        match loaded.and_then(|index| maps.catalog().shell_maps().get(index)) {
            Some(map) => {
                let file_name = map.file_name.clone();
                Self::note_selected_shell_map(shell_art, frontend, &file_name);
                Self::close_skirmish_setups(&mut frontend.skirmish_shell_state);
            }
            None => {
                let body = crate::i18n::tr_fill("VERA:SetupMapMissing", &[("name", &name)]);
                Self::show_setups_prompt(
                    &mut frontend.skirmish_shell_state,
                    strings,
                    SetupPurpose::Error,
                    body,
                    false,
                );
            }
        }
    }

    fn apply_skirmish_setups_outcome(
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &Maps,
        strings: &Strings,
        outcome: SetupOutcome,
    ) {
        match outcome {
            SavedSeedOutcome::BeginConvert(_) => {}
            SetupOutcome::Close => Self::close_skirmish_setups(&mut frontend.skirmish_shell_state),
            SetupOutcome::Save { description, .. } => {
                let name = String::from_utf16_lossy(description.units());
                if name.trim().is_empty() {
                    let body =
                        strings.label("TXT_MUSTENTER_DESCRIPTION", "You must enter a description!");
                    Self::show_setups_prompt(
                        &mut frontend.skirmish_shell_state,
                        strings,
                        SetupPurpose::EmptyDescription,
                        body,
                        false,
                    );
                } else if (frontend.multiplayer_shell_runtime).has_named_setup(&name) {
                    let body = crate::i18n::tr_fill("VERA:SetupOverwrite", &[("name", &name)]);
                    let purpose = SetupPurpose::Overwrite {
                        file_name: name,
                        description,
                    };
                    Self::show_setups_prompt(
                        &mut frontend.skirmish_shell_state,
                        strings,
                        purpose,
                        body,
                        true,
                    );
                } else {
                    Self::save_skirmish_setup(frontend, maps, strings, &name);
                }
            }
            SetupOutcome::Load(name) => {
                Self::load_skirmish_setup(shell_art, frontend, maps, strings, &name)
            }
            SetupOutcome::Delete(name) => {
                let body = crate::i18n::tr_fill("VERA:SetupDelete", &[("name", &name)]);
                let purpose = SetupPurpose::Delete { file_name: name };
                Self::show_setups_prompt(
                    &mut frontend.skirmish_shell_state,
                    strings,
                    purpose,
                    body,
                    true,
                );
            }
        }
    }

    fn resolve_skirmish_setups_prompt(
        renderer: &RendererState,
        frontend: &mut FrontendState,
        maps: &Maps,
        strings: &Strings,
        affirmative: bool,
    ) {
        let Some(browser) = frontend.skirmish_shell_state.setups_browser_mut() else {
            return;
        };
        let Some(prompt) = browser.take_prompt() else {
            return;
        };
        match prompt.purpose {
            SetupPurpose::EmptyDescription => browser.focus_edit(),
            SetupPurpose::Saved => Self::close_skirmish_setups(&mut frontend.skirmish_shell_state),
            SetupPurpose::Overwrite { file_name, .. } if affirmative => {
                Self::save_skirmish_setup(frontend, maps, strings, &file_name);
            }
            SetupPurpose::Delete { file_name } if affirmative => {
                let rows = saved_browser_rows(&setups_layout(
            renderer,
            frontend.chrome.screen(),
            frontend.chrome.shell_route(),
            &frontend.skirmish_shell_state,
        ));
                (frontend.multiplayer_shell_runtime).delete_named_setup(&file_name);
                if let Some(browser) = frontend.skirmish_shell_state.setups_browser_mut() {
                    browser.remove_entry(&file_name, rows);
                }
            }
            _ => {}
        }
    }

    fn apply_skirmish_setups_input(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &Maps,
        strings: &Strings,
        sounds: &mut UiSounds,
        results: Vec<BrowserInputResult<String>>,
    ) {
        for result in results {
            match result {
                BrowserInputResult::Outcome(outcome) => {
                    Self::apply_skirmish_setups_outcome(shell_art, frontend, maps, strings, outcome)
                }
                BrowserInputResult::PromptAnswer(answer) => {
                    Self::resolve_skirmish_setups_prompt(renderer, frontend, maps, strings, answer)
                }
                BrowserInputResult::Cue(cue) => sounds.push(UiSound::from(cue)),
            }
        }
        window.request_redraw();
    }

    pub(super) fn handle_skirmish_setups_key(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &Maps,
        match_state: &MatchState,
        strings: &Strings,
        sounds: &mut UiSounds,
        code: Option<KeyCode>,
        text: Option<&str>,
    ) {
        let Some(browser) = frontend.skirmish_shell_state.setups_browser_mut() else {
            return;
        };
        // Esc leaves the page through Back when no message box is up.
        let results = saved_file_input::key(browser, code, text);
        Self::apply_skirmish_setups_input(
            window, renderer, shell_art, frontend, maps, strings, sounds, results,
        );
        Self::update_skirmish_setups_scroll(
            window,
            renderer,
            shell_art,
            frontend,
            maps,
            match_state,
            strings,
            sounds,
            false,
        );
    }

    /// Each frame, and on a pointer move: the scroll repeat, a held thumb
    /// and the edit's scroll.
    pub(super) fn update_skirmish_setups_scroll(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &Maps,
        match_state: &MatchState,
        strings: &Strings,
        sounds: &mut UiSounds,
        pointer_moved: bool,
    ) {
        if pointer_moved {
            Self::skirmish_setups_pointer(
                window,
                renderer,
                shell_art,
                frontend,
                maps,
                match_state,
                strings,
                sounds,
                None,
            );
        }
        let layout = setups_layout(
            renderer,
            frontend.chrome.screen(),
            frontend.chrome.shell_route(),
            &frontend.skirmish_shell_state,
        );
        let extent = (
            renderer.render_width(frontend.chrome.screen()),
            renderer.render_height(frontend.chrome.screen()),
        );
        let font = &renderer.bit_font;
        if let Some(browser) = frontend.skirmish_shell_state.setups_browser_mut() {
            saved_file_input::update(browser, &layout, extent, |text| font.text_width(text));
        }
    }

    pub(super) fn skirmish_setups_pointer(
        window: &crate::app::state::PlatformWindow,
        renderer: &RendererState,
        shell_art: &mut ShellArt,
        frontend: &mut FrontendState,
        maps: &Maps,
        match_state: &MatchState,
        strings: &Strings,
        sounds: &mut UiSounds,
        down: Option<bool>,
    ) {
        let layout = setups_layout(
            renderer,
            frontend.chrome.screen(),
            frontend.chrome.shell_route(),
            &frontend.skirmish_shell_state,
        );
        let extent = (
            renderer.render_width(frontend.chrome.screen()),
            renderer.render_height(frontend.chrome.screen()),
        );
        let pointer = match_state.input.cursor_px();
        let Some(browser) = frontend.skirmish_shell_state.setups_browser_mut() else {
            return;
        };
        let results = saved_file_input::pointer(browser, &layout, extent, pointer, down);
        Self::apply_skirmish_setups_input(
            window, renderer, shell_art, frontend, maps, strings, sounds, results,
        );
    }
}
