//! The Play Profiles editor. A profile picker and a searchable settings list
//! have independent selections, so inspecting a profile never changes a rule.

use std::path::Path;

use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::persistence::play_profiles::{
    EditChange, active_id_in, available_profiles, displayed_setting_value, profile_menu_plan,
    read_live_setting,
};
use crate::skirmish_launch::SessionOptions;
use crate::util::play_profiles::{
    ActiveModProfile, FeatureGroup, PlayProfile, ProfileBaseline, SETTING_SPECS, SettingCategory,
    SettingSpec, SettingValue, UiElement, cycle_setting_value, cycle_setting_value_backward,
    is_reserved_id, load_baseline,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayProfilesReturn {
    #[default]
    Options,
    Skirmish,
}

/// A menu control and its underlying setting share one line. A machine-local
/// control has no portable value. Some portable values have no visibility switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileRow {
    Group(&'static [FeatureGroup]),
    Control(UiElement, Option<&'static SettingSpec>),
    Section(SettingCategory),
    Value(&'static SettingSpec),
}

impl ProfileRow {
    pub fn label_key(self) -> &'static str {
        match self {
            Self::Group([group]) => group.label_key(),
            Self::Group(_) => "VERA:ProfileOptionsGroup",
            Self::Control(element, _) => element.label_key(),
            Self::Section(category) => category.label_key(),
            Self::Value(spec) => spec.label_key,
        }
    }

    pub fn help_key(self) -> &'static str {
        match self {
            Self::Group([group]) => group.help_key(),
            Self::Group(_) => "VERA:ProfileGroupHelp",
            Self::Control(element, _) => element.help_key(),
            Self::Section(_) => "VERA:ProfileValueHelp",
            Self::Value(spec) => spec.help_key,
        }
    }

    pub fn setting(self) -> Option<&'static SettingSpec> {
        match self {
            Self::Control(_, spec) => spec,
            Self::Value(spec) => Some(spec),
            _ => None,
        }
    }

    pub fn has_menu(self) -> bool {
        matches!(self, Self::Group(_) | Self::Control(..))
    }

    pub fn is_heading(self) -> bool {
        matches!(self, Self::Group(_) | Self::Section(_))
    }

    fn matches(self, query: &str, translate: &impl Fn(&'static str) -> String) -> bool {
        translate(self.label_key()).to_lowercase().contains(query)
            || self
                .label_key()
                .split_once(':')
                .is_some_and(|(_, key)| key.to_lowercase().contains(query))
            || self
                .setting()
                .is_some_and(|s| s.key.to_lowercase().contains(query))
    }
}

/// Prefer the Skirmish rule for a setting that also has a shortcut in Options.
/// The two menu locations keep their independent visibility switches.
fn control_setting(element: UiElement) -> Option<&'static SettingSpec> {
    SETTING_SPECS.iter().find(|spec| match element {
        UiElement::Rule(key) => spec.skirmish_control == Some(key),
        UiElement::Options(key) => {
            spec.skirmish_control.is_none() && key.as_str().eq_ignore_ascii_case(spec.key)
        }
        _ => false,
    })
}

/// Whether only VERA.INI sets it (`LauncherCheckboxId::ini_only`). The editor
/// leaves it out, as the Options pages do; a profile file, or a mod's
/// `veraprofile.json`, may still carry it.
fn ini_only(spec: &SettingSpec) -> bool {
    use crate::ui::main_menu_dialogs::options::{ROWS, Setting};
    ROWS.iter().any(|row| {
        row.id == spec.key && matches!(row.setting, Setting::Checkbox(id) if id.ini_only())
    })
}

