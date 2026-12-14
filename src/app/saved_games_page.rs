//! Single Player's Load Saved Game `0xB7` and the saved-game loading box
//! `0xF0`: the page's browser while its route shows
//! (`App::open_load_saved_game_page`) and the box's widgets
//! (`skirmish_shell_render::render_saved_game_loading`). The saved-game loop
//! `0x00558DD0` (`app::shell_saved_games`) drives the browser on the menu
//! through these operations, as it drives the in-game dialog's.

use std::path::PathBuf;

use winit::keyboard::KeyCode;

use crate::ui::shell::controller::DialogController;
use crate::ui::shell::modal::{BoxParts, ShellBox};
use crate::ui::shell::saved_file_input::{self, BrowserInputResult};
use crate::ui::skirmish_shell::{SavedSeedBrowserState, SavedSeedLayout, SavedSeedPrompt};

/// Load Saved Game `0xB7`'s browser and the loading box `0xF0`.
#[derive(Default)]
pub struct SavedGamesPage {
    /// The browser while Load Saved Game's route shows.
    browser: Option<SavedSeedBrowserState<PathBuf>>,
    /// The loading box `0xF0`'s widgets: it takes no input, so no other
    /// controller holds it.
    loading_box: DialogController,
    /// Changes whenever the browser or its rows are replaced, so a still
    /// picture can tell a new list from the one on screen.
    rows_revision: u64,
}

impl SavedGamesPage {
    /// The browser while the page shows.
    pub fn browser(&self) -> Option<&SavedSeedBrowserState<PathBuf>> {
        self.browser.as_ref()
    }

    /// The rows revision, raised by [`Self::show_rows`], [`Self::close`] and
    /// [`Self::remove_save`].
    pub fn rows_revision(&self) -> u64 {
        self.rows_revision
    }

    /// The page shows `browser`'s rows: as it opens, and when the saved-game
    /// loop replaces them (a conversion's slots, and the list it returns to).
    pub fn show_rows(&mut self, browser: SavedSeedBrowserState<PathBuf>) {
        self.browser = Some(browser);
        self.rows_revision = self.rows_revision.wrapping_add(1);
    }

    /// The browser goes: Back's teardown, or a load that succeeded.
    pub fn close(&mut self) {
        self.browser = None;
        self.rows_revision = self.rows_revision.wrapping_add(1);
    }

    /// One pointer message at `pointer` on `layout` in `extent` (`down`:
    /// `None` moves), and what the browser's widgets ask of the saved-game
    /// loop, in order; nothing while the page is closed.
    pub fn pointer(
        &mut self,
        layout: &SavedSeedLayout,
        extent: (u32, u32),
        pointer: (i32, i32),
        down: Option<bool>,
    ) -> Vec<BrowserInputResult<PathBuf>> {
        self.browser.as_mut().map_or_else(Vec::new, |browser| {
            saved_file_input::pointer(browser, layout, extent, pointer, down)
        })
    }

    /// A key, with the text it types, and what the browser asks of the
    /// saved-game loop, in order; nothing while the page is closed.
    pub fn key(
        &mut self,
        code: Option<KeyCode>,
        text: Option<&str>,
    ) -> Vec<BrowserInputResult<PathBuf>> {
        self.browser.as_mut().map_or_else(Vec::new, |browser| {
            saved_file_input::key(browser, code, text)
        })
    }

    /// The wheel on the browser's list; whether it scrolled.
    pub fn wheel(&mut self, lines: f32) -> bool {
        self.browser
            .as_mut()
            .is_some_and(|browser| saved_file_input::wheel(browser, lines))
    }

    /// Each frame the page shows: the scrollbar arrow's repeat
    /// (`0x0061C690`), and the name edit keeps its caret in view (`measure`:
    /// text widths in the font's authored units).
    pub fn scroll(
        &mut self,
        layout: &SavedSeedLayout,
        extent: (u32, u32),
        measure: impl Fn(&str) -> u32,
    ) {
        if let Some(browser) = self.browser.as_mut() {
            saved_file_input::update(browser, layout, extent, measure);
        }
    }

    /// A message box over the browser, which takes its input until answered.
    pub fn show_prompt(&mut self, prompt: SavedSeedPrompt<PathBuf>) {
        if let Some(browser) = self.browser.as_mut() {
            browser.show_prompt(prompt);
        }
    }

    /// The answered box goes, and the browser takes the input again.
    pub fn take_prompt(&mut self) -> Option<SavedSeedPrompt<PathBuf>> {
        self.browser.as_mut()?.take_prompt()
    }

    /// The name edit takes the focus back after a warning (`0x00559269`).
    pub fn focus_name(&mut self) {
        if let Some(browser) = self.browser.as_mut() {
            browser.focus_edit();
        }
    }

    /// Delete took `file_name`'s row out of a list showing `visible_rows`.
    pub fn remove_save(&mut self, file_name: &PathBuf, visible_rows: usize) {
        if let Some(browser) = self.browser.as_mut() {
            browser.remove_entry(file_name, visible_rows);
            self.rows_revision = self.rows_revision.wrapping_add(1);
        }
    }

    /// The loading box shows `shell_box` on `parts`: its widgets are built
    /// the first time it shows and synced to the box on every paint. Its
    /// paint draws them from the controller this returns; the box takes no
    /// input, so that paint is the only code that changes them, and this
    /// operation, which it calls, the only one that hands them out.
    pub fn lay_out_loading_box(
        &mut self,
        shell_box: &ShellBox,
        parts: &BoxParts,
    ) -> &DialogController {
        let ui = &mut self.loading_box;
        if ui.root_in(shell_box.dialog).is_none() {
            ui.push(shell_box.dialog);
        }
        crate::ui::shell::menu_page::sync_box(ui, shell_box, parts);
        &self.loading_box
    }
}
