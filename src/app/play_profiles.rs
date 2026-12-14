//! Closed owner for VERA's in-game Play Profiles page (`ui::play_profiles_shell`).
//!
//! Lives in `vera20k-app-leaf` (`Layer::Leaf`) with all fields private so
//! `FrontendState` owns it cleanly without open slots.

use std::path::Path;

use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::play_profiles::{
    displayed_setting_value, list_profiles_with_live,
};
use crate::skirmish_launch::SessionOptions;
use crate::util::play_profiles::{
    ActiveModProfile, DEFAULT_PROFILE_ID, FeatureGroup, MenuPlan, OptionsControlKey, PlayProfile,
    SETTING_SPECS, SettingCategory, SettingSpec, UiElement, is_modified_from_default,
};

/// Where closing the Play Profiles page returns the player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayProfilesReturn {
    #[default]
    Options,
    Skirmish,
}

/// Active view inside the Play Profiles page.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayProfilesMode {
    /// Browse, switch, copy, share, import, rename, or delete profiles.
    #[default]
    List,
    /// Customize Skirmish Game Options visibility or profile settings.
    Customize,
}

/// Active sub-view inside Customize mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CustomizeTab {
    /// Simple 1-click Show / Hide checklist for menu feature groups and individual controls.
    #[default]
    Menus,
    /// Searchable 1-click On / Off / choice list for portable settings.
    Settings,
}

/// One row shown in the Customize → Menus checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuRow {
    Group(FeatureGroup),
    Element(UiElement),
}

impl MenuRow {
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Group(group) => group.label_key(),
            Self::Element(element) => element.label_key(),
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::Group(group) => group.help_key(),
            Self::Element(element) => element.help_key(),
        }
    }

    pub const fn is_group(self) -> bool {
        matches!(self, Self::Group(_))
    }
}

/// Ordered list of all Customize → Menus rows: 9 coarse feature groups followed
/// by all 48 individual control pins.
pub fn menu_rows() -> Vec<MenuRow> {
    FeatureGroup::ALL
        .into_iter()
        .map(MenuRow::Group)
        .chain(UiElement::ALL.into_iter().map(MenuRow::Element))
        .collect()
}

/// Category filter active in Customize → Settings mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CategoryFilter {
    #[default]
    All,
    Changed,
    Only(SettingCategory),
}

impl CategoryFilter {
    /// Cycle `All -> Changed -> SkirmishRules -> HudAndWidgets -> Visuals -> Controls -> All`.
    pub const fn next(self) -> Self {
        match self {
            Self::All => Self::Changed,
            Self::Changed => Self::Only(SettingCategory::SkirmishRules),
            Self::Only(SettingCategory::SkirmishRules) => Self::Only(SettingCategory::HudAndWidgets),
            Self::Only(SettingCategory::HudAndWidgets) => Self::Only(SettingCategory::Visuals),
            Self::Only(SettingCategory::Visuals) => Self::Only(SettingCategory::Controls),
            Self::Only(SettingCategory::Controls) => Self::All,
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::All => "VERA:ProfileCategoryAll",
            Self::Changed => "VERA:ProfileCategoryChanged",
            Self::Only(category) => category.label_key(),
        }
    }

    pub fn matches_category(self, category: SettingCategory) -> bool {
        match self {
            Self::All | Self::Changed => true,
            Self::Only(wanted) => wanted == category,
        }
    }
}

/// Closed owner for the Play Profiles screen state.
#[derive(Default)]
pub struct PlayProfiles {
    open: bool,
    return_to: PlayProfilesReturn,
    profiles: Vec<PlayProfile>,
    mode: PlayProfilesMode,
    customize_tab: CustomizeTab,
    editing: Option<PlayProfile>,
    /// Whether the profile being edited in Customize is the live active profile
    /// (persists across auto-cloning an active preset so edits 2..n stay live).
    editing_is_active: bool,
    category: CategoryFilter,
    search: String,
    renaming_id: Option<String>,
    rename_draft: String,
    /// Pending two-click confirmation for Delete or Reset Default: `(profile_id, armed_at_ms)`.
    confirm_delete: Option<(String, u64)>,
    status_notice: Option<String>,
    last_selected_row: Option<usize>,
    last_click_row: Option<usize>,
    last_click_ms: u64,
}

