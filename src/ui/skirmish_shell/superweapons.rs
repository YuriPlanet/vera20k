//! VERA's per-superweapon build-limit data model, rendered as the dedicated
//! final page inside Skirmish Game Options (`ui::skirmish_shell::game_options`)
//! whenever `SuperweaponLimit` is visible.
//!
//! The rows are the superweapons the rules define, named by the
//! `SuperWeapon=`/`SuperWeapon2=` entries buildings give, so a mod's own supers
//! show up without a table here. A row the page never touched follows the Game
//! Options' Superweapon Limit and saves no entry of its own, which is what
//! keeps this page an override rather than a second global setting.

use std::borrow::Cow;
use std::collections::BTreeMap;

use crate::rules::personal_rules::SUPERWEAPON_LIMIT_MAX;

use super::game_options::superweapon_limit_text;

/// The label of the Superweapons page title line.
pub const TITLE_LABEL: &str = "VERA:Superweapons";

/// The Superweapons page status help.
pub const HELP: &str = "VERA:SuperweaponsHelp";

/// The button that takes every superweapon back to the global limit.
pub const RESET_LABEL: &str = "VERA:SuperweaponsReset";

/// What a row at 0 reads, as the Game Options' slider reads its own left end.
pub const OFF_LABEL: &str = "VERA:SuperweaponLimitOff";

/// Maximum rows shown on the Superweapons page; extra mod superweapons keep
/// following the global limit.
pub const MAX_ROWS: usize = 10;

/// One superweapon the rules carry, its label and the most of it the page
/// allows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperweaponRow {
    /// The name the rules read, as `SuperWeapon=` writes it.
    pub name: String,
    /// The row's caption: the superweapon's `UIName=` text when it has one.
    pub label: String,
    /// `None` follows the Game Options' Superweapon Limit and saves nothing;
    /// `Some(0)` keeps the superweapon out of the game.
    pub limit: Option<u8>,
}

/// The page's rows, in rules order, and the global limit an unset row follows.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SuperweaponPage {
    rows: Vec<SuperweaponRow>,
    followed: u8,
    dirty: bool,
}

impl SuperweaponPage {
    /// The page over `entries` (`(name, label)` in rules order), showing each
    /// superweapon's saved limit and nothing for one the profile never set, so
    /// that row keeps following `followed`.
    pub fn new(entries: &[(String, String)], saved: &BTreeMap<String, u8>, followed: u8) -> Self {
        let rows = entries
            .iter()
            .map(|(name, label)| SuperweaponRow {
                name: name.clone(),
                label: label.clone(),
                limit: saved.get(name).copied(),
            })
            .collect();
        Self {
            rows,
            followed,
            dirty: false,
        }
    }

    pub fn rows(&self) -> &[SuperweaponRow] {
        &self.rows
    }

    /// Whether the player explicitly modified or reset any row on this page.
    pub fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// What the page saves for its own rows: only the rows with explicit limits.
    pub fn values(&self) -> BTreeMap<String, u8> {
        self.rows
            .iter()
            .filter_map(|row| row.limit.map(|limit| (row.name.clone(), limit)))
            .collect()
    }

    /// Merge this page's edits into `target` without pruning saved overrides
    /// belonging to superweapons from another mod that are not in `self.rows`.
    pub fn apply_to(&self, target: &mut BTreeMap<String, u8>) {
        for row in &self.rows {
            match row.limit {
                Some(limit) => {
                    target.insert(row.name.clone(), limit);
                }
                None => {
                    target.remove(&row.name);
                }
            }
        }
    }

    /// The value row `index` holds, `None` while it follows the global limit.
    pub fn row_value(&self, index: usize) -> Option<u8> {
        self.rows.get(index).and_then(|row| row.limit)
    }

    /// The slider's position for row `index`: its own value, or the global
    /// limit's slider position while the row follows it.
    pub fn slider_value(&self, index: usize) -> i32 {
        match self.rows.get(index).and_then(|row| row.limit) {
            Some(limit) => i32::from(limit),
            None => i32::from(self.followed.max(1)),
        }
    }