fn profile_rows() -> Vec<ProfileRow> {
    let mut rows = Vec::new();
    use FeatureGroup::*;
    // The last two pages have a single switch each. Keep them under the same
    // Options heading as Enhancements, with one count for every row below it.
    const SECTIONS: &[&[FeatureGroup]] = &[
        &[MatchOptions],
        &[VeraRules],
        &[LobbyTools],
        &[BattleMenu],
        &[System],
        &[General],
        &[Enhancements, Experimental, Extensions],
    ];
    for &section in SECTIONS {
        rows.push(ProfileRow::Group(section));
        for &element in section.iter().flat_map(|group| group.elements()) {
            rows.push(ProfileRow::Control(element, control_setting(element)));
        }
    }
    for category in SettingCategory::ALL {
        let mut first = true;
        let specs = SETTING_SPECS
            .iter()
            .filter(|s| s.category == category && !ini_only(s));
        for spec in specs {
            if rows.iter().any(|r| r.setting() == Some(spec)) {
                continue;
            }
            if first {
                rows.push(ProfileRow::Section(category));
                first = false;
            }
            rows.push(ProfileRow::Value(spec));
        }
    }
    rows
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProfileEdit {
    Visibility,
    Next,
    Previous,
    Reset,
}

/// Selection in the dropdown is independent of the active game profile and the
/// focused row in the list. Only "Use Profile" applies an inactive profile.
#[derive(Default)]
pub struct PlayProfiles {
    open: bool,
    return_to: PlayProfilesReturn,
    profiles: Vec<PlayProfile>,
    picker_labels: Vec<String>,
    selected: usize,
    baseline: ProfileBaseline,
    rows: Vec<ProfileRow>,
    search_results: Vec<ProfileRow>,
    search: String,
    rename: Option<String>,
    confirm_delete: Option<(String, u64)>,
    status_notice: Option<String>,
}

impl PlayProfiles {
    pub fn open(
        &mut self,
        settings_dir: Option<&Path>,
        mod_ctx: Option<&ActiveModProfile>,
        options: &RetailOptionsProfile,
        return_to: PlayProfilesReturn,
    ) {
        *self = Self {
            open: true,
            return_to,
            rows: profile_rows(),
            ..Self::default()
        };
        self.reload(settings_dir, mod_ctx, options, None);
    }

    pub fn close(&mut self) {
        *self = Self::default();
    }

    pub fn is_open(&self) -> bool {
        self.open
    }
    pub fn return_to(&self) -> PlayProfilesReturn {
        self.return_to
    }
    pub fn profiles(&self) -> &[PlayProfile] {
        &self.profiles
    }
    pub fn picker_labels(&self) -> &[String] {
        &self.picker_labels
    }

    pub fn selected_index(&self) -> usize {
        self.selected
    }
    pub fn editing(&self) -> Option<&PlayProfile> {
        self.profiles.get(self.selected)
    }

    pub fn is_active(&self, options: &RetailOptionsProfile) -> bool {
        let active = active_id_in(&self.profiles, options);
        self.editing()
            .is_some_and(|p| p.id.eq_ignore_ascii_case(active))
    }

    /// Keep a selection by ID when a copy or rename changes the sort order.
    /// On deletion, return to the profile the player is actually using.
    pub fn reload(
        &mut self,
        settings_dir: Option<&Path>,
        mod_ctx: Option<&ActiveModProfile>,
        options: &RetailOptionsProfile,
        select_id: Option<&str>,
    ) {
        self.profiles = available_profiles(settings_dir, mod_ctx, options);
        self.baseline = settings_dir.map(load_baseline).unwrap_or_default();
        let find = |id: &str| {
            self.profiles
                .iter()
                .position(|p| p.id.eq_ignore_ascii_case(id))
        };
        let active = find(active_id_in(&self.profiles, options)).unwrap_or(0);
        let index = select_id.and_then(find).unwrap_or(active);
        self.picker_labels = self
            .profiles
            .iter()
            .enumerate()
            .map(|(i, profile)| {
                let name = crate::app::persistence::play_profiles::localized_profile_name(profile);
                if i == active {
                    format!("{} ({})", name, crate::i18n::tr("VERA:ProfileActiveTag"))
                } else {
                    name
                }
            })
            .collect();
        self.select(index);
    }

    /// A cell edit keeps the profile's name and position. Only creating or
    /// removing a profile requires a fresh directory listing.
    pub fn accept_edit(&mut self, draft: PlayProfile, new_baseline: Option<ProfileBaseline>) {
        if let Some(selected) = self.profiles.get_mut(self.selected)
            && selected.id == draft.id
        {
            *selected = draft;
            if let Some(baseline) = new_baseline {
                self.baseline = baseline;
            }
            self.status_notice = None;
        }
    }

    pub fn select(&mut self, index: usize) {
        if index < self.profiles.len() {
            self.selected = index;
            self.rename = None;
            self.confirm_delete = None;
            self.status_notice = None;
        }
    }

    pub fn rows(&self) -> &[ProfileRow] {
        if self.search.trim().is_empty() {
            &self.rows
        } else {
            &self.search_results
        }
    }
    pub fn search(&self) -> &str {
        &self.search
    }

    /// Filtering happens only on text changes. A bulk switch is shown in a
    /// search only when its whole group is shown, so it cannot change hidden hits.
    pub fn set_search(&mut self, text: String, translate: impl Fn(&'static str) -> String) {
        self.search = text;
        let query = self.search.trim().to_lowercase();
        self.search_results.clear();
        if !query.is_empty() {
            let mut whole_section = false;
            for &row in &self.rows {
                if row.is_heading() {
                    whole_section = row.matches(&query, &translate);
                }
                if whole_section || (!row.is_heading() && row.matches(&query, &translate)) {
                    self.search_results.push(row);
                }
            }
        }
        self.clear_confirm_delete();
        self.status_notice = None;
    }

    pub fn rename_draft(&self) -> Option<&str> {
        self.rename.as_deref()
    }

    pub fn set_rename_draft(&mut self, text: String) {
        if self.rename.is_some() {
            self.rename = Some(text);
        }
    }

    pub fn edit_text(&self) -> &str {
        self.rename_draft().unwrap_or(&self.search)
    }

    pub fn begin_rename(&mut self) -> bool {
        let Some(profile) = self.editing() else {
            return false;
        };
        if profile.built_in_preset || is_reserved_id(&profile.id) {
            return false;
        }
        self.rename = Some(profile.name.clone());
        self.clear_confirm_delete();
        self.status_notice = None;
        true
    }

    pub fn cancel_rename(&mut self) {
        self.rename = None;
    }

    pub fn is_confirming_delete(&self, id: &str) -> bool {
        self.confirm_delete
            .as_ref()
            .is_some_and(|(pending, _)| pending.eq_ignore_ascii_case(id))
    }

    pub fn confirm_delete_ready(&self, id: &str, now_ms: u64) -> bool {
        self.confirm_delete
            .as_ref()
            .is_some_and(|(pending, armed)| {
                pending.eq_ignore_ascii_case(id) && now_ms.saturating_sub(*armed) >= 350
            })
    }

    pub fn arm_confirm_delete(&mut self, id: String, now_ms: u64) {
        self.confirm_delete = Some((id, now_ms));
    }

    pub fn clear_confirm_delete(&mut self) {
        if self.confirm_delete.take().is_some() {
            self.status_notice = None;
        }
    }

    pub fn status_notice(&self) -> Option<&str> {
        self.status_notice.as_deref()
    }
    pub fn set_status_notice(&mut self, notice: Option<String>) {
        self.status_notice = notice;
    }

    /// Show the value this profile would use. Inherited settings revert to the
    /// player's saved value when leaving an active profile with an override.
    pub fn setting_value(
        &self,
        spec: &SettingSpec,
        options: &RetailOptionsProfile,
        session: &SessionOptions,
    ) -> SettingValue {
        let Some(profile) = self.editing() else {
            return spec.default.to_value();
        };
        let active = self.is_active(options);
        if active || profile.settings.contains_key(spec.key) {
            return displayed_setting_value(profile, active, spec, options, session);
        }
        if self.baseline.applied_keys.contains(spec.key)
            || self.profiles.iter().any(|p| {
                p.id.eq_ignore_ascii_case(options.active_profile_id())
                    && p.settings.contains_key(spec.key)
            })
        {
            return self
                .baseline
                .settings
                .get(spec.key)
                .cloned()
                .unwrap_or_else(|| spec.default.to_value());
        }
        read_live_setting(spec.key, options, session).unwrap_or_else(|| spec.default.to_value())
    }

    /// Construct a draft for one cell. The list continues to show the last
    /// saved profile until the caller has persisted this change.
    pub fn draft_edit(
        &self,
        row: usize,
        edit: ProfileEdit,
        options: &RetailOptionsProfile,
        session: &SessionOptions,
    ) -> Option<(PlayProfile, EditChange)> {
        let row = *self.rows().get(row)?;
        let mut profile = self.editing()?.clone();
        let change = if edit == ProfileEdit::Visibility {
            let plan = profile_menu_plan(&profile);
            match row {
                ProfileRow::Group(groups) => {
                    let show = !groups.iter().all(|&group| plan.shows_group(group));
                    for &group in groups {
                        profile.visible.set_group_visible(group, show);
                    }
                }
                ProfileRow::Control(element, _) => {
                    profile
                        .visible
                        .set_element_visible(element, !plan.shows(element));
                }
                _ => return None,
            }
            if profile_menu_plan(&profile) == plan {
                return None;
            }
            EditChange::VisibilityOnly
        } else {
            let spec = row.setting()?;
            let current = self.setting_value(spec, options, session);
            if edit == ProfileEdit::Reset {
                if !profile.settings.contains_key(spec.key)
                    && (!self.is_active(options) || current == spec.default.to_value())
                {
                    return None;
                }
                EditChange::UnsetSetting { key: spec.key }
            } else {
                let value = if edit == ProfileEdit::Next {
                    cycle_setting_value(spec, &current)
                } else {
                    cycle_setting_value_backward(spec, &current)
                };
                EditChange::SetSetting {
                    key: spec.key,
                    value,
                }
            }
        };
        Some((profile, change))
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::util::play_profiles::{
        ADVANCED_PROFILE_ID, DEFAULT_PROFILE_ID, OptionsControlKey, SkirmishControlKey,
        setting_spec,
    };

    #[test]
    fn one_editor_covers_each_menu_location_and_each_portable_setting_once() {
        let options = RetailOptionsProfile::default();
        let mut editor = PlayProfiles::default();
        editor.open(None, None, &options, PlayProfilesReturn::Options);
        assert!(editor.is_open() && editor.is_active(&options));
        assert_eq!(editor.editing().unwrap().id, DEFAULT_PROFILE_ID);
        for element in UiElement::ALL {
            assert_eq!(
                editor
                    .rows()
                    .iter()
                    .filter(|row| matches!(row, ProfileRow::Control(e,_) if *e == element))
                    .count(),
                1,
                "{element:?}"
            );
        }
        const INI_ONLY: [&str; 4] = [
            "CommanderFeedback",
            "CustomEndGameBanner",
            "CustomEndGameScore",
            "CustomEndGameMovie",
        ];
        for spec in SETTING_SPECS {
            assert_eq!(
                editor
                    .rows()
                    .iter()
                    .filter(|row| row.setting() == Some(spec))
                    .count(),
                usize::from(!INI_ONLY.contains(&spec.key)),
                "{}",
                spec.key
            );
        }
        for item in editor.rows() {
            if let ProfileRow::Control(UiElement::Rule(key), spec) = *item {
                assert_eq!(spec.and_then(|s| s.skirmish_control), Some(key));
            }
        }
        assert_eq!(
            control_setting(UiElement::Options(OptionsControlKey::YrOriginalStyle)),
            setting_spec("YROriginalStyle")
        );
        assert!(
            control_setting(UiElement::Options(
                OptionsControlKey::BuildingProductionQueue
            ))
            .is_none()
        );
        assert_eq!(
            control_setting(UiElement::Rule(SkirmishControlKey::BuildingProductionQueue)),
            setting_spec("BuildingProductionQueue")
        );
        assert!(!editor.begin_rename());
        editor.select(1);
        assert!(!editor.begin_rename());
        editor.select(usize::MAX);
        assert_eq!(editor.editing().unwrap().id, ADVANCED_PROFILE_ID);
        assert!(!editor.is_active(&options));
        assert_eq!(options.active_profile_id(), DEFAULT_PROFILE_ID);
        editor.close();
        assert!(!editor.is_open());
        assert!(editor.rows().is_empty());
    }

    #[test]
    fn every_group_count_and_bulk_action_match_exactly_the_rows_below_it() {
        let options = RetailOptionsProfile::default();
        let mut editor = PlayProfiles::default();
        editor.open(None, None, &options, PlayProfilesReturn::Options);
        for (index, item) in editor.rows().iter().enumerate() {
            let ProfileRow::Group(groups) = item else {
                continue;
            };
            let elements: Vec<_> = editor.rows()[index + 1..]
                .iter()
                .take_while(|r| !r.is_heading())
                .map(|&row| match row {
                    ProfileRow::Control(element, _) => element,
                    _ => panic!("expected a menu control"),
                })
                .collect();
            assert_eq!(
                groups
                    .iter()
                    .flat_map(|g| g.elements())
                    .copied()
                    .collect::<Vec<_>>(),
                elements
            );
            let (draft, _) = editor
                .draft_edit(
                    index,
                    ProfileEdit::Visibility,
                    &options,
                    &SessionOptions::default(),
                )
                .unwrap();
            let plan = profile_menu_plan(&draft);
            for element in UiElement::ALL {
                let always_shown =
                    profile_menu_plan(&PlayProfile::default_profile()).shows(element);
                assert_eq!(
                    plan.shows(element),
                    always_shown || elements.contains(&element)
                );
            }
        }
    }

    #[test]
    fn a_single_rule_has_independent_menu_and_value_edits() {
        let options = RetailOptionsProfile::default();
        let session = SessionOptions::default();
        let mut editor = PlayProfiles::default();
        editor.open(None, None, &options, PlayProfilesReturn::Skirmish);
        editor.select(1);
        editor.set_search("fogofwar".into(), str::to_owned);
        let fog = UiElement::Rule(SkirmishControlKey::FogOfWar);
        assert_eq!(
            editor.rows(),
            &[ProfileRow::Control(fog, setting_spec("FogOfWar"))]
        );
        let original = editor.editing().unwrap().clone();
        let (draft, change) = editor
            .draft_edit(0, ProfileEdit::Visibility, &options, &session)
            .unwrap();
        assert_eq!(change, EditChange::VisibilityOnly);
        assert!(draft.settings.is_empty());
        assert!(!profile_menu_plan(&draft).shows(fog));
        assert!(profile_menu_plan(&draft).shows(UiElement::Rule(SkirmishControlKey::Bases)));
        let (draft, change) = editor
            .draft_edit(0, ProfileEdit::Next, &options, &session)
            .unwrap();
        assert!(matches!(
            change,
            EditChange::SetSetting {
                key: "FogOfWar",
                ..
            }
        ));
        assert_eq!(draft.visible, original.visible);
        assert_eq!(editor.editing(), Some(&original));
        assert!(
            editor
                .draft_edit(1, ProfileEdit::Next, &options, &session)
                .is_none()
        );
        editor.select(0);
        assert_eq!(editor.rows().len(), 1);
        assert_eq!(editor.search(), "fogofwar");
    }

    #[test]
    fn searching_includes_translated_names_and_only_complete_group_actions() {
        let mut editor = PlayProfiles::default();
        let options = RetailOptionsProfile::default();
        let session = SessionOptions::default();
        editor.open(None, None, &options, PlayProfilesReturn::Options);
        editor.set_search("  НАСТРОЙКИ  ".into(), |key| match key {
            "VERA:MenuGroupMatchOptions" => "Настройки боя".into(),
            _ => key.to_owned(),
        });
        let group = FeatureGroup::MatchOptions;
        assert_eq!(
            editor.rows()[0],
            ProfileRow::Group(&[FeatureGroup::MatchOptions])
        );
        assert_eq!(editor.rows().len(), 1 + group.elements().len());
        let (draft, change) = editor
            .draft_edit(0, ProfileEdit::Visibility, &options, &session)
            .unwrap();
        assert!(profile_menu_plan(&draft).shows_group(group));
        assert_eq!(change, EditChange::VisibilityOnly);
        assert!(
            editor
                .draft_edit(0, ProfileEdit::Next, &options, &session)
                .is_none()
        );
        editor.set_search("crate".into(), str::to_owned);
        // UpgradeCrateLimit, ExtraUpgradeCrates, then the three crate economy sliders.
        assert_eq!(editor.rows().len(), 5);
        assert!(editor.rows().iter().all(|row| !row.is_heading()));
        editor.set_search("MinimapBeacons".into(), str::to_owned);
        assert_eq!(editor.rows().len(), 1);
        assert!(
            editor
                .draft_edit(0, ProfileEdit::Visibility, &options, &session)
                .is_none()
        );
        editor.set_search("nothing matching this".into(), str::to_owned);
        assert!(editor.rows().is_empty());
        editor.set_search("  ".into(), str::to_owned);
        assert_eq!(editor.rows(), profile_rows());
        editor.set_search("fogofwar".into(), str::to_owned);
        assert_eq!(editor.rows().len(), 1);
        editor.set_search(String::new(), str::to_owned);
        assert_eq!(editor.rows(), profile_rows());
    }

    #[test]
    fn global_preferences_only_offer_visibility_in_the_editor() {
        use OptionsControlKey::*;
        let options = RetailOptionsProfile::default();
        let session = SessionOptions::default();
        let mut editor = PlayProfiles::default();
        editor.open(None, None, &options, PlayProfilesReturn::Options);
        for key in [
            RightClickOrders,
            MouseWheelZoom,
            ScrollWheelQueue,
            ShiftQueue,
            WideMainMenu,
        ] {
            let element = UiElement::Options(key);
            editor.set_search(key.as_str().into(), str::to_owned);
            assert_eq!(editor.rows(), &[ProfileRow::Control(element, None)]);
            for index in 0..=1 {
                editor.select(index);
                for edit in [ProfileEdit::Next, ProfileEdit::Previous, ProfileEdit::Reset] {
                    assert!(editor.draft_edit(0, edit, &options, &session).is_none());
                }
                let (draft, change) = editor
                    .draft_edit(0, ProfileEdit::Visibility, &options, &session)
                    .unwrap();
                assert_eq!(change, EditChange::VisibilityOnly);
                assert!(draft.settings.is_empty());
                assert_eq!(profile_menu_plan(&draft).shows(element), index == 0);
            }
        }
    }

    #[test]
    fn inactive_values_preview_the_personal_baseline_and_respect_explicit_settings() {
        let mut editor = PlayProfiles::default();
        let mut options = RetailOptionsProfile::default();
        let session = SessionOptions::default();
        options.tick_box(
            crate::ui::main_menu_dialogs::options::LauncherCheckboxId::MinimapBeacons,
            true,
        );
        editor.open(None, None, &options, PlayProfilesReturn::Options);
        let spec = setting_spec("MinimapBeacons").unwrap();
        let mut copy = editor
            .editing()
            .unwrap()
            .duplicate_as("Personal", "personal".to_owned());
        editor.profiles.push(copy.clone());
        editor.select(2);
        assert_eq!(
            editor.setting_value(spec, &options, &session),
            SettingValue::Bool(true)
        );
        editor.baseline.applied_keys.insert(spec.key.into());
        editor
            .baseline
            .settings
            .insert(spec.key.into(), SettingValue::Bool(false));
        assert_eq!(
            editor.setting_value(spec, &options, &session),
            SettingValue::Bool(false)
        );
        copy.settings
            .insert(spec.key.into(), SettingValue::Bool(true));
        editor.profiles[2] = copy;
        assert_eq!(
            editor.setting_value(spec, &options, &session),
            SettingValue::Bool(true)
        );
        editor.set_search(spec.key.into(), str::to_owned);
        let (_, edit) = editor
            .draft_edit(0, ProfileEdit::Next, &options, &session)
            .unwrap();
        assert_eq!(
            edit,
            EditChange::SetSetting {
                key: spec.key,
                value: SettingValue::Bool(false)
            }
        );
        let (_, edit) = editor
            .draft_edit(0, ProfileEdit::Reset, &options, &session)
            .unwrap();
        assert_eq!(edit, EditChange::UnsetSetting { key: spec.key });
        assert!(editor.begin_rename());
        assert_eq!(editor.edit_text(), "Personal");
        editor.set_rename_draft("Draft".to_owned());
        editor.cancel_rename();
        assert_eq!(editor.edit_text(), spec.key);
        editor.arm_confirm_delete("personal".to_owned(), 1000);
        assert!(!editor.confirm_delete_ready("personal", 1100));
        assert!(editor.confirm_delete_ready("personal", 1400));
        editor.select(0);
        assert!(!editor.is_confirming_delete("personal"));
    }

    #[test]
    fn shipped_profile_can_be_inspected_without_changing_the_active_profile() {
        let mut editor = PlayProfiles::default();
        let options = RetailOptionsProfile::default();
        let shipped =
            PlayProfile::from_mod_json_bytes(br#"{"version":1,"name":"Custom mod"}"#, "Custom mod")
                .unwrap();
        let context = ActiveModProfile::new("CustomMod", Some(shipped));
        editor.open(None, Some(&context), &options, PlayProfilesReturn::Skirmish);
        assert_eq!(editor.selected_index(), 1);
        editor.select(0);
        assert!(!editor.is_active(&options));
        assert!(!editor.begin_rename());
        assert_eq!(editor.return_to(), PlayProfilesReturn::Skirmish);
        assert_eq!(editor.profiles().len(), 3);
    }
}