impl PlayProfiles {
    /// Open the Play Profiles page, loading all built-in, mod-shipped, and saved profiles.
    pub fn open(
        &mut self,
        settings_dir: Option<&Path>,
        mod_ctx: Option<&ActiveModProfile>,
        options: &RetailOptionsProfile,
        skirmish: &SessionOptions,
        return_to: PlayProfilesReturn,
    ) {
        self.open = true;
        self.return_to = return_to;
        self.mode = PlayProfilesMode::List;
        self.customize_tab = CustomizeTab::Menus;
        self.editing = None;
        self.editing_is_active = false;
        self.category = CategoryFilter::All;
        self.search.clear();
        self.renaming_id = None;
        self.rename_draft.clear();
        self.confirm_delete = None;
        self.status_notice = None;
        self.last_selected_row = None;
        self.last_click_row = None;
        self.last_click_ms = 0;
        self.reload(settings_dir, mod_ctx, options, skirmish);
    }

    /// Close the Play Profiles page and drop its loaded list.
    pub fn close(&mut self) {
        self.open = false;
        self.profiles.clear();
        self.editing = None;
        self.editing_is_active = false;
        self.renaming_id = None;
        self.rename_draft.clear();
        self.confirm_delete = None;
        self.search.clear();
        self.status_notice = None;
        self.last_selected_row = None;
        self.last_click_row = None;
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn return_to(&self) -> PlayProfilesReturn {
        self.return_to
    }

    pub fn mode(&self) -> PlayProfilesMode {
        self.mode
    }

    pub fn profiles(&self) -> &[PlayProfile] {
        &self.profiles
    }

    /// Reload profile list from disk.
    pub fn reload(
        &mut self,
        settings_dir: Option<&Path>,
        mod_ctx: Option<&ActiveModProfile>,
        options: &RetailOptionsProfile,
        skirmish: &SessionOptions,
    ) {
        self.profiles = list_profiles_with_live(settings_dir, mod_ctx, options, skirmish);
    }

    pub fn editing(&self) -> Option<&PlayProfile> {
        self.editing.as_ref()
    }

    pub fn editing_mut(&mut self) -> Option<&mut PlayProfile> {
        self.editing.as_mut()
    }

    pub fn editing_is_active(&self) -> bool {
        self.editing_is_active
    }

    /// Enter Customize mode for the profile at `index`, recording whether it is
    /// currently active so edits apply live only when editing the active profile.
    pub fn enter_customize(&mut self, index: usize, is_active: bool) -> bool {
        let Some(profile) = self.profiles.get(index).cloned() else {
            return false;
        };
        self.editing = Some(profile);
        self.editing_is_active = is_active;
        self.mode = PlayProfilesMode::Customize;
        self.customize_tab = CustomizeTab::Menus;
        self.category = CategoryFilter::All;
        self.search.clear();
        self.renaming_id = None;
        self.rename_draft.clear();
        self.confirm_delete = None;
        self.status_notice = None;
        self.last_click_row = None;
        true
    }

    /// Return from Customize mode to the Profiles list.
    pub fn leave_customize(&mut self) -> Option<String> {
        let edited_id = self.editing.take().map(|p| p.id);
        self.editing_is_active = false;
        self.mode = PlayProfilesMode::List;
        self.search.clear();
        self.confirm_delete = None;
        self.status_notice = None;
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
        self.confirm_delete = None;
        self.status_notice = None;
        true
    }

    pub fn cancel_rename(&mut self) {
        self.renaming_id = None;
        self.rename_draft.clear();
    }

    pub fn is_confirming_delete(&self, id: &str) -> bool {
        self.confirm_delete
            .as_ref()
            .is_some_and(|(pending, _)| pending.eq_ignore_ascii_case(id))
    }

    /// True when the second click arrives after the brief accidental-double-click
    /// guard (`350 ms`) for the armed profile `id`.
    pub fn confirm_delete_ready(&self, id: &str, now_ms: u64) -> bool {
        const CONFIRM_DELAY_MS: u64 = 350;
        self.confirm_delete.as_ref().is_some_and(|(pending, armed)| {
            pending.eq_ignore_ascii_case(id) && now_ms.saturating_sub(*armed) >= CONFIRM_DELAY_MS
        })
    }

    pub fn arm_confirm_delete(&mut self, id: String, now_ms: u64) {
        self.confirm_delete = Some((id, now_ms));
    }

    pub fn clear_confirm_delete(&mut self) {
        self.confirm_delete = None;
    }

    pub fn status_notice(&self) -> Option<&str> {
        self.status_notice.as_deref()
    }

    pub fn set_status_notice(&mut self, notice: Option<String>) {
        self.status_notice = notice;
    }

    /// Clear transient notices and pending delete confirmation when selection moves.
    pub fn note_selected_row(&mut self, selected: Option<usize>) {
        if self.last_selected_row != selected {
            self.last_selected_row = selected;
            self.confirm_delete = None;
            if self.mode == PlayProfilesMode::List {
                self.status_notice = None;
            }
        }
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

    /// Base [`MenuPlan`] underneath `profile_id`'s overlay (`MenuLevel` alone
    /// for `Default`, or `MenuLevel` + `Default`'s overlay for any other profile).
    pub fn base_menu_plan_for(
        &self,
        profile_id: &str,
        options: &RetailOptionsProfile,
    ) -> MenuPlan {
        if profile_id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
            return MenuPlan::from_level(options.menu_level());
        }
        match self
            .profiles
            .iter()
            .find(|p| p.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID))
        {
            Some(default_profile) => {
                MenuPlan::resolve(options.menu_level(), &[&default_profile.visible])
            }
            None => MenuPlan::from_level(options.menu_level()),
        }
    }

