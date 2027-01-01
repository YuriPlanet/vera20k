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

/// Basic retains the original Default ID and any saved customizations.
pub const DEFAULT_PROFILE_ID: &str = "default";

/// Outside the custom slug alphabet so an existing "advanced" file stays accessible.
pub const ADVANCED_PROFILE_ID: &str = "@advanced";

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

/// Maximum number of entries accepted in any one `visible` JSON array.
pub const MAX_VISIBLE_ENTRIES: usize = 128;

/// Controls that can be pinned/shown inside the Skirmish Game Options popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SkirmishControlKey {
    SuperweaponLimit,
    TechLevel,
    UpgradeCrateLimit,
    ProductionQueueLimit,
    Bases,
    FogOfWar,
    MultiEngineer,
    HarvesterTruce,
    NoHarvesterAutoAttack,
    TerrainDeformation,
    SkirmishCheats,
    ExtraUpgradeCrates,
    FixOriginalBugs,
    UnitRebalance,
    Pathfinding,
    BuildingProductionQueue,
    AutoRepair,
    DropshipLoadout,
    CrateMaximum,
    CrateMinimum,
    CrateRegen,
    TiberiumValuePercent,
    TiberiumGrowthPercent,
}

impl SkirmishControlKey {
    /// Every control Skirmish Game Options knows how to display, in canonical order.
    pub const ALL: [Self; 23] = [
        Self::SuperweaponLimit,
        Self::TechLevel,
        Self::UpgradeCrateLimit,
        Self::ProductionQueueLimit,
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
        Self::UnitRebalance,
        Self::BuildingProductionQueue,
        Self::AutoRepair,
        Self::DropshipLoadout,
        Self::CrateMaximum,
        Self::CrateMinimum,
        Self::CrateRegen,
        Self::TiberiumValuePercent,
        Self::TiberiumGrowthPercent,
    ];

    /// Baseline four everyday Skirmish checkboxes used by standalone
    /// `GameOptionsDialogState::new` when no explicit `MenuPlan` is passed.
    pub const DEFAULT_VISIBLE: [Self; 4] = [
        Self::Bases,
        Self::FogOfWar,
        Self::MultiEngineer,
        Self::HarvesterTruce,
    ];

    /// Compact five-control Skirmish subset used in unit tests.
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
            Self::ProductionQueueLimit => "ProductionQueueLimit",
            Self::Bases => "Bases",
            Self::FogOfWar => "FogOfWar",
            Self::MultiEngineer => "MultiEngineer",
            Self::HarvesterTruce => "HarvesterTruce",
            Self::NoHarvesterAutoAttack => "NoHarvesterAutoAttack",
            Self::TerrainDeformation => "TerrainDeformation",
            Self::SkirmishCheats => "SkirmishCheats",
            Self::ExtraUpgradeCrates => "ExtraUpgradeCrates",
            Self::FixOriginalBugs => "FixOriginalBugs",
            Self::UnitRebalance => "UnitRebalance",
            Self::Pathfinding => "Pathfinding",
            Self::BuildingProductionQueue => "BuildingProductionQueue",
            Self::AutoRepair => "AutoRepair",
            Self::DropshipLoadout => "DropshipLoadout",
            Self::CrateMaximum => "CrateMaximum",
            Self::CrateMinimum => "CrateMinimum",
            Self::CrateRegen => "CrateRegen",
            Self::TiberiumValuePercent => "TiberiumValuePercent",
            Self::TiberiumGrowthPercent => "TiberiumGrowthPercent",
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
            Self::SuperweaponLimit
                | Self::TechLevel
                | Self::UpgradeCrateLimit
                | Self::ProductionQueueLimit
                | Self::CrateMaximum
                | Self::CrateMinimum
                | Self::CrateRegen
                | Self::TiberiumValuePercent
                | Self::TiberiumGrowthPercent
        )
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::SuperweaponLimit => "VERA:SuperweaponLimit",
            Self::TechLevel => "VERA:TechLevel",
            Self::UpgradeCrateLimit => "VERA:UpgradeCrateLimit",
            Self::ProductionQueueLimit => "VERA:ProductionQueueLimit",
            Self::Bases => "VERA:Bases",
            Self::FogOfWar => "VERA:FogOfWar",
            Self::MultiEngineer => "VERA:MultiEngineer",
            Self::HarvesterTruce => "VERA:HarvesterTruce",
            Self::NoHarvesterAutoAttack => "VERA:NoHarvesterAutoAttack",
            Self::TerrainDeformation => "VERA:TerrainDeformation",
            Self::SkirmishCheats => "VERA:SkirmishCheats",
            Self::ExtraUpgradeCrates => "VERA:ExtraUpgradeCrates",
            Self::FixOriginalBugs => "VERA:FixOriginalBugs",
            Self::UnitRebalance => "VERA:UnitRebalance",
            Self::Pathfinding => "VERA:Pathfinding",
            Self::BuildingProductionQueue => "VERA:BuildingProductionQueue",
            Self::AutoRepair => "VERA:AutoRepair",
            Self::DropshipLoadout => "VERA:DropshipLoadoutOption",
            Self::CrateMaximum => "VERA:CrateMaximum",
            Self::CrateMinimum => "VERA:CrateMinimum",
            Self::CrateRegen => "VERA:CrateRegen",
            Self::TiberiumValuePercent => "VERA:TiberiumValuePercent",
            Self::TiberiumGrowthPercent => "VERA:TiberiumGrowthPercent",
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::SuperweaponLimit => "VERA:SuperweaponLimitHelp",
            Self::TechLevel => "VERA:TechLevelHelp",
            Self::UpgradeCrateLimit => "VERA:UpgradeCrateLimitHelp",
            Self::ProductionQueueLimit => "VERA:ProductionQueueLimitHelp",
            Self::Bases => "VERA:BasesHelp",
            Self::FogOfWar => "VERA:FogOfWarHelp",
            Self::MultiEngineer => "VERA:MultiEngineerHelp",
            Self::HarvesterTruce => "VERA:HarvesterTruceHelp",
            Self::NoHarvesterAutoAttack => "VERA:NoHarvesterAutoAttackHelp",
            Self::TerrainDeformation => "VERA:TerrainDeformationHelp",
            Self::SkirmishCheats => "VERA:SkirmishCheatsHelp",
            Self::ExtraUpgradeCrates => "VERA:ExtraUpgradeCratesHelp",
            Self::FixOriginalBugs => "VERA:FixOriginalBugsHelp",
            Self::UnitRebalance => "VERA:UnitRebalanceHelp",
            Self::Pathfinding => "VERA:PathfindingHelp",
            Self::BuildingProductionQueue => "VERA:BuildingProductionQueueHelp",
            Self::AutoRepair => "VERA:AutoRepairHelp",
            Self::DropshipLoadout => "VERA:DropshipLoadoutOptionHelp",
            Self::CrateMaximum => "VERA:CrateMaximumHelp",
            Self::CrateMinimum => "VERA:CrateMinimumHelp",
            Self::CrateRegen => "VERA:CrateRegenHelp",
            Self::TiberiumValuePercent => "VERA:TiberiumValuePercentHelp",
            Self::TiberiumGrowthPercent => "VERA:TiberiumGrowthPercentHelp",
        }
    }
}

/// Optional Main Menu → Options pages and controls toggled through [`MenuPlan`].
///
/// Core display, audio and gameplay controls, Profile, Keyboard, Profiles and
/// Main Menu are always available. Language is on Main or General.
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
    RightClickOrders,
    MouseWheelZoom,
    ScrollWheelQueue,
}

impl OptionsControlKey {
    /// Canonical list of all optional Main Menu → Options pages and controls.
    pub const ALL: [Self; 19] = [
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
        Self::RightClickOrders,
        Self::MouseWheelZoom,
        Self::ScrollWheelQueue,
    ];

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
            Self::RightClickOrders => "RightClickOrders",
            Self::MouseWheelZoom => "MouseWheelZoom",
            Self::ScrollWheelQueue => "ScrollWheelQueue",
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
            Self::RightClickOrders => "VERA:RightClickOrders",
            Self::MouseWheelZoom => "VERA:MouseWheelZoom",
            Self::ScrollWheelQueue => "VERA:ScrollWheelQueue",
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
            Self::RightClickOrders => "VERA:RightClickOrdersHelp",
            Self::MouseWheelZoom => "VERA:MouseWheelZoomHelp",
            Self::ScrollWheelQueue => "VERA:ScrollWheelQueueHelp",
        }
    }
}

/// Optional Skirmish Setup screen helper controls outside the retail layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum LobbyElement {
    /// Quick Team Setup dropdown.
    TeamMenu,
    /// Bulk Seat Actions dropdown.
    SeatMenu,
    /// Saved Skirmish Setups button.
    Setups,
    /// Wide Skirmish Switch Layout button.
    LayoutSwitch,
}

impl LobbyElement {
    pub const ALL: [Self; 4] = [
        Self::TeamMenu,
        Self::SeatMenu,
        Self::Setups,
        Self::LayoutSwitch,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::TeamMenu => "TeamMenu",
            Self::SeatMenu => "SeatMenu",
            Self::Setups => "Setups",
            Self::LayoutSwitch => "LayoutSwitch",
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
            Self::TeamMenu => "VERA:QuickTeamSetup",
            Self::SeatMenu => "VERA:BulkSeatActions",
            Self::Setups => "VERA:Setups",
            Self::LayoutSwitch => "VERA:SwitchLayout",
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::TeamMenu => "VERA:QuickTeamSetupHelp",
            Self::SeatMenu => "VERA:BulkSeatActionsHelp",
            Self::Setups => "VERA:SetupsHelp",
            Self::LayoutSwitch => "VERA:SwitchLayoutHelp",
        }
    }
}

/// Optional hardware, window, and updater controls on Main Menu Options and the Esc menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SystemElement {
    DisplayDevice,
    VSync,
    GraphicsApi,
    LockCursor,
    AudioOutput,
    CheckForUpdates,
    PerformanceStats,
    SetWindowSize,
}

impl SystemElement {
    pub const ALL: [Self; 8] = [
        Self::DisplayDevice,
        Self::VSync,
        Self::GraphicsApi,
        Self::LockCursor,
        Self::AudioOutput,
        Self::CheckForUpdates,
        Self::PerformanceStats,
        Self::SetWindowSize,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DisplayDevice => "DisplayDevice",
            Self::VSync => "VSync",
            Self::GraphicsApi => "GraphicsApi",
            Self::LockCursor => "LockCursor",
            Self::AudioOutput => "AudioOutput",
            Self::CheckForUpdates => "CheckForUpdates",
            Self::PerformanceStats => "PerformanceStats",
            Self::SetWindowSize => "SetWindowSize",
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
            Self::DisplayDevice => "VERA:Display",
            Self::VSync => "VERA:VSync",
            Self::GraphicsApi => "VERA:GraphicsApi",
            Self::LockCursor => "VERA:LockCursor",
            Self::AudioOutput => "VERA:AudioOutput",
            Self::CheckForUpdates => "VERA:CheckForUpdates",
            Self::PerformanceStats => "VERA:PerformanceStats",
            Self::SetWindowSize => "VERA:SetWindowSize",
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::DisplayDevice => "VERA:DisplayHelp",
            Self::VSync => "VERA:VSyncHelp",
            Self::GraphicsApi => "VERA:GraphicsApiHelp",
            Self::LockCursor => "VERA:LockCursorHelp",
            Self::AudioOutput => "VERA:AudioOutputHelp",
            Self::CheckForUpdates => "VERA:CheckForUpdatesHelp",
            Self::PerformanceStats => "VERA:PerformanceStatsHelp",
            Self::SetWindowSize => "VERA:SetWindowSizeHelp",
        }
    }
}

/// Optional extra controls inside the in-game pause menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum BattleElement {
    /// VERA20k's extra in-game settings tabs (Display, Gameplay, General, Interface, Mouse).
    SettingsTabs,
    /// In-game Edit Layout button.
    EditLayout,
    /// In-game Experimental shortcut button.
    ExperimentalLink,
}

impl BattleElement {
    pub const ALL: [Self; 3] = [
        Self::SettingsTabs,
        Self::EditLayout,
        Self::ExperimentalLink,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::SettingsTabs => "SettingsTabs",
            Self::EditLayout => "EditLayout",
            Self::ExperimentalLink => "ExperimentalLink",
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
            Self::SettingsTabs => "VERA:BattleSettingsTabs",
            Self::EditLayout => "VERA:LayoutEdit",
            Self::ExperimentalLink => "VERA:Experimental",
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::SettingsTabs => "VERA:BattleSettingsTabsHelp",
            Self::EditLayout => "VERA:EditLayoutHelp",
            Self::ExperimentalLink => "VERA:ExperimentalHelp",
        }
    }
}

