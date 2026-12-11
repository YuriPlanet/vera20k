//! Saved-seed browser input and persistence transactions.

use winit::keyboard::KeyCode;

use super::shell_random_map::{
    RANDOM_MAP_DESCRIPTION_FALLBACK, RANDOM_MAP_DESCRIPTION_KEY, random_map_dialog,
};
use crate::app::frontend::frontend_owners::SkirmishAuxOwner;
use crate::app::frontend::shell_chrome::ShellChromeOwner;
use crate::app::frontend::shell_layout::{self, saved_browser_prompt, saved_browser_rows};
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::input::state::MatchInputState;
use crate::app::maps::Maps;
use crate::app::match_runtime::session::MatchSession;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::strings::Strings;
use crate::app::ui_sound::{UiSound, UiSounds};
use crate::map::rmg::saved_seeds::{SavedSeedFile, SeedWrite};
use crate::map::rmg::{SeedDescription, saved_seeds};
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::saved_file_input::{self, BrowserInputResult};
use crate::ui::skirmish_shell::{
    SavedSeedBrowserState, SavedSeedLayout, SavedSeedMode, SavedSeedOutcome, SavedSeedPromptPurpose,
    SkirmishShellState,
};
use crate::util::config::GameConfig;

fn saved_seed_browser(
    skirmish_shell: &mut SkirmishShellState,
) -> Option<&mut SavedSeedBrowserState> {
    skirmish_shell.saved_seed_browser_mut()
}

/// The open browser's layout.
fn saved_seed_layout(
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &SkirmishShellState,
) -> Option<SavedSeedLayout> {
    let browser = skirmish_shell.saved_seed_browser()?;
    Some(shell_layout::saved_seed_layout(
        renderer,
        chrome.screen(),
        chrome.shell_route(),
        skirmish_shell,
        browser.mode,
    ))
}

pub(crate) fn open_saved_seed_browser(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    dialogs: &mut DialogController,
    strings: &Strings,
    mode: SavedSeedMode,
) {
    let entries = super::shell_random_map::random_map_dir(game_config)
        .map(|dir| saved_seeds::list_saved_seeds(&dir))
        .unwrap_or_default();
    let modal = skirmish_shell.random_map_setup_modal();
    let current = modal
        .map(|modal| modal.options.description.clone())
        .unwrap_or_default();
    let empty = strings.label("TXT_EMPTY_SLOT", "[EMPTY SLOT]");
    let rows = saved_browser_rows(&shell_layout::saved_seed_layout(
        renderer,
        chrome.screen(),
        chrome.shell_route(),
        skirmish_shell,
        mode,
    ));
    let time = saved_seeds::new_slot_file_time(crate::util::time::SystemTime::now());
    let browser = SavedSeedBrowserState::open(mode, entries, current, empty.into(), time, rows);
    skirmish_shell.set_saved_seed_browser(Some(browser));
    super::shell_skirmish::blur_player_name(dialogs);
}

fn close_saved_seed_browser(
    game_config: Option<&GameConfig>,
    skirmish_shell: &mut SkirmishShellState,
) {
    skirmish_shell.set_saved_seed_browser(None);
    // Re-entry sees physical disk state, including failed deletes.
    let available = super::shell_random_map::random_map_dir(game_config)
        .is_some_and(|dir| saved_seeds::saved_seeds_available(&dir));
    if let Some(modal) = random_map_dialog(skirmish_shell) {
        modal.saved_seed_buttons_enabled = available;
        // The random-map page is uncovered, not shown again: its statics repaint.
        modal.statics.uncovered();
    }
}

fn show_saved_seed_prompt(
    skirmish_shell: &mut SkirmishShellState,
    strings: &Strings,
    purpose: SavedSeedPromptPurpose,
    body: String,
    confirm: bool,
) {
    let prompt = saved_browser_prompt(strings, purpose, body, confirm);
    if let Some(browser) = saved_seed_browser(skirmish_shell) {
        browser.show_prompt(prompt);
    }
}

