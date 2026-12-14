//! Portable Play Profiles: VS Code-style switchable settings, pinned menu
//! controls, and optional `veraui.ini` HUD layout overlays.
//!
//! Profiles live under `<settings_dir>/PlayProfiles/<slug>.veraprofile.json`
//! and can also be exchanged as compact `VP1-…` share codes. Only explicitly
//! allowlisted portable gameplay and UI keys enter a profile; machine-local
//! paths, credentials, display/audio hardware picks, language, mod selection,
//! and keybindings stay global in `VERA.INI` / `Account.json`.
//!
//! ## Dependency rules
//! - Part of `util/` — no dependencies on other game modules.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(
        clippy::unwrap_used,
        clippy::expect_used,
        clippy::panic,
        clippy::unreachable
    )
)]

use std::collections::{BTreeMap, BTreeSet};
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::util::base64::{base64_decode, base64_encode};

/// Current portable profile JSON format version.
pub const FORMAT_VERSION: u32 = 1;

/// Subfolder inside `<settings_dir>` holding custom `.veraprofile.json` files.
/// Kept distinct from `Profiles/`, which holds portable `VERA.INI` install links.
pub const PROFILES_DIR_NAME: &str = "PlayProfiles";

/// File extension for exported and saved play profiles.
pub const FILE_EXTENSION: &str = ".veraprofile.json";

/// Optional Play Profile file shipped at the top level of a mod folder
/// (`Mods/<YourMod>/veraprofile.json`).
pub const MOD_PROFILE_FILE_NAME: &str = "veraprofile.json";

/// Prefix for compact clipboard share codes (`VP1-…`).
pub const SHARE_CODE_PREFIX: &str = "VP1-";

/// Maximum accepted raw JSON size (on disk or after share-code inflation).
pub const MAX_PROFILE_BYTES: usize = 128 * 1024;

/// Maximum accepted embedded `veraui.ini` HUD layout size.
pub const MAX_HUD_LAYOUT_BYTES: usize = 64 * 1024;

/// Maximum number of per-superweapon limit overrides accepted in one profile.
pub const MAX_SUPERWEAPON_LIMIT_ENTRIES: usize = 64;

/// Maximum per-superweapon build limit value (`rules::personal_rules::SUPERWEAPON_LIMIT_MAX`).
pub const MAX_SUPERWEAPON_LIMIT_VALUE: u8 = 20;

/// Maximum superweapon INI section name length in ASCII bytes.
const MAX_SUPERWEAPON_KEY_CHARS: usize = 32;

/// Maximum accepted share-code string length in bytes.
pub const MAX_SHARE_CODE_CHARS: usize = 16 * 1024;

/// Maximum profile display name length in Unicode scalar values.
pub const MAX_NAME_CHARS: usize = 48;

/// Maximum profile description length in Unicode scalar values.
pub const MAX_DESCRIPTION_CHARS: usize = 240;

/// Maximum profile author length in Unicode scalar values.
pub const MAX_AUTHOR_CHARS: usize = 48;

/// Built-in writable default profile identifier.
pub const DEFAULT_PROFILE_ID: &str = "default";

/// Built-in read-only Classic YR preset identifier.
pub const CLASSIC_YR_PROFILE_ID: &str = "classic-yr";

/// Built-in read-only Skirmish Sandbox preset identifier.
pub const SKIRMISH_SANDBOX_PROFILE_ID: &str = "skirmish-sandbox";

/// Reserved read-only identifier for the active mod's shipped `veraprofile.json`.
pub const MOD_PROFILE_ID: &str = "mod-default";

/// Maximum length in Unicode scalar values of a remembered mod folder key.
const MAX_MOD_CONTEXT_KEY_CHARS: usize = 128;

/// Maximum number of per-mod remembered profile entries kept in `_baseline.json`.
const MAX_REMEMBERED_MOD_PROFILES: usize = 256;

/// Read-only active mod context for Play Profiles during a launch.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ActiveModProfile {
    /// Normalized lowercase folder name of the active mod (`ActiveMod::folder`).
    pub mod_folder: String,
    /// Optional validated Play Profile shipped in `<mod_dir>/veraprofile.json`.
    pub shipped_profile: Option<PlayProfile>,
}

impl ActiveModProfile {
    /// Normalize a mod folder name into a bounded, case-folded lookup key.
    pub fn normalize_mod_folder(folder: &str) -> String {
        sanitize_line(folder, MAX_MOD_CONTEXT_KEY_CHARS).to_ascii_lowercase()
    }

    pub fn new(folder: &str, shipped_profile: Option<PlayProfile>) -> Self {
        Self {
            mod_folder: Self::normalize_mod_folder(folder),
            shipped_profile,
        }
    }
}

/// High-level group in the Customize Profile checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingCategory {
    SkirmishRules,
    HudAndWidgets,
    Visuals,
    Controls,
}

impl SettingCategory {
    pub const ALL: [Self; 4] = [
        Self::SkirmishRules,
        Self::HudAndWidgets,
        Self::Visuals,
        Self::Controls,
    ];

    /// Translation key for the category tab caption.
    pub const fn label_key(self) -> &'static str {
        match self {
            Self::SkirmishRules => "VERA:ProfileCategorySkirmish",
            Self::HudAndWidgets => "VERA:ProfileCategoryHud",
            Self::Visuals => "VERA:ProfileCategoryVisuals",
            Self::Controls => "VERA:ProfileCategoryControls",
        }
    }
}

/// Whether a setting affects only this player's screen/input or match rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingScope {
    /// Local presentation or input convenience; works in every game including online.
    Local,
    /// Gameplay rule; applies in offline Skirmish / custom rooms (Quick Match & standard rooms stay standardized).
    Skirmish,
}

/// Controls that can be pinned/shown inside the Skirmish Game Options popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SkirmishControlKey {
    SuperweaponLimit,
    TechLevel,
    UpgradeCrateLimit,
    Bases,
    FogOfWar,
    MultiEngineer,
    HarvesterTruce,
    NoHarvesterAutoAttack,
    TerrainDeformation,
    SkirmishCheats,
    ExtraUpgradeCrates,
    FixOriginalBugs,
    Pathfinding,
    OriginalAi,
    BuildingProductionQueue,
    AutoRepair,
}

impl SkirmishControlKey {
    /// Every control Skirmish Game Options knows how to display, in canonical order.
    pub const ALL: [Self; 16] = [
        Self::SuperweaponLimit,
        Self::TechLevel,
        Self::UpgradeCrateLimit,
        Self::Bases,
        Self::FogOfWar,
        Self::MultiEngineer,
        Self::HarvesterTruce,
        Self::NoHarvesterAutoAttack,
        Self::TerrainDeformation,
        Self::SkirmishCheats,
        Self::ExtraUpgradeCrates,
        Self::FixOriginalBugs,
        Self::Pathfinding,
        Self::OriginalAi,
        Self::BuildingProductionQueue,
        Self::AutoRepair,
    ];

    /// Controls shown by default in Skirmish Game Options: four everyday
    /// Skirmish checkboxes on a single clean page (no sliders or pagination).
    /// Sandbox and power-user controls live in `Skirmish Sandbox`, `Classic YR`,
    /// or Profiles → Customize → Skirmish Menu, and any non-default live rule
    /// surfaces automatically.
    pub const DEFAULT_VISIBLE: [Self; 4] = [
        Self::Bases,
        Self::FogOfWar,
        Self::MultiEngineer,
        Self::HarvesterTruce,
    ];

    /// Compact retail-only Skirmish controls for the Classic YR starter preset.
    pub const CLASSIC_VISIBLE: [Self; 5] = [
        Self::Bases,
        Self::FogOfWar,
        Self::MultiEngineer,
        Self::HarvesterTruce,
        Self::Pathfinding,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SuperweaponLimit => "SuperweaponLimit",
            Self::TechLevel => "TechLevel",
            Self::UpgradeCrateLimit => "UpgradeCrateLimit",
            Self::Bases => "Bases",
            Self::FogOfWar => "FogOfWar",
            Self::MultiEngineer => "MultiEngineer",
            Self::HarvesterTruce => "HarvesterTruce",
            Self::NoHarvesterAutoAttack => "NoHarvesterAutoAttack",
            Self::TerrainDeformation => "TerrainDeformation",
            Self::SkirmishCheats => "SkirmishCheats",
            Self::ExtraUpgradeCrates => "ExtraUpgradeCrates",
            Self::FixOriginalBugs => "FixOriginalBugs",
            Self::Pathfinding => "Pathfinding",
            Self::OriginalAi => "OriginalAI",
            Self::BuildingProductionQueue => "BuildingProductionQueue",
            Self::AutoRepair => "AutoRepair",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        let trimmed = token.trim();
        Self::ALL
            .into_iter()
            .find(|key| key.as_str().eq_ignore_ascii_case(trimmed))
    }

    pub const fn is_slider(self) -> bool {
        matches!(
            self,
            Self::SuperweaponLimit | Self::TechLevel | Self::UpgradeCrateLimit
        )
    }
}

/// Optional Main Menu → Options pages and controls controlled by a Play
/// Profile's `visible.options_menu` allowlist.
///
/// Core display/audio/retail controls on the main Options screen, `Language`
/// and `Check for Updates` on `General`, and the essential rail buttons
/// (`Keyboard`, `General`, `Profiles`, `Mods`, `Main Menu`) always stay
/// accessible so no profile can trap a player.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OptionsControlKey {
    /// Optional right-rail `Enhancements` page.
    EnhancementsPage,
    /// Optional right-rail `Experimental` page.
    ExperimentalPage,
    /// Optional right-rail `Extensions` page.
    ExtensionsPage,
    /// `Original 4:3 Shape` checkbox on the main Options screen.
    OriginalShape,
    /// `Smooth unit movement` checkbox on the main Options & General screens.
    RenderInterpolation,
    /// `Shift-Click Batch Queue` checkbox on the main Options screen.
    ShiftQueue,
    /// `Building Production Queue` checkbox on the main Options screen.
    BuildingProductionQueue,
    /// `Font` selector on the `General` page.
    Font,
    /// `HD Art` selector on the `General` page.
    HdLook,
    /// `Original YR Style` checkbox on the `General` page.
    YrOriginalStyle,
    /// `Widescreen Menus` checkbox on the `General` page.
    WideMainMenu,
    /// `Smooth Online Menus` checkbox on the `General` page.
    SmoothOnlineMenus,
    /// `HD Map Previews` checkbox on the `General` page.
    HdMapPreviews,
    /// `VERA Icon` checkbox on the `General` page.
    VeraIcon,
    /// `Skip Intro` checkbox on the `General` page.
    SkipIntro,
    /// `Show String Keys` checkbox on the `General` page.
    ShowStringKeys,
}

impl OptionsControlKey {
    /// Canonical list of all optional Main Menu → Options pages and controls.
    pub const ALL: [Self; 16] = [
        Self::EnhancementsPage,
        Self::ExperimentalPage,
        Self::ExtensionsPage,
        Self::OriginalShape,
        Self::RenderInterpolation,
        Self::ShiftQueue,
        Self::BuildingProductionQueue,
        Self::Font,
        Self::HdLook,
        Self::YrOriginalStyle,
        Self::WideMainMenu,
        Self::SmoothOnlineMenus,
        Self::HdMapPreviews,
        Self::VeraIcon,
        Self::SkipIntro,
        Self::ShowStringKeys,
    ];

    /// Optional Main Menu → Options items shown on `Default`: none, keeping the
    /// starter Options menu uncluttered for beginners (core Display/Game/UI/Audio,
    /// Keyboard, General with Language + Check for Updates, Profiles, Mods, Back).
    pub const DEFAULT_VISIBLE: [Self; 0] = [];

    /// Optional Main Menu → Options items shown on `Classic YR`: classic display
    /// and original style toggles without VERA's advanced subpages.
    pub const CLASSIC_VISIBLE: [Self; 3] = [
        Self::OriginalShape,
        Self::RenderInterpolation,
        Self::YrOriginalStyle,
    ];

    pub const fn bit(self) -> u32 {
        1u32 << (self as u32)
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::EnhancementsPage => "EnhancementsPage",
            Self::ExperimentalPage => "ExperimentalPage",
            Self::ExtensionsPage => "ExtensionsPage",
            Self::OriginalShape => "OriginalShape",
            Self::RenderInterpolation => "RenderInterpolation",
            Self::ShiftQueue => "ShiftQueue",
            Self::BuildingProductionQueue => "BuildingProductionQueue",
            Self::Font => "Font",
            Self::HdLook => "HdLook",
            Self::YrOriginalStyle => "YrOriginalStyle",
            Self::WideMainMenu => "WideMainMenu",
            Self::SmoothOnlineMenus => "SmoothOnlineMenus",
            Self::HdMapPreviews => "HdMapPreviews",
            Self::VeraIcon => "VeraIcon",
            Self::SkipIntro => "SkipIntro",
            Self::ShowStringKeys => "ShowStringKeys",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        let trimmed = token.trim();
        Self::ALL
            .into_iter()
            .find(|key| key.as_str().eq_ignore_ascii_case(trimmed))
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::EnhancementsPage => "VERA:Enhancements",
            Self::ExperimentalPage => "VERA:Experimental",
            Self::ExtensionsPage => "VERA:ExtensionsOptions",
            Self::OriginalShape => "VERA:OriginalShape",
            Self::RenderInterpolation => "VERA:RenderInterpolation",
            Self::ShiftQueue => "VERA:ShiftQueue",
            Self::BuildingProductionQueue => "VERA:BuildingProductionQueue",
            Self::Font => "VERA:Font",
            Self::HdLook => "VERA:HdLook",
            Self::YrOriginalStyle => "VERA:YrOriginalStyle",
            Self::WideMainMenu => "VERA:WideMainMenu",
            Self::SmoothOnlineMenus => "VERA:SmoothOnlineMenus",
            Self::HdMapPreviews => "VERA:HdMapPreviews",
            Self::VeraIcon => "VERA:VeraIcon",
            Self::SkipIntro => "VERA:SkipIntro",
            Self::ShowStringKeys => "VERA:ShowStringKeys",
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::EnhancementsPage => "VERA:EnhancementsHelp",
            Self::ExperimentalPage => "VERA:ExperimentalHelp",
            Self::ExtensionsPage => "VERA:ExtensionsOptionsHelp",
            Self::OriginalShape => "VERA:OriginalShapeHelp",
            Self::RenderInterpolation => "VERA:RenderInterpolationHelp",
            Self::ShiftQueue => "VERA:ShiftQueueHelp",
            Self::BuildingProductionQueue => "VERA:BuildingProductionQueueHelp",
            Self::Font => "VERA:FontHelp",
            Self::HdLook => "VERA:HdLookHelp",
            Self::YrOriginalStyle => "VERA:YrOriginalStyleHelp",
            Self::WideMainMenu => "VERA:WideMainMenuHelp",
            Self::SmoothOnlineMenus => "VERA:SmoothOnlineMenusHelp",
            Self::HdMapPreviews => "VERA:HdMapPreviewsHelp",
            Self::VeraIcon => "VERA:VeraIconHelp",
            Self::SkipIntro => "VERA:SkipIntroHelp",
            Self::ShowStringKeys => "VERA:ShowStringKeysHelp",
        }
    }
}