/// One optional UI page or control governed by [`MenuPlan`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum UiElement {
    Rule(SkirmishControlKey),
    Options(OptionsControlKey),
    Lobby(LobbyElement),
    System(SystemElement),
    Battle(BattleElement),
}

impl UiElement {
    const RULE_SHIFT: u32 = 0;
    const OPTIONS_SHIFT: u32 = SkirmishControlKey::ALL.len() as u32;
    const LOBBY_SHIFT: u32 = Self::OPTIONS_SHIFT + OptionsControlKey::ALL.len() as u32;
    const SYSTEM_SHIFT: u32 = Self::LOBBY_SHIFT + LobbyElement::ALL.len() as u32;
    const BATTLE_SHIFT: u32 = Self::SYSTEM_SHIFT + SystemElement::ALL.len() as u32;
    pub const TOTAL_COUNT: usize = SkirmishControlKey::ALL.len()
        + OptionsControlKey::ALL.len()
        + LobbyElement::ALL.len()
        + SystemElement::ALL.len()
        + BattleElement::ALL.len();

    /// Canonical list of all optional UI elements across every governed menu.
    pub const ALL: [Self; Self::TOTAL_COUNT] = [
        Self::Rule(SkirmishControlKey::SuperweaponLimit),
        Self::Rule(SkirmishControlKey::TechLevel),
        Self::Rule(SkirmishControlKey::UpgradeCrateLimit),
        Self::Rule(SkirmishControlKey::ProductionQueueLimit),
        Self::Rule(SkirmishControlKey::Bases),
        Self::Rule(SkirmishControlKey::FogOfWar),
        Self::Rule(SkirmishControlKey::MultiEngineer),
        Self::Rule(SkirmishControlKey::HarvesterTruce),
        Self::Rule(SkirmishControlKey::NoHarvesterAutoAttack),
        Self::Rule(SkirmishControlKey::TerrainDeformation),
        Self::Rule(SkirmishControlKey::SkirmishCheats),
        Self::Rule(SkirmishControlKey::ExtraUpgradeCrates),
        Self::Rule(SkirmishControlKey::FixOriginalBugs),
        Self::Rule(SkirmishControlKey::Pathfinding),
        Self::Rule(SkirmishControlKey::UnitRebalance),
        Self::Rule(SkirmishControlKey::BuildingProductionQueue),
        Self::Rule(SkirmishControlKey::AutoRepair),
        Self::Rule(SkirmishControlKey::DropshipLoadout),
        Self::Rule(SkirmishControlKey::CrateMaximum),
        Self::Rule(SkirmishControlKey::CrateMinimum),
        Self::Rule(SkirmishControlKey::CrateRegen),
        Self::Rule(SkirmishControlKey::TiberiumValuePercent),
        Self::Rule(SkirmishControlKey::TiberiumGrowthPercent),
        Self::Options(OptionsControlKey::EnhancementsPage),
        Self::Options(OptionsControlKey::ExperimentalPage),
        Self::Options(OptionsControlKey::ExtensionsPage),
        Self::Options(OptionsControlKey::OriginalShape),
        Self::Options(OptionsControlKey::RenderInterpolation),
        Self::Options(OptionsControlKey::ShiftQueue),
        Self::Options(OptionsControlKey::BuildingProductionQueue),
        Self::Options(OptionsControlKey::Font),
        Self::Options(OptionsControlKey::HdLook),
        Self::Options(OptionsControlKey::YrOriginalStyle),
        Self::Options(OptionsControlKey::WideMainMenu),
        Self::Options(OptionsControlKey::SmoothOnlineMenus),
        Self::Options(OptionsControlKey::HdMapPreviews),
        Self::Options(OptionsControlKey::VeraIcon),
        Self::Options(OptionsControlKey::SkipIntro),
        Self::Options(OptionsControlKey::ShowStringKeys),
        Self::Options(OptionsControlKey::RightClickOrders),
        Self::Options(OptionsControlKey::MouseWheelZoom),
        Self::Options(OptionsControlKey::ScrollWheelQueue),
        Self::Lobby(LobbyElement::TeamMenu),
        Self::Lobby(LobbyElement::SeatMenu),
        Self::Lobby(LobbyElement::Setups),
        Self::Lobby(LobbyElement::LayoutSwitch),
        Self::System(SystemElement::DisplayDevice),
        Self::System(SystemElement::VSync),
        Self::System(SystemElement::GraphicsApi),
        Self::System(SystemElement::LockCursor),
        Self::System(SystemElement::AudioOutput),
        Self::System(SystemElement::CheckForUpdates),
        Self::System(SystemElement::PerformanceStats),
        Self::System(SystemElement::SetWindowSize),
        Self::Battle(BattleElement::SettingsTabs),
        Self::Battle(BattleElement::EditLayout),
        Self::Battle(BattleElement::ExperimentalLink),
    ];

    pub const fn bit(self) -> u64 {
        match self {
            Self::Rule(key) => 1u64 << (Self::RULE_SHIFT + key as u32),
            Self::Options(key) => 1u64 << (Self::OPTIONS_SHIFT + key as u32),
            Self::Lobby(key) => 1u64 << (Self::LOBBY_SHIFT + key as u32),
            Self::System(key) => 1u64 << (Self::SYSTEM_SHIFT + key as u32),
            Self::Battle(key) => 1u64 << (Self::BATTLE_SHIFT + key as u32),
        }
    }

    /// Namespaced wire token for JSON (`"skirmish:FogOfWar"`, `"options:ShiftQueue"`, ...).
    pub fn to_token(self) -> String {
        match self {
            Self::Rule(key) => format!("skirmish:{}", key.as_str()),
            Self::Options(key) => format!("options:{}", key.as_str()),
            Self::Lobby(key) => format!("lobby:{}", key.as_str()),
            Self::System(key) => format!("system:{}", key.as_str()),
            Self::Battle(key) => format!("battle:{}", key.as_str()),
        }
    }

    pub fn parse_token(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        let (ns, name) = trimmed.split_once(':')?;
        let ns = ns.trim();
        let name = name.trim();
        if ns.eq_ignore_ascii_case("skirmish") {
            SkirmishControlKey::parse(name).map(Self::Rule)
        } else if ns.eq_ignore_ascii_case("options") {
            OptionsControlKey::parse(name).map(Self::Options)
        } else if ns.eq_ignore_ascii_case("lobby") {
            LobbyElement::parse(name).map(Self::Lobby)
        } else if ns.eq_ignore_ascii_case("system") {
            SystemElement::parse(name).map(Self::System)
        } else if ns.eq_ignore_ascii_case("battle") {
            BattleElement::parse(name).map(Self::Battle)
        } else {
            None
        }
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::Rule(key) => key.label_key(),
            Self::Options(key) => key.label_key(),
            Self::Lobby(key) => key.label_key(),
            Self::System(key) => key.label_key(),
            Self::Battle(key) => key.label_key(),
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::Rule(key) => key.help_key(),
            Self::Options(key) => key.help_key(),
            Self::Lobby(key) => key.help_key(),
            Self::System(key) => key.help_key(),
            Self::Battle(key) => key.help_key(),
        }
    }
}

/// Coarse player-facing feature groups that expand into [`UiElement`] bitsets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum FeatureGroup {
    MatchOptions,
    VeraRules,
    LobbyTools,
    BattleMenu,
    System,
    General,
    Enhancements,
    Experimental,
    Extensions,
}

const MATCH_OPTIONS_ELEMENTS: &[UiElement] = &[
    UiElement::Rule(SkirmishControlKey::TechLevel),
    UiElement::Rule(SkirmishControlKey::Bases),
    UiElement::Rule(SkirmishControlKey::FogOfWar),
    UiElement::Rule(SkirmishControlKey::MultiEngineer),
    UiElement::Rule(SkirmishControlKey::HarvesterTruce),
    UiElement::Rule(SkirmishControlKey::NoHarvesterAutoAttack),
];

const VERA_RULES_ELEMENTS: &[UiElement] = &[
    UiElement::Rule(SkirmishControlKey::SuperweaponLimit),
    UiElement::Rule(SkirmishControlKey::UpgradeCrateLimit),
    UiElement::Rule(SkirmishControlKey::ProductionQueueLimit),
    UiElement::Rule(SkirmishControlKey::ExtraUpgradeCrates),
    UiElement::Rule(SkirmishControlKey::TerrainDeformation),
    UiElement::Rule(SkirmishControlKey::FixOriginalBugs),
    UiElement::Rule(SkirmishControlKey::UnitRebalance),
    UiElement::Rule(SkirmishControlKey::Pathfinding),
    UiElement::Rule(SkirmishControlKey::BuildingProductionQueue),
    UiElement::Rule(SkirmishControlKey::AutoRepair),
    UiElement::Rule(SkirmishControlKey::DropshipLoadout),
    UiElement::Rule(SkirmishControlKey::SkirmishCheats),
    UiElement::Rule(SkirmishControlKey::CrateMaximum),
    UiElement::Rule(SkirmishControlKey::CrateMinimum),
    UiElement::Rule(SkirmishControlKey::CrateRegen),
    UiElement::Rule(SkirmishControlKey::TiberiumValuePercent),
    UiElement::Rule(SkirmishControlKey::TiberiumGrowthPercent),
];

const LOBBY_TOOLS_ELEMENTS: &[UiElement] = &[
    UiElement::Lobby(LobbyElement::TeamMenu),
    UiElement::Lobby(LobbyElement::SeatMenu),
    UiElement::Lobby(LobbyElement::Setups),
    UiElement::Lobby(LobbyElement::LayoutSwitch),
];

const BATTLE_MENU_ELEMENTS: &[UiElement] = &[
    UiElement::Battle(BattleElement::SettingsTabs),
    UiElement::Battle(BattleElement::EditLayout),
    UiElement::Battle(BattleElement::ExperimentalLink),
];

const SYSTEM_ELEMENTS: &[UiElement] = &[
    UiElement::System(SystemElement::DisplayDevice),
    UiElement::System(SystemElement::VSync),
    UiElement::System(SystemElement::GraphicsApi),
    UiElement::System(SystemElement::LockCursor),
    UiElement::System(SystemElement::AudioOutput),
    UiElement::System(SystemElement::CheckForUpdates),
    UiElement::System(SystemElement::PerformanceStats),
    UiElement::System(SystemElement::SetWindowSize),
];

const GENERAL_ELEMENTS: &[UiElement] = &[
    UiElement::Options(OptionsControlKey::Font),
    UiElement::Options(OptionsControlKey::HdLook),
    UiElement::Options(OptionsControlKey::YrOriginalStyle),
    UiElement::Options(OptionsControlKey::WideMainMenu),
    UiElement::Options(OptionsControlKey::SmoothOnlineMenus),
    UiElement::Options(OptionsControlKey::HdMapPreviews),
    UiElement::Options(OptionsControlKey::VeraIcon),
    UiElement::Options(OptionsControlKey::SkipIntro),
    UiElement::Options(OptionsControlKey::ShowStringKeys),
];

const ENHANCEMENTS_ELEMENTS: &[UiElement] = &[
    UiElement::Options(OptionsControlKey::EnhancementsPage),
    UiElement::Options(OptionsControlKey::OriginalShape),
    UiElement::Options(OptionsControlKey::RenderInterpolation),
    UiElement::Options(OptionsControlKey::ShiftQueue),
    UiElement::Options(OptionsControlKey::RightClickOrders),
    UiElement::Options(OptionsControlKey::MouseWheelZoom),
    UiElement::Options(OptionsControlKey::ScrollWheelQueue),
    UiElement::Options(OptionsControlKey::BuildingProductionQueue),
];

const EXPERIMENTAL_ELEMENTS: &[UiElement] =
    &[UiElement::Options(OptionsControlKey::ExperimentalPage)];

const EXTENSIONS_ELEMENTS: &[UiElement] =
    &[UiElement::Options(OptionsControlKey::ExtensionsPage)];

const fn elements_bits(mut elements: &[UiElement]) -> u64 {
    let mut bits = 0u64;
    while let [first, rest @ ..] = elements {
        bits |= first.bit();
        elements = rest;
    }
    bits
}