fn finish_saved_seed_write(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    strings: &Strings,
    file_name: SavedSeedFile,
    description: SeedDescription,
    action: SeedWrite,
) {
    let Some(dir) = super::shell_random_map::random_map_dir(game_config) else {
        show_saved_seed_error(skirmish_shell, strings, "VERA:RandomMapSaveFailed");
        return;
    };
    let Some(modal) = random_map_dialog(skirmish_shell) else {
        return;
    };
    // Update the working description before file I/O.
    modal.options.description = description;
    if let Err(error) =
        saved_seeds::write_browser_seed(&dir, &file_name, &modal.options, modal.ares, action)
    {
        log::warn!("saved seed: could not save {file_name}: {error}");
        show_saved_seed_error(skirmish_shell, strings, "VERA:RandomMapSaveFailed");
        return;
    }
    super::shell_skirmish::refresh_saved_random_maps(game_config, renderer, chrome, skirmish_shell);
    let body = strings.label("GUI:MapSaved", "Map Saved");
    show_saved_seed_prompt(
        skirmish_shell,
        strings,
        SavedSeedPromptPurpose::Saved,
        body,
        false,
    );
}

fn resolve_saved_seed_prompt(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    strings: &Strings,
    affirmative: bool,
) {
    let Some(prompt) = saved_seed_browser(skirmish_shell).and_then(|browser| browser.take_prompt())
    else {
        return;
    };
    match prompt.purpose {
        // Restore the edit focus after the empty-description warning.
        SavedSeedPromptPurpose::EmptyDescription => {
            if let Some(browser) = saved_seed_browser(skirmish_shell) {
                browser.focus_edit();
            }
        }
        SavedSeedPromptPurpose::Saved => {
            close_saved_seed_browser(game_config, skirmish_shell);
        }
        SavedSeedPromptPurpose::Overwrite {
            file_name,
            description,
        } if affirmative => {
            finish_saved_seed_write(
                game_config,
                renderer,
                chrome,
                skirmish_shell,
                strings,
                file_name,
                description,
                SeedWrite::Overwrite,
            );
        }
        SavedSeedPromptPurpose::Delete { file_name } if affirmative => {
            if let Some(dir) = super::shell_random_map::random_map_dir(game_config)
                && let Err(error) = file_name.delete(&dir)
            {
                log::warn!("saved seed: could not delete {file_name}: {error}");
            }
            // Drop the row after the delete attempt; the chooser reflects the files on disk.
            super::shell_skirmish::refresh_saved_random_maps(
                game_config,
                renderer,
                chrome,
                skirmish_shell,
            );
            let layout = shell_layout::saved_seed_layout(
                renderer,
                chrome.screen(),
                chrome.shell_route(),
                skirmish_shell,
                SavedSeedMode::Delete,
            );
            let rows = saved_browser_rows(&layout);
            let empty = saved_seed_browser(skirmish_shell).is_some_and(|browser| {
                browser.remove_entry(&file_name, rows);
                browser.entries.is_empty()
            });
            if empty {
                close_saved_seed_browser(game_config, skirmish_shell);
            }
        }
        _ => {} // Message-box dismissal focuses the parent dialog, not its old edit.
    }
}

fn show_saved_seed_error(skirmish_shell: &mut SkirmishShellState, strings: &Strings, key: &str) {
    show_saved_seed_prompt(
        skirmish_shell,
        strings,
        SavedSeedPromptPurpose::Error,
        crate::i18n::tr(key),
        false,
    );
}