/// Compact bitset of visible [`OptionsControlKey`] items for Main Menu → Options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OptionsMenuVisibility(u32);

impl Default for OptionsMenuVisibility {
    fn default() -> Self {
        Self::default_visible()
    }
}

impl OptionsMenuVisibility {
    pub const fn empty() -> Self {
        Self(0)
    }

    pub const fn default_visible() -> Self {
        Self::from_slice(&OptionsControlKey::DEFAULT_VISIBLE)
    }

    pub const fn classic_visible() -> Self {
        Self::from_slice(&OptionsControlKey::CLASSIC_VISIBLE)
    }

    pub const fn all() -> Self {
        Self::from_slice(&OptionsControlKey::ALL)
    }

    pub const fn from_slice(mut keys: &[OptionsControlKey]) -> Self {
        let mut bits = 0u32;
        while let [first, rest @ ..] = keys {
            bits |= first.bit();
            keys = rest;
        }
        Self(bits)
    }

    pub const fn contains(self, key: OptionsControlKey) -> bool {
        (self.0 & key.bit()) != 0
    }

    pub fn insert(&mut self, key: OptionsControlKey) {
        self.0 |= key.bit();
    }

    pub const fn with(self, key: OptionsControlKey) -> Self {
        Self(self.0 | key.bit())
    }

    pub const fn union(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Number of optional right-rail subpage buttons (`Enhancements`,
    /// `Experimental`, `Extensions`) currently shown on `LauncherMain`.
    pub const fn optional_subpage_count(self) -> u32 {
        self.contains(OptionsControlKey::EnhancementsPage) as u32
            + self.contains(OptionsControlKey::ExperimentalPage) as u32
            + self.contains(OptionsControlKey::ExtensionsPage) as u32
    }
}

/// Map a portable setting key from [`SETTING_SPECS`] to the optional Main Menu
/// → Options control or subpage that hosts it, if any.
pub fn options_control_for_setting(key: &str) -> Option<OptionsControlKey> {
    use OptionsControlKey as O;
    match key {
        "OriginalShape" => Some(O::OriginalShape),
        "RenderInterpolation" => Some(O::RenderInterpolation),
        "ShiftQueue" => Some(O::ShiftQueue),
        "BuildingProductionQueue" => Some(O::BuildingProductionQueue),
        "YROriginalStyle" => Some(O::YrOriginalStyle),
        "WideMainMenu" => Some(O::WideMainMenu),
        "SmoothOnlineMenus" => Some(O::SmoothOnlineMenus),
        "HdMapPreviews" => Some(O::HdMapPreviews),
        "Sidebar"
        | "SidebarColumns"
        | "HealthBars"
        | "ColorVisionMode"
        | "HouseColorStrength"
        | "AutoRepair"
        | "RightClickOrders"
        | "HdRadar"
        | "MinimapBeacons"
        | "CompactSuperTimers"
        | "MouseWheelZoom"
        | "DetailedEvaText"
        | "GroupedSuperTimers"
        | "ConvenienceHelp"
        | "ScrollWheelQueue"
        | "SkirmishCheats" => Some(O::EnhancementsPage),
        "SmoothSidebar"
        | "ExperimentalMaster"
        | "SidebarSixTabs"
        | "PerFactoryQueues"
        | "LeftSupportPowerBar"
        | "LeftSupportPowerLayout"
        | "LeftSupportPowerScale"
        | "LeftSupportPowerNumbers"
        | "BuildPerimeter" => Some(O::ExperimentalPage),
        "CommanderFeedback"
        | "CustomEndGameBanner"
        | "CustomEndGameScore"
        | "CustomEndGameMovie"
        | "OriginalAI" => Some(O::ExtensionsPage),
        _ => None,
    }
}

/// Allowed value domain of a portable setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingKind {
    Bool,
    /// Inclusive integer range (`min..=max`).
    Int { min: i32, max: i32 },
    /// `0` (Off) or an inclusive range (`min..=max`). Values below `min` collapse to `0`.
    OffOrRange { min: i32, max: i32 },
    /// `0` (Off) or `2..=(1 << max_exp)` (displayed as powers of two on sliders).
    Pow2OrOff { max_exp: u8 },
    /// Fixed set of canonical choice tokens.
    Choice { options: &'static [&'static str] },
}

/// Const-compatible default value for [`SettingSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SettingDefault {
    Bool(bool),
    Int(i32),
    Choice(&'static str),
}

impl SettingDefault {
    pub fn to_value(self) -> SettingValue {
        match self {
            Self::Bool(v) => SettingValue::Bool(v),
            Self::Int(v) => SettingValue::Int(v),
            Self::Choice(v) => SettingValue::Choice(v.to_owned()),
        }
    }
}

/// Dynamic typed setting value stored inside a [`PlayProfile`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    Bool(bool),
    Int(i32),
    Choice(String),
}

impl SettingValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Self::Bool(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_int(&self) -> Option<i32> {
        match self {
            Self::Int(v) => Some(*v),
            _ => None,
        }
    }

    pub fn as_choice(&self) -> Option<&str> {
        match self {
            Self::Choice(v) => Some(v.as_str()),
            _ => None,
        }
    }
}

/// Canonical metadata for one allowlisted portable setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingSpec {
    pub key: &'static str,
    pub label_key: &'static str,
    pub help_key: &'static str,
    pub category: SettingCategory,
    pub scope: SettingScope,
    pub kind: SettingKind,
    pub default: SettingDefault,
    /// If `Some`, this setting can be pinned/unpinned in Skirmish Game Options.
    pub skirmish_control: Option<SkirmishControlKey>,
}

const SIDEBAR_OPTIONS: &[&str] = &["Normal", "Large", "XL"];
const HEALTH_BARS_OPTIONS: &[&str] = &["Original", "AllUnits", "AllUnitsNotFull"];
const COLOR_VISION_OPTIONS: &[&str] = &[
    "Off",
    "Generic",
    "Deuteranopia",
    "Protanopia",
    "Tritanopia",
];
const LEFT_SW_LAYOUT_OPTIONS: &[&str] = &["split", "flow"];
const LEFT_SW_SCALE_OPTIONS: &[&str] = &["75", "100"];