    /// Sets row `index` to `limit` as the page admits it, and reports whether
    /// that changed the page.
    pub fn set(&mut self, index: usize, limit: i32) -> bool {
        let limit = limit.clamp(0, i32::from(SUPERWEAPON_LIMIT_MAX)) as u8;
        let Some(row) = self.rows.get_mut(index) else {
            return false;
        };
        let changed = std::mem::replace(&mut row.limit, Some(limit)) != Some(limit);
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// Takes every row back to following the Game Options' Superweapon Limit,
    /// the rows staying on the page, and reports whether anything changed.
    pub fn reset(&mut self) -> bool {
        let mut changed = false;
        for row in &mut self.rows {
            changed |= row.limit.take().is_some();
        }
        if changed {
            self.dirty = true;
        }
        changed
    }

    /// The global limit an unset row follows.
    pub fn followed(&self) -> u8 {
        self.followed
    }

    /// Updates the global limit that unset rows follow.
    pub fn set_followed(&mut self, followed: u8) {
        self.followed = followed;
    }

    /// What row `index`'s value reads: its number, `off` at 0, and `followed`
    /// for a row the page never touched.
    pub fn text_for<'a>(&'a self, index: usize, off: &'a str, followed: &'a str) -> Cow<'a, str> {
        match self.rows.get(index) {
            Some(row) => match row.limit {
                Some(0) => Cow::Borrowed(off),
                Some(limit) => Cow::Owned(limit.to_string()),
                None => Cow::Borrowed(followed),
            },
            None => Cow::Borrowed(""),
        }
    }

    /// [`Self::text_for`] with the page's own catalogue lookups, for a caller
    /// that reads one row rather than the whole page.
    pub fn value_text(&self, index: usize) -> String {
        let off = crate::i18n::tr(OFF_LABEL);
        let followed = superweapon_limit_text(self.followed);
        self.text_for(index, &off, &followed).into_owned()
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn entries() -> Vec<(String, String)> {
        [
            ("NukeSpecial", "Nuclear Missile"),
            ("IronCurtainSpecial", "Iron Curtain"),
        ]
        .map(|(name, label)| (name.to_string(), label.to_string()))
        .to_vec()
    }

    #[test]
    fn an_unset_row_follows_the_global_limit_and_saves_nothing() {
        let mut saved = BTreeMap::new();
        saved.insert("IronCurtainSpecial".to_string(), 0u8);
        let page = SuperweaponPage::new(&entries(), &saved, 4);
        assert!(!page.is_dirty());
        assert_eq!(page.row_value(0), None);
        assert_eq!(page.row_value(1), Some(0));
        assert_eq!(page.slider_value(0), 4, "the global limit's position");
        assert_eq!(page.value_text(0), superweapon_limit_text(4));
        assert_eq!(
            page.values(),
            [("IronCurtainSpecial".to_string(), 0u8)].into_iter().collect()
        );
    }

    #[test]
    fn a_row_stays_within_zero_and_the_limit_and_zero_reads_off() {
        let mut page = SuperweaponPage::new(&entries(), &BTreeMap::new(), 0);
        assert!(page.set(0, 4));
        assert!(page.is_dirty());
        assert!(!page.set(0, 4));
        assert!(page.set(0, 0));
        assert_eq!(page.row_value(0), Some(0));
        assert_eq!(page.value_text(0), crate::i18n::tr(OFF_LABEL));
        assert!(page.set(1, SUPERWEAPON_LIMIT_MAX as i32 + 99));
        assert_eq!(page.row_value(1), Some(SUPERWEAPON_LIMIT_MAX));
        assert!(!page.set(7, 1));
    }

    #[test]
    fn reset_keeps_the_rows_and_returns_them_to_the_global_limit() {
        let mut page = SuperweaponPage::new(&entries(), &BTreeMap::new(), 3);
        page.set(0, 5);
        page.set(1, 0);
        assert_eq!(page.values().len(), 2);
        assert!(page.reset());
        assert_eq!(page.rows().len(), 2, "Reset keeps the rows on the page");
        assert!(page.values().is_empty());
        assert_eq!(page.value_text(0), superweapon_limit_text(3));
        assert!(!page.reset(), "a second Reset changes nothing");
    }

    #[test]
    fn apply_to_preserves_other_mods_superweapon_overrides() {
        let mut saved = BTreeMap::from([
            ("ModOnlySuper".to_string(), 2u8),
            ("NukeSpecial".to_string(), 1u8),
        ]);
        let mut page = SuperweaponPage::new(&entries(), &saved, 0);
        page.set(0, 0);
        page.apply_to(&mut saved);
        assert_eq!(saved.get("ModOnlySuper"), Some(&2));
        assert_eq!(saved.get("NukeSpecial"), Some(&0));
        page.reset();
        page.apply_to(&mut saved);
        assert_eq!(saved.get("ModOnlySuper"), Some(&2));
        assert!(!saved.contains_key("NukeSpecial"));
    }
}