/// Load one saved seed. The chooser's Use Map generates it and then accepts
/// it in the chosen mode; Load in the generator leaves its controls open.
pub(crate) fn load_random_map_seed(
    game_config: Option<&GameConfig>,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    random: &crate::app::process_random::ProcessRandom,
    file: &SavedSeedFile,
    use_map: bool,
) {
    let dir = super::shell_random_map::random_map_dir(game_config);
    let default = strings.label(RANDOM_MAP_DESCRIPTION_KEY, RANDOM_MAP_DESCRIPTION_FALLBACK);
    let Some(modal) = skirmish_shell.random_map_setup_modal_mut() else {
        return;
    };
    let loaded = dir
        .ok_or_else(|| std::io::Error::other("no maps directory"))
        .and_then(|dir| {
            // The chooser plays the saved map independently of the editor:
            // a zero-valued Advanced slider is omitted from the seed file.
            let defaults = crate::map::rmg::RmgOptions::default();
            let current = if use_map { &defaults } else { &modal.options };
            saved_seeds::read_browser_seed(&dir, file, current, &default, modal.ares)
        });
    let mut options = match loaded {
        Ok(options) => options,
        Err(error) => {
            log::warn!("saved seed: could not read {file}: {error}");
            if use_map {
                modal.extras_note = Some((
                    "VERA:RandomMapOpenFailed",
                    "Could not open this saved map. Go back and pick another.",
                ));
            } else {
                show_saved_seed_error(skirmish_shell, strings, "VERA:RandomMapOpenFailed");
            }
            return;
        }
    };
    if use_map {
        if options.num_players > modal.players_range.max
            && chrome.shell_route() == crate::app::shell_route::ShellRoute::NetworkSetup
        {
            modal.extras_note = Some((
                "VERA:RandomMapRoomLimit",
                "This map has too many players for a network room.",
            ));
            return;
        }
    } else {
        // Loading into the editor keeps square dimensions and resets the working label.
        options.height = options.width;
        options.description = default.into();
    }
    modal.extras_note = None;
    modal.adopt_saved_seed(options);
    let options = modal.options.clone();
    modal.begin_generate();
    if !use_map {
        close_saved_seed_browser(game_config, skirmish_shell);
    }
    if !super::shell_random_map::start_random_map_generation(
        chrome,
        skirmish_shell,
        skirmish_aux,
        runtime,
        maps,
        session,
        sim_runtime,
        process_assets,
        random,
        &options,
        use_map,
    ) && let Some(modal) = skirmish_shell.random_map_setup_modal_mut()
    {
        modal.fail_generate();
    }
}

fn apply_saved_seed_outcome(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    random: &mut crate::app::process_random::ProcessRandom,
    outcome: SavedSeedOutcome,
) {
    match outcome {
        SavedSeedOutcome::Close => close_saved_seed_browser(game_config, skirmish_shell),
        SavedSeedOutcome::BeginConvert(_) => {}
        SavedSeedOutcome::Load(file_name) => load_random_map_seed(
            game_config,
            chrome,
            skirmish_shell,
            skirmish_aux,
            runtime,
            maps,
            session,
            sim_runtime,
            process_assets,
            strings,
            random,
            &file_name,
            false,
        ),
        SavedSeedOutcome::Save {
            file_name,
            description,
        } => {
            if description.is_empty() {
                let body =
                    strings.label("TXT_MUSTENTER_DESCRIPTION", "You must enter a description!");
                let purpose = SavedSeedPromptPurpose::EmptyDescription;
                show_saved_seed_prompt(skirmish_shell, strings, purpose, body, false);
                return;
            }
            if let Some(file_name) = file_name {
                let body = strings.label("TXT_CONFIRM_SAVE", "Overwrite existing save game?");
                let purpose = SavedSeedPromptPurpose::Overwrite {
                    file_name,
                    description,
                };
                show_saved_seed_prompt(skirmish_shell, strings, purpose, body, true);
                return;
            }
            let Some(dir) = super::shell_random_map::random_map_dir(game_config) else {
                show_saved_seed_error(skirmish_shell, strings, "VERA:RandomMapSaveFailed");
                return;
            };
            let assets = process_assets.manager();
            match saved_seeds::allocate_seed_file_name(&dir, random.crt_mut(), |name| {
                assets.is_some_and(|assets| assets.contains(name))
            }) {
                Ok(file_name) => finish_saved_seed_write(
                    game_config,
                    renderer,
                    chrome,
                    skirmish_shell,
                    strings,
                    file_name,
                    description,
                    SeedWrite::New,
                ),
                Err(error) => {
                    log::warn!("saved seed: could not create a new slot: {error}");
                    show_saved_seed_error(skirmish_shell, strings, "VERA:RandomMapSaveFailed");
                }
            }
        }
        SavedSeedOutcome::Delete(file_name) => {
            let prefix = strings.label("TXT_DELETE_FILE_QUERY", "Delete this file?");
            let browser = skirmish_shell.saved_seed_browser();
            let row = browser.and_then(|browser| browser.selected_entry());
            let description = row.map(|row| row.description.display_text());
            let body = format!("{prefix}\n\n{}", description.unwrap_or_default());
            let purpose = SavedSeedPromptPurpose::Delete { file_name };
            show_saved_seed_prompt(skirmish_shell, strings, purpose, body, true);
        }
    }
}