impl FeatureGroup {
    pub const ALL: [Self; 9] = [
        Self::MatchOptions,
        Self::VeraRules,
        Self::LobbyTools,
        Self::BattleMenu,
        Self::System,
        Self::General,
        Self::Enhancements,
        Self::Experimental,
        Self::Extensions,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MatchOptions => "match-options",
            Self::VeraRules => "vera-rules",
            Self::LobbyTools => "lobby-tools",
            Self::BattleMenu => "battle-menu",
            Self::System => "system",
            Self::General => "general",
            Self::Enhancements => "enhancements",
            Self::Experimental => "experimental",
            Self::Extensions => "extensions",
        }
    }

    pub fn parse(token: &str) -> Option<Self> {
        let trimmed = token.trim();
        Self::ALL
            .into_iter()
            .find(|group| group.as_str().eq_ignore_ascii_case(trimmed))
    }

    pub const fn elements(self) -> &'static [UiElement] {
        match self {
            Self::MatchOptions => MATCH_OPTIONS_ELEMENTS,
            Self::VeraRules => VERA_RULES_ELEMENTS,
            Self::LobbyTools => LOBBY_TOOLS_ELEMENTS,
            Self::BattleMenu => BATTLE_MENU_ELEMENTS,
            Self::System => SYSTEM_ELEMENTS,
            Self::General => GENERAL_ELEMENTS,
            Self::Enhancements => ENHANCEMENTS_ELEMENTS,
            Self::Experimental => EXPERIMENTAL_ELEMENTS,
            Self::Extensions => EXTENSIONS_ELEMENTS,
        }
    }

    pub const fn bits(self) -> u64 {
        elements_bits(self.elements())
    }

    pub const fn contains(self, element: UiElement) -> bool {
        (self.bits() & element.bit()) != 0
    }

    pub const fn label_key(self) -> &'static str {
        match self {
            Self::MatchOptions => "VERA:MenuGroupMatchOptions",
            Self::VeraRules => "VERA:MenuGroupVeraRules",
            Self::LobbyTools => "VERA:MenuGroupLobbyTools",
            Self::BattleMenu => "VERA:MenuGroupBattleMenu",
            Self::System => "VERA:MenuGroupSystem",
            Self::General => "VERA:General",
            Self::Enhancements => "VERA:Enhancements",
            Self::Experimental => "VERA:Experimental",
            Self::Extensions => "VERA:ExtensionsOptions",
        }
    }

    pub const fn help_key(self) -> &'static str {
        match self {
            Self::MatchOptions => "VERA:MenuGroupMatchOptionsHelp",
            Self::VeraRules => "VERA:MenuGroupVeraRulesHelp",
            Self::LobbyTools => "VERA:MenuGroupLobbyToolsHelp",
            Self::BattleMenu => "VERA:MenuGroupBattleMenuHelp",
            Self::System => "VERA:MenuGroupSystemHelp",
            Self::General => "VERA:GeneralPageHelp",
            Self::Enhancements => "VERA:EnhancementsHelp",
            Self::Experimental => "VERA:ExperimentalHelp",
            Self::Extensions => "VERA:ExtensionsOptionsHelp",
        }
    }
}

/// Resolved menu visibility across Main Menu Options, Skirmish Setup,
/// Skirmish Game Options, In-Game Pause Menu, and Front-End Esc Menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuPlan {
    shown: u64,
    profile_controls: bool,
}

impl Default for MenuPlan {
    fn default() -> Self {
        Self::standard()
    }
}

impl MenuPlan {
    pub const ALL_BITS: u64 = (1u64 << UiElement::TOTAL_COUNT) - 1;
    const RULE_BITS: u64 = (1u64 << SkirmishControlKey::ALL.len()) - 1;

    /// Ordinary play exposes all supported options directly, without a picker or editor.
    pub const fn standard() -> Self {
        Self {
            shown: Self::ALL_BITS,
            profile_controls: false,
        }
    }

    pub const fn shows_profiles(self) -> bool {
        self.profile_controls
    }

    pub const fn simple() -> Self {
        Self {
            shown: 0,
            profile_controls: true,
        }
    }

    pub const fn full() -> Self {
        Self {
            shown: Self::ALL_BITS,
            profile_controls: true,
        }
    }

    pub const fn is_full(self) -> bool {
        self.shown == Self::ALL_BITS
    }

    /// The active profile owns the whole menu. Individual exclusions win over groups.
    pub fn resolve(visible: &VisibleControls) -> Self {
        let mut plan = Self::simple();
        for &group in &visible.groups {
            plan = plan.with_group(group);
        }
        for &element in &visible.show {
            plan.surface_element(element);
        }
        for &element in &visible.hide {
            plan = plan.without_element(element);
        }
        plan
    }

    pub const fn shows(self, element: UiElement) -> bool {
        (self.shown & element.bit()) != 0
    }

    pub const fn shows_option(self, key: OptionsControlKey) -> bool {
        self.shows(UiElement::Options(key))
    }

    pub const fn shows_lobby(self, key: LobbyElement) -> bool {
        self.shows(UiElement::Lobby(key))
    }

    pub const fn shows_system(self, key: SystemElement) -> bool {
        self.shows(UiElement::System(key))
    }

    pub const fn shows_battle(self, key: BattleElement) -> bool {
        self.shows(UiElement::Battle(key))
    }

    /// True when every element in `group` is currently shown.
    pub const fn shows_group(self, group: FeatureGroup) -> bool {
        let mask = group.bits();
        (self.shown & mask) == mask
    }

    /// True when at least one Skirmish Game Options control is visible.
    pub const fn shows_any_skirmish_rule(self) -> bool {
        (self.shown & Self::RULE_BITS) != 0
    }

    /// True when `Language` sits directly on Main Menu → Options (`LauncherMain`)
    /// in the slot otherwise occupied by the `Display` monitor selector.
    pub const fn shows_main_page_language(self) -> bool {
        !self.shows_system(SystemElement::DisplayDevice)
    }

    /// True when the `General` button appears on Main Menu → Options' right rail.
    ///
    /// Invariant: `shows_main_page_language() || shows_general_page()` is always
    /// true so `Language` can never become unreachable.
    pub const fn shows_general_page(self) -> bool {
        self.shows_system(SystemElement::DisplayDevice)
            || self.shows_system(SystemElement::CheckForUpdates)
            || (self.shown & FeatureGroup::General.bits()) != 0
    }

    /// Number of optional right-rail subpage buttons (`Enhancements`,
    /// `Experimental`, `Extensions`, `General`) shown on `LauncherMain`.
    pub const fn optional_options_subpage_count(self) -> u32 {
        self.shows_option(OptionsControlKey::EnhancementsPage) as u32
            + self.shows_option(OptionsControlKey::ExperimentalPage) as u32
            + self.shows_option(OptionsControlKey::ExtensionsPage) as u32
            + self.shows_general_page() as u32
    }

    /// Force-surface one [`UiElement`] after overlay resolution (e.g. a
    /// non-standard match rule or Android's touch controls page).
    pub fn surface_element(&mut self, element: UiElement) {
        self.shown |= element.bit();
    }

    /// Force-surface one Skirmish match rule so modified rules are never hidden.
    pub fn surface_rule(&mut self, key: SkirmishControlKey) {
        self.surface_element(UiElement::Rule(key));
    }

    pub const fn with_element(self, element: UiElement) -> Self {
        Self {
            shown: (self.shown | element.bit()) & Self::ALL_BITS,
            ..self
        }
    }

    pub const fn without_element(self, element: UiElement) -> Self {
        Self {
            shown: self.shown & !element.bit(),
            ..self
        }
    }

    pub const fn with_group(self, group: FeatureGroup) -> Self {
        Self {
            shown: (self.shown | group.bits()) & Self::ALL_BITS,
            ..self
        }
    }

    /// Canonical ordered list of visible Skirmish Game Options controls.
    pub fn skirmish_rules(self) -> Vec<SkirmishControlKey> {
        SkirmishControlKey::ALL
            .into_iter()
            .filter(|&key| self.shows(UiElement::Rule(key)))
            .collect()
    }
}

/// Skirmish queue sizes include the active build. Zero preserves the game rules.
/// Profiles, the slider and the rules layer all use the same steps.
pub const PRODUCTION_QUEUE_LIMITS: [i32; 6] = [0, 50, 100, 250, 500, 1000];

pub fn admitted_production_queue_limit(total: i32) -> i32 {
    if PRODUCTION_QUEUE_LIMITS.contains(&total) {
        total
    } else {
        0
    }
}

/// Crate count steps of the Skirmish Game Options sliders and Play Profiles:
/// 0 keeps the scenario's own `[CrateRules]` value.
pub const CRATE_COUNT_STEPS: [i32; 10] = [0, 1, 2, 4, 8, 16, 32, 64, 128, 255];
/// Average minutes between crate regenerations; 0 keeps the scenario's own.
pub const CRATE_REGEN_STEPS: [i32; 7] = [0, 1, 2, 3, 5, 10, 15];
/// Tiberium value and growth/spread speed percentages: 100 keeps the
/// scenario's own rules; 0 growth stops both growth and spread.
pub const TIBERIUM_PERCENT_STEPS: [i32; 8] = [0, 25, 50, 75, 100, 150, 200, 300];

/// Snap a value to the nearest step, so a hand-edited `VERA.INI` value still
/// maps to a legal Play Profile setting and slider position.
pub fn nearest_step(steps: &[i32], value: i32) -> i32 {
    steps
        .iter()
        .copied()
        .min_by_key(|step| (i64::from(*step) - i64::from(value)).abs())
        .unwrap_or(value)
}

/// Slider position of `value` among `steps`, clamped to the ends.
pub fn step_position(steps: &[i32], value: i32) -> i32 {
    let nearest = nearest_step(steps, value);
    steps
        .iter()
        .position(|step| *step == nearest)
        .unwrap_or(0) as i32
}

/// A step value from a slider position, clamped to the ends.
pub fn step_value(steps: &[i32], position: i32) -> i32 {
    steps
        .get(position.max(0) as usize)
        .copied()
        .or_else(|| steps.last().copied())
        .unwrap_or(0)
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
    /// Ordered numeric choices. Save the number rather than the slider position.
    Steps(&'static [i32]),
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
/// A profile may show or hide a control without storing its value. Mouse
/// controls, Shift-click batching, widescreen menus and zoom stay in VERA.INI
/// alongside device choices, language and key bindings.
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
        key: "ProductionQueueLimit",
        label_key: "VERA:ProductionQueueLimit",
        help_key: "VERA:ProductionQueueLimitHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Steps(&PRODUCTION_QUEUE_LIMITS),
        default: SettingDefault::Int(0),
        skirmish_control: Some(SkirmishControlKey::ProductionQueueLimit),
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
        key: "UnitRebalance",
        label_key: "VERA:UnitRebalance",
        help_key: "VERA:UnitRebalanceHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::UnitRebalance),
    },
    SettingSpec {
        key: "DropshipLoadout",
        label_key: "VERA:DropshipLoadoutOption",
        help_key: "VERA:DropshipLoadoutOptionHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
        skirmish_control: Some(SkirmishControlKey::DropshipLoadout),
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
    SettingSpec {
        key: "CrateMaximum",
        label_key: "VERA:CrateMaximum",
        help_key: "VERA:CrateMaximumHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Steps(&CRATE_COUNT_STEPS),
        default: SettingDefault::Int(0),
        skirmish_control: Some(SkirmishControlKey::CrateMaximum),
    },
    SettingSpec {
        key: "CrateMinimum",
        label_key: "VERA:CrateMinimum",
        help_key: "VERA:CrateMinimumHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Steps(&CRATE_COUNT_STEPS),
        default: SettingDefault::Int(0),
        skirmish_control: Some(SkirmishControlKey::CrateMinimum),
    },
    SettingSpec {
        key: "CrateRegen",
        label_key: "VERA:CrateRegen",
        help_key: "VERA:CrateRegenHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Steps(&CRATE_REGEN_STEPS),
        default: SettingDefault::Int(0),
        skirmish_control: Some(SkirmishControlKey::CrateRegen),
    },
    SettingSpec {
        key: "TiberiumValuePercent",
        label_key: "VERA:TiberiumValuePercent",
        help_key: "VERA:TiberiumValuePercentHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Steps(&TIBERIUM_PERCENT_STEPS),
        default: SettingDefault::Int(100),
        skirmish_control: Some(SkirmishControlKey::TiberiumValuePercent),
    },
    SettingSpec {
        key: "TiberiumGrowthPercent",
        label_key: "VERA:TiberiumGrowthPercent",
        help_key: "VERA:TiberiumGrowthPercentHelp",
        category: SettingCategory::SkirmishRules,
        scope: SettingScope::Skirmish,
        kind: SettingKind::Steps(&TIBERIUM_PERCENT_STEPS),
        default: SettingDefault::Int(100),
        skirmish_control: Some(SkirmishControlKey::TiberiumGrowthPercent),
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
        key: "EvaNotificationCompensation",
        label_key: "VERA:EvaNotificationCompensation",
        help_key: "VERA:EvaNotificationCompensationHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Int { min: 0, max: 3 },
        default: SettingDefault::Int(0),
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
        key: "PlacementPreview",
        label_key: "VERA:PlacementPreview",
        help_key: "VERA:PlacementPreviewHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(false),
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
        key: "TeammateCursors",
        label_key: "VERA:TeammateCursors",
        help_key: "VERA:TeammateCursorsHelp",
        category: SettingCategory::HudAndWidgets,
        scope: SettingScope::Local,
        kind: SettingKind::Bool,
        default: SettingDefault::Bool(true),
        skirmish_control: None,
    },
];

/// Look up an allowlisted setting specification by key (case-insensitive).
pub fn setting_spec(key: &str) -> Option<&'static SettingSpec> {
    SETTING_SPECS
        .iter()
        .find(|spec| spec.key.eq_ignore_ascii_case(key))
}