    /// Preview [`MenuPlan`] if `profile` were active at the current [`MenuLevel`].
    pub fn preview_menu_plan_for(
        &self,
        profile: &PlayProfile,
        options: &RetailOptionsProfile,
    ) -> MenuPlan {
        let mut plan = if profile.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
            MenuPlan::resolve(options.menu_level(), &[&profile.visible])
        } else {
            match self
                .profiles
                .iter()
                .find(|p| p.id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID))
            {
                Some(default_profile) => MenuPlan::resolve(
                    options.menu_level(),
                    &[&default_profile.visible, &profile.visible],
                ),
                None => MenuPlan::resolve(options.menu_level(), &[&profile.visible]),
            }
        };
        if cfg!(target_os = "android") {
            plan.surface_element(UiElement::Options(OptionsControlKey::ExtensionsPage));
        }
        plan
    }

    /// Base [`MenuPlan`] underneath the currently edited profile.
    pub fn editing_base_menu_plan(&self, options: &RetailOptionsProfile) -> MenuPlan {
        match self.editing.as_ref() {
            Some(editing) => self.base_menu_plan_for(&editing.id, options),
            None => MenuPlan::from_level(options.menu_level()),
        }
    }

    /// Live preview [`MenuPlan`] for the currently edited profile.
    pub fn editing_preview_menu_plan(&self, options: &RetailOptionsProfile) -> MenuPlan {
        match self.editing.as_ref() {
            Some(editing) => self.preview_menu_plan_for(editing, options),
            None => MenuPlan::from_level(options.menu_level()),
        }
    }

    /// Return the filtered list of [`SettingSpec`] rows for Customize → Settings.
    pub fn filtered_specs(
        &self,
        options: &RetailOptionsProfile,
        skirmish: &SessionOptions,
        label_of: impl Fn(&'static str) -> String,
    ) -> Vec<&'static SettingSpec> {
        if self.customize_tab != CustomizeTab::Settings {
            return Vec::new();
        }
        let query = self.search.trim().to_ascii_lowercase();
        let editing = self.editing.as_ref();
        let editing_is_active = self.editing_is_active;
        SETTING_SPECS
            .iter()
            .filter(|spec| match self.category {
                CategoryFilter::Changed => {
                    let has_override =
                        editing.is_some_and(|profile| profile.settings.contains_key(spec.key));
                    let live_modified = editing_is_active
                        && editing.is_some_and(|profile| {
                            let val = displayed_setting_value(profile, true, spec, options, skirmish);
                            is_modified_from_default(spec, &val)
                        });
                    has_override || live_modified
                }
                other => other.matches_category(spec.category),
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
    fn customize_filtering_matches_changed_category_and_search_query() {
        let mut state = PlayProfiles::default();
        let mut options = RetailOptionsProfile::default();
        let skirmish = SessionOptions::default();
        options.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::RightClickOrders,
            true,
        );
        state.open(None, None, &options, &skirmish, PlayProfilesReturn::Options);
        assert!(state.is_open());
        assert_eq!(state.profiles().len(), 3);
        assert!(state.enter_customize(0, true));
        assert_eq!(state.mode(), PlayProfilesMode::Customize);
        assert!(state.editing_is_active());
        assert_eq!(state.customize_tab(), CustomizeTab::Menus);
        assert!(!state.shows_edit_box());
        assert_eq!(
            menu_rows().len(),
            FeatureGroup::ALL.len() + UiElement::TOTAL_COUNT
        );

        state.set_customize_tab(CustomizeTab::Settings);
        assert!(state.shows_edit_box());
        let all = state.filtered_specs(&options, &skirmish, |k| k.to_owned());
        assert_eq!(all.len(), SETTING_SPECS.len());

        // First cycle lands on Changed, showing only live/profile non-default settings.
        state.cycle_category();
        assert_eq!(state.category(), CategoryFilter::Changed);
        let changed = state.filtered_specs(&options, &skirmish, |k| k.to_owned());
        assert_eq!(changed.len(), 1);
        assert_eq!(changed[0].key, "RightClickOrders");

        // Next cycle lands on SkirmishRules.
        state.cycle_category();
        assert_eq!(
            state.category(),
            CategoryFilter::Only(SettingCategory::SkirmishRules)
        );
        let skirmish_specs = state.filtered_specs(&options, &skirmish, |k| k.to_owned());
        assert!(skirmish_specs
            .iter()
            .all(|s| s.category == SettingCategory::SkirmishRules));
        assert!(!skirmish_specs.is_empty());

        state.set_search("crate".to_owned());
        let crates = state.filtered_specs(&options, &skirmish, |k| k.to_owned());
        assert!(crates.iter().any(|s| s.key == "UpgradeCrateLimit"));
        assert!(crates.iter().any(|s| s.key == "ExtraUpgradeCrates"));
        assert!(crates.len() < skirmish_specs.len());

        assert_eq!(state.leave_customize().as_deref(), Some("default"));
        assert_eq!(state.mode(), PlayProfilesMode::List);
        assert!(!state.editing_is_active());
    }

    #[test]
    fn built_in_profiles_refuse_inline_rename_and_selection_clears_delete_confirm() {
        let mut state = PlayProfiles::default();
        let options = RetailOptionsProfile::default();
        let skirmish = SessionOptions::default();
        state.open(None, None, &options, &skirmish, PlayProfilesReturn::Options);
        assert!(!state.begin_rename(0));
        assert!(!state.begin_rename(1));
        assert!(!state.begin_rename(2));
        assert!(state.renaming_id().is_none());

        state.note_selected_row(Some(0));
        state.arm_confirm_delete("default".to_owned(), 1_000);
        state.set_status_notice(Some("Click again".to_owned()));
        assert!(state.is_confirming_delete("default"));
        assert!(!state.confirm_delete_ready("default", 1_100));
        assert!(state.confirm_delete_ready("default", 1_400));
        state.note_selected_row(Some(1));
        assert!(!state.is_confirming_delete("default"));
        assert!(state.status_notice().is_none());

        // Mod-shipped preset appears first and also refuses inline rename.
        let shipped = PlayProfile::from_mod_json_bytes(
            br#"{"version":1,"name":"Mental Omega"}"#,
            "Mental Omega",
        )
        .unwrap();
        let mod_ctx = ActiveModProfile::new("MentalOmega", Some(shipped));
        state.open(
            None,
            Some(&mod_ctx),
            &options,
            &skirmish,
            PlayProfilesReturn::Skirmish,
        );
        assert_eq!(state.profiles().len(), 4);
        assert_eq!(
            state.profiles().first().map(|p| p.id.as_str()),
            Some(crate::util::play_profiles::MOD_PROFILE_ID)
        );
        assert!(!state.begin_rename(0));
        assert!(state.enter_customize(0, true));
        assert_eq!(state.customize_tab(), CustomizeTab::Menus);
    }
}