fn apply_saved_seed_input(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    random: &mut crate::app::process_random::ProcessRandom,
    sounds: &mut UiSounds,
    results: Vec<BrowserInputResult<SavedSeedFile>>,
) {
    for result in results {
        match result {
            BrowserInputResult::Outcome(outcome) => apply_saved_seed_outcome(
                game_config,
                renderer,
                chrome,
                skirmish_shell,
                skirmish_aux,
                runtime,
                maps,
                session,
                sim_runtime,
                process_assets,
                strings,
                random,
                outcome,
            ),
            BrowserInputResult::PromptAnswer(answer) => resolve_saved_seed_prompt(
                game_config,
                renderer,
                chrome,
                skirmish_shell,
                strings,
                answer,
            ),
            BrowserInputResult::Cue(cue) => sounds.push(UiSound::from(cue)),
        }
    }
}

pub(crate) fn handle_saved_seed_browser_key(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    random: &mut crate::app::process_random::ProcessRandom,
    sounds: &mut UiSounds,
    code: Option<KeyCode>,
    text: Option<&str>,
) {
    if let Some(browser) = saved_seed_browser(skirmish_shell) {
        let results = saved_file_input::key(browser, code, text);
        apply_saved_seed_input(
            game_config,
            renderer,
            chrome,
            skirmish_shell,
            skirmish_aux,
            runtime,
            maps,
            session,
            sim_runtime,
            process_assets,
            strings,
            random,
            sounds,
            results,
        );
    }
}

/// One pointer message on the browser (`down`: `None` moves); false
/// when none is open.
pub(crate) fn saved_seed_browser_pointer(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    input: &MatchInputState,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    random: &mut crate::app::process_random::ProcessRandom,
    sounds: &mut UiSounds,
    down: Option<bool>,
) -> bool {
    let Some(layout) = saved_seed_layout(renderer, chrome, skirmish_shell) else {
        return false;
    };
    let extent = (
        renderer.render_width(chrome.screen()),
        renderer.render_height(chrome.screen()),
    );
    let pointer = input.cursor_px();
    if let Some(browser) = saved_seed_browser(skirmish_shell) {
        let results = saved_file_input::pointer(browser, &layout, extent, pointer, down);
        apply_saved_seed_input(
            game_config,
            renderer,
            chrome,
            skirmish_shell,
            skirmish_aux,
            runtime,
            maps,
            session,
            sim_runtime,
            process_assets,
            strings,
            random,
            sounds,
            results,
        );
    }
    true
}

/// Each frame, and on a pointer move: the scroll repeat, a held thumb
/// and the edit's scroll.
pub(crate) fn update_saved_seed_browser_scroll(
    game_config: Option<&GameConfig>,
    renderer: &RendererState,
    chrome: &ShellChromeOwner,
    skirmish_shell: &mut SkirmishShellState,
    skirmish_aux: &mut SkirmishAuxOwner,
    runtime: &mut MultiplayerShellRuntime,
    maps: &Maps,
    input: &MatchInputState,
    session: &MatchSession,
    sim_runtime: &mut SimHost,
    process_assets: &mut ProcessAssets,
    strings: &Strings,
    random: &mut crate::app::process_random::ProcessRandom,
    sounds: &mut UiSounds,
    pointer_moved: bool,
) {
    if pointer_moved {
        saved_seed_browser_pointer(
            game_config,
            renderer,
            chrome,
            skirmish_shell,
            skirmish_aux,
            runtime,
            maps,
            input,
            session,
            sim_runtime,
            process_assets,
            strings,
            random,
            sounds,
            None,
        );
    }
    let Some(layout) = saved_seed_layout(renderer, chrome, skirmish_shell) else {
        return;
    };
    let extent = (
        renderer.render_width(chrome.screen()),
        renderer.render_height(chrome.screen()),
    );
    let font = &renderer.bit_font;
    if let Some(browser) = skirmish_shell.saved_seed_browser_mut() {
        saved_file_input::update(browser, &layout, extent, |text| font.text_width(text));
    }
}