/// Menu groups and individual controls for one profile.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct VisibleControls {
    /// Coarse feature groups shown by this profile.
    pub groups: BTreeSet<FeatureGroup>,
    /// Individual UI elements pinned visible by this profile.
    pub show: BTreeSet<UiElement>,
    /// Individual UI elements hidden by this profile.
    pub hide: BTreeSet<UiElement>,
}

impl VisibleControls {
    pub fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.show.is_empty() && self.hide.is_empty()
    }

    /// A group choice replaces any individual exceptions in that group.
    pub fn set_group_visible(&mut self, group: FeatureGroup, visible: bool) {
        for element in group.elements() {
            self.hide.remove(element);
            self.show.remove(element);
        }
        if visible {
            self.groups.insert(group);
        } else {
            self.groups.remove(&group);
        }
    }

    /// Store only exceptions to the profile's own groups.
    pub fn set_element_visible(&mut self, element: UiElement, visible: bool) {
        self.show.remove(&element);
        self.hide.remove(&element);
        if self.groups.iter().any(|group| group.contains(element)) {
            if !visible {
                self.hide.insert(element);
            }
        } else if visible {
            self.show.insert(element);
        }
    }
}

/// One VERA20k Play Profile.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayProfile {
    /// Stable built-in identifier or custom filename slug.
    pub id: String,
    /// Human-readable profile name.
    pub name: String,
    /// Optional short description shown in the Profiles list.
    pub description: String,
    /// Optional creator label for shared profiles.
    pub author: String,
    /// Editing a read-only preset creates a custom copy.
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
    /// For recognizing an unchanged mod on upgrade. Never serialized or copied
    /// into a personal profile.
    pub legacy_mod_fingerprints: Vec<String>,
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    groups: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    show: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    hide: Vec<String>,
    /// Legacy v1 field: read into `show` (`skirmish:<Key>`), no longer emitted.
    #[serde(default, skip_serializing)]
    skirmish_game_options: Option<Vec<String>>,
    /// Legacy v1 field: read into `show` (`options:<Key>`), no longer emitted.
    #[serde(default, skip_serializing)]
    options_menu: Option<Vec<String>>,
}

impl WireVisible {
    fn is_empty(&self) -> bool {
        self.groups.is_empty() && self.show.is_empty() && self.hide.is_empty()
    }
}

/// Whether `id` is one of the read-only built-in or mod-shipped presets.
pub fn is_built_in_preset_id(id: &str) -> bool {
    id.eq_ignore_ascii_case(ADVANCED_PROFILE_ID)
        || id.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID)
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