/// Canonical allowlist of every portable setting a Play Profile may store.
///
/// Machine-local paths, online credentials, display/audio hardware picks,
/// interface language, mod selection, and keyboard bindings are intentionally
/// omitted so shared profiles are always safe to import.
pub const SETTING_SPECS: &[SettingSpec] = &[
    // --- Skirmish / Gameplay rules ---
    SettingSpec {
        key: "SuperweaponLimit",
        label_key: "VERA:SuperweaponLimit",
        help_key: "VERA:SuperweaponLimitHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::OffOrRange { min: 2, max: 20 },
        default: SettingDefault::Int(0),
        skirmish_control: Some(SkirmishControlKey::SuperweaponLimit),
    },
    SettingSpec {
        key: "TechLevel",
        label_key: "VERA:TechLevel",
        help_key: "VERA:TechLevelHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Int { min: 1, max: 10 },
        default: SettingDefault::Int(10),
        skirmish_control: Some(SkirmishControlKey::TechLevel),
    },
    SettingSpec {
        key: "UpgradeCrateLimit",
        label_key: "VERA:UpgradeCrateLimit",
        help_key: "VERA:UpgradeCrateLimitHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Pow2OrOff { max_exp: 10 },
        default: SettingDefault::Int(0),
        skirmish_control: Some(SkirmishControlKey::UpgradeCrateLimit),
    },
    SettingSpec {
        key: "ExtraUpgradeCrates",
        label_key: "VERA:ExtraUpgradeCrates",
        help_key: "VERA:ExtraUpgradeCratesHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::ExtraUpgradeCrates),
    },
    SettingSpec {
        key: "TerrainDeformation",
        label_key: "VERA:TerrainDeformation",
        help_key: "VERA:TerrainDeformationHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::TerrainDeformation),
    },
    SettingSpec {
        key: "FixOriginalBugs",
        label_key: "VERA:FixOriginalBugs",
        help_key: "VERA:FixOriginalBugsHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::FixOriginalBugs),
    },
    SettingSpec {
        key: "VeraPathfinding",
        label_key: "VERA:Pathfinding",
        help_key: "VERA:PathfindingHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: Some(SkirmishControlKey::Pathfinding),
    },
    SettingSpec {
        key: "Bases",
        label_key: "VERA:Bases",
        help_key: "VERA:BasesHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: Some(SkirmishControlKey::Bases),
    },
    SettingSpec {
        key: "FogOfWar",
        label_key: "VERA:FogOfWar",
        help_key: "VERA:FogOfWarHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::FogOfWar),
    },
    SettingSpec {
        key: "MultiEngineer",
        label_key: "VERA:MultiEngineer",
        help_key: "VERA:MultiEngineerHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::MultiEngineer),
    },
    SettingSpec {
        key: "HarvesterTruce",
        label_key: "VERA:HarvesterTruce",
        help_key: "VERA:HarvesterTruceHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::HarvesterTruce),
    },
    SettingSpec {
        key: "NoHarvesterAutoAttack",
        label_key: "VERA:NoHarvesterAutoAttack",
        help_key: "VERA:NoHarvesterAutoAttackHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::NoHarvesterAutoAttack),
    },
    SettingSpec {
        key: "SkirmishCheats",
        label_key: "VERA:SkirmishCheats",
        help_key: "VERA:SkirmishCheatsHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::SkirmishCheats),
    },
    SettingSpec {
        key: "OriginalAI",
        label_key: "VERA:OriginalAI",
        help_key: "VERA:OriginalAIHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::OriginalAi),
    },
    SettingSpec {
        key: "BuildingProductionQueue",
        label_key: "VERA:BuildingProductionQueue",
        help_key: "VERA:BuildingProductionQueueHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::BuildingProductionQueue),
    },
    SettingSpec {
        key: "AutoRepair",
        label_key: "VERA:AutoRepair",
        help_key: "VERA:AutoRepairHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::AutoRepair),
    },
    // --- HUD & Widgets ---
    SettingSpec {
        key: "Sidebar",
        label_key: "VERA:Sidebar",
        help_key: "VERA:SidebarHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Choice {
            options: SIDEBAR_OPTIONS,
        },
        default: SettingDefault::Choice("Normal"),
        skirmish_control: None,
    },
    SettingSpec {
        key: "SidebarColumns",
        label_key: "VERA:SidebarColumns",
        help_key: "VERA:SidebarColumnsHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Int { min: 2, max: 5 },
        default: SettingDefault::Int(2),
        skirmish_control: None,
    },
    SettingSpec {
        key: "HealthBars",
        label_key: "VERA:HealthBars",
        help_key: "VERA:HealthBarsHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Choice {
            options: HEALTH_BARS_OPTIONS,
        },
        default: SettingDefault::Choice("Original"),
        skirmish_control: None,
    },
    SettingSpec {
        key: "UpgradeSymbols",
        label_key: "VERA:UpgradeSymbols",
        help_key: "VERA:UpgradeSymbolsHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
    SettingSpec {
        key: "HdRadar",
        label_key: "VERA:HdRadar",
        help_key: "VERA:HdRadarHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "SmoothSidebar",
        label_key: "VERA:SmoothSidebar",
        help_key: "VERA:SmoothSidebarHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "CompactSuperTimers",
        label_key: "VERA:CompactSuperTimers",
        help_key: "VERA:CompactSuperTimersHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "GroupedSuperTimers",
        label_key: "VERA:GroupedSuperTimers",
        help_key: "VERA:GroupedSuperTimersHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "SuperweaponBuildingTimers",
        label_key: "VERA:SuperweaponBuildingTimers",
        help_key: "VERA:SuperweaponBuildingTimersHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "DetailedEvaText",
        label_key: "VERA:DetailedEvaText",
        help_key: "VERA:DetailedEvaTextHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "ConvenienceHelp",
        label_key: "VERA:ConvenienceHelp",
        help_key: "VERA:ConvenienceHelpHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "BuildPerimeter",
        label_key: "VERA:BuildPerimeter",
        help_key: "VERA:BuildPerimeterHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
    SettingSpec {
        key: "Tooltips",
        label_key: "GUI:Tooltips",
        help_key: "STT:MainOptCBoxTooltips",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
    SettingSpec {
        key: "UnitActionLines",
        label_key: "GUI:TargetLines",
        help_key: "STT:MainOptCBoxTargetLines",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
    SettingSpec {
        key: "ShowHidden",
        label_key: "GUI:ShowHidden",
        help_key: "STT:MainOptCBoxHidden",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "ExperimentalMaster",
        label_key: "VERA:ExperimentalMaster",
        help_key: "VERA:ExperimentalMasterHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "SidebarSixTabs",
        label_key: "VERA:SidebarSixTabs",
        help_key: "VERA:SidebarSixTabsHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "PerFactoryQueues",
        label_key: "VERA:PerFactoryQueues",
        help_key: "VERA:PerFactoryQueuesHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "LeftSupportPowerBar",
        label_key: "VERA:LeftSupportPowerBar",
        help_key: "VERA:LeftSupportPowerBarHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "LeftSupportPowerLayout",
        label_key: "VERA:LeftSupportPowerLayout",
        help_key: "VERA:LeftSupportPowerLayoutHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Choice {
            options: LEFT_SW_LAYOUT_OPTIONS,
        },
        default: SettingDefault::Choice("split"),
        skirmish_control: None,
    },
    SettingSpec {
        key: "LeftSupportPowerScale",
        label_key: "VERA:LeftSupportPowerScale",
        help_key: "VERA:LeftSupportPowerScaleHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Choice {
            options: LEFT_SW_SCALE_OPTIONS,
        },
        default: SettingDefault::Choice("75"),
        skirmish_control: None,
    },
    SettingSpec {
        key: "LeftSupportPowerNumbers",
        label_key: "VERA:LeftSupportPowerNumbers",
        help_key: "VERA:LeftSupportPowerNumbersHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    // --- Visuals ---
    SettingSpec {
        key: "HouseColorStrength",
        label_key: "VERA:HouseColorStrength",
        help_key: "VERA:HouseColorStrengthHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Int { min: 1, max: 10 },
        default: SettingDefault::Int(1),
        skirmish_control: None,
    },
    SettingSpec {
        key: "ColorVisionMode",
        label_key: "VERA:ColorVision",
        help_key: "VERA:ColorVisionHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Choice {
            options: COLOR_VISION_OPTIONS,
        },
        default: SettingDefault::Choice("Off"),
        skirmish_control: None,
    },
    SettingSpec {
        key: "YROriginalStyle",
        label_key: "VERA:YrOriginalStyle",
        help_key: "VERA:YrOriginalStyleHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "WideMainMenu",
        label_key: "VERA:WideMainMenu",
        help_key: "VERA:WideMainMenuHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "OriginalShape",
        label_key: "VERA:OriginalShape",
        help_key: "VERA:OriginalShapeHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "RenderInterpolation",
        label_key: "VERA:RenderInterpolation",
        help_key: "VERA:RenderInterpolationHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
    SettingSpec {
        key: "SmoothOnlineMenus",
        label_key: "VERA:SmoothOnlineMenus",
        help_key: "VERA:SmoothOnlineMenusHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "HdMapPreviews",
        label_key: "VERA:HdMapPreviews",
        help_key: "VERA:HdMapPreviewsHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
    SettingSpec {
        key: "CommanderFeedback",
        label_key: "VERA:CommanderFeedback",
        help_key: "VERA:CommanderFeedbackHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
    SettingSpec {
        key: "CustomEndGameBanner",
        label_key: "VERA:CustomEndGameBanner",
        help_key: "VERA:CustomEndGameBannerHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "CustomEndGameScore",
        label_key: "VERA:CustomEndGameScore",
        help_key: "VERA:CustomEndGameScoreHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "CustomEndGameMovie",
        label_key: "VERA:CustomEndGameMovie",
        help_key: "VERA:CustomEndGameMovieHelp",
        category: SettingCategory::Visuals,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    // --- Controls ---
    SettingSpec {
        key: "ShiftQueue",
        label_key: "VERA:ShiftQueue",
        help_key: "VERA:ShiftQueueHelp",
        category: SettingCategory::Controls,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "RightClickOrders",
        label_key: "VERA:RightClickOrders",
        help_key: "VERA:RightClickOrdersHelp",
        category: SettingCategory::Controls,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "MinimapBeacons",
        label_key: "VERA:MinimapBeacons",
        help_key: "VERA:MinimapBeaconsHelp",
        category: SettingCategory::Controls,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "MouseWheelZoom",
        label_key: "VERA:MouseWheelZoom",
        help_key: "VERA:MouseWheelZoomHelp",
        category: SettingCategory::Controls,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
    SettingSpec {
        key: "ScrollWheelQueue",
        label_key: "VERA:ScrollWheelQueue",
        help_key: "VERA:ScrollWheelQueueHelp",
        category: SettingCategory::Controls,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: None,
    },
];

/// Look up an allowlisted setting specification by key (case-insensitive).
pub fn setting_spec(key: &str) -> Option<&'static SettingSpec> {
    SETTING_SPECS
        .iter()
        .find(|spec| spec.key.eq_ignore_ascii_case(key))
}

/// Which controls are visible/pinned in menus under this profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VisibleControls {
    /// Ordered Skirmish Game Options controls shown in the popup.
    /// `None` uses [`SkirmishControlKey::DEFAULT_VISIBLE`].
    pub skirmish_game_options: Option<Vec<SkirmishControlKey>>,
    /// Optional Main Menu → Options pages and controls shown by this profile.
    /// `None` uses [`OptionsControlKey::DEFAULT_VISIBLE`].
    pub options_menu: Option<Vec<OptionsControlKey>>,
}

impl VisibleControls {
    /// Effective ordered list of Skirmish Game Options controls.
    pub fn effective_skirmish_game_options(&self) -> Vec<SkirmishControlKey> {
        match &self.skirmish_game_options {
            Some(list) => list.clone(),
            None => SkirmishControlKey::DEFAULT_VISIBLE.to_vec(),
        }
    }

    /// Whether `control` is currently pinned/visible in Skirmish Game Options.
    pub fn shows_skirmish_control(&self, control: SkirmishControlKey) -> bool {
        match &self.skirmish_game_options {
            Some(list) => list.contains(&control),
            None => SkirmishControlKey::DEFAULT_VISIBLE.contains(&control),
        }
    }

    /// Toggle whether `control` is shown in Skirmish Game Options, preserving
    /// any custom ordering already stored on this profile.
    pub fn set_skirmish_control_visible(&mut self, control: SkirmishControlKey, visible: bool) {
        let list = self
            .skirmish_game_options
            .get_or_insert_with(|| SkirmishControlKey::DEFAULT_VISIBLE.to_vec());
        if visible {
            if !list.contains(&control) {
                list.push(control);
            }
        } else {
            list.retain(|each| *each != control);
        }
    }

    /// Effective list of optional Main Menu → Options pages and controls.
    pub fn effective_options_menu(&self) -> Vec<OptionsControlKey> {
        match &self.options_menu {
            Some(list) => list.clone(),
            None => OptionsControlKey::DEFAULT_VISIBLE.to_vec(),
        }
    }

    /// Effective bitset of visible optional Main Menu → Options pages and controls.
    pub fn effective_options_menu_visibility(&self) -> OptionsMenuVisibility {
        match &self.options_menu {
            Some(list) => OptionsMenuVisibility::from_slice(list),
            None => OptionsMenuVisibility::default_visible(),
        }
    }

    /// Whether `control` is currently shown in Main Menu → Options.
    pub fn shows_options_control(&self, control: OptionsControlKey) -> bool {
        match &self.options_menu {
            Some(list) => list.contains(&control),
            None => OptionsControlKey::DEFAULT_VISIBLE.contains(&control),
        }
    }

    /// Toggle whether `control` is shown in Main Menu → Options.
    pub fn set_options_control_visible(&mut self, control: OptionsControlKey, visible: bool) {
        let list = self
            .options_menu
            .get_or_insert_with(|| OptionsControlKey::DEFAULT_VISIBLE.to_vec());
        if visible {
            if !list.contains(&control) {
                list.push(control);
            }
        } else {
            list.retain(|each| *each != control);
        }
    }
}

/// One VERA20k Play Profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayProfile {
    /// Stable filename-safe identifier (`"default"`, `"classic-yr"`, or a custom slug).
    pub id: String,
    /// Human-readable profile name.
    pub name: String,
    /// Optional short description shown in the Profiles list.
    pub description: String,
    /// Optional creator label for shared profiles.
    pub author: String,
    /// True for read-only built-in starter presets (`classic-yr`, `skirmish-sandbox`).
    /// `default` is built-in in discovery but writable like VS Code's Default profile.
    pub built_in_preset: bool,
    /// Sparse allowlisted portable settings explicitly configured by this profile.
    /// Omitted keys are left untouched when activating this profile.
    pub settings: BTreeMap<String, SettingValue>,
    /// Optional per-superweapon build limit overrides (`[VERA] SuperweaponLimits`).
    /// `None` leaves existing overrides untouched; `Some(map)` applies `map` (`{}` clears).
    pub superweapon_limits: Option<BTreeMap<String, u8>>,
    /// Visible/pinned controls configuration.
    pub visible: VisibleControls,
    /// Preserved on JSON round-trip for forward compatibility; v1 does not
    /// silently overwrite `<settings_dir>/veraui.ini`.
    pub hud_layout: Option<String>,
}

/// Errors produced when decoding or encoding external profile files or share codes.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ProfileError {
    #[error("profile exceeds the {MAX_PROFILE_BYTES}-byte limit")]
    TooLarge,
    #[error("profile HUD layout exceeds the {MAX_HUD_LAYOUT_BYTES}-byte limit")]
    HudLayoutTooLarge,
    #[error("profile is too large for a share code; export as a file instead")]
    TooLargeForShareCode,
    #[error("unsupported profile version {0} (expected {FORMAT_VERSION})")]
    UnsupportedVersion(u32),
    #[error("profile JSON is invalid: {0}")]
    InvalidJson(String),
    #[error("profile contains no name or recognized settings")]
    EmptyProfile,
    #[error("share code must start with {SHARE_CODE_PREFIX}")]
    InvalidShareCodePrefix,
    #[error("share code is corrupt or truncated")]
    InvalidShareCodePayload,
    #[error("share code checksum mismatch")]
    ShareCodeChecksumMismatch,
}

#[derive(Debug, Serialize, Deserialize)]
struct WireProfile {
    version: u32,
    #[serde(default)]
    name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    description: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    author: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    settings: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    superweapon_limits: Option<BTreeMap<String, i64>>,
    #[serde(default, skip_serializing_if = "WireVisible::is_empty")]
    visible: WireVisible,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    hud_layout: Option<String>,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct WireVisible {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    skirmish_game_options: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    options_menu: Option<Vec<String>>,
}

impl WireVisible {
    fn is_empty(&self) -> bool {
        self.skirmish_game_options.is_none() && self.options_menu.is_none()
    }
}

/// Whether `id` is one of the read-only built-in or mod-shipped presets.
pub fn is_built_in_preset_id(id: &str) -> bool {
    id.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID)
        || id.eq_ignore_ascii_case(SKIRMISH_SANDBOX_PROFILE_ID)
        || id.eq_ignore_ascii_case(MOD_PROFILE_ID)
}

/// Whether `id` is any reserved built-in identifier (including `default`).
pub fn is_reserved_id(id: &str) -> bool {
    id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) || is_built_in_preset_id(id)
}

fn is_bidi_format_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{061C}' | '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}'
    )
}

/// Truncate and strip control and bidirectional format characters from a single-line field.
pub fn sanitize_line(text: &str, max_chars: usize) -> String {
    text.chars()
        .filter(|c| !c.is_control() && !is_bidi_format_char(*c))
        .collect::<String>()
        .trim()
        .chars()
        .take(max_chars)
        .collect()
}

fn sanitize_superweapon_key(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > MAX_SUPERWEAPON_KEY_CHARS
        || !trimmed
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return None;
    }
    Some(trimmed.to_owned())
}

/// Pick a unique human-readable copy name such as `"Classic YR (Custom)"`,
/// `"Classic YR (Custom 2)"`, etc., respecting [`MAX_NAME_CHARS`].
pub fn unique_copy_name<'a>(
    existing_names: impl IntoIterator<Item = &'a str>,
    base_name: &str,
    tag: &str,
) -> String {
    let existing: Vec<String> = existing_names
        .into_iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .collect();
    let base = sanitize_line(base_name, MAX_NAME_CHARS);
    let make = |suffix: &str| {
        let max_prefix = MAX_NAME_CHARS.saturating_sub(suffix.len());
        let prefix: String = base.chars().take(max_prefix).collect();
        format!("{}{}", prefix.trim_end(), suffix)
    };
    let first = make(&format!(" ({tag})"));
    if !existing.iter().any(|n| *n == first.to_ascii_lowercase()) {
        return first;
    }
    for n in 2_u32..10_000 {
        let candidate = make(&format!(" ({tag} {n})"));
        if !existing.iter().any(|e| *e == candidate.to_ascii_lowercase()) {
            return candidate;
        }
    }
    first
}

/// Maximum filename slug length in ASCII bytes.
const MAX_ID_CHARS: usize = 40;

/// Convert a display name into a safe, lowercase ASCII filename slug.
pub fn slugify_id(name: &str) -> String {
    let mut slug = String::new();
    let mut prev_dash = false;
    for ch in name.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else if !prev_dash && !slug.is_empty() {
            slug.push('-');
            prev_dash = true;
        }
        if slug.len() >= MAX_ID_CHARS {
            break;
        }
    }
    while slug.ends_with('-') {
        slug.pop();
    }
    if slug.is_empty() || is_windows_reserved_stem(&slug) {
        String::from("profile")
    } else {
        slug
    }
}

