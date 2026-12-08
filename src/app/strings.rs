//! The game's string table in the language in use, with one owner: every
//! label a page, the match or a capture draws reads through [`Strings`].
//! Startup loads the table with the archives (`app::initialize`), a world
//! install replaces it with the one its load read
//! (`loading::transitions::install_world_presentation`), and a new
//! language, the String Keys box or hotkey, or a reload of the language
//! files puts the language over it again
//! (`shell_main_menu::refresh_string_key_labels`).

use std::path::Path;

use crate::assets::csf_file::CsfFile;
use crate::i18n::LanguageFileWatch;

/// The loaded string table and the watch over the language files that
/// String Keys reloads.
pub(crate) struct Strings {
    /// The game's string table: localized display names for units,
    /// buildings and interface text, with the language in use put over it
    /// ([`crate::i18n::apply`]). `None` until one has loaded.
    csf: Option<CsfFile>,
    /// The language files the String Keys reload last saw
    /// ([`Self::poll_language_files`]).
    language_files: LanguageFileWatch,
}

impl Strings {
    /// The table startup loaded, if it did.
    pub(crate) fn new(csf: Option<CsfFile>) -> Self {
        Self {
            csf,
            language_files: LanguageFileWatch::default(),
        }
    }

    /// A label in the language in use ([`crate::i18n::label`]): VERA's own
    /// (`VERA:`) come from its language files, the game's from the loaded
    /// table, and `fallback` stands in while none is loaded.
    pub(crate) fn label(&self, key: &str, fallback: &str) -> String {
        crate::i18n::label(self.csf.as_ref(), key, fallback)
    }

    /// [`Self::label`] with the key itself standing in while no table is
    /// loaded (a missing label resolves to the CSF's `MISSING:'key'` text).
    pub(crate) fn text(&self, key: &str) -> String {
        self.label(key, key)
    }

    /// A hotkey command's name: [`Self::label`] with the catalog's `%d` and
    /// `%2d` parameter fills applied.
    pub(crate) fn command_label(&self, key: &str, parameter: Option<u8>) -> String {
        let text = self.label(key, key);
        match parameter {
            Some(value) => text
                .replace("%2d", &format!("{value:2}"))
                .replace("%d", &value.to_string()),
            None => text,
        }
    }

    /// The loaded table, for readers that resolve through it themselves
    /// (map titles and briefings, House and type names, EVA texts).
    pub(crate) fn table(&self) -> Option<&CsfFile> {
        self.csf.as_ref()
    }

    /// Replace the table with the one a world's load read, as the world
    /// installs.
    pub(crate) fn install_world(&mut self, csf: Option<CsfFile>) {
        self.csf = csf;
    }

    /// Put the language in use over the loaded table again, after a new
    /// language, the String Keys box or its hotkey changed what labels
    /// answer. The table, for what resolves from it next; `None` while none
    /// is loaded.
    pub(crate) fn apply_language(&mut self) -> Option<&CsfFile> {
        let csf = self.csf.as_mut()?;
        crate::i18n::apply(csf);
        Some(csf)
    }

    /// [`LanguageFileWatch::poll`] over `settings_dir`: true when the
    /// language files were loaded again, so the caller puts the language
    /// over the table again.
    pub(crate) fn poll_language_files(&mut self, settings_dir: Option<&Path>) -> bool {
        self.language_files.poll(settings_dir)
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    /// A label reads its fallback until a world installs a table, then the
    /// table's text; a key the table lacks reads as the table's missing text.
    #[test]
    fn strings_label_falls_back_until_a_table_is_installed() {
        let mut strings = Strings::new(None);
        assert_eq!(strings.label("GUI:OK", "x"), "x");
        assert_eq!(strings.text("GUI:Nope"), "GUI:Nope");
        let table = crate::assets::csf_file::test_csf(&[("GUI:OK", "OK!")]);
        strings.install_world(Some(table));
        assert_eq!(strings.label("GUI:OK", "x"), "OK!");
        assert_eq!(strings.text("GUI:Nope"), "MISSING:'GUI:Nope'");
    }
}