/// Convert a display name into a safe, deterministic, lowercase ASCII filename
/// slug of at most [`MAX_ID_CHARS`] bytes.
///
/// Ordinary short ASCII names keep clean human-readable slugs (`"My Profile"` ->
/// `"my-profile"`). Non-ASCII names, Windows-reserved device stems, names whose
/// ASCII slug exceeds [`MAX_ID_CHARS`], and punctuation-only names include a
/// deterministic 32-bit FNV-1a hex suffix so distinct names never collapse onto
/// the same slug. The function is idempotent on every slug it returns.
pub fn slugify_id(name: &str) -> String {
    let trimmed = name.trim();
    let mut full_slug = String::new();
    let mut prev_dash = false;
    let mut has_non_ascii = false;
    for ch in trimmed.chars() {
        if ch.is_ascii_alphanumeric() {
            full_slug.push(ch.to_ascii_lowercase());
            prev_dash = false;
        } else {
            if !ch.is_ascii() {
                has_non_ascii = true;
            }
            if !prev_dash && !full_slug.is_empty() {
                full_slug.push('-');
                prev_dash = true;
            }
        }
    }
    while full_slug.ends_with('-') {
        full_slug.pop();
    }
    let truncated = full_slug.len() > MAX_ID_CHARS;
    let reserved = is_windows_reserved_stem(&full_slug);
    let empty_non_blank = full_slug.is_empty() && !trimmed.is_empty();
    if has_non_ascii || truncated || reserved || empty_non_blank {
        let hash = format!("{:08x}", fnv1a_32(trimmed.to_lowercase().as_bytes()));
        let base = if full_slug.is_empty() {
            String::from("profile")
        } else if reserved {
            format!("profile-{full_slug}")
        } else {
            full_slug
        };
        let max_prefix = MAX_ID_CHARS.saturating_sub(hash.len().saturating_add(1));
        let mut prefix: String = base.chars().take(max_prefix).collect();
        while prefix.ends_with('-') {
            prefix.pop();
        }
        if prefix.is_empty() {
            format!("profile-{hash}")
        } else {
            format!("{prefix}-{hash}")
        }
    } else if full_slug.is_empty() {
        String::from("profile")
    } else {
        full_slug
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

fn normalize_bool(raw: &serde_json::Value) -> Option<SettingValue> {
    match raw {
        serde_json::Value::Bool(v) => Some(SettingValue::Bool(*v)),
        serde_json::Value::String(s) => match s.trim().to_ascii_lowercase().as_str() {
            "yes" | "true" | "1" | "on" => Some(SettingValue::Bool(true)),
            "no" | "false" | "0" | "off" => Some(SettingValue::Bool(false)),
            _ => None,
        },
        _ => None,
    }
}

/// Normalize one candidate JSON value against its allowlisted [`SettingSpec`].
pub fn normalize_setting_value(
    spec: &SettingSpec,
    raw: &serde_json::Value,
) -> Option<SettingValue> {
    match spec.kind {
        SettingKind::Bool => normalize_bool(raw),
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
        SettingKind::Steps(steps) => {
            let value = i32::try_from(json_to_i64(raw)?).ok()?;
            steps.contains(&value).then_some(SettingValue::Int(value))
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
        SettingKind::Steps(steps) => {
            let now = current.as_int().unwrap_or(0);
            let next = steps.iter().find(|&&n| n > now).or_else(|| steps.first());
            SettingValue::Int(next.copied().unwrap_or(now))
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
        SettingKind::Steps(steps) => {
            let now = current.as_int().unwrap_or(0);
            let next = steps
                .iter()
                .rev()
                .find(|&&n| n < now)
                .or_else(|| steps.last());
            SettingValue::Int(next.copied().unwrap_or(now))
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
    /// Basic and Advanced are always reusable. Explicit customization makes
    /// a personal copy, while ordinary Options edits stay in VERA.INI.
    pub fn default_profile() -> Self {
        Self {
            id: DEFAULT_PROFILE_ID.to_owned(),
            name: String::from("Basic"),
            description: String::from("Everyday settings and a simpler Skirmish menu."),
            author: String::from("VERA20k"),
            built_in_preset: true,
            settings: BTreeMap::new(),
            superweapon_limits: None,
            visible: VisibleControls::default(),
            hud_layout: None,
            legacy_mod_fingerprints: Vec::new(),
        }
    }

    /// Advanced is a menu preset, with no gameplay or personal overrides.
    /// Keeping the groups in the profile also preserves them on copy and share.
    pub fn advanced_profile() -> Self {
        Self {
            id: ADVANCED_PROFILE_ID.to_owned(),
            name: String::from("Advanced"),
            description: String::from("All settings, Skirmish tools and in-game controls."),
            visible: VisibleControls {
                groups: FeatureGroup::ALL.into_iter().collect(),
                ..Default::default()
            },
            ..Self::default_profile()
        }
    }

    /// Legacy presets remain loadable for saved selections and per-mod memory.
    pub fn legacy_preset(id: &str) -> Option<Self> {
        if id.eq_ignore_ascii_case(CLASSIC_YR_PROFILE_ID) {
            Some(Self::classic_yr_preset())
        } else if id.eq_ignore_ascii_case(SKIRMISH_SANDBOX_PROFILE_ID) {
            Some(Self::skirmish_sandbox_preset())
        } else {
            None
        }
    }

    /// Built-in Classic YR starter preset: retail feel with compact retail Skirmish options.
    pub fn classic_yr_preset() -> Self {
        let mut settings = BTreeMap::new();
        settings.insert("VeraPathfinding".to_owned(), SettingValue::Bool(false));
        settings.insert(
            "HealthBars".to_owned(),
            SettingValue::Choice(String::from("Original")),
        );
        settings.insert("UpgradeSymbols".to_owned(), SettingValue::Bool(false));
        settings.insert("ExtraUpgradeCrates".to_owned(), SettingValue::Bool(false));
        settings.insert("UpgradeCrateLimit".to_owned(), SettingValue::Int(0));
        settings.insert("ProductionQueueLimit".to_owned(), SettingValue::Int(0));
        settings.insert("SuperweaponLimit".to_owned(), SettingValue::Int(0));
        settings.insert("TerrainDeformation".to_owned(), SettingValue::Bool(false));
        settings.insert("FixOriginalBugs".to_owned(), SettingValue::Bool(false));
        settings.insert("UnitRebalance".to_owned(), SettingValue::Bool(false));
        settings.insert("DropshipLoadout".to_owned(), SettingValue::Bool(false));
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
                "Original Yuri's Revenge rules with a compact Skirmish menu.",
            ),
            author: String::from("VERA20k"),
            built_in_preset: true,
            settings,
            superweapon_limits: Some(BTreeMap::new()),
            visible: VisibleControls::default(),
            hud_layout: None,
            legacy_mod_fingerprints: Vec::new(),
        }
    }

    /// Built-in Skirmish Sandbox starter preset: arcade Skirmish features enabled
    /// with full Skirmish Game Options shown (leaving Main Menu Options clean).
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
                groups: [FeatureGroup::MatchOptions, FeatureGroup::VeraRules]
                    .into_iter()
                    .collect(),
                show: BTreeSet::new(),
                hide: BTreeSet::new(),
            },
            hud_layout: None,
            legacy_mod_fingerprints: Vec::new(),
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
        copy.legacy_mod_fingerprints.clear();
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
        Self::parse_json_bytes(bytes, false, None)
    }

    /// Strict parser for clipboard JSON imports: refuses bare `{"version":1}`
    /// objects that carry neither a profile name nor any recognized settings.
    pub fn from_clipboard_json_bytes(bytes: &[u8]) -> Result<Self, ProfileError> {
        Self::parse_json_bytes(bytes, true, None)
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
        let mut profile = Self::parse_json_bytes(bytes, false, Some(fallback_name))?;
        profile.id = MOD_PROFILE_ID.to_owned();
        profile.built_in_preset = true;
        Ok(profile)
    }

    fn parse_json_bytes(
        bytes: &[u8],
        require_payload: bool,
        mod_fallback: Option<&str>,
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

        let mut groups = BTreeSet::new();
        for token in wire.visible.groups.into_iter().take(MAX_VISIBLE_ENTRIES) {
            if let Some(group) = FeatureGroup::parse(&token) {
                groups.insert(group);
            }
        }
        let mut show = BTreeSet::new();
        for token in wire.visible.show.into_iter().take(MAX_VISIBLE_ENTRIES) {
            if let Some(element) = UiElement::parse_token(&token) {
                show.insert(element);
            }
        }
        let mut hide = BTreeSet::new();
        for token in wire.visible.hide.into_iter().take(MAX_VISIBLE_ENTRIES) {
            if let Some(element) = UiElement::parse_token(&token) {
                hide.insert(element);
            }
        }
        if let Some(legacy_skirmish) = wire.visible.skirmish_game_options {
            for token in legacy_skirmish.into_iter().take(MAX_VISIBLE_ENTRIES) {
                if let Some(key) = SkirmishControlKey::parse(&token) {
                    let element = UiElement::Rule(key);
                    if !hide.contains(&element) {
                        show.insert(element);
                    }
                }
            }
        }
        if let Some(legacy_options) = wire.visible.options_menu {
            for token in legacy_options.into_iter().take(MAX_VISIBLE_ENTRIES) {
                if let Some(key) = OptionsControlKey::parse(&token) {
                    let element = UiElement::Options(key);
                    if !hide.contains(&element) {
                        show.insert(element);
                    }
                }
            }
        }
        let visible = VisibleControls { groups, show, hide };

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
            && visible.is_empty()
        {
            return Err(ProfileError::EmptyProfile);
        }

        let name = if raw_name.is_empty() {
            mod_fallback.unwrap_or("Imported Profile").to_owned()
        } else {
            raw_name
        };

        let id = slugify_id(&name);
        let mut profile = Self {
            id,
            name,
            description,
            author,
            built_in_preset: false,
            settings,
            superweapon_limits,
            visible,
            hud_layout,
            legacy_mod_fingerprints: Vec::new(),
        };
        if mod_fallback.is_some() {
            profile.legacy_mod_fingerprints = profile.previous_mod_fingerprints(&wire.settings);
        }
        Ok(profile)
    }

    /// Recognize earlier portable setting lists without putting
    /// retired values into the active profile, the editor or share codes.
    fn previous_mod_fingerprints(&self, raw: &BTreeMap<String, serde_json::Value>) -> Vec<String> {
        use OptionsControlKey::*;
        let mut fingerprints = Vec::new();
        let mut previous = self.clone();
        // Reconstruct each prior list, newest first. As in the regular
        // parser, the last valid spelling of each key wins.
        for retired in ["SmoothSidebar", "OriginalAI"] {
            if let Some(value) = raw
                .iter()
                .rev()
                .filter(|(key, _)| key.eq_ignore_ascii_case(retired))
                .find_map(|(_, value)| normalize_bool(value))
            {
                previous.settings.insert(retired.to_owned(), value);
                fingerprints.push(previous.overlay_fingerprint());
            }
        }

        // Earlier builds also included these five global controls.
        let count = previous.settings.len();
        for (key, value) in raw {
            if let Some(
                key @ (RightClickOrders | MouseWheelZoom | ScrollWheelQueue | ShiftQueue
                | WideMainMenu),
            ) = OptionsControlKey::parse(key)
                && let Some(value) = normalize_bool(value)
            {
                previous.settings.insert(key.as_str().to_owned(), value);
            }
        }
        if previous.settings.len() != count {
            fingerprints.push(previous.overlay_fingerprint());
        }
        fingerprints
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
        let groups: Vec<String> = self
            .visible
            .groups
            .iter()
            .take(MAX_VISIBLE_ENTRIES)
            .map(|group| group.as_str().to_owned())
            .collect();
        let show: Vec<String> = self
            .visible
            .show
            .iter()
            .take(MAX_VISIBLE_ENTRIES)
            .map(|element| element.to_token())
            .collect();
        let hide: Vec<String> = self
            .visible
            .hide
            .iter()
            .take(MAX_VISIBLE_ENTRIES)
            .map(|element| element.to_token())
            .collect();
        Ok(WireProfile {
            version: FORMAT_VERSION,
            name: sanitize_line(&self.name, MAX_NAME_CHARS),
            description: sanitize_line(&self.description, MAX_DESCRIPTION_CHARS),
            author: sanitize_line(&self.author, MAX_AUTHOR_CHARS),
            settings,
            superweapon_limits,
            visible: WireVisible {
                groups,
                show,
                hide,
                skirmish_game_options: None,
                options_menu: None,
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

/// Read a regular file only when its plaintext size is at most `limit` bytes.
/// Returns `Ok(None)` when the file exceeds `limit`, avoiding unbounded allocation.
/// Rejects symlinks (including dangling links) and non-regular entries.
pub fn read_bounded_bytes(path: &Path, limit: usize) -> io::Result<Option<Vec<u8>>> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let result = {
        let meta = std::fs::symlink_metadata(path)?;
        if crate::util::file_system::is_link(&meta) || !meta.is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not a regular file", path.display()),
            ));
        }
        let file = crate::util::file_system::regular_file(path)?;
        crate::util::content_crypt::read_file_bounded(file, limit as u64)
    };
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let result = crate::util::content_crypt::read_bounded(path, limit as u64);
    match result {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == io::ErrorKind::FileTooLarge => Ok(None),
        Err(error) => Err(error),
    }
}

/// Strip `.veraprofile.json` case-insensitively without altering the UTF-8 stem.
fn profile_file_stem(file_name: &str) -> Option<&str> {
    let prefix_len = file_name.len().checked_sub(FILE_EXTENSION.len())?;
    let tail = file_name.as_bytes().get(prefix_len..)?;
    if tail.eq_ignore_ascii_case(FILE_EXTENSION.as_bytes()) {
        file_name.get(..prefix_len)
    } else {
        None
    }
}

/// Whether a directory entry exists at `path` (including a dangling symlink).
fn path_entry_exists(path: &Path) -> bool {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        std::fs::symlink_metadata(path).is_ok()
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        crate::util::file_system::exists(path)
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn is_symlink_dir(dir: &Path) -> bool {
    std::fs::symlink_metadata(dir).is_ok_and(|meta| crate::util::file_system::is_link(&meta))
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn is_symlink_dir(_dir: &Path) -> bool {
    false
}

/// Ensure `PlayProfiles/` exists as a real directory, refusing a symlinked folder.
fn ensure_profiles_dir(dir: &Path) -> io::Result<()> {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    match std::fs::symlink_metadata(dir) {
        Ok(meta) if crate::util::file_system::is_link(&meta) || !meta.is_dir() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not a directory", dir.display()),
            ));
        }
        Ok(_) => return Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    crate::util::file_system::create_dir_all(dir)
}

/// Directory storing saved Play Profiles under `settings_dir`.
pub fn profiles_dir(settings_dir: &Path) -> PathBuf {
    settings_dir.join(PROFILES_DIR_NAME)
}

/// Canonical path for profile `id` inside `settings_dir/PlayProfiles/`.
pub fn profile_file_path(settings_dir: &Path, id: &str) -> PathBuf {
    let safe_id = canonical_profile_id(id);
    profiles_dir(settings_dir).join(format!("{safe_id}{FILE_EXTENSION}"))
}

/// Keep the built-in ID distinct from a custom profile named Advanced.
pub fn canonical_profile_id(id: &str) -> String {
    if id.trim().eq_ignore_ascii_case(ADVANCED_PROFILE_ID) {
        ADVANCED_PROFILE_ID.to_owned()
    } else {
        slugify_id(id)
    }
}

/// Whether `PlayProfiles/` currently has any `.veraprofile.json` matching `id`
/// (including non-canonical or unreadable files occupying that slug).
pub fn profile_exists_on_disk(settings_dir: &Path, id: &str) -> bool {
    let dir = profiles_dir(settings_dir);
    if is_symlink_dir(&dir) {
        return false;
    }
    let canonical = canonical_profile_id(id);
    if path_entry_exists(&profile_file_path(settings_dir, &canonical)) {
        return true;
    }
    if is_reserved_id(&canonical) {
        return false;
    }
    let Ok(entries) = crate::util::file_system::read_dir(&dir) else {
        return false;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = profile_file_stem(file_name) else {
            continue;
        };
        if slugify_id(stem) == canonical {
            return true;
        }
    }
    false
}

/// Choose a unique custom slug id that collides with neither built-in presets
/// nor existing saved files (including corrupt, unreadable, or non-canonical files).
pub fn unique_custom_id(settings_dir: &Path, desired_name: &str) -> String {
    let base = slugify_id(desired_name);
    let existing = list_profiles(settings_dir);
    let mut disk_ids: BTreeSet<String> = BTreeSet::new();
    let dir = profiles_dir(settings_dir);
    if !is_symlink_dir(&dir)
        && let Ok(entries) = crate::util::file_system::read_dir(&dir)
    {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Some(file_name) = path.file_name().and_then(|n| n.to_str())
                && let Some(stem) = profile_file_stem(file_name)
            {
                disk_ids.insert(slugify_id(stem));
            }
        }
    }
    let taken = |candidate: &str| {
        is_reserved_id(candidate)
            || existing
                .iter()
                .any(|p| p.id.eq_ignore_ascii_case(candidate))
            || disk_ids.contains(candidate)
            || path_entry_exists(&profile_file_path(settings_dir, candidate))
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

/// List the two menu profiles and saved profiles sorted by display name.
pub fn list_profiles(settings_dir: &Path) -> Vec<PlayProfile> {
    list_profiles_with_mod(settings_dir, None)
}

/// List all available Play Profiles including an optional active mod's shipped
/// preset (placed first so mod players see it immediately).
pub fn list_profiles_with_mod(
    settings_dir: &Path,
    mod_profile: Option<&PlayProfile>,
) -> Vec<PlayProfile> {
    let mut out = Vec::with_capacity(3);
    if let Some(shipped) = mod_profile {
        out.push(shipped.clone());
    }
    out.push(load_profile(settings_dir, DEFAULT_PROFILE_ID));
    out.push(PlayProfile::advanced_profile());

    let dir = profiles_dir(settings_dir);
    let mut by_id: BTreeMap<String, (bool, PlayProfile)> = BTreeMap::new();
    if !is_symlink_dir(&dir)
        && let Ok(entries) = crate::util::file_system::read_dir(&dir)
    {
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            let Some(stem) = profile_file_stem(file_name) else {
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
        let dir = profiles_dir(settings_dir);
        if !is_symlink_dir(&dir) {
            let default_path = profile_file_path(settings_dir, DEFAULT_PROFILE_ID);
            if let Ok(Some(bytes)) = read_bounded_bytes(&default_path, MAX_PROFILE_BYTES)
                && let Ok(mut loaded) = PlayProfile::from_json_bytes(&bytes)
            {
                // Preserve explicit overrides from an older writable Default.
                // A reset or empty file is the same as a fresh Basic profile.
                if !loaded.visible.is_empty()
                    || !loaded.settings.is_empty()
                    || loaded.superweapon_limits.is_some()
                    || loaded.hud_layout.is_some()
                {
                    loaded.id = DEFAULT_PROFILE_ID.to_owned();
                    loaded.name = String::from("Basic");
                    return Some(loaded);
                }
            }
        }
        return Some(PlayProfile::default_profile());
    }
    if wanted.eq_ignore_ascii_case(MOD_PROFILE_ID) {
        return mod_profile.cloned();
    }
    if wanted.eq_ignore_ascii_case(ADVANCED_PROFILE_ID) {
        return Some(PlayProfile::advanced_profile());
    }
    if let Some(legacy) = PlayProfile::legacy_preset(wanted) {
        return Some(legacy);
    }

    let dir = profiles_dir(settings_dir);
    if is_symlink_dir(&dir) {
        return None;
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
    let Ok(entries) = crate::util::file_system::read_dir(&dir) else {
        return None;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Some(file_name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = profile_file_stem(file_name) else {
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

/// Find the sole valid non-canonical `.veraprofile.json` in `dir` matching
/// `canonical` (excluding `canonical_name` and its case-insensitive alias).
/// Returns `None` if zero or multiple colliding files match, or if the sole
/// match is not a readable regular valid [`PlayProfile`], so unrelated or
/// corrupt files are never deleted.
fn unique_valid_non_canonical_file(dir: &Path, canonical: &str) -> Option<PathBuf> {
    let entries = crate::util::file_system::read_dir(dir).ok()?;
    let canonical_name = format!("{canonical}{FILE_EXTENSION}");
    let case_insensitive = cfg!(any(
        target_os = "macos",
        target_os = "windows",
        target_os = "horizon"
    ));
    let mut matches = Vec::new();
    for entry in entries.flatten() {
        let entry_path = entry.path();
        let Some(file_name) = entry_path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let Some(stem) = profile_file_stem(file_name) else {
            continue;
        };
        if slugify_id(stem) != canonical {
            continue;
        }
        if !is_same_profile_file_name(file_name, &canonical_name, case_insensitive) {
            matches.push(entry_path);
        }
    }
    if matches.len() != 1 {
        return None;
    }
    let only = matches.into_iter().next()?;
    let bytes = read_bounded_bytes(&only, MAX_PROFILE_BYTES).ok()??;
    PlayProfile::from_json_bytes(&bytes).ok()?;
    Some(only)
}

/// Persist a custom profile (or `"default"`'s overrides) to `<settings_dir>/PlayProfiles/`.
/// Refuses overwriting read-only built-in starter presets, rejects symlinks,
/// and writes atomically via a staged file.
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
    ensure_profiles_dir(&dir)?;
    let path = profile_file_path(settings_dir, &canonical);
    let canonical_existed = path_entry_exists(&path);
    // Only when canonicalizing an unambiguous single hand-dropped file (no
    // canonical file existed yet, and exactly one valid non-canonical file
    // maps to `canonical`) remove that predecessor after the write succeeds.
    let legacy_source = if !is_reserved_id(&canonical) && !canonical_existed {
        unique_valid_non_canonical_file(&dir, &canonical)
    } else {
        None
    };

    crate::util::file_system::write_regular_atomic(&path, json.as_bytes())?;

    if let Some(old_path) = legacy_source {
        let _ = crate::util::file_system::remove_regular_file(&old_path);
    }
    Ok(path)
}

/// Whether `file_name` refers to `canonical_name` on the active filesystem.
/// On case-insensitive volumes (macOS, Windows, Horizon FAT32/exFAT `sdmc:/`),
/// names differing only in ASCII case alias the canonical file we just wrote.
fn is_same_profile_file_name(file_name: &str, canonical_name: &str, case_insensitive: bool) -> bool {
    if case_insensitive {
        file_name.eq_ignore_ascii_case(canonical_name)
    } else {
        file_name == canonical_name
    }
}

/// Resolve the single deletable regular file for custom profile `id` without
/// modifying disk. Returns `Ok(None)` when `id` is reserved, missing, or only
/// matched by ambiguous/corrupt non-canonical colliding files, and `Err` when
/// `PlayProfiles/` or the canonical target is a symlink or non-regular entry.
pub fn resolve_deletable_profile_path(
    settings_dir: &Path,
    id: &str,
) -> io::Result<Option<PathBuf>> {
    let canonical = canonical_profile_id(id);
    if is_reserved_id(&canonical) {
        return Ok(None);
    }
    let dir = profiles_dir(settings_dir);
    if is_symlink_dir(&dir) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a directory", dir.display()),
        ));
    }
    let path = profile_file_path(settings_dir, &canonical);
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    match std::fs::symlink_metadata(&path) {
        Ok(meta) if crate::util::file_system::is_link(&meta) || !meta.is_file() => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not a regular file", path.display()),
            ));
        }
        Ok(_) => return Ok(Some(path)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if crate::util::file_system::is_file(&path) {
        return Ok(Some(path));
    }
    Ok(unique_valid_non_canonical_file(&dir, &canonical))
}

/// Delete a saved custom profile file (only removing the exact canonical file,
/// or an unambiguous single valid non-canonical file when no canonical file
/// exists). Refuses deleting `"default"`, built-in presets, symlinks, or
/// unrelated colliding files.
pub fn delete_profile(settings_dir: &Path, id: &str) -> io::Result<bool> {
    let Some(target) = resolve_deletable_profile_path(settings_dir, id)? else {
        return Ok(false);
    };
    crate::util::file_system::remove_regular_file(&target)
}

const BASELINE_FILE_NAME: &str = "_baseline.json";
const CORRUPT_BASELINE_BACKUP_NAME: &str = "_baseline.json.corrupt";
const MAX_CORRUPT_BASELINE_BACKUP_BYTES: usize = 4 * 1024 * 1024;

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
    /// Prior `[Skirmish] ShortGame` value captured when a `Bases=false` profile
    /// forced `ShortGame=no`, so switching back to `Bases=true` restores it.
    pub saved_short_game: Option<bool>,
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
            && self.saved_short_game.is_none()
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    saved_short_game: Option<bool>,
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
    Some(canonical_profile_id(trimmed))
}

/// Path to the local pre-override baseline store under `settings_dir/PlayProfiles/`.
pub fn baseline_file_path(settings_dir: &Path) -> PathBuf {
    profiles_dir(settings_dir).join(BASELINE_FILE_NAME)
}

/// Path where `reset_default_profile` backs up a corrupt regular `_baseline.json`
/// before clearing or replacing it.
pub fn baseline_corrupt_backup_path(settings_dir: &Path) -> PathBuf {
    profiles_dir(settings_dir).join(CORRUPT_BASELINE_BACKUP_NAME)
}

/// Whether `<settings_dir>/PlayProfiles/` is a real directory (not a symlink)
/// and `_baseline.json` inside it is a regular file (not a symlink or directory).
pub fn is_regular_baseline_file(settings_dir: &Path) -> bool {
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        let dir = profiles_dir(settings_dir);
        let dir_ok = std::fs::symlink_metadata(&dir)
            .is_ok_and(|meta| !crate::util::file_system::is_link(&meta) && meta.is_dir());
        if !dir_ok {
            return false;
        }
        let path = baseline_file_path(settings_dir);
        std::fs::symlink_metadata(&path)
            .is_ok_and(|meta| !crate::util::file_system::is_link(&meta) && meta.is_file())
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        crate::util::file_system::is_file(&baseline_file_path(settings_dir))
    }
}

/// Best-effort backup of a corrupt regular `_baseline.json` to
/// `_baseline.json.corrupt`, refusing symlinks and non-regular destinations.
pub fn backup_corrupt_baseline(settings_dir: &Path) {
    if !is_regular_baseline_file(settings_dir) {
        return;
    }
    let src = baseline_file_path(settings_dir);
    let dst = baseline_corrupt_backup_path(settings_dir);
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        if let Ok(meta) = std::fs::symlink_metadata(&dst)
            && (crate::util::file_system::is_link(&meta) || !meta.is_file())
        {
            log::warn!(
                "Skipping corrupt Play Profile baseline backup because {} is not a regular file",
                dst.display()
            );
            return;
        }
        let file = match crate::util::file_system::regular_file(&src) {
            Ok(file) => file,
            Err(error) => {
                log::warn!(
                    "Could not open corrupt Play Profile baseline {} for backup: {error}",
                    src.display()
                );
                return;
            }
        };
        let mut bytes = Vec::new();
        if let Err(error) = file
            .take(MAX_CORRUPT_BASELINE_BACKUP_BYTES as u64)
            .read_to_end(&mut bytes)
        {
            log::warn!(
                "Could not read corrupt Play Profile baseline {} for backup: {error}",
                src.display()
            );
            return;
        }
        if let Err(error) = crate::util::file_system::write_regular_atomic(&dst, &bytes) {
            log::warn!(
                "Could not write corrupt Play Profile baseline backup {}: {error}",
                dst.display()
            );
        }
    }
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        match crate::util::file_system::read(&src) {
            Ok(mut bytes) => {
                bytes.truncate(MAX_CORRUPT_BASELINE_BACKUP_BYTES);
                if let Err(error) = crate::util::file_system::write_regular_atomic(&dst, &bytes) {
                    log::warn!(
                        "Could not write corrupt Play Profile baseline backup {}: {error}",
                        dst.display()
                    );
                }
            }
            Err(error) => {
                log::warn!(
                    "Could not read corrupt Play Profile baseline {} for backup: {error}",
                    src.display()
                );
            }
        }
    }
}

/// Load the local pre-override baseline, distinguishing a missing file (`Ok(default)`)
/// from a corrupt, oversized, symlinked, or unreadable `_baseline.json` (`Err`).
///
/// Mutating callers must use this instead of [`load_baseline`] so a corrupt
/// baseline is never silently overwritten or mistaken for empty personal state.
pub fn try_load_baseline(settings_dir: &Path) -> io::Result<ProfileBaseline> {
    let dir = profiles_dir(settings_dir);
    if is_symlink_dir(&dir) {
        let error = io::Error::new(
            io::ErrorKind::InvalidData,
            format!("{} is not a directory", dir.display()),
        );
        log::warn!("Refusing symlinked Play Profiles directory {}: {error}", dir.display());
        return Err(error);
    }
    let path = baseline_file_path(settings_dir);
    let bytes = match read_bounded_bytes(&path, MAX_PROFILE_BYTES) {
        Ok(Some(bytes)) => bytes,
        Ok(None) => {
            log::warn!(
                "Ignoring oversized Play Profile baseline {} (limit {MAX_PROFILE_BYTES} bytes)",
                path.display()
            );
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("play profile baseline exceeds {MAX_PROFILE_BYTES}-byte limit"),
            ));
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(ProfileBaseline::default());
        }
        Err(error) => {
            log::warn!(
                "Could not read Play Profile baseline {}: {error}",
                path.display()
            );
            return Err(error);
        }
    };
    let wire = serde_json::from_slice::<WireBaseline>(&bytes).map_err(|error| {
        log::warn!(
            "Corrupt Play Profile baseline {}: {error}",
            path.display()
        );
        io::Error::new(io::ErrorKind::InvalidData, error)
    })?;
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
    Ok(ProfileBaseline {
        settings,
        superweapon_limits,
        applied_keys,
        applied_superweapon_limits: wire.applied_superweapon_limits,
        applied_mod_fingerprint,
        last_mod,
        vanilla_profile,
        mod_profiles,
        saved_short_game: wire.saved_short_game,
    })
}