/// Join `base` and `suffix` into a canonical slug guaranteed not to exceed
/// [`MAX_ID_CHARS`] (so [`profile_file_path`] never truncates the suffix back off).
fn suffixed_slug(base: &str, suffix: &str) -> String {
    let max_prefix = MAX_ID_CHARS.saturating_sub(suffix.len().saturating_add(1));
    let mut prefix: String = base.chars().take(max_prefix).collect();
    while prefix.ends_with('-') {
        prefix.pop();
    }
    if prefix.is_empty() {
        slugify_id(suffix)
    } else {
        slugify_id(&format!("{prefix}-{suffix}"))
    }
}

fn is_windows_reserved_stem(stem: &str) -> bool {
    matches!(
        stem,
        "con"
            | "prn"
            | "aux"
            | "nul"
            | "com1"
            | "com2"
            | "com3"
            | "com4"
            | "com5"
            | "com6"
            | "com7"
            | "com8"
            | "com9"
            | "lpt1"
            | "lpt2"
            | "lpt3"
            | "lpt4"
            | "lpt5"
            | "lpt6"
            | "lpt7"
            | "lpt8"
            | "lpt9"
    )
}

/// Normalize one candidate JSON value against its allowlisted [`SettingSpec`].
pub fn normalize_setting_value(
    spec: &SettingSpec,
    raw: &serde_json::Value,
) -> Option<SettingValue> {
    match spec.kind {
        SettingKind::Bool => match raw {
            serde_json::Value::Bool(v) => Some(SettingValue::Bool(*v)),
            serde_json::Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
                "yes" | "true" | "1" | "on" => Some(SettingValue::Bool(true)),
                "no" | "false" | "0" | "off" => Some(SettingValue::Bool(false)),
                _ => None,
            },
            _ => None,
        },
        SettingKind::Int { min, max } => {
            let n = json_to_i64(raw)?;
            let clamped = n.clamp(i64::from(min), i64::from(max)) as i32;
            Some(SettingValue::Int(clamped))
        }
        SettingKind::OffOrRange { min, max } => {
            let n = json_to_i64(raw)?;
            let value = if n < i64::from(min) {
                0
            } else {
                n.clamp(i64::from(min), i64::from(max)) as i32
            };
            Some(SettingValue::Int(value))
        }
        SettingKind::Pow2OrOff { max_exp } => {
            let n = json_to_i64(raw)?;
            let ceiling = 1_i64 << max_exp;
            let value = if n <= 1 {
                0
            } else {
                n.min(ceiling) as i32
            };
            Some(SettingValue::Int(value))
        }
        SettingKind::Choice { options } => {
            let token = match raw {
                serde_json::Value::String(s) => s.trim().to_owned(),
                serde_json::Value::Number(n) => n.to_string(),
                _ => return None,
            };
            // Accept legacy numeric sidebar/health-bar aliases cleanly.
            let mapped = match (spec.key, token.as_str()) {
                ("Sidebar", "100") => "Normal",
                ("Sidebar", "150") => "Large",
                ("Sidebar", "200") => "XL",
                ("HealthBars", "0") => "Original",
                ("HealthBars", "1") => "AllUnits",
                ("HealthBars", "2") => "AllUnitsNotFull",
                ("ColorVisionMode", "0") => "Off",
                ("ColorVisionMode", "1") => "Generic",
                ("ColorVisionMode", "2") => "Deuteranopia",
                ("ColorVisionMode", "3") => "Protanopia",
                ("ColorVisionMode", "4") => "Tritanopia",
                _ => token.as_str(),
            };
            options
                .iter()
                .find(|candidate| candidate.eq_ignore_ascii_case(mapped))
                .map(|canonical| SettingValue::Choice((*canonical).to_owned()))
        }
    }
}

fn json_to_i64(raw: &serde_json::Value) -> Option<i64> {
    match raw {
        serde_json::Value::Number(n) => n.as_i64(),
        serde_json::Value::String(s) => s.trim().parse::<i64>().ok(),
        _ => None,
    }
}

fn setting_to_json(value: &SettingValue) -> serde_json::Value {
    match value {
        SettingValue::Bool(v) => serde_json::Value::Bool(*v),
        SettingValue::Int(v) => serde_json::Value::Number((*v).into()),
        SettingValue::Choice(v) => serde_json::Value::String(v.clone()),
    }
}

/// Advance a setting to its next discrete value (used by the Customize checklist).
pub fn cycle_setting_value(spec: &SettingSpec, current: &SettingValue) -> SettingValue {
    match spec.kind {
        SettingKind::Bool => SettingValue::Bool(!current.as_bool().unwrap_or(false)),
        SettingKind::Int { min, max } => {
            let now = current.as_int().unwrap_or(min);
            let next = if now >= max { min } else { now + 1 };
            SettingValue::Int(next)
        }
        SettingKind::OffOrRange { min, max } => {
            let now = current.as_int().unwrap_or(0);
            let next = if now < min {
                min
            } else if now >= max {
                0
            } else {
                now + 1
            };
            SettingValue::Int(next)
        }
        SettingKind::Pow2OrOff { max_exp } => {
            let now = current.as_int().unwrap_or(0);
            let max = 1_i32 << max_exp;
            let next = if now <= 1 {
                2
            } else if now >= max {
                0
            } else {
                let mut p = 2_i32;
                while p <= now && p < max {
                    p <<= 1;
                }
                p.min(max)
            };
            SettingValue::Int(next)
        }
        SettingKind::Choice { options } => {
            let now = current.as_choice().unwrap_or("");
            let index = options
                .iter()
                .position(|opt| opt.eq_ignore_ascii_case(now))
                .map_or(0, |i| (i + 1) % options.len().max(1));
            SettingValue::Choice(options.get(index).copied().unwrap_or_default().to_owned())
        }
    }
}

/// Step a setting backward to its previous discrete value (used by right-click / Left arrow).
pub fn cycle_setting_value_backward(spec: &SettingSpec, current: &SettingValue) -> SettingValue {
    match spec.kind {
        SettingKind::Bool => SettingValue::Bool(!current.as_bool().unwrap_or(false)),
        SettingKind::Int { min, max } => {
            let now = current.as_int().unwrap_or(min);
            let prev = if now <= min { max } else { now - 1 };
            SettingValue::Int(prev)
        }
        SettingKind::OffOrRange { min, max } => {
            let now = current.as_int().unwrap_or(0);
            let prev = if now < min {
                max
            } else if now == min {
                0
            } else {
                now - 1
            };
            SettingValue::Int(prev)
        }
        SettingKind::Pow2OrOff { max_exp } => {
            let now = current.as_int().unwrap_or(0);
            let max = 1_i32 << max_exp;
            let prev = if now <= 1 {
                max
            } else if now <= 2 {
                0
            } else {
                let mut p = 2_i32;
                while (p << 1) < now && (p << 1) <= max {
                    p <<= 1;
                }
                p
            };
            SettingValue::Int(prev)
        }
        SettingKind::Choice { options } => {
            let now = current.as_choice().unwrap_or("");
            let len = options.len().max(1);
            let index = options
                .iter()
                .position(|opt| opt.eq_ignore_ascii_case(now))
                .map_or(len - 1, |i| (i + len - 1) % len);
            SettingValue::Choice(options.get(index).copied().unwrap_or_default().to_owned())
        }
    }
}

/// Whether `value` differs from `spec`'s stock default.
pub fn is_modified_from_default(spec: &SettingSpec, value: &SettingValue) -> bool {
    *value != spec.default.to_value()
}

impl PlayProfile {
    /// Built-in writable Default profile: empty override map (keeps standard defaults
    /// and standard Skirmish Game Options visibility).
    pub fn default_profile() -> Self {
        Self {
            id: DEFAULT_PROFILE_ID.to_owned(),
            name: String::from("Default"),
            description: String::from("Standard VERA20k settings and Skirmish menu."),
            author: String::from("VERA20k"),
            built_in_preset: false,
            settings: BTreeMap::new(),
            superweapon_limits: None,
            visible: VisibleControls::default(),
            hud_layout: None,
        }
    }

    /// Built-in Classic YR starter preset: retail feel with compact retail Skirmish options.
    pub fn classic_yr_preset() -> Self {
        let mut settings = BTreeMap::new();
        settings.insert("VeraPathfinding".to_owned(), SettingValue::Bool(false));
        settings.insert("OriginalAI".to_owned(), SettingValue::Bool(true));
        settings.insert(
            "HealthBars".to_owned(),
            SettingValue::Choice(String::from("Original")),
        );
        settings.insert("UpgradeSymbols".to_owned(), SettingValue::Bool(false));
        settings.insert("ExtraUpgradeCrates".to_owned(), SettingValue::Bool(false));
        settings.insert("UpgradeCrateLimit".to_owned(), SettingValue::Int(0));
        settings.insert("SuperweaponLimit".to_owned(), SettingValue::Int(0));
        settings.insert("TerrainDeformation".to_owned(), SettingValue::Bool(false));
        settings.insert("FixOriginalBugs".to_owned(), SettingValue::Bool(false));
        settings.insert("SkirmishCheats".to_owned(), SettingValue::Bool(false));
        settings.insert("AutoRepair".to_owned(), SettingValue::Bool(false));
        settings.insert(
            "BuildingProductionQueue".to_owned(),
            SettingValue::Bool(false),
        );
        settings.insert("YROriginalStyle".to_owned(), SettingValue::Bool(true));
        Self {
            id: CLASSIC_YR_PROFILE_ID.to_owned(),
            name: String::from("Classic YR"),
            description: String::from(
                "Original Yuri's Revenge rules and AI with a compact Skirmish menu.",
            ),
            author: String::from("VERA20k"),
            built_in_preset: true,
            settings,
            superweapon_limits: Some(BTreeMap::new()),
            visible: VisibleControls {
                skirmish_game_options: Some(SkirmishControlKey::CLASSIC_VISIBLE.to_vec()),
                options_menu: Some(OptionsControlKey::CLASSIC_VISIBLE.to_vec()),
            },
            hud_layout: None,
        }
    }

    /// Built-in Skirmish Sandbox starter preset: arcade Skirmish features enabled and pinned.
    pub fn skirmish_sandbox_preset() -> Self {
        let mut settings = BTreeMap::new();
        settings.insert("ExtraUpgradeCrates".to_owned(), SettingValue::Bool(true));
        settings.insert("UpgradeCrateLimit".to_owned(), SettingValue::Int(64));
        settings.insert("SuperweaponLimit".to_owned(), SettingValue::Int(10));
        settings.insert("TerrainDeformation".to_owned(), SettingValue::Bool(true));
        settings.insert("FixOriginalBugs".to_owned(), SettingValue::Bool(true));
        settings.insert("SkirmishCheats".to_owned(), SettingValue::Bool(true));
        settings.insert("AutoRepair".to_owned(), SettingValue::Bool(true));
        settings.insert(
            "BuildingProductionQueue".to_owned(),
            SettingValue::Bool(true),
        );
        settings.insert("UpgradeSymbols".to_owned(), SettingValue::Bool(true));
        settings.insert(
            "HealthBars".to_owned(),
            SettingValue::Choice(String::from("AllUnitsNotFull")),
        );
        settings.insert("VeraPathfinding".to_owned(), SettingValue::Bool(true));
        Self {
            id: SKIRMISH_SANDBOX_PROFILE_ID.to_owned(),
            name: String::from("Skirmish Sandbox"),
            description: String::from(
                "Extra crates, high limits, cheats, and all Skirmish options shown.",
            ),
            author: String::from("VERA20k"),
            built_in_preset: true,
            settings,
            superweapon_limits: Some(BTreeMap::new()),
            visible: VisibleControls {
                skirmish_game_options: Some(SkirmishControlKey::ALL.to_vec()),
                options_menu: Some(OptionsControlKey::ALL.to_vec()),
            },
            hud_layout: None,
        }
    }

    /// Effective value of setting `key`: stored value if present, otherwise the spec default.
    pub fn effective_value(&self, spec: &SettingSpec) -> SettingValue {
        self.settings
            .get(spec.key)
            .cloned()
            .unwrap_or_else(|| spec.default.to_value())
    }

    /// Set one allowlisted setting by key. Returns false if `key` is unknown.
    pub fn set_setting(&mut self, key: &str, value: SettingValue) -> bool {
        let Some(spec) = setting_spec(key) else {
            return false;
        };
        let raw = setting_to_json(&value);
        let Some(normalized) = normalize_setting_value(spec, &raw) else {
            return false;
        };
        self.settings.insert(spec.key.to_owned(), normalized);
        true
    }

    /// Create an editable custom copy of this profile with a unique slug id.
    pub fn duplicate_as(&self, new_name: &str, new_id: String) -> Self {
        let mut copy = self.clone();
        copy.id = new_id;
        copy.name = sanitize_line(new_name, MAX_NAME_CHARS);
        if copy.name.is_empty() {
            copy.name = String::from("Custom Profile");
        }
        if copy.author.eq_ignore_ascii_case("VERA20k") {
            copy.author.clear();
        }
        copy.built_in_preset = false;
        copy
    }

    /// Encode this profile as pretty-printed version-1 JSON.
    pub fn to_json_pretty(&self) -> Result<String, ProfileError> {
        let wire = self.to_wire()?;
        let json = serde_json::to_string_pretty(&wire)
            .map_err(|error| ProfileError::InvalidJson(error.to_string()))?;
        if json.len() > MAX_PROFILE_BYTES {
            return Err(ProfileError::TooLarge);
        }
        Ok(json)
    }

    /// Parse and validate a portable version-1 profile from raw JSON bytes.
    ///
    /// Unknown or machine-local setting keys are dropped; valid keys are clamped
    /// to their allowlisted domain.
    pub fn from_json_bytes(bytes: &[u8]) -> Result<Self, ProfileError> {
        Self::parse_json_bytes(bytes, false, "Imported Profile")
    }

