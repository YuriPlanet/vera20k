//! Closed owner for VERA's in-game Play Profiles page (`ui::play_profiles_shell`).
//!
//! Lives in `vera20k-app-leaf` (`Layer::Leaf`) with all fields private so
//! `FrontendState` owns it cleanly without open slots.

use std::path::Path;

use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::play_profiles::list_profiles_with_live;
use crate::skirmish_launch::SessionOptions;
use crate::util::play_profiles::{
    PlayProfile, SETTING_SPECS, SettingCategory, SettingSpec,
};

/// Active view inside the Play Profiles page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayProfilesMode {
    /// Browse, switch, share, import, rename, or delete profiles.
    #[default]
    List,
    /// Customize Skirmish Game Options visibility or profile settings.
    Customize,
}

/// Active sub-view inside Customize mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CustomizeTab {
    /// Simple 1-click Show / Hide checklist for Skirmish Game Options.
    #[default]
    SkirmishMenu,
    /// Searchable 1-click On / Off / choice list for portable settings.
    Settings,
}

/// Which shell screen Back returns to once Play Profiles closes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayProfilesReturn {
    #[default]
    Options,
    Skirmish,
}

/// Category filter active in Customize mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CategoryFilter {
    #[default]
    All,
    Only(SettingCategory),
}

impl CategoryFilter {
    /// Cycle `All -> SkirmishRules -> HudAndWidgets -> Visuals -> Controls -> All`.
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Only(SettingCategory::SkirmishRules),
            Self::Only(SettingCategory::SkirmishRules) => Self::Only(SettingCategory::HudAndWidgets),
            Self::Only(SettingCategory::HudAndWidgets) => Self::Only(SettingCategory::Visuals),
            Self::Only(SettingCategory::Visuals) => Self::Only(SettingCategory::Controls),
            Self::Only(SettingCategory::Controls) => Self::All,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::All => "VERA:ProfileCategoryAll",
            Self::Only(category) => category.label_key(),
        }
    }

    pub fn matches(self, category: SettingCategory) -> bool {
        match self {
            Self::All => true,
            Self::Only(wanted) => wanted == category,
        }
    }
}

/// Closed owner for the Play Profiles screen state.
#[derive(Default)]
pub struct PlayProfiles {
    open: bool,
    profiles: Vec<PlayProfile>,
    mode: PlayProfilesMode,
    customize_tab: CustomizeTab,
    return_to: PlayProfilesReturn,
    editing: Option<PlayProfile>,
    category: CategoryFilter,
    search: String,
    renaming_id: Option<String>,
    rename_draft: String,
    status_notice: Option<String>,
    last_click_row: Option<usize>,
    last_click_ms: u64,
}

impl PlayProfiles {
    /// Open the Play Profiles page, loading all built-in and saved profiles
    /// (seeding an unsaved `Default` profile from live `options` + `skirmish`).
    pub fn open(
        &mut self,
        settings_dir: Option<&Path>,
        options: &RetailOptionsProfile,
        skirmish: &SessionOptions,
        return_to: PlayProfilesReturn,
    ) {
        self.open = true;
        self.mode = PlayProfilesMode::List;
        self.customize_tab = CustomizeTab::SkirmishMenu;
        self.return_to = return_to;
        self.editing = None;
        self.category = CategoryFilter::All;
        self.search.clear();
        self.renaming_id = None;
        self.rename_draft.clear();
        self.status_notice = None;
        self.last_click_row = None;
        self.last_click_ms = 0;
        self.reload(settings_dir, options, skirmish);
    }