/// Load the local pre-override baseline for read-only display, logging a warning
/// and returning empty on an unreadable or corrupt file.
pub fn load_baseline(settings_dir: &Path) -> ProfileBaseline {
    try_load_baseline(settings_dir).unwrap_or_default()
}

/// Persist the local pre-override baseline atomically (rejecting symlinks),
/// removing `_baseline.json` when empty.
pub fn save_baseline(settings_dir: &Path, baseline: &ProfileBaseline) -> io::Result<()> {
    let dir = profiles_dir(settings_dir);
    let path = baseline_file_path(settings_dir);
    if baseline.is_empty() {
        if is_symlink_dir(&dir) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{} is not a directory", dir.display()),
            ));
        }
        return crate::util::file_system::remove_regular_file(&path).map(|_| ());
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
        saved_short_game: baseline.saved_short_game,
    };
    let json = serde_json::to_string_pretty(&wire)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error.to_string()))?;
    ensure_profiles_dir(&dir)?;
    crate::util::file_system::write_regular_atomic(&path, json.as_bytes())
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn production_queue_limit_cycles_over_exact_totals_and_round_trips() {
        let spec = setting_spec("ProductionQueueLimit").unwrap();
        let mut current = spec.default.to_value();
        assert_eq!(current, SettingValue::Int(0));
        for total in [50, 100, 250, 500, 1000, 0] {
            let next = cycle_setting_value(spec, &current);
            assert_eq!(next, SettingValue::Int(total));
            assert_eq!(cycle_setting_value_backward(spec, &next), current);
            assert_eq!(
                normalize_setting_value(spec, &serde_json::json!(total)),
                Some(next.clone())
            );
            current = next;
        }
        for invalid in [-1, 1, 29, 30, 75, 1001, i32::MAX] {
            assert_eq!(
                normalize_setting_value(spec, &serde_json::json!(invalid)),
                None
            );
        }
        let mut profile = PlayProfile::skirmish_sandbox_preset()
            .duplicate_as("Long queues", "queue-test".to_owned());
        profile
            .settings
            .insert(spec.key.into(), SettingValue::Int(250));
        let copy =
            PlayProfile::from_json_bytes(profile.to_json_pretty().unwrap().as_bytes()).unwrap();
        assert_eq!(copy.settings.get(spec.key), Some(&SettingValue::Int(250)));
    }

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
        // Visibility toggles stay minimal against the profile's own groups.
        let mut vis = VisibleControls::default();
        vis.set_group_visible(FeatureGroup::MatchOptions, true);
        assert!(vis.groups.contains(&FeatureGroup::MatchOptions));
        assert!(vis.show.is_empty() && vis.hide.is_empty());
        // Turning off one member of an enabled group records only a hide pin.
        vis.set_element_visible(
            UiElement::Rule(SkirmishControlKey::TechLevel),
            false,
        );
        let plan = MenuPlan::resolve(&vis);
        assert!(plan.shows(UiElement::Rule(SkirmishControlKey::Bases)));
        assert!(!plan.shows(UiElement::Rule(SkirmishControlKey::TechLevel)));
        // Turning the whole group off returns to a clean empty overlay.
        vis.set_group_visible(FeatureGroup::MatchOptions, false);
        assert!(vis.is_empty());

        let advanced = PlayProfile::advanced_profile();
        let mut vis = advanced.visible.clone();
        vis.set_group_visible(FeatureGroup::LobbyTools, false);
        assert!(vis.show.is_empty() && vis.hide.is_empty());
        let hidden_plan = MenuPlan::resolve(&vis);
        assert!(!hidden_plan.shows_group(FeatureGroup::LobbyTools));
        assert!(hidden_plan.shows_group(FeatureGroup::MatchOptions));
        vis.set_group_visible(FeatureGroup::LobbyTools, true);
        assert_eq!(vis, advanced.visible);
    }

    #[test]
    fn menu_plan_partition_language_invariant_and_legacy_v1_import() {
        // Every UiElement has a unique bit < TOTAL_COUNT and round-trips its token.
        let mut seen_bits = 0u64;
        for element in UiElement::ALL {
            let bit = element.bit();
            assert_eq!(bit.count_ones(), 1);
            assert_eq!(seen_bits & bit, 0, "duplicate bit for {element:?}");
            seen_bits |= bit;
            assert_eq!(UiElement::parse_token(&element.to_token()), Some(element));
            assert!(!element.label_key().is_empty());
            assert!(!element.help_key().is_empty());
        }
        assert_eq!(seen_bits, MenuPlan::ALL_BITS);

        // The 9 FeatureGroups form an exact disjoint partition of all UiElement::TOTAL_COUNT elements.
        let mut group_union = 0u64;
        for group in FeatureGroup::ALL {
            assert_eq!(FeatureGroup::parse(group.as_str()), Some(group));
            assert!(!group.label_key().is_empty());
            assert!(!group.help_key().is_empty());
            assert_eq!(group_union & group.bits(), 0, "overlap in {group:?}");
            group_union |= group.bits();
        }
        assert_eq!(group_union, MenuPlan::ALL_BITS);

        // Basic keeps Language on the main page. Advanced exposes every optional control.
        let simple = MenuPlan::simple();
        assert!(!simple.shows_any_skirmish_rule());
        assert!(simple.shows_main_page_language());
        assert!(!simple.shows_general_page());
        let full = MenuPlan::full();
        for element in UiElement::ALL {
            assert!(full.shows(element));
        }
        assert!(!full.shows_main_page_language());
        assert!(full.shows_general_page());

        // Language reachability invariant holds even when pinning only DisplayDevice on Basic.
        let only_display = MenuPlan::simple().with_element(UiElement::System(SystemElement::DisplayDevice));
        assert!(!only_display.shows_main_page_language());
        assert!(only_display.shows_general_page());

        // Basic and the legacy Classic YR preset have no extra controls.
        // Skirmish Sandbox only adds the two groups of match rules.
        assert!(PlayProfile::default_profile().visible.is_empty());
        assert!(PlayProfile::classic_yr_preset().visible.is_empty());
        let sandbox_plan = MenuPlan::resolve(&PlayProfile::skirmish_sandbox_preset().visible);
        assert_eq!(sandbox_plan.skirmish_rules(), SkirmishControlKey::ALL.to_vec());
        assert!(!sandbox_plan.shows_option(OptionsControlKey::EnhancementsPage));
        assert!(!sandbox_plan.shows_general_page());

        // Both profiles are safe to activate without changing any match or player setting.
        let advanced = PlayProfile::advanced_profile();
        for profile in [PlayProfile::default_profile(), advanced.clone()] {
            assert!(profile.settings.is_empty());
            assert!(profile.superweapon_limits.is_none());
        }
        assert_eq!(MenuPlan::resolve(&advanced.visible), full);
        let shared = PlayProfile::from_share_code(&advanced.to_share_code().unwrap()).unwrap();
        assert_eq!(MenuPlan::resolve(&shared.visible), full);

        // A hide pin takes priority over a group or show pin. A changed rule can still surface.
        let mut visible = advanced.visible;
        let tech = UiElement::Rule(SkirmishControlKey::TechLevel);
        visible.show.insert(tech);
        visible.hide.insert(tech);
        let mut plan = MenuPlan::resolve(&visible);
        assert!(!plan.shows(tech));
        assert!(plan.shows(UiElement::Rule(SkirmishControlKey::FogOfWar)));
        plan.surface_rule(SkirmishControlKey::TechLevel);
        assert_eq!(plan, full);

        // Legacy v1 `skirmish_game_options` and `options_menu` read cleanly into `show`
        // and round-trip as `groups`/`show`/`hide` without emitting legacy fields.
        let raw = br#"{
            "version": 1,
            "name": "Options Custom",
            "visible": {
                "groups": ["lobby-tools", "future-group"],
                "show": ["battle:EditLayout", "future:Widget"],
                "hide": ["lobby:ProfileMenu"],
                "skirmish_game_options": ["TechLevel", "NotReal"],
                "options_menu": ["EnhancementsPage", "NotReal", "enhancementspage", "WideMainMenu"]
            }
        }"#;
        let parsed = PlayProfile::from_json_bytes(raw).unwrap();
        assert!(parsed.visible.groups.contains(&FeatureGroup::LobbyTools));
        assert!(
            parsed.visible.hide.is_empty(),
            "old pins cannot hide the profile selector"
        );
        assert!(
            parsed
                .visible
                .show
                .contains(&UiElement::Battle(BattleElement::EditLayout))
        );
        assert!(
            parsed
                .visible
                .show
                .contains(&UiElement::Rule(SkirmishControlKey::TechLevel))
        );
        assert!(
            parsed
                .visible
                .show
                .contains(&UiElement::Options(OptionsControlKey::EnhancementsPage))
        );
        assert!(
            parsed
                .visible
                .show
                .contains(&UiElement::Options(OptionsControlKey::WideMainMenu))
        );

        let exported = parsed.to_json_pretty().unwrap();
        assert!(!exported.contains("skirmish_game_options"));
        assert!(!exported.contains("options_menu"));

        let code = parsed.to_share_code().unwrap();
        let decoded = PlayProfile::from_share_code(&code).unwrap();
        assert_eq!(decoded.visible, parsed.visible);
    }

    #[test]
    fn retired_original_ai_is_ignored_in_saved_settings_and_menu_layouts() {
        let old = br#"{
            "version":1,"name":"Custom",
            "settings":{"OriginalAI":true,"AutoRepair":true},
            "visible":{"skirmish_game_options":["OriginalAI","AutoRepair"]}
        }"#;
        let profile = PlayProfile::from_json_bytes(old).unwrap();
        assert_eq!(profile.settings.len(), 1);
        assert_eq!(profile.settings["AutoRepair"], SettingValue::Bool(true));
        assert!(SkirmishControlKey::parse("OriginalAI").is_none());
        assert!(setting_spec("OriginalAI").is_none());
        assert_eq!(
            profile.visible.show,
            [UiElement::Rule(SkirmishControlKey::AutoRepair)].into()
        );
        let classic = PlayProfile::classic_yr_preset();
        assert!(!classic.settings.contains_key("OriginalAI"));
    }

    #[test]
    fn old_profiles_discard_global_values_but_round_trip_their_visibility() {
        let old = br#"{
            "version":1,"name":"Custom",
            "settings":{"RightClickOrders":true,"MouseWheelZoom":false,"ScrollWheelQueue":true,
                "ShiftQueue":true,"WideMainMenu":true,"Zoom":150,"MinimapBeacons":true},
            "visible":{"groups":["enhancements","general"],
                "hide":["options:RightClickOrders","options:MouseWheelZoom","options:ScrollWheelQueue",
                    "options:ShiftQueue","options:WideMainMenu"]}
        }"#;
        let mut profile = PlayProfile::from_json_bytes(old).unwrap();
        assert_eq!(profile.settings.len(), 1);
        assert_eq!(profile.settings["MinimapBeacons"], SettingValue::Bool(true));
        assert_eq!(
            PlayProfile::from_mod_json_bytes(old, "Mod")
                .unwrap()
                .settings,
            profile.settings
        );
        for key in [
            "RightClickOrders",
            "MouseWheelZoom",
            "ScrollWheelQueue",
            "ShiftQueue",
            "WideMainMenu",
        ] {
            assert!(setting_spec(key).is_none());
            assert!(!profile.set_setting(key, SettingValue::Bool(true)));
            let element = UiElement::Options(OptionsControlKey::parse(key).unwrap());
            assert!(profile.visible.hide.contains(&element));
            // Even a manually constructed profile cannot export these values.
            profile
                .settings
                .insert(key.into(), SettingValue::Bool(true));
        }
        assert!(setting_spec("Zoom").is_none());
        for key in [
            "ColorVisionMode",
            "HouseColorStrength",
            "OriginalShape",
            "SmoothOnlineMenus",
        ] {
            assert!(setting_spec(key).is_some(), "{key}");
        }
        let shared = PlayProfile::from_share_code(&profile.to_share_code().unwrap()).unwrap();
        assert_eq!(shared.visible, profile.visible);
        assert_eq!(shared.settings.len(), 1);
        assert_eq!(shared.settings["MinimapBeacons"], SettingValue::Bool(true));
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
            parsed.visible.show,
            [
                UiElement::Rule(SkirmishControlKey::ExtraUpgradeCrates),
                UiElement::Rule(SkirmishControlKey::TechLevel),
            ]
            .into_iter()
            .collect()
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
        assert_eq!(initial.len(), 2);
        assert_eq!(initial[0].id, DEFAULT_PROFILE_ID);
        assert_eq!(initial[1].id, ADVANCED_PROFILE_ID);
        assert!(initial.iter().all(|profile| profile.built_in_preset));
        assert!(save_profile(&dir, &initial[0]).is_err());
        assert!(save_profile(&dir, &initial[1]).is_err());
        assert!(!delete_profile(&dir, ADVANCED_PROFILE_ID).unwrap());
        assert_eq!(load_profile(&dir, ADVANCED_PROFILE_ID), initial[1]);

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
        assert_eq!(listed.len(), 3);
        assert_eq!(listed[2].id, "my-chaos-setup");
        assert_eq!(load_profile(&dir, "my-chaos-setup").name, "My Chaos Setup!");

        assert!(delete_profile(&dir, "my-chaos-setup").unwrap());
        assert_eq!(list_profiles(&dir).len(), 2);

        // Local baseline round-trips cleanly, is invisible to list_profiles, and cleans up when empty.
        let mut baseline = ProfileBaseline::default();
        baseline.settings.insert(
            "ColorVisionMode".to_owned(),
            SettingValue::Choice("Deuteranopia".to_owned()),
        );
        baseline.superweapon_limits = Some(BTreeMap::from([("NukeSpecial".to_owned(), 4)]));
        save_baseline(&dir, &baseline).unwrap();
        assert!(baseline_file_path(&dir).exists());
        assert_eq!(list_profiles(&dir).len(), 2);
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
        assert_eq!(list_profiles(&dir).len(), 4);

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
        assert_eq!(
            listed.iter().filter(|p| p.id == DEFAULT_PROFILE_ID).count(),
            1
        );
        assert_eq!(
            listed
                .iter()
                .filter(|p| p.id == CLASSIC_YR_PROFILE_ID)
                .count(),
            0
        );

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
            shipped.visible.show,
            [
                UiElement::Rule(SkirmishControlKey::Bases),
                UiElement::Rule(SkirmishControlKey::FogOfWar),
            ]
            .into_iter()
            .collect()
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
            saved_short_game: None,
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

    #[test]
    fn case_insensitive_profile_cleanup_preserves_ascii_case_aliases() {
        let canonical = format!("myprofile{FILE_EXTENSION}");
        let mixed_case = format!("MyProfile{FILE_EXTENSION}");
        let spaced = format!("My Profile{FILE_EXTENSION}");

        // On case-insensitive volumes (macOS, Windows, Horizon SD storage), an
        // ASCII case alias points to the file we just wrote and must not be deleted.
        assert!(is_same_profile_file_name(&mixed_case, &canonical, true));
        assert!(!is_same_profile_file_name(&spaced, &canonical, true));

        // On case-sensitive volumes (Linux), mixed-case duplicates are distinct files.
        assert!(!is_same_profile_file_name(&mixed_case, &canonical, false));
        assert!(is_same_profile_file_name(&canonical, &canonical, false));
    }

    #[test]
    fn non_ascii_reserved_long_and_colliding_profiles_never_delete_unrelated_files() {
        let dir = std::env::temp_dir().join(format!(
            "vera-play-profiles-slug-safety-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(profiles_dir(&dir)).unwrap();

        // Distinct non-ASCII, Windows-reserved, >40-char, and punctuation-only names
        // must all get distinct, bounded, idempotent slugs.
        let samples = [
            "竞技模式",
            "休闲模式",
            "玩家1",
            "地图1",
            "Русский",
            "한국어",
            "con",
            "aux",
            "nul",
            "com1",
            "lpt9",
            "Ultra Long Skirmish Profile Name Number FortyEight",
            "Ultra Long Skirmish Profile Name Number FortyNine",
            "!!!",
            "???",
        ];
        let mut seen = BTreeSet::new();
        for sample in samples {
            let slug = slugify_id(sample);
            assert!(slug.len() <= MAX_ID_CHARS, "{sample} -> {slug}");
            assert!(!is_windows_reserved_stem(&slug), "{sample} -> {slug}");
            assert_eq!(slugify_id(&slug), slug, "non-idempotent slug for {sample}");
            assert!(
                seen.insert(slug.clone()),
                "slug collision for {sample}: {slug}"
            );
        }
        // Unicode and ASCII case variants stay deterministic.
        assert_eq!(slugify_id("ИГРА"), slugify_id("игра"));
        assert_eq!(slugify_id("CON"), slugify_id("con"));

        // Hand-dropped Chinese profiles coexist cleanly on list, save, and delete.
        let cn_a_json = PlayProfile::default_profile()
            .duplicate_as("竞技模式", "a".to_owned())
            .to_json_pretty()
            .unwrap();
        let cn_b_json = PlayProfile::default_profile()
            .duplicate_as("休闲模式", "b".to_owned())
            .to_json_pretty()
            .unwrap();
        let cn_a_path = profiles_dir(&dir).join(format!("竞技模式{FILE_EXTENSION}"));
        let cn_b_path = profiles_dir(&dir).join(format!("休闲模式{FILE_EXTENSION}"));
        std::fs::write(&cn_a_path, cn_a_json.as_bytes()).unwrap();
        std::fs::write(&cn_b_path, cn_b_json.as_bytes()).unwrap();

        let listed = list_profiles(&dir);
        assert!(listed.iter().any(|p| p.name == "竞技模式"));
        assert!(listed.iter().any(|p| p.name == "休闲模式"));

        let cn_a_id = slugify_id("竞技模式");
        let cn_b_id = slugify_id("休闲模式");
        let mut loaded_a = load_exact_profile(&dir, &cn_a_id).unwrap();
        loaded_a.description = "Edited".to_owned();
        save_profile(&dir, &loaded_a).unwrap();
        assert!(cn_b_path.exists(), "saving one Chinese profile must not delete another");
        assert!(delete_profile(&dir, &cn_a_id).unwrap());
        assert!(cn_b_path.exists(), "deleting one Chinese profile must not delete another");
        assert_eq!(load_exact_profile(&dir, &cn_b_id).unwrap().name, "休闲模式");

        // Punctuation variants colliding on the same ASCII slug (`foo-bar`) must
        // never be silently wiped by save_profile or delete_profile.
        let p_space = profiles_dir(&dir).join(format!("foo bar{FILE_EXTENSION}"));
        let p_under = profiles_dir(&dir).join(format!("foo_bar{FILE_EXTENSION}"));
        std::fs::write(&p_space, cn_a_json.as_bytes()).unwrap();
        std::fs::write(&p_under, cn_b_json.as_bytes()).unwrap();

        let canonical_foo = PlayProfile::default_profile().duplicate_as("Foo Bar", "foo-bar".into());
        save_profile(&dir, &canonical_foo).unwrap();
        assert!(profile_file_path(&dir, "foo-bar").exists());
        assert!(p_space.exists(), "ambiguous colliding file must survive save");
        assert!(p_under.exists(), "ambiguous colliding file must survive save");

        assert!(delete_profile(&dir, "foo-bar").unwrap());
        assert!(!profile_file_path(&dir, "foo-bar").exists());
        assert!(p_space.exists(), "deleting canonical file must not delete colliding neighbor");
        assert!(p_under.exists(), "deleting canonical file must not delete colliding neighbor");
        assert!(!delete_profile(&dir, "foo-bar").unwrap());
        assert!(p_space.exists() && p_under.exists());

        // `unique_custom_id` avoids corrupt/unreadable files occupying a slug on disk.
        let corrupt_non_canon = profiles_dir(&dir).join(format!("My Broken{FILE_EXTENSION}"));
        let corrupt_canon = profiles_dir(&dir).join(format!("broken{FILE_EXTENSION}"));
        std::fs::write(&corrupt_non_canon, b"{not valid json").unwrap();
        std::fs::write(&corrupt_canon, b"{not valid json").unwrap();
        let next_my_broken = unique_custom_id(&dir, "My Broken");
        assert_ne!(next_my_broken, "my-broken");
        let next_broken = unique_custom_id(&dir, "Broken");
        assert_ne!(next_broken, "broken");

        // Saving even directly to `my-broken` must not delete a corrupt neighbor.
        let direct = PlayProfile::default_profile().duplicate_as("My Broken", "my-broken".into());
        save_profile(&dir, &direct).unwrap();
        assert_eq!(std::fs::read(&corrupt_non_canon).unwrap(), b"{not valid json");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn try_load_baseline_distinguishes_missing_corrupt_oversized_and_persists_short_game() {
        let dir = std::env::temp_dir().join(format!(
            "vera-play-profiles-baseline-safety-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        // Missing baseline is clean default.
        assert_eq!(try_load_baseline(&dir).unwrap(), ProfileBaseline::default());

        // `saved_short_game` round-trips cleanly and keeps baseline non-empty.
        let baseline = ProfileBaseline {
            saved_short_game: Some(true),
            ..Default::default()
        };
        assert!(!baseline.is_empty());
        save_baseline(&dir, &baseline).unwrap();
        assert_eq!(try_load_baseline(&dir).unwrap(), baseline);

        // Corrupt JSON is rejected with InvalidData rather than silently treated as empty.
        std::fs::write(baseline_file_path(&dir), b"{truncated").unwrap();
        assert_eq!(
            try_load_baseline(&dir).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(load_baseline(&dir), ProfileBaseline::default());

        // Oversized baseline is also rejected with InvalidData.
        let huge = format!(
            "{{\"last_mod\":\"{}\"}}",
            "x".repeat(MAX_PROFILE_BYTES + 64)
        );
        std::fs::write(baseline_file_path(&dir), huge.as_bytes()).unwrap();
        assert_eq!(
            try_load_baseline(&dir).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn profile_and_baseline_operations_reject_symlinks_without_touching_targets() {
        use std::os::unix::fs::symlink;

        let dir = std::env::temp_dir().join(format!(
            "vera-play-profiles-symlinks-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(profiles_dir(&dir)).unwrap();

        let outside = dir.join("outside.txt");
        std::fs::write(&outside, b"ORIGINAL").unwrap();

        // Symlinked profile target (live and dangling).
        let profile_link = profile_file_path(&dir, "linked");
        symlink(&outside, &profile_link).unwrap();
        let prof = PlayProfile::default_profile().duplicate_as("Linked", "linked".into());
        assert_eq!(
            save_profile(&dir, &prof).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(std::fs::read(&outside).unwrap(), b"ORIGINAL");
        assert_eq!(
            delete_profile(&dir, "linked").unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(profile_link.symlink_metadata().is_ok());

        let dangling_link = profile_file_path(&dir, "dangling");
        let missing_target = dir.join("never-create.txt");
        symlink(&missing_target, &dangling_link).unwrap();
        let dangling_prof =
            PlayProfile::default_profile().duplicate_as("Dangling", "dangling".into());
        assert_eq!(
            save_profile(&dir, &dangling_prof).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!missing_target.exists());
        assert_ne!(unique_custom_id(&dir, "Dangling"), "dangling");

        // Symlinked _baseline.json (live and dangling).
        let baseline_link = baseline_file_path(&dir);
        symlink(&outside, &baseline_link).unwrap();
        let non_empty = ProfileBaseline {
            last_mod: Some("moda".into()),
            ..Default::default()
        };
        assert_eq!(
            try_load_baseline(&dir).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            save_baseline(&dir, &non_empty).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            save_baseline(&dir, &ProfileBaseline::default())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(std::fs::read(&outside).unwrap(), b"ORIGINAL");
        std::fs::remove_file(&baseline_link).unwrap();

        symlink(&missing_target, &baseline_link).unwrap();
        assert_eq!(
            try_load_baseline(&dir).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            save_baseline(&dir, &non_empty).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert!(!missing_target.exists());

        // Symlinked PlayProfiles/ directory itself (including for `"default"` reads).
        let linked_root = dir.join("linked-root");
        let outside_dir = dir.join("outside-dir");
        std::fs::create_dir_all(&linked_root).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        let mut outside_default = PlayProfile {
            built_in_preset: false,
            ..PlayProfile::default_profile()
        };
        outside_default.set_setting("AutoRepair", SettingValue::Bool(true));
        std::fs::write(
            outside_dir.join(format!("{DEFAULT_PROFILE_ID}{FILE_EXTENSION}")),
            outside_default.to_json_pretty().unwrap().as_bytes(),
        )
        .unwrap();
        symlink(&outside_dir, profiles_dir(&linked_root)).unwrap();
        assert_eq!(
            load_exact_profile(&linked_root, DEFAULT_PROFILE_ID),
            Some(PlayProfile::default_profile())
        );
        assert_eq!(
            load_profile(&linked_root, DEFAULT_PROFILE_ID),
            PlayProfile::default_profile()
        );
        assert_eq!(
            list_profiles(&linked_root),
            vec![PlayProfile::default_profile(), PlayProfile::advanced_profile()]
        );
        assert_eq!(
            save_profile(&linked_root, &prof).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            save_baseline(&linked_root, &non_empty).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        assert_eq!(
            try_load_baseline(&linked_root).unwrap_err().kind(),
            io::ErrorKind::InvalidData
        );
        let outside_entries: Vec<_> = std::fs::read_dir(&outside_dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name())
            .collect();
        assert_eq!(
            outside_entries,
            vec![std::ffi::OsString::from(format!(
                "{DEFAULT_PROFILE_ID}{FILE_EXTENSION}"
            ))]
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn read_bounded_bytes_checks_plaintext_size_for_encrypted_files() {
        use crate::util::content_crypt::testing::{install_xor, seal};

        install_xor();
        let dir = tempfile::tempdir().unwrap();
        let plain = vec![b'{'; 256];
        let sealed = seal(&plain, 64, 0x42);
        assert!(sealed.len() > plain.len());

        let encrypted_path = dir.path().join("profile.veraprofile.json");
        std::fs::write(&encrypted_path, &sealed).unwrap();

        // Raw encrypted file exceeds 256 bytes due to header/tags, but plaintext fits `limit`.
        assert_eq!(read_bounded_bytes(&encrypted_path, 256).unwrap(), Some(plain.clone()));
        // Plaintext exceeding `limit` returns `Ok(None)`, matching unencrypted files.
        assert_eq!(read_bounded_bytes(&encrypted_path, 255).unwrap(), None);

        let plain_path = dir.path().join("plain.veraprofile.json");
        std::fs::write(&plain_path, &plain).unwrap();
        assert_eq!(read_bounded_bytes(&plain_path, 256).unwrap(), Some(plain));
        assert_eq!(read_bounded_bytes(&plain_path, 255).unwrap(), None);
    }

    #[test]
    fn stepped_setting_helpers_clamp_to_both_ends() {
        const STEPS: [i32; 4] = [0, 25, 100, 300];

        assert_eq!(nearest_step(&STEPS, i32::MIN), 0);
        assert_eq!(nearest_step(&STEPS, -50), 0);
        assert_eq!(nearest_step(&STEPS, 40), 25);
        assert_eq!(nearest_step(&STEPS, 999), 300);

        assert_eq!(step_position(&STEPS, -50), 0);
        assert_eq!(step_position(&STEPS, 100), 2);
        assert_eq!(step_position(&STEPS, 999), 3);

        assert_eq!(step_value(&STEPS, -5), 0);
        assert_eq!(step_value(&STEPS, 2), 100);
        assert_eq!(step_value(&STEPS, i32::MAX), 300);
    }
}