    /// Strict parser for clipboard JSON imports: refuses bare `{"version":1}`
    /// objects that carry neither a profile name nor any recognized settings.
    pub fn from_clipboard_json_bytes(bytes: &[u8]) -> Result<Self, ProfileError> {
        Self::parse_json_bytes(bytes, true, "Imported Profile")
    }

    /// Parse and validate a mod-shipped `veraprofile.json` as a read-only preset.
    ///
    /// Falls back to `mod_title` (or `"Mod Profile"`) when `"name"` is omitted,
    /// pins `id` to [`MOD_PROFILE_ID`], and marks the profile read-only so edits
    /// automatically fork into the player's own `PlayProfiles/` folder.
    pub fn from_mod_json_bytes(bytes: &[u8], mod_title: &str) -> Result<Self, ProfileError> {
        let fallback = sanitize_line(mod_title, MAX_NAME_CHARS);
        let fallback_name = if fallback.is_empty() {
            "Mod Profile"
        } else {
            fallback.as_str()
        };
        let mut profile = Self::parse_json_bytes(bytes, false, fallback_name)?;
        profile.id = MOD_PROFILE_ID.to_owned();
        profile.built_in_preset = true;
        Ok(profile)
    }

    fn parse_json_bytes(
        bytes: &[u8],
        require_payload: bool,
        fallback_name: &str,
    ) -> Result<Self, ProfileError> {
        if bytes.len() > MAX_PROFILE_BYTES {
            return Err(ProfileError::TooLarge);
        }
        let trimmed = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
        let wire: WireProfile = serde_json::from_slice(trimmed)
            .map_err(|error| ProfileError::InvalidJson(error.to_string()))?;
        if wire.version != FORMAT_VERSION {
            return Err(ProfileError::UnsupportedVersion(wire.version));
        }
        let raw_name = sanitize_line(&wire.name, MAX_NAME_CHARS);
        let description = sanitize_line(&wire.description, MAX_DESCRIPTION_CHARS);
        let author = sanitize_line(&wire.author, MAX_AUTHOR_CHARS);

        let mut settings = BTreeMap::new();
        for (raw_key, raw_value) in &wire.settings {
            if let Some(spec) = setting_spec(raw_key)
                && let Some(normalized) = normalize_setting_value(spec, raw_value)
            {
                settings.insert(spec.key.to_owned(), normalized);
            }
        }

        let superweapon_limits = wire.superweapon_limits.map(|raw_map| {
            let mut out = BTreeMap::new();
            for (raw_key, raw_val) in raw_map {
                if out.len() >= MAX_SUPERWEAPON_LIMIT_ENTRIES {
                    break;
                }
                if let Some(key) = sanitize_superweapon_key(&raw_key) {
                    let clamped = raw_val.clamp(0, i64::from(MAX_SUPERWEAPON_LIMIT_VALUE)) as u8;
                    out.insert(key, clamped);
                }
            }
            out
        });

        let skirmish_game_options = wire.visible.skirmish_game_options.map(|tokens| {
            let mut out = Vec::new();
            for token in tokens {
                if let Some(key) = SkirmishControlKey::parse(&token)
                    && !out.contains(&key)
                {
                    out.push(key);
                }
            }
            out
        });

        let options_menu = wire.visible.options_menu.map(|tokens| {
            let mut out = Vec::new();
            for token in tokens {
                if let Some(key) = OptionsControlKey::parse(&token)
                    && !out.contains(&key)
                {
                    out.push(key);
                }
            }
            out
        });

        let hud_layout = match wire.hud_layout {
            Some(text) => {
                if text.len() > MAX_HUD_LAYOUT_BYTES {
                    return Err(ProfileError::HudLayoutTooLarge);
                }
                let cleaned: String = text.chars().filter(|c| *c != '\0').collect();
                (!cleaned.trim().is_empty()).then_some(cleaned)
            }
            None => None,
        };

        if require_payload
            && raw_name.is_empty()
            && settings.is_empty()
            && superweapon_limits.is_none()
            && skirmish_game_options.is_none()
            && options_menu.is_none()
        {
            return Err(ProfileError::EmptyProfile);
        }

        let name = if raw_name.is_empty() {
            fallback_name.to_owned()
        } else {
            raw_name
        };

        let id = slugify_id(&name);
        Ok(Self {
            id,
            name,
            description,
            author,
            built_in_preset: false,
            settings,
            superweapon_limits,
            visible: VisibleControls {
                skirmish_game_options,
                options_menu,
            },
            hud_layout,
        })
    }

    /// Encode this profile as a compact `VP1-…` share code for clipboard exchange.
    pub fn to_share_code(&self) -> Result<String, ProfileError> {
        let wire = self.to_wire()?;
        let json = serde_json::to_vec(&wire)
            .map_err(|error| ProfileError::InvalidJson(error.to_string()))?;
        if json.len() > MAX_PROFILE_BYTES {
            return Err(ProfileError::TooLargeForShareCode);
        }
        let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
        encoder
            .write_all(&json)
            .map_err(|_| ProfileError::InvalidShareCodePayload)?;
        let compressed = encoder
            .finish()
            .map_err(|_| ProfileError::InvalidShareCodePayload)?;

        let checksum = fnv1a_32(&json).to_le_bytes();
        let mut packet = Vec::with_capacity(4 + compressed.len());
        packet.extend_from_slice(&checksum);
        packet.extend_from_slice(&compressed);

        let encoded = base64_encode(&packet)
            .replace('+', "-")
            .replace('/', "_")
            .trim_end_matches('=')
            .to_owned();
        let code = format!("{SHARE_CODE_PREFIX}{encoded}");
        if code.len() > MAX_SHARE_CODE_CHARS {
            return Err(ProfileError::TooLargeForShareCode);
        }
        Ok(code)
    }

    /// Decode a `VP1-…` share code back into a validated [`PlayProfile`].
    pub fn from_share_code(input: &str) -> Result<Self, ProfileError> {
        let mut compact = String::new();
        for ch in input.chars().filter(|c| !c.is_ascii_whitespace()) {
            if compact.len().saturating_add(ch.len_utf8()) > MAX_SHARE_CODE_CHARS {
                return Err(ProfileError::TooLarge);
            }
            compact.push(ch);
        }
        let body = compact
            .get(..SHARE_CODE_PREFIX.len())
            .filter(|prefix| prefix.eq_ignore_ascii_case(SHARE_CODE_PREFIX))
            .and_then(|_| compact.get(SHARE_CODE_PREFIX.len()..))
            .ok_or(ProfileError::InvalidShareCodePrefix)?;
        if body.is_empty() {
            return Err(ProfileError::InvalidShareCodePayload);
        }
        let mut standard = body.replace('-', "+").replace('_', "/");
        let rem = standard.len() % 4;
        if rem == 1 {
            return Err(ProfileError::InvalidShareCodePayload);
        }
        if rem > 0 {
            let last_sextet = match standard.as_bytes().last().copied() {
                Some(byte @ b'A'..=b'Z') => Some(byte - b'A'),
                Some(byte @ b'a'..=b'z') => Some(byte - b'a' + 26),
                Some(byte @ b'0'..=b'9') => Some(byte - b'0' + 52),
                Some(b'+') => Some(62),
                Some(b'/') => Some(63),
                _ => None,
            }
            .ok_or(ProfileError::InvalidShareCodePayload)?;
            let unused_mask = if rem == 2 { 0x0f } else { 0x03 };
            if (last_sextet & unused_mask) != 0 {
                return Err(ProfileError::InvalidShareCodePayload);
            }
            for _ in 0..(4 - rem) {
                standard.push('=');
            }
        }
        let packet = base64_decode(&standard).map_err(|_| ProfileError::InvalidShareCodePayload)?;
        let header: [u8; 4] = packet
            .get(..4)
            .and_then(|slice| slice.try_into().ok())
            .ok_or(ProfileError::InvalidShareCodePayload)?;
        let expected_checksum = u32::from_le_bytes(header);
        let compressed = packet.get(4..).ok_or(ProfileError::InvalidShareCodePayload)?;

        let mut decoder = DeflateDecoder::new(compressed).take(MAX_PROFILE_BYTES as u64 + 1);
        let mut json = Vec::new();
        decoder
            .read_to_end(&mut json)
            .map_err(|_| ProfileError::InvalidShareCodePayload)?;
        if json.len() > MAX_PROFILE_BYTES {
            return Err(ProfileError::TooLarge);
        }
        if fnv1a_32(&json) != expected_checksum {
            return Err(ProfileError::ShareCodeChecksumMismatch);
        }
        Self::from_json_bytes(&json)
    }

    /// Deterministic 64-bit hex fingerprint of the portable settings and
    /// `superweapon_limits` carried by this profile (used to tell whether a
    /// mod's `veraprofile.json` actually changed between launches without
    /// clobbering external `VERA.INI` edits).
    pub fn overlay_fingerprint(&self) -> String {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let feed = |h: &mut u64, bytes: &[u8]| {
            for &b in bytes {
                *h ^= u64::from(b);
                *h = h.wrapping_mul(0x0000_0100_0000_01b3);
            }
            *h ^= 0xff;
            *h = h.wrapping_mul(0x0000_0100_0000_01b3);
        };
        for (key, value) in &self.settings {
            feed(&mut hash, b"s");
            feed(&mut hash, key.as_bytes());
            match value {
                SettingValue::Bool(v) => feed(&mut hash, if *v { b"b1" } else { b"b0" }),
                SettingValue::Int(n) => feed(&mut hash, &n.to_le_bytes()),
                SettingValue::Choice(choice) => {
                    feed(&mut hash, b"c");
                    feed(&mut hash, choice.as_bytes());
                }
            }
        }
        if let Some(limits) = &self.superweapon_limits {
            feed(&mut hash, b"sw");
            for (key, &count) in limits {
                feed(&mut hash, key.as_bytes());
                feed(&mut hash, &[count]);
            }
        }
        format!("{hash:016x}")
    }

    fn to_wire(&self) -> Result<WireProfile, ProfileError> {
        if let Some(layout) = &self.hud_layout
            && layout.len() > MAX_HUD_LAYOUT_BYTES
        {
            return Err(ProfileError::HudLayoutTooLarge);
        }
        let mut settings = BTreeMap::new();
        for (key, value) in &self.settings {
            if let Some(spec) = setting_spec(key) {
                settings.insert(spec.key.to_owned(), setting_to_json(value));
            }
        }
        let superweapon_limits = self.superweapon_limits.as_ref().map(|map| {
            map.iter()
                .filter_map(|(k, &v)| {
                    sanitize_superweapon_key(k)
                        .map(|clean| (clean, i64::from(v.min(MAX_SUPERWEAPON_LIMIT_VALUE))))
                })
                .take(MAX_SUPERWEAPON_LIMIT_ENTRIES)
                .collect()
        });
        let skirmish_game_options = self
            .visible
            .skirmish_game_options
            .as_ref()
            .map(|keys| keys.iter().map(|k| k.as_str().to_owned()).collect());
        let options_menu = self
            .visible
            .options_menu
            .as_ref()
            .map(|keys| keys.iter().map(|k| k.as_str().to_owned()).collect());
        Ok(WireProfile {
            version: FORMAT_VERSION,
            name: sanitize_line(&self.name, MAX_NAME_CHARS),
            description: sanitize_line(&self.description, MAX_DESCRIPTION_CHARS),
            author: sanitize_line(&self.author, MAX_AUTHOR_CHARS),
            settings,
            superweapon_limits,
            visible: WireVisible {
                skirmish_game_options,
                options_menu,
            },
            hud_layout: self.hud_layout.clone(),
        })
    }
}

fn fnv1a_32(bytes: &[u8]) -> u32 {
    let mut hash: u32 = 0x811C_9DC5;
    for &b in bytes {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// Read a file only when its size is at most `limit` bytes.
/// Returns `Ok(None)` when the file exceeds `limit`, avoiding unbounded allocation.
pub fn read_bounded_bytes(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    let meta = crate::util::file_system::metadata(path)?;
    if meta.len() > limit as u64 {
        return Ok(None);
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        let file = crate::util::file_system::regular_file(path)?;
        let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0).min(limit));
        file.take((limit as u64).saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Ok(None);
        }
        Ok(Some(bytes))
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        let bytes = crate::util::file_system::read(path)?;
        if bytes.len() > limit {
            return Ok(None);
        }
        Ok(Some(bytes))
    }
}

/// Directory storing saved Play Profiles under `settings_dir`.
pub fn profiles_dir(settings_dir: &Path) -> PathBuf {
    settings_dir.join(PROFILES_DIR_NAME)
}

/// Canonical path for profile `id` inside `settings_dir/PlayProfiles/`.
pub fn profile_file_path(settings_dir: &Path, id: &str) -> PathBuf {
    let safe_id = if id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        DEFAULT_PROFILE_ID.to_owned()
    } else {
        slugify_id(id)
    };
    profiles_dir(settings_dir).join(format!("{safe_id}{FILE_EXTENSION}"))
}

fn canonical_profile_id(id: &str) -> String {
    if id.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        DEFAULT_PROFILE_ID.to_owned()
    } else {
        slugify_id(id)
    }
}

/// Whether `PlayProfiles/` currently has a saved `.veraprofile.json` matching `id`.
pub fn profile_exists_on_disk(settings_dir: &Path, id: &str) -> bool {
    let canonical = canonical_profile_id(id);
    if crate::util::file_system::exists(profile_file_path(settings_dir, &canonical)) {
        return true;
    }
    if is_reserved_id(&canonical) {
        return false;
    }
    let dir = profiles_dir(settings_dir);
    let Ok(entries) = crate::util::file_system::read_dir(&dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        let Some(stem) = lower.strip_suffix(FILE_EXTENSION) else {
            continue;
        };
        if slugify_id(stem) == canonical {
            return true;
        }
    }
    false
}