    /// Close the Play Profiles page and drop its loaded list.
    pub fn close(&mut self) {
        self.open = false;
        self.profiles.clear();
        self.editing = None;
        self.renaming_id = None;
        self.rename_draft.clear();
        self.search.clear();
        self.status_notice = None;
        self.last_click_row = None;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn mode(&self) -> PlayProfilesMode {
        self.mode
    }

    pub fn return_to(&self) -> PlayProfilesReturn {
        self.return_to
    }

    pub fn profiles(&self) -> &[PlayProfile] {
        &self.profiles
    }

    /// Reload profile list from disk, seeding an unsaved `Default` from live settings.
    pub fn reload(
        &mut self,
        settings_dir: Option<&Path>,
        options: &RetailOptionsProfile,
        skirmish: &SessionOptions,
    ) {
        self.profiles = list_profiles_with_live(settings_dir, options, skirmish);
    }

    pub fn editing(&self) -> Option<&PlayProfile> {
        self.editing.as_ref()
    }

    pub fn editing_mut(&mut self) -> Option<&mut PlayProfile> {
        self.editing.as_mut()
    }

    /// Enter Customize mode for the profile at `index`.
    pub fn enter_customize(&mut self, index: usize) -> bool {
        let Some(profile) = self.profiles.get(index).cloned() else {
            return false;
        };
        self.editing = Some(profile);
        self.mode = PlayProfilesMode::Customize;
        self.customize_tab = CustomizeTab::SkirmishMenu;
        self.category = CategoryFilter::All;
        self.search.clear();
        self.renaming_id = None;
        self.rename_draft.clear();
        self.status_notice = None;
        self.last_click_row = None;
        true
    }

    /// Return from Customize mode to the Profiles list.
    pub fn leave_customize(&mut self) -> Option<String> {
        let edited_id = self.editing.take().map(|p| p.id);
        self.mode = PlayProfilesMode::List;
        self.search.clear();
        self.last_click_row = None;
        edited_id
    }

    pub fn customize_tab(&self) -> CustomizeTab {
        self.customize_tab
    }

    pub fn set_customize_tab(&mut self, tab: CustomizeTab) {
        if self.customize_tab != tab {
            self.customize_tab = tab;
            self.search.clear();
            self.last_click_row = None;
        }
    }

    pub fn category(&self) -> CategoryFilter {
        self.category
    }

    pub fn cycle_category(&mut self) {
        self.category = self.category.next();
    }

    pub fn search(&self) -> &str {
        &self.search
    }

    pub fn set_search(&mut self, text: String) {
        self.search = text;
    }

    /// Whether the inline edit box above the list should be shown (Settings search or List rename).
    pub fn shows_edit_box(&self) -> bool {
        (self.mode == PlayProfilesMode::Customize
            && self.customize_tab == CustomizeTab::Settings)
            || self.renaming_id.is_some()
    }

    pub fn renaming_id(&self) -> Option<&str> {
        self.renaming_id.as_deref()
    }

    pub fn rename_draft(&self) -> &str {
        &self.rename_draft
    }

    pub fn set_rename_draft(&mut self, text: String) {
        self.rename_draft = text;
    }

    /// Begin inline renaming for custom profile `index` (ignores Default and presets).
    pub fn begin_rename(&mut self, index: usize) -> bool {
        let Some(profile) = self.profiles.get(index) else {
            return false;
        };
        if profile.built_in_preset
            || crate::util::play_profiles::is_reserved_id(&profile.id)
        {
            return false;
        }
        self.renaming_id = Some(profile.id.clone());
        self.rename_draft = profile.name.clone();
        self.status_notice = None;
        true
    }

    pub fn cancel_rename(&mut self) {
        self.renaming_id = None;
        self.rename_draft.clear();
    }

    pub fn status_notice(&self) -> Option<&str> {
        self.status_notice.as_deref()
    }

    pub fn set_status_notice(&mut self, notice: Option<String>) {
        self.status_notice = notice;
    }

    /// Record a click on list row `row` at `now_ms`; returns true if it forms a double-click.
    pub fn note_row_click(&mut self, row: usize, now_ms: u64) -> bool {
        let double = self.last_click_row == Some(row)
            && now_ms.saturating_sub(self.last_click_ms) <= 450;
        if double {
            self.last_click_row = None;
            self.last_click_ms = 0;
        } else {
            self.last_click_row = Some(row);
            self.last_click_ms = now_ms;
        }
        double
    }

    /// Return the filtered list of [`SettingSpec`] rows for the active Customize tab.
    pub fn filtered_specs(&self, label_of: impl Fn(&'static str) -> String) -> Vec<&'static SettingSpec> {
        let query = self.search.trim().to_ascii_lowercase();
        SETTING_SPECS
            .iter()
            .filter(|spec| match self.customize_tab {
                CustomizeTab::SkirmishMenu => spec.skirmish_control.is_some(),
                CustomizeTab::Settings => self.category.matches(spec.category),
            })
            .filter(|spec| {
                if query.is_empty() {
                    return true;
                }
                spec.key.to_ascii_lowercase().contains(&query)
                    || label_of(spec.label_key)
                        .to_ascii_lowercase()
                        .contains(&query)
                    || label_of(spec.help_key)
                        .to_ascii_lowercase()
                        .contains(&query)
            })
            .collect()
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;

    #[test]
    fn customize_filtering_matches_category_and_search_query() {
        let mut state = PlayProfiles::default();
        let options = RetailOptionsProfile::default();
        let skirmish = SessionOptions::default();
        state.open(None, &options, &skirmish, PlayProfilesReturn::Options);
        assert!(state.is_open());
        assert_eq!(state.profiles().len(), 3);
        assert!(state.enter_customize(0));
        assert_eq!(state.mode(), PlayProfilesMode::Customize);
        assert_eq!(state.customize_tab(), CustomizeTab::SkirmishMenu);
        assert!(!state.shows_edit_box());

        let skirmish_menu = state.filtered_specs(|k| k.to_owned());
        assert_eq!(skirmish_menu.len(), crate::util::play_profiles::SkirmishControlKey::ALL.len());
        assert!(skirmish_menu.iter().all(|s| s.skirmish_control.is_some()));

        state.set_customize_tab(CustomizeTab::Settings);
        assert!(state.shows_edit_box());
        let all = state.filtered_specs(|k| k.to_owned());
        assert_eq!(all.len(), SETTING_SPECS.len());

        state.cycle_category();
        assert_eq!(
            state.category(),
            CategoryFilter::Only(SettingCategory::SkirmishRules)
        );
        let skirmish = state.filtered_specs(|k| k.to_owned());
        assert!(skirmish
            .iter()
            .all(|s| s.category == SettingCategory::SkirmishRules));
        assert!(!skirmish.is_empty());

        state.set_search("crate".to_owned());
        let crates = state.filtered_specs(|k| k.to_owned());
        assert!(crates.iter().any(|s| s.key == "UpgradeCrateLimit"));
        assert!(crates.iter().any(|s| s.key == "ExtraUpgradeCrates"));
        assert!(crates.len() < skirmish.len());

        assert_eq!(state.leave_customize().as_deref(), Some("default"));
        assert_eq!(state.mode(), PlayProfilesMode::List);
    }

    #[test]
    fn built_in_profiles_refuse_inline_rename() {
        let mut state = PlayProfiles::default();
        let options = RetailOptionsProfile::default();
        let skirmish = SessionOptions::default();
        state.open(None, &options, &skirmish, PlayProfilesReturn::Skirmish);
        assert!(!state.begin_rename(0));
        assert!(!state.begin_rename(1));
        assert!(!state.begin_rename(2));
        assert!(state.renaming_id().is_none());
    }
}