/// Choose a unique custom slug id that collides with neither built-in presets
/// nor existing saved files.
pub fn unique_custom_id(settings_dir: &Path, desired_name: &str) -> String {
    let base = slugify_id(desired_name);
    let existing = list_profiles(settings_dir);
    let taken = |candidate: &str| {
        is_reserved_id(candidate)
            || existing
                .iter()
                .any(|p| p.id.eq_ignore_ascii_case(candidate))
            || crate::util::file_system::exists(profile_file_path(settings_dir, candidate))
    };
    if !taken(&base) {
        return base;
    }
    for n in 2_u32..10_000 {
        let candidate = suffixed_slug(&base, &n.to_string());
        if !taken(&candidate) {
            return candidate;
        }
    }
    suffixed_slug(&base, "custom")
}

/// Load an optional mod-shipped `veraprofile.json` from `mod_dir` (case-insensitive).
///
/// Invalid, oversized, or unreadable files are logged and ignored so a broken
/// profile never stops a mod from launching.
pub fn load_mod_profile(mod_dir: &Path, mod_title: &str) -> Option<PlayProfile> {
    let path = crate::util::case_insensitive_path::find(mod_dir, MOD_PROFILE_FILE_NAME)?;
    let bytes = match read_bounded_bytes(&path, MAX_PROFILE_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            log::warn!(
                "Ignoring oversized mod play profile {} (limit {MAX_PROFILE_BYTES} bytes)",
                path.display()
            );
            return None;
        }
        Err(error) => {
            log::warn!("Ignoring unreadable mod play profile {}: {error}", path.display());
            return None;
        }
    };
    match PlayProfile::from_mod_json_bytes(&bytes, mod_title) {
        Ok(profile) => Some(profile),
        Err(error) => {
            log::warn!("Ignoring invalid mod play profile {}: {error}", path.display());
            None
        }
    }
}

/// List all available Play Profiles: Default, built-in starter presets, then
/// custom saved `.veraprofile.json` files sorted by display name.
pub fn list_profiles(settings_dir: &Path) -> Vec<PlayProfile> {
    list_profiles_with_mod(settings_dir, None)
}

/// List all available Play Profiles including an optional active mod's shipped
/// preset (placed first so mod players see it immediately).
pub fn list_profiles_with_mod(
    settings_dir: &Path,
    mod_profile: Option<&PlayProfile>,
) -> Vec<PlayProfile> {
    let mut default = PlayProfile::default_profile();
    let default_path = profile_file_path(settings_dir, DEFAULT_PROFILE_ID);
    if let Ok(Some(bytes)) = read_bounded_bytes(&default_path, MAX_PROFILE_BYTES) {
        match PlayProfile::from_json_bytes(&bytes) {
            Ok(mut loaded) => {
                loaded.id = DEFAULT_PROFILE_ID.to_owned();
                loaded.name = String::from("Default");
                loaded.built_in_preset = false;
                default = loaded;
            }
            Err(error) => {
                log::warn!(
                    "Ignoring unreadable Default play profile {}: {error}",
                    default_path.display()
                );
            }
        }
    }

    let mut out = Vec::with_capacity(4);
    if let Some(shipped) = mod_profile {
        out.push(shipped.clone());
    }
    out.push(default);
    out.push(PlayProfile::classic_yr_preset());
    out.push(PlayProfile::skirmish_sandbox_preset());

    let dir = profiles_dir(settings_dir);
    let mut by_id: BTreeMap<String, (bool, PlayProfile)> = BTreeMap::new();
    if let Ok(entries) = crate::util::file_system::read_dir(&dir) {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = file_name.to_ascii_lowercase();
            let Some(stem) = lower.strip_suffix(FILE_EXTENSION) else {
                continue;
            };
            let id = slugify_id(stem);
            if is_reserved_id(&id) {
                continue;
            }
            let is_canonical = file_name == format!("{id}{FILE_EXTENSION}");
            let bytes = match read_bounded_bytes(&path, MAX_PROFILE_BYTES) {
                Ok(Some(bytes)) => bytes,
                Ok(None) => {
                    log::warn!("Skipping oversized play profile {}", path.display());
                    continue;
                }
                Err(error) => {
                    log::warn!("Skipping unreadable play profile {}: {error}", path.display());
                    continue;
                }
            };
            match PlayProfile::from_json_bytes(&bytes) {
                Ok(mut profile) => {
                    profile.id = id.clone();
                    profile.built_in_preset = false;
                    let replace = match by_id.get(&id) {
                        None => true,
                        Some((existing_canonical, _)) => !existing_canonical && is_canonical,
                    };
                    if replace {
                        by_id.insert(id, (is_canonical, profile));
                    }
                }
                Err(error) => {
                    log::warn!("Skipping unreadable play profile {}: {error}", path.display());
                }
            }
        }
    }
    let mut custom: Vec<PlayProfile> = by_id.into_values().map(|(_, p)| p).collect();
    custom.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.id.cmp(&b.id))
    });
    out.extend(custom);
    out
}

/// Load one profile directly by exact `id` without scanning the whole folder.
/// Returns `None` when a custom `id` does not exist on disk or is unreadable
/// (so callers never mistake a dangling deleted id for `Default`).
pub fn load_exact_profile(settings_dir: &Path, id: &str) -> Option<PlayProfile> {
    load_exact_profile_with_mod(settings_dir, None, id)
}

/// Load one profile directly by exact `id`, resolving [`MOD_PROFILE_ID`] to
/// `mod_profile` when the active mod ships one.
pub fn load_exact_profile_with_mod(
    settings_dir: &Path,
    mod_profile: Option<&PlayProfile>,
    id: &str,
) -> Option<PlayProfile> {
    let wanted = id.trim();
    if wanted.is_empty() || wanted.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        let default_path = profile_file_path(settings_dir, DEFAULT_PROFILE_ID);
        if let Ok(Some(bytes)) = read_bounded_bytes(&default_path, MAX_PROFILE_BYTES)
            && let Ok(mut loaded) = PlayProfile::from_json_bytes(&bytes)
        {
            loaded.id = DEFAULT_PROFILE_ID.to_owned();
            loaded.name = String::from("Default");
            loaded.built_in_preset = false;
            return Some(loaded);
        }
        return Some(PlayProfile::default_profile());
    }
    if wanted.eq_ignore_ascii_case(MOD_PROFILE_ID) {
        return mod_profile.cloned();
    }
    if wanted.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID) {
        return Some(PlayProfile::classic_yr_preset());
    }
    if wanted.eq_ignore_ascii_case(SKIRMISH_SANDBOX_PROFILE_ID) {
        return Some(PlayProfile::skirmish_sandbox_preset());
    }

    let canonical = slugify_id(wanted);
    if is_reserved_id(&canonical) {
        return None;
    }
    // Fast O(1) path: read the canonical file directly.
    let direct = profile_file_path(settings_dir, &canonical);
    if let Ok(Some(bytes)) = read_bounded_bytes(&direct, MAX_PROFILE_BYTES)
        && let Ok(mut profile) = PlayProfile::from_json_bytes(&bytes)
    {
        profile.id = canonical;
        profile.built_in_preset = false;
        return Some(profile);
    }

    // Fallback for hand-dropped non-canonical filenames (e.g. `My Profile.veraprofile.json`).
    let dir = profiles_dir(settings_dir);
    let Ok(entries) = crate::util::file_system::read_dir(&dir) else {
        return None;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let lower = file_name.to_ascii_lowercase();
        let Some(stem) = lower.strip_suffix(FILE_EXTENSION) else {
            continue;
        };
        if slugify_id(stem) != canonical {
            continue;
        }
        if let Ok(Some(bytes)) = read_bounded_bytes(&path, MAX_PROFILE_BYTES)
            && let Ok(mut profile) = PlayProfile::from_json_bytes(&bytes)
        {
            profile.id = canonical;
            profile.built_in_preset = false;
            return Some(profile);
        }
    }
    None
}

/// Find profile `id` (falling back to `Default` if empty or missing).
pub fn load_profile(settings_dir: &Path, id: &str) -> PlayProfile {
    load_profile_with_mod(settings_dir, None, id)
}

/// Find profile `id` with optional mod-shipped profile support (falling back to `Default`).
pub fn load_profile_with_mod(
    settings_dir: &Path,
    mod_profile: Option<&PlayProfile>,
    id: &str,
) -> PlayProfile {
    load_exact_profile_with_mod(settings_dir, mod_profile, id)
        .or_else(|| load_exact_profile(settings_dir, DEFAULT_PROFILE_ID))
        .unwrap_or_else(PlayProfile::default_profile)
}

/// Persist a custom profile (or `"default"`'s overrides) to `<settings_dir>/PlayProfiles/`.
/// Refuses overwriting read-only built-in starter presets.
pub fn save_profile(settings_dir: &Path, profile: &PlayProfile) -> io::Result<PathBuf> {
    let canonical = canonical_profile_id(&profile.id);
    if profile.built_in_preset || is_built_in_preset_id(&canonical) {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "built-in starter presets are read-only; duplicate to customize",
        ));
    }
    let json = profile
        .to_json_pretty()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let dir = profiles_dir(settings_dir);
    crate::util::file_system::create_dir_all(&dir)?;
    let path = profile_file_path(settings_dir, &canonical);
    crate::util::file_system::write(&path, json.as_bytes())?;

    // If a player manually dropped a non-canonical file that slugifies to the
    // same id (e.g. `My Profile.veraprofile.json`), remove it so editing does
    // not leave duplicate files behind.
    if !is_reserved_id(&canonical)
        && let Ok(entries) = crate::util::file_system::read_dir(&dir)
    {
        let canonical_name = format!("{canonical}{FILE_EXTENSION}");
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let Some(file_name) = entry_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = file_name.to_ascii_lowercase();
            let Some(stem) = lower.strip_suffix(FILE_EXTENSION) else {
                continue;
            };
            if slugify_id(stem) != canonical {
                continue;
            }
            // On case-insensitive filesystems (macOS/Windows), filenames differing
            // only in ASCII case refer to the canonical file we just wrote.
            let same_file = if cfg!(any(target_os = "macos", target_os = "windows")) {
                file_name.eq_ignore_ascii_case(&canonical_name)
            } else {
                file_name == canonical_name
            };
            if !same_file {
                let _ = crate::util::file_system::remove_file(&entry_path);
            }
        }
    }
    Ok(path)
}

/// Delete a saved custom profile file (including any non-canonical filename
/// whose slug matches `id`). Refuses deleting `"default"` or built-in presets.
pub fn delete_profile(settings_dir: &Path, id: &str) -> io::Result<bool> {
    let canonical = canonical_profile_id(id);
    if is_reserved_id(&canonical) {
        return Ok(false);
    }
    let mut removed = false;
    let path = profile_file_path(settings_dir, &canonical);
    match crate::util::file_system::remove_file(&path) {
        Ok(()) => removed = true,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    let dir = profiles_dir(settings_dir);
    if let Ok(entries) = crate::util::file_system::read_dir(&dir) {
        for entry in entries.flatten() {
            let entry_path = entry.path();
            let Some(file_name) = entry_path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let lower = file_name.to_ascii_lowercase();
            let Some(stem) = lower.strip_suffix(FILE_EXTENSION) else {
                continue;
            };
            if slugify_id(stem) == canonical {
                match crate::util::file_system::remove_file(&entry_path) {
                    Ok(()) => removed = true,
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                    Err(error) => return Err(error),
                }
            }
        }
    }
    Ok(removed)
}

const BASELINE_FILE_NAME: &str = "_baseline.json";

/// Local pre-override personal setting values and active-context bookkeeping
/// stored in `<settings_dir>/PlayProfiles/_baseline.json`.
///
/// Never listed as a player profile or exported in share codes. Keeping the
/// applied overlay keys and per-mod profile memory here ensures that switching
/// between vanilla and mods (or updating/removing a mod's `veraprofile.json`)
/// always restores every overridden personal setting cleanly.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ProfileBaseline {
    pub settings: BTreeMap<String, SettingValue>,
    pub superweapon_limits: Option<BTreeMap<String, u8>>,
    /// Exact allowlisted setting keys applied by the currently active overlay.
    pub applied_keys: BTreeSet<String>,
    /// Whether the currently active overlay explicitly applied `superweapon_limits`.
    pub applied_superweapon_limits: bool,
    /// Fingerprint of the last applied mod-shipped `veraprofile.json` while
    /// [`MOD_PROFILE_ID`] is active (`None` otherwise).
    pub applied_mod_fingerprint: Option<String>,
    /// Last active mod folder (normalized lowercase), or `None` for vanilla.
    pub last_mod: Option<String>,
    /// Remembered Play Profile id for vanilla (never [`MOD_PROFILE_ID`]).
    pub vanilla_profile: Option<String>,
    /// Remembered Play Profile id per mod (normalized lowercase folder -> profile id).
    pub mod_profiles: BTreeMap<String, String>,
}

impl ProfileBaseline {
    pub fn is_empty(&self) -> bool {
        self.settings.is_empty()
            && self.superweapon_limits.is_none()
            && self.applied_keys.is_empty()
            && !self.applied_superweapon_limits
            && self.applied_mod_fingerprint.is_none()
            && self.last_mod.is_none()
            && self.vanilla_profile.is_none()
            && self.mod_profiles.is_empty()
    }
}

fn is_false(flag: &bool) -> bool {
    !*flag
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct WireBaseline {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    settings: BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    superweapon_limits: Option<BTreeMap<String, i64>>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    applied_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "is_false")]
    applied_superweapon_limits: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    applied_mod_fingerprint: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    last_mod: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    vanilla_profile: Option<String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    mod_profiles: BTreeMap<String, String>,
}

fn sanitize_fingerprint(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    (trimmed.len() == 16 && trimmed.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| trimmed.to_ascii_lowercase())
}

fn sanitize_remembered_profile_id(raw: &str, allow_mod_id: bool) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.eq_ignore_ascii_case(DEFAULT_PROFILE_ID) {
        return Some(DEFAULT_PROFILE_ID.to_owned());
    }
    if trimmed.eq_ignore_ascii_case(MOD_PROFILE_ID) {
        return allow_mod_id.then(|| MOD_PROFILE_ID.to_owned());
    }
    Some(slugify_id(trimmed))
}

/// Path to the local pre-override baseline store under `settings_dir/PlayProfiles/`.
pub fn baseline_file_path(settings_dir: &Path) -> PathBuf {
    profiles_dir(settings_dir).join(BASELINE_FILE_NAME)
}

/// Load the local pre-override baseline (returns empty on missing or invalid file).
pub fn load_baseline(settings_dir: &Path) -> ProfileBaseline {
    let path = baseline_file_path(settings_dir);
    let Ok(Some(bytes)) = read_bounded_bytes(&path, MAX_PROFILE_BYTES) else {
        return ProfileBaseline::default();
    };
    let Ok(wire) = serde_json::from_slice::<WireBaseline>(&bytes) else {
        return ProfileBaseline::default();
    };
    let mut settings = BTreeMap::new();
    for (raw_key, raw_value) in &wire.settings {
        if let Some(spec) = setting_spec(raw_key)
            && let Some(normalized) = normalize_setting_value(spec, raw_value)
        {
            settings.insert(spec.key.to_owned(), normalized);
        }
    }
    let superweapon_limits = wire.superweapon_limits.map(|raw_map| {
        let mut out = BTreeMap::new();
        for (raw_key, raw_val) in raw_map {
            if out.len() >= MAX_SUPERWEAPON_LIMIT_ENTRIES {
                break;
            }
            if let Some(key) = sanitize_superweapon_key(&raw_key) {
                let clamped = raw_val.clamp(0, i64::from(MAX_SUPERWEAPON_LIMIT_VALUE)) as u8;
                out.insert(key, clamped);
            }
        }
        out
    });
    let mut applied_keys = BTreeSet::new();
    for raw_key in &wire.applied_keys {
        if let Some(spec) = setting_spec(raw_key) {
            applied_keys.insert(spec.key.to_owned());
        }
    }
    let last_mod = wire.last_mod.and_then(|raw| {
        let normalized = ActiveModProfile::normalize_mod_folder(&raw);
        (!normalized.is_empty()).then_some(normalized)
    });
    let vanilla_profile = wire
        .vanilla_profile
        .as_deref()
        .and_then(|raw| sanitize_remembered_profile_id(raw, false));
    let mut mod_profiles = BTreeMap::new();
    for (raw_mod, raw_id) in &wire.mod_profiles {
        if mod_profiles.len() >= MAX_REMEMBERED_MOD_PROFILES {
            break;
        }
        let folder = ActiveModProfile::normalize_mod_folder(raw_mod);
        if folder.is_empty() {
            continue;
        }
        if let Some(id) = sanitize_remembered_profile_id(raw_id, true) {
            mod_profiles.insert(folder, id);
        }
    }
    let applied_mod_fingerprint = wire
        .applied_mod_fingerprint
        .as_deref()
        .and_then(sanitize_fingerprint);
    ProfileBaseline {
        settings,
        superweapon_limits,
        applied_keys,
        applied_superweapon_limits: wire.applied_superweapon_limits,
        applied_mod_fingerprint,
        last_mod,
        vanilla_profile,
        mod_profiles,
    }
}

/// Persist the local pre-override baseline, removing `_baseline.json` when empty.
pub fn save_baseline(settings_dir: &Path, baseline: &ProfileBaseline) -> io::Result<()> {
    let path = baseline_file_path(settings_dir);
    if baseline.is_empty() {
        return match crate::util::file_system::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
        };
    }
    let mut settings = BTreeMap::new();
    for (key, value) in &baseline.settings {
        if let Some(spec) = setting_spec(key) {
            settings.insert(spec.key.to_owned(), setting_to_json(value));
        }
    }
    let superweapon_limits = baseline.superweapon_limits.as_ref().map(|map| {
        map.iter()
            .filter_map(|(k, &v)| {
                sanitize_superweapon_key(k)
                    .map(|clean| (clean, i64::from(v.min(MAX_SUPERWEAPON_LIMIT_VALUE))))
            })
            .take(MAX_SUPERWEAPON_LIMIT_ENTRIES)
            .collect()
    });
    let applied_keys: Vec<String> = baseline
        .applied_keys
        .iter()
        .filter_map(|key| setting_spec(key).map(|spec| spec.key.to_owned()))
        .collect();
    let last_mod = baseline.last_mod.as_deref().and_then(|raw| {
        let normalized = ActiveModProfile::normalize_mod_folder(raw);
        (!normalized.is_empty()).then_some(normalized)
    });
    let vanilla_profile = baseline
        .vanilla_profile
        .as_deref()
        .and_then(|raw| sanitize_remembered_profile_id(raw, false));
    let mod_profiles: BTreeMap<String, String> = baseline
        .mod_profiles
        .iter()
        .filter_map(|(raw_mod, raw_id)| {
            let folder = ActiveModProfile::normalize_mod_folder(raw_mod);
            if folder.is_empty() {
                return None;
            }
            sanitize_remembered_profile_id(raw_id, true).map(|id| (folder, id))
        })
        .take(MAX_REMEMBERED_MOD_PROFILES)
        .collect();
    let applied_mod_fingerprint = baseline
        .applied_mod_fingerprint
        .as_deref()
        .and_then(sanitize_fingerprint);
    let wire = WireBaseline {
        settings,
        superweapon_limits,
        applied_keys,
        applied_superweapon_limits: baseline.applied_superweapon_limits,
        applied_mod_fingerprint,
        last_mod,
        vanilla_profile,
        mod_profiles,
    };
    let json = serde_json::to_string_pretty(&wire)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    let dir = profiles_dir(settings_dir);
    crate::util::file_system::create_dir_all(&dir)?;
    crate::util::file_system::write(&path, json.as_bytes())
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn json_and_share_code_round_trip_preserve_settings_visibility_and_layout() {
        let mut profile = PlayProfile::skirmish_sandbox_preset().duplicate_as(
            "Map Snipers",
            "map-snipers".to_owned(),
        );
        // Cloning a built-in preset clears "VERA20k" author rather than copying it.
        assert!(profile.author.is_empty());
        profile.author = "Halvor".to_owned();
        profile.superweapon_limits = Some(
            [("NukeSpecial".to_owned(), 0), ("ChronoSphereSpecial".to_owned(), 3)]
                .into_iter()
                .collect(),
        );
        profile.hud_layout = Some("[Layouts]\nDefault=GDI\n".to_owned());

        let json = profile.to_json_pretty().unwrap();
        let from_json = PlayProfile::from_json_bytes(json.as_bytes()).unwrap();
        assert_eq!(from_json.name, "Map Snipers");
        assert_eq!(from_json.author, "Halvor");
        assert_eq!(from_json.settings, profile.settings);
        assert_eq!(from_json.superweapon_limits, profile.superweapon_limits);
        assert_eq!(from_json.visible, profile.visible);
        assert_eq!(from_json.hud_layout, profile.hud_layout);

        let code = profile.to_share_code().unwrap();
        assert!(code.starts_with(SHARE_CODE_PREFIX));
        let from_code = PlayProfile::from_share_code(&format!("  {code}\n")).unwrap();
        assert_eq!(from_code.settings, profile.settings);
        assert_eq!(from_code.superweapon_limits, profile.superweapon_limits);
        assert_eq!(from_code.visible, profile.visible);
        assert_eq!(from_code.hud_layout, profile.hud_layout);
    }

    #[test]
    fn sanitize_strips_bidi_and_backward_cycling_inverts_forward() {
        assert_eq!(sanitize_line("Safe\u{202E}Evil\u{2066}Name", 48), "SafeEvilName");
        assert_eq!(
            PlayProfile::from_clipboard_json_bytes(br#"{"version":1}"#),
            Err(ProfileError::EmptyProfile)
        );
        for spec in SETTING_SPECS {
            let start = spec.default.to_value();
            let fwd = cycle_setting_value(spec, &start);
            let back = cycle_setting_value_backward(spec, &fwd);
            assert_eq!(back, start, "backward cycle mismatch for {}", spec.key);
        }
        assert_eq!(
            unique_copy_name(["Classic YR (Custom)", "Classic YR (Custom 2)"], "Classic YR", "Custom"),
            "Classic YR (Custom 3)"
        );
        // Preserving imported control order when adding another control.
        let mut vis = VisibleControls {
            skirmish_game_options: Some(vec![
                SkirmishControlKey::Pathfinding,
                SkirmishControlKey::Bases,
            ]),
            options_menu: None,
        };
        vis.set_skirmish_control_visible(SkirmishControlKey::FogOfWar, true);
        assert_eq!(
            vis.skirmish_game_options,
            Some(vec![
                SkirmishControlKey::Pathfinding,
                SkirmishControlKey::Bases,
                SkirmishControlKey::FogOfWar,
            ])
        );
        assert!(vis.effective_options_menu().is_empty());
        vis.set_options_control_visible(OptionsControlKey::EnhancementsPage, true);
        vis.set_options_control_visible(OptionsControlKey::WideMainMenu, true);
        assert!(vis.shows_options_control(OptionsControlKey::EnhancementsPage));
        assert!(vis.shows_options_control(OptionsControlKey::WideMainMenu));
        assert!(!vis.shows_options_control(OptionsControlKey::ExperimentalPage));
        vis.set_options_control_visible(OptionsControlKey::EnhancementsPage, false);
        assert_eq!(vis.options_menu, Some(vec![OptionsControlKey::WideMainMenu]));
    }

    #[test]
    fn options_menu_visibility_round_trips_and_matches_presets() {
        for key in OptionsControlKey::ALL {
            assert_eq!(OptionsControlKey::parse(key.as_str()), Some(key));
            assert!(!key.label_key().is_empty());
            assert!(!key.help_key().is_empty());
        }
        assert_eq!(
            PlayProfile::default_profile()
                .visible
                .effective_options_menu_visibility(),
            OptionsMenuVisibility::default_visible()
        );
        assert_eq!(
            PlayProfile::classic_yr_preset()
                .visible
                .effective_options_menu_visibility(),
            OptionsMenuVisibility::classic_visible()
        );
        assert_eq!(
            PlayProfile::skirmish_sandbox_preset()
                .visible
                .effective_options_menu_visibility(),
            OptionsMenuVisibility::all()
        );

        let raw = br#"{
            "version": 1,
            "name": "Options Custom",
            "visible": {
                "options_menu": ["EnhancementsPage", "NotReal", "enhancementspage", "WideMainMenu"]
            }
        }"#;
        let parsed = PlayProfile::from_json_bytes(raw).unwrap();
        assert_eq!(
            parsed.visible.options_menu,
            Some(vec![
                OptionsControlKey::EnhancementsPage,
                OptionsControlKey::WideMainMenu,
            ])
        );
        let code = parsed.to_share_code().unwrap();
        let decoded = PlayProfile::from_share_code(&code).unwrap();
        assert_eq!(decoded.visible.options_menu, parsed.visible.options_menu);
    }

    #[test]
    fn allowlist_drops_machine_local_sensitive_and_unknown_keys() {
        let raw = r#"{
            "version": 1,
            "name": "Untrusted Import",
            "settings": {
                "GameDir": "C:\\Evil",
                "SettingsDir": "/tmp/pwn",
                "Account": "secret",
                "OnlineName": "Admin",
                "Display": "\\\\.\\DISPLAY2",
                "AudioOutput": "wasapi:xyz",
                "GraphicsAPI": "opengl",
                "FullScreen": true,
                "Language": "de",
                "Mod": "EvilMod",
                "FutureKeyFrom2030": 42,
                "ExtraUpgradeCrates": true,
                "UpgradeCrateLimit": 99999,
                "SuperweaponLimit": 1,
                "Sidebar": "150",
                "HealthBars": "2"
            },
            "visible": {
                "skirmish_game_options": ["ExtraUpgradeCrates", "NotARealControl", "ExtraUpgradeCrates", "TechLevel"]
            }
        }"#;
        let parsed = PlayProfile::from_json_bytes(raw.as_bytes()).unwrap();
        assert_eq!(parsed.settings.len(), 5);
        assert_eq!(
            parsed.settings.get("ExtraUpgradeCrates"),
            Some(&SettingValue::Bool(true))
        );
        assert_eq!(
            parsed.settings.get("UpgradeCrateLimit"),
            Some(&SettingValue::Int(1024))
        );
        // SuperweaponLimit < 2 collapses to Off (0).
        assert_eq!(
            parsed.settings.get("SuperweaponLimit"),
            Some(&SettingValue::Int(0))
        );
        assert_eq!(
            parsed.settings.get("Sidebar"),
            Some(&SettingValue::Choice("Large".to_owned()))
        );
        assert_eq!(
            parsed.settings.get("HealthBars"),
            Some(&SettingValue::Choice("AllUnitsNotFull".to_owned()))
        );
        assert_eq!(
            parsed.visible.skirmish_game_options,
            Some(vec![
                SkirmishControlKey::ExtraUpgradeCrates,
                SkirmishControlKey::TechLevel,
            ])
        );
    }

    #[test]
    fn corrupt_share_codes_and_oversized_inputs_are_refused_cleanly() {
        assert_eq!(
            PlayProfile::from_share_code("WRONG-abc"),
            Err(ProfileError::InvalidShareCodePrefix)
        );
        let valid = PlayProfile::classic_yr_preset().to_share_code().unwrap();
        // Tampering the middle of the compressed payload is refused.
        let mut tampered_body = valid.as_bytes().to_vec();
        let mid = tampered_body.len() / 2;
        tampered_body[mid] = if tampered_body[mid] == b'A' { b'B' } else { b'A' };
        let tampered_body = String::from_utf8(tampered_body).unwrap();
        assert!(PlayProfile::from_share_code(&tampered_body).is_err());

        // Truncating the share code is refused.
        assert!(PlayProfile::from_share_code(&valid[..valid.len() - 4]).is_err());

        // Tampering the checksum header triggers ShareCodeChecksumMismatch.
        let mut tampered_header = valid.into_bytes();
        tampered_header[SHARE_CODE_PREFIX.len()] =
            if tampered_header[SHARE_CODE_PREFIX.len()] == b'A' {
                b'B'
            } else {
                b'A'
            };
        let tampered_header = String::from_utf8(tampered_header).unwrap();
        assert_eq!(
            PlayProfile::from_share_code(&tampered_header),
            Err(ProfileError::ShareCodeChecksumMismatch)
        );

        let huge = vec![b' '; MAX_PROFILE_BYTES + 1];
        assert_eq!(PlayProfile::from_json_bytes(&huge), Err(ProfileError::TooLarge));

        let future = br#"{"version": 99, "name": "Future"}"#;
        assert_eq!(
            PlayProfile::from_json_bytes(future),
            Err(ProfileError::UnsupportedVersion(99))
        );
    }

    #[test]
    fn directory_store_lists_built_ins_saves_custom_and_protects_presets() {
        let dir = std::env::temp_dir().join(format!(
            "vera-play-profiles-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let initial = list_profiles(&dir);
        assert_eq!(initial.len(), 3);
        assert_eq!(initial[0].id, DEFAULT_PROFILE_ID);
        assert_eq!(initial[1].id, CLASSIC_YR_PROFILE_ID);
        assert_eq!(initial[2].id, SKIRMISH_SANDBOX_PROFILE_ID);

        assert!(save_profile(&dir, &PlayProfile::classic_yr_preset()).is_err());
        assert!(!delete_profile(&dir, CLASSIC_YR_PROFILE_ID).unwrap());
        assert!(!delete_profile(&dir, DEFAULT_PROFILE_ID).unwrap());

        let id = unique_custom_id(&dir, "My Chaos Setup!");
        assert_eq!(id, "my-chaos-setup");
        let custom = PlayProfile::skirmish_sandbox_preset().duplicate_as("My Chaos Setup!", id);
        save_profile(&dir, &custom).unwrap();

        // Corrupt neighbor file must be skipped without breaking listing.
        std::fs::write(profiles_dir(&dir).join("broken.veraprofile.json"), b"{bad").unwrap();

        let listed = list_profiles(&dir);
        assert_eq!(listed.len(), 4);
        assert_eq!(listed[3].id, "my-chaos-setup");
        assert_eq!(load_profile(&dir, "my-chaos-setup").name, "My Chaos Setup!");

        assert!(delete_profile(&dir, "my-chaos-setup").unwrap());
        assert_eq!(list_profiles(&dir).len(), 3);

        // Local baseline round-trips cleanly, is invisible to list_profiles, and cleans up when empty.
        let mut baseline = ProfileBaseline::default();
        baseline.settings.insert(
            "ColorVisionMode".to_owned(),
            SettingValue::Choice("Deuteranopia".to_owned()),
        );
        baseline.superweapon_limits = Some(BTreeMap::from([("NukeSpecial".to_owned(), 4)]));
        save_baseline(&dir, &baseline).unwrap();
        assert!(baseline_file_path(&dir).exists());
        assert_eq!(list_profiles(&dir).len(), 3);
        assert_eq!(load_baseline(&dir), baseline);
        save_baseline(&dir, &ProfileBaseline::default()).unwrap();
        assert!(!baseline_file_path(&dir).exists());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn long_names_duplicate_without_overwriting_and_non_canonical_files_clean_up() {
        let dir = std::env::temp_dir().join(format!(
            "vera-play-profiles-edge-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(profiles_dir(&dir)).unwrap();

        // 48-char name whose slug hits MAX_ID_CHARS (40): duplicating must produce a
        // distinct <=40-char id without clobbering the first file.
        let long_name = "Ultra Long Skirmish Profile Name Number FortyEight";
        let first_id = unique_custom_id(&dir, long_name);
        assert!(first_id.len() <= MAX_ID_CHARS);
        let first = PlayProfile::skirmish_sandbox_preset().duplicate_as(long_name, first_id.clone());
        save_profile(&dir, &first).unwrap();

        let second_id = unique_custom_id(&dir, long_name);
        assert_ne!(second_id, first_id);
        assert!(second_id.len() <= MAX_ID_CHARS);
        assert_ne!(
            profile_file_path(&dir, &first_id),
            profile_file_path(&dir, &second_id)
        );
        let second = first.duplicate_as(long_name, second_id.clone());
        save_profile(&dir, &second).unwrap();
        assert_eq!(list_profiles(&dir).len(), 5);

        // Non-canonical dropped file (`My Profile.veraprofile.json`) lists cleanly,
        // canonicalizes on save without leaving a duplicate, and deletes cleanly.
        let dropped = PlayProfile::default_profile().duplicate_as("My Profile", "my-profile".to_owned());
        let dropped_json = dropped.to_json_pretty().unwrap();
        std::fs::write(
            profiles_dir(&dir).join("My Profile.veraprofile.json"),
            dropped_json.as_bytes(),
        )
        .unwrap();
        // Dropped file whose slug collides with a reserved id (`Default!`, `Classic_YR`)
        // must not shadow or duplicate built-in entries.
        std::fs::write(
            profiles_dir(&dir).join("Default!.veraprofile.json"),
            dropped_json.as_bytes(),
        )
        .unwrap();
        std::fs::write(
            profiles_dir(&dir).join("Classic_YR.veraprofile.json"),
            dropped_json.as_bytes(),
        )
        .unwrap();

        let listed = list_profiles(&dir);
        assert_eq!(listed.iter().filter(|p| p.id == "my-profile").count(), 1);
        assert_eq!(listed.iter().filter(|p| p.id == DEFAULT_PROFILE_ID).count(), 1);
        assert_eq!(listed.iter().filter(|p| p.id == CLASSIC_YR_PROFILE_ID).count(), 1);

        let mut loaded = load_profile(&dir, "my-profile");
        loaded.name = "My Profile Edited".to_owned();
        save_profile(&dir, &loaded).unwrap();
        assert!(!profiles_dir(&dir).join("My Profile.veraprofile.json").exists());
        assert!(profile_file_path(&dir, "my-profile").exists());
        assert_eq!(list_profiles(&dir).iter().filter(|p| p.id == "my-profile").count(), 1);
        assert!(delete_profile(&dir, "my-profile").unwrap());
        assert!(!profile_file_path(&dir, "my-profile").exists());

        // Oversized share code is rejected without unbounded growth.
        let huge_code = format!("{SHARE_CODE_PREFIX}{}", "A".repeat(MAX_SHARE_CODE_CHARS + 64));
        assert_eq!(PlayProfile::from_share_code(&huge_code), Err(ProfileError::TooLarge));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn mod_profile_loading_read_only_guards_and_baseline_context_round_trip() {
        let settings_dir = std::env::temp_dir().join(format!(
            "vera-mod-profile-settings-{}",
            std::process::id()
        ));
        let mod_dir = std::env::temp_dir().join(format!(
            "vera-mod-profile-mod-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&settings_dir);
        let _ = std::fs::remove_dir_all(&mod_dir);
        std::fs::create_dir_all(&settings_dir).unwrap();
        std::fs::create_dir_all(&mod_dir).unwrap();

        // Missing file returns None cleanly.
        assert!(load_mod_profile(&mod_dir, "Mental Omega").is_none());

        // UTF-8 BOM + uppercase filename + omitted name falls back to mod title,
        // strips disallowed keys, sets MOD_PROFILE_ID, and marks read-only.
        let mut raw = Vec::from(b"\xEF\xBB\xBF".as_slice());
        raw.extend_from_slice(
            br#"{
                "version": 1,
                "settings": {
                    "HealthBars": "Original",
                    "AutoRepair": true,
                    "Mod": "EvilMod",
                    "GameDir": "/etc/passwd"
                },
                "visible": {
                    "skirmish_game_options": ["Bases", "FogOfWar"]
                }
            }"#,
        );
        std::fs::write(mod_dir.join("VERAPROFILE.JSON"), &raw).unwrap();
        let shipped = load_mod_profile(&mod_dir, "Mental Omega").unwrap();
        assert_eq!(shipped.id, MOD_PROFILE_ID);
        assert_eq!(shipped.name, "Mental Omega");
        assert!(shipped.built_in_preset);
        assert_eq!(shipped.settings.len(), 2);
        assert_eq!(
            shipped.settings.get("HealthBars"),
            Some(&SettingValue::Choice("Original".to_owned()))
        );
        assert_eq!(
            shipped.settings.get("AutoRepair"),
            Some(&SettingValue::Bool(true))
        );
        assert_eq!(
            shipped.visible.skirmish_game_options,
            Some(vec![SkirmishControlKey::Bases, SkirmishControlKey::FogOfWar])
        );

        // Read-only preset cannot be saved over or deleted, and custom ids never collide.
        assert_eq!(
            save_profile(&settings_dir, &shipped).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert!(!delete_profile(&settings_dir, MOD_PROFILE_ID).unwrap());
        assert_ne!(unique_custom_id(&settings_dir, "Mod Default"), MOD_PROFILE_ID);

        // Listed first when mod profile is present; resolved only when present.
        let listed = list_profiles_with_mod(&settings_dir, Some(&shipped));
        assert_eq!(listed.first().map(|p| p.id.as_str()), Some(MOD_PROFILE_ID));
        assert_eq!(
            load_exact_profile_with_mod(&settings_dir, Some(&shipped), MOD_PROFILE_ID),
            Some(shipped.clone())
        );
        assert_eq!(
            load_exact_profile_with_mod(&settings_dir, None, MOD_PROFILE_ID),
            None
        );

        // Malformed JSON, unsupported version, oversized file, and symlinks are
        // all refused cleanly without crashing.
        std::fs::write(mod_dir.join("VERAPROFILE.JSON"), b"{not valid json").unwrap();
        assert!(load_mod_profile(&mod_dir, "Mental Omega").is_none());
        std::fs::write(
            mod_dir.join("VERAPROFILE.JSON"),
            br#"{"version":99,"name":"Future"}"#,
        )
        .unwrap();
        assert!(load_mod_profile(&mod_dir, "Mental Omega").is_none());
        let oversized = format!(
            "{{\"version\":1,\"name\":\"Big\",\"description\":\"{}\"}}",
            "x".repeat(MAX_PROFILE_BYTES + 64)
        );
        std::fs::write(mod_dir.join("VERAPROFILE.JSON"), oversized.as_bytes()).unwrap();
        assert!(load_mod_profile(&mod_dir, "Mental Omega").is_none());
        #[cfg(unix)]
        {
            let target = settings_dir.join("outside.json");
            std::fs::write(&target, br#"{"version":1,"name":"Link"}"#).unwrap();
            let _ = std::fs::remove_file(mod_dir.join("VERAPROFILE.JSON"));
            std::os::unix::fs::symlink(&target, mod_dir.join("veraprofile.json")).unwrap();
            assert!(load_mod_profile(&mod_dir, "Mental Omega").is_none());
        }

        // Extended baseline persists applied_keys + applied_mod_fingerprint + per-mod
        // context cleanly and rejects MOD_PROFILE_ID inside vanilla_profile.
        let mut baseline = ProfileBaseline {
            settings: [(
                "HealthBars".to_owned(),
                SettingValue::Choice("AllUnits".to_owned()),
            )]
            .into_iter()
            .collect(),
            superweapon_limits: Some([("NukeSpecial".to_owned(), 1)].into_iter().collect()),
            applied_keys: ["HealthBars".to_owned(), "AutoRepair".to_owned()]
                .into_iter()
                .collect(),
            applied_superweapon_limits: true,
            applied_mod_fingerprint: Some(shipped.overlay_fingerprint()),
            last_mod: Some("MentalOmega".to_owned()),
            vanilla_profile: Some(MOD_PROFILE_ID.to_owned()),
            mod_profiles: [
                ("MentalOmega".to_owned(), MOD_PROFILE_ID.to_owned()),
                ("OtherMod".to_owned(), "skirmish-sandbox".to_owned()),
            ]
            .into_iter()
            .collect(),
        };
        save_baseline(&settings_dir, &baseline).unwrap();
        let reloaded = load_baseline(&settings_dir);
        assert_eq!(reloaded.settings, baseline.settings);
        assert_eq!(reloaded.superweapon_limits, baseline.superweapon_limits);
        assert_eq!(reloaded.applied_keys, baseline.applied_keys);
        assert!(reloaded.applied_superweapon_limits);
        assert_eq!(
            reloaded.applied_mod_fingerprint.as_deref(),
            Some(shipped.overlay_fingerprint().as_str())
        );
        assert_eq!(reloaded.last_mod.as_deref(), Some("mentalomega"));
        assert_eq!(reloaded.vanilla_profile, None);
        assert_eq!(
            reloaded.mod_profiles.get("mentalomega").map(String::as_str),
            Some(MOD_PROFILE_ID)
        );
        assert_eq!(
            reloaded.mod_profiles.get("othermod").map(String::as_str),
            Some("skirmish-sandbox")
        );

        // Valid vanilla_profile round-trips cleanly.
        baseline.vanilla_profile = Some(CLASSIC_YR_PROFILE_ID.to_owned());
        save_baseline(&settings_dir, &baseline).unwrap();
        assert_eq!(
            load_baseline(&settings_dir).vanilla_profile.as_deref(),
            Some(CLASSIC_YR_PROFILE_ID)
        );

        let _ = std::fs::remove_dir_all(&settings_dir);
        let _ = std::fs::remove_dir_all(&mod_dir);
    }
}
