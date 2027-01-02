//! VERA's Game Options box on the skirmish page (`0x102`). OK, Enter,
//! Escape and clicks outside the popup save and close it. Left/Right,
//! PageUp/PageDown or the mouse wheel turn pages when controls span multiple pages.
//! VERA's own settings go under `[VERA]`, and the session options gamemd keeps
//! but YR's page never shows (Tech Level, Bases, Fog of War, Multi-Engineer and
//! Harvester Truce), with VERA's No Harvester Auto-Attack and Upgrade Crate
//! Limit, save back to the page.
//! Superweapon Limit, Terrain Deformation, Building Production Queue and Fix
//! Original Gameplay Bugs also seed a host's network room.
//! Allow cheat codes applies only to typed commands during offline skirmish.

use vera20k_gui::{NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::rules::personal_rules::{SUPERWEAPON_LIMIT_MAX, admitted_superweapon_limit};
use crate::skirmish_launch::SessionOptions;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, SHELL_BASE_H, SHELL_BASE_W, ShellAlign, ShellScale};
use crate::ui::shell::page::{self, PageCue, PageEvent};
use crate::util::play_profiles::{
    CRATE_COUNT_STEPS, CRATE_REGEN_STEPS, PRODUCTION_QUEUE_LIMITS, TIBERIUM_PERCENT_STEPS,
    SkirmishControlKey, step_position, step_value,
};
use vera20k_gui::shell::trackbar::TrackbarRange;

use super::SkirmishShellLayout;
use super::superweapons::{self, SuperweaponPage};

/// The page's button: the room's button text.
pub const GAME_OPTIONS_LABEL: &str = "GUI:GameOptions";
pub const GAME_OPTIONS_HELP: &str = "VERA:SkirmishGameOptionsHelp";
/// `docs/en/terrain-deformation.md`.
pub const TERRAIN_DEFORMATION_LABEL: &str = "VERA:TerrainDeformation";
pub const TERRAIN_DEFORMATION_HELP: &str = "VERA:TerrainDeformationHelp";
/// `docs/en/original-bug-fixes.md`.
pub const FIX_ORIGINAL_BUGS_LABEL: &str = "VERA:FixOriginalBugs";
pub const FIX_ORIGINAL_BUGS_HELP: &str = "VERA:FixOriginalBugsHelp";
/// Optional Unit Rebalance overlay (`PersonalRules::unit_rebalance`).
pub const UNIT_REBALANCE_LABEL: &str = "VERA:UnitRebalance";
pub const UNIT_REBALANCE_HELP: &str = "VERA:UnitRebalanceHelp";
pub const PATHFINDING_LABEL: &str = "VERA:Pathfinding";
pub const PATHFINDING_HELP: &str = "VERA:PathfindingHelp";
pub const SKIRMISH_CHEATS_LABEL: &str = "VERA:SkirmishCheats";
pub const SKIRMISH_CHEATS_HELP: &str = "VERA:SkirmishCheatsHelp";
/// `docs/en/superweapon-limit.md`.
pub const SUPERWEAPON_LIMIT_LABEL: &str = "VERA:SuperweaponLimit";
pub const SUPERWEAPON_LIMIT_HELP: &str = "VERA:SuperweaponLimitHelp";
/// The slider's plaque at its left end.
pub const SUPERWEAPON_LIMIT_OFF: &str = "VERA:SuperweaponLimitOff";
/// Match options gamemd keeps but YR's skirmish and room dialogs never show
/// (`[MultiplayerDialogSettings]`, `GameOptions::from_multiplayer_dialog_settings`);
/// this box and the room's Game Options show them.
pub const TECH_LEVEL_LABEL: &str = "VERA:TechLevel";
pub const TECH_LEVEL_HELP: &str = "VERA:TechLevelHelp";
pub const BASES_LABEL: &str = "VERA:Bases";
pub const BASES_HELP: &str = "VERA:BasesHelp";
pub const FOG_OF_WAR_LABEL: &str = "VERA:FogOfWar";
pub const FOG_OF_WAR_HELP: &str = "VERA:FogOfWarHelp";
pub const MULTI_ENGINEER_LABEL: &str = "VERA:MultiEngineer";
pub const MULTI_ENGINEER_HELP: &str = "VERA:MultiEngineerHelp";
pub const HARVESTER_TRUCE_LABEL: &str = "VERA:HarvesterTruce";
pub const HARVESTER_TRUCE_HELP: &str = "VERA:HarvesterTruceHelp";
/// VERA's own match option beside them; `docs/en/no-harvester-auto-attack.md`.
pub const NO_HARVESTER_AUTO_ATTACK_LABEL: &str = "VERA:NoHarvesterAutoAttack";
pub const NO_HARVESTER_AUTO_ATTACK_HELP: &str = "VERA:NoHarvesterAutoAttackHelp";
/// VERA's Upgrade Crate Limit (`GameOptions::upgrade_crate_limit`).
pub const UPGRADE_CRATE_LIMIT_LABEL: &str = "VERA:UpgradeCrateLimit";
pub const UPGRADE_CRATE_LIMIT_HELP: &str = "VERA:UpgradeCrateLimitHelp";
/// The slider's plaque at its left end: gamemd's own, once.
pub const UPGRADE_CRATE_LIMIT_OFF: &str = "VERA:UpgradeCrateLimitOff";
/// VERA's Extra Upgrade Crates (`GameOptions::extra_upgrade_crates`).
pub const EXTRA_UPGRADE_CRATES_LABEL: &str = "VERA:ExtraUpgradeCrates";
pub const EXTRA_UPGRADE_CRATES_HELP: &str = "VERA:ExtraUpgradeCratesHelp";
/// Extra pinnable gameplay switches from the Play Profile catalog.
pub const BUILDING_PRODUCTION_QUEUE_LABEL: &str = "VERA:BuildingProductionQueue";
pub const BUILDING_PRODUCTION_QUEUE_HELP: &str = "VERA:BuildingProductionQueueHelp";
pub const AUTO_REPAIR_LABEL: &str = "VERA:AutoRepair";
pub const AUTO_REPAIR_HELP: &str = "VERA:AutoRepairHelp";
/// `docs/en/dropship-loadout.md`.
pub const DROPSHIP_LOADOUT_LABEL: &str = "VERA:DropshipLoadoutOption";
pub const DROPSHIP_LOADOUT_HELP: &str = "VERA:DropshipLoadoutOptionHelp";
/// Crate and Tiberium economy sliders on the dedicated economy page.
pub const CRATE_MAXIMUM_LABEL: &str = "VERA:CrateMaximum";
pub const CRATE_MINIMUM_LABEL: &str = "VERA:CrateMinimum";
pub const CRATE_REGEN_LABEL: &str = "VERA:CrateRegen";
pub const TIBERIUM_VALUE_PERCENT_LABEL: &str = "VERA:TiberiumValuePercent";
pub const TIBERIUM_GROWTH_PERCENT_LABEL: &str = "VERA:TiberiumGrowthPercent";
pub const CRATE_MAXIMUM_HELP: &str = "VERA:CrateMaximumHelp";
pub const CRATE_MINIMUM_HELP: &str = "VERA:CrateMinimumHelp";
pub const CRATE_REGEN_HELP: &str = "VERA:CrateRegenHelp";
pub const TIBERIUM_VALUE_PERCENT_HELP: &str = "VERA:TiberiumValuePercentHelp";
pub const TIBERIUM_GROWTH_PERCENT_HELP: &str = "VERA:TiberiumGrowthPercentHelp";
/// Plaque text for a crate slider's left end, where the scenario's own rules apply.
pub const ECONOMY_DEFAULT: &str = "VERA:EconomyDefault";
/// Plaque text for 100% Tiberium value or growth, the scenario's own rules.
pub const ECONOMY_PERCENT_DEFAULT: &str = "VERA:EconomyPercentDefault";
/// Plaque text for 0% Tiberium growth, where growth and spread stop.
pub const ECONOMY_GROWTH_OFF: &str = "VERA:EconomyGrowthOff";
pub const PAGE_NAV_HELP: &str = "VERA:ProfilesPageHelp";
/// Static text showing `"Page X/Y"` when pinned controls span multiple pages.
pub const PAGE_INDICATOR_ID: i32 = 25;
/// Title static for the inline per-superweapon overrides page.
pub const SUPERWEAPONS_TITLE_ID: i32 = 30;
/// Fallback hint shown when a custom profile hides every control and all rules are default.
pub const EMPTY_HINT_ID: i32 = 32;

/// Widget id for per-superweapon row `index`'s caption.
const fn superweapon_label_id(index: usize) -> i32 {
    40 + (index as i32) * 2
}

/// Widget id for per-superweapon row `index`'s slider.
const fn superweapon_slider_id(index: usize) -> i32 {
    41 + (index as i32) * 2
}

/// Which per-superweapon row `id` belongs to, when it is a row caption.
pub fn superweapon_row_of_label(id: i32) -> Option<usize> {
    let index = (id - superweapon_label_id(0)) / 2;
    (0..superweapons::MAX_ROWS as i32)
        .contains(&index)
        .then_some(index as usize)
        .filter(|index| superweapon_label_id(*index) == id)
}

/// Which per-superweapon row `id` belongs to, when it is a row slider.
fn superweapon_row_of_slider(id: i32) -> Option<usize> {
    let index = (id - superweapon_slider_id(0)) / 2;
    (0..superweapons::MAX_ROWS as i32)
        .contains(&index)
        .then_some(index as usize)
        .filter(|index| superweapon_slider_id(*index) == id)
}

/// Maximum checkboxes shown on a page with two or more sliders (where the
/// Upgrade Crate Limit slider sits below the checkbox rows).
const CHECKBOXES_PER_PAGE: usize = 10;

/// Maximum checkboxes shown on a page with zero or one slider (6 rows x 2
/// columns fits cleanly above the bottom margin, keeping Default single-page).
const COMPACT_CHECKBOXES_PER_PAGE: usize = 12;

/// The Tech Level slider of this box and of the room's Game Options, over
/// the levels `[MultiplayerDialogSettings] TechLevel` holds in retail (10)
/// and below.
pub const TECH_LEVEL_RANGE: TrackbarRange = TrackbarRange::new(1, 10, 1);

/// A stored Tech Level the slider can hold; `None` leaves the rules' or the
/// page's own value, as the page's other remembered values do.
pub fn admitted_tech_level(value: i32) -> Option<i32> {
    (TECH_LEVEL_RANGE.min..=TECH_LEVEL_RANGE.max)
        .contains(&value)
        .then_some(value)
}

/// The Superweapon Limit slider of this box and of the room's Game Options:
/// 1 is Off, then the limit itself up to [`SUPERWEAPON_LIMIT_MAX`].
pub const SUPERWEAPON_LIMIT_RANGE: TrackbarRange =
    TrackbarRange::new(1, SUPERWEAPON_LIMIT_MAX as i32, 1);

/// What the slider's plaque reads for a limit as the profile stores it (0
/// while off).
pub fn superweapon_limit_text(limit: u8) -> String {
    match limit {
        0 => crate::i18n::tr(SUPERWEAPON_LIMIT_OFF),
        limit => limit.to_string(),
    }
}

/// The Upgrade Crate Limit slider: its left end is gamemd's own (0), each
/// step right doubles the limit, 2 up to
/// [`UPGRADE_CRATE_LIMIT_MAX`](crate::sim::game_options::UPGRADE_CRATE_LIMIT_MAX).
pub const UPGRADE_CRATE_LIMIT_RANGE: TrackbarRange = TrackbarRange::new(0, 10, 1);

/// The slider position of a stored limit: the doubling at or below it.
pub fn upgrade_crate_limit_position(limit: u16) -> i32 {
    if limit <= 1 {
        0
    } else {
        (limit.ilog2() as i32).min(UPGRADE_CRATE_LIMIT_RANGE.max)
    }
}

/// The limit a slider position stores.
pub fn upgrade_crate_limit_at(position: i32) -> u16 {
    match UPGRADE_CRATE_LIMIT_RANGE
        .stepped(position)
        .min(UPGRADE_CRATE_LIMIT_RANGE.max)
    {
        position if position <= 0 => 0,
        position => 1 << position,
    }
}

/// What the slider's plaque reads for a stored limit.
pub fn upgrade_crate_limit_text(limit: u16) -> String {
    match limit {
        0 | 1 => crate::i18n::tr(UPGRADE_CRATE_LIMIT_OFF),
        limit => limit.to_string(),
    }
}

/// Plaque text for a crate count step (0 keeps the scenario's own value).
pub fn crate_count_text(value: i32) -> String {
    if value == 0 {
        crate::i18n::tr(ECONOMY_DEFAULT)
    } else {
        value.to_string()
    }
}

/// Plaque text for a crate regeneration interval in minutes.
pub fn crate_regen_text(minutes: i32) -> String {
    if minutes == 0 {
        crate::i18n::tr(ECONOMY_DEFAULT)
    } else {
        crate::i18n::tr_fill(
            "VERA:CrateRegenMinutes",
            &[("minutes", &minutes.to_string())],
        )
    }
}

/// Plaque text for a Tiberium value percentage (100 keeps the scenario's own).
pub fn tiberium_value_text(percent: u16) -> String {
    if percent == 100 {
        crate::i18n::tr(ECONOMY_PERCENT_DEFAULT)
    } else {
        format!("{percent}%")
    }
}

/// Plaque text for a Tiberium growth/spread speed percentage (100 keeps the
/// scenario's own timers, 0 stops both).
pub fn tiberium_growth_text(percent: u16) -> String {
    match percent {
        0 => crate::i18n::tr(ECONOMY_GROWTH_OFF),
        100 => crate::i18n::tr(ECONOMY_PERCENT_DEFAULT),
        percent => format!("{percent}%"),
    }
}

/// The rules the box shows: VERA's own, as the profile stores them, and the
/// page's session options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MatchRules {
    /// 0 while off, else 2 up ([`admitted_superweapon_limit`]).
    pub superweapon_limit: u8,
    /// Total orders per production queue, or zero to follow the rules.
    pub production_queue_limit: i32,
    pub terrain_deformation: bool,
    pub fix_original_bugs: bool,
    pub unit_rebalance: bool,
    pub retail_pathfinding: bool,
    pub skirmish_cheats: bool,
    /// Local desktop preference. Absent on platforms without TikFinity.
    pub viewer_gifts: Option<bool>,
    pub building_production_queue: bool,
    pub auto_repair: bool,
    pub dropship_loadout: bool,
    /// Crate and Tiberium economy overrides; 0 for crate values and 100 for
    /// percentages keep the scenario's own rules.
    pub crate_maximum: i32,
    pub crate_minimum: i32,
    pub crate_regen_minutes: i32,
    pub tiberium_value_percent: u16,
    pub tiberium_growth_percent: u16,
    /// `SkirmishShellState::session`.
    pub session: SessionOptions,
    /// The page's Short Game, which unticking Bases unticks.
    pub short_game: bool,
}

impl Default for MatchRules {
    fn default() -> Self {
        Self {
            superweapon_limit: 0,
            production_queue_limit: 0,
            terrain_deformation: false,
            fix_original_bugs: false,
            unit_rebalance: false,
            retail_pathfinding: false,
            skirmish_cheats: false,
            viewer_gifts: None,
            building_production_queue: false,
            auto_repair: false,
            dropship_loadout: false,
            crate_maximum: 0,
            crate_minimum: 0,
            crate_regen_minutes: 0,
            tiberium_value_percent: 100,
            tiberium_growth_percent: 100,
            session: SessionOptions::default(),
            short_game: false,
        }
    }
}

impl MatchRules {
    /// Directly stored checkbox values. Pathfinding displays the inverse of the Retail override.
    fn check_mut(&mut self, control: GameOptionsControl) -> Option<&mut bool> {
        match control {
            GameOptionsControl::Bases => Some(&mut self.session.bases),
            GameOptionsControl::FogOfWar => Some(&mut self.session.fog_of_war),
            GameOptionsControl::MultiEngineer => Some(&mut self.session.multi_engineer),
            GameOptionsControl::HarvesterTruce => Some(&mut self.session.harvester_truce),
            GameOptionsControl::NoHarvesterAutoAttack => {
                Some(&mut self.session.no_harvester_auto_attack)
            }
            GameOptionsControl::ExtraUpgradeCrates => Some(&mut self.session.extra_upgrade_crates),
            GameOptionsControl::TerrainDeformation => Some(&mut self.terrain_deformation),
            GameOptionsControl::FixOriginalBugs => Some(&mut self.fix_original_bugs),
            GameOptionsControl::UnitRebalance => Some(&mut self.unit_rebalance),
            GameOptionsControl::SkirmishCheats => Some(&mut self.skirmish_cheats),
            GameOptionsControl::ViewerGifts => self.viewer_gifts.as_mut(),
            GameOptionsControl::BuildingProductionQueue => {
                Some(&mut self.building_production_queue)
            }
            GameOptionsControl::AutoRepair => Some(&mut self.auto_repair),
            GameOptionsControl::DropshipLoadout => Some(&mut self.dropship_loadout),
            GameOptionsControl::SuperweaponsReset
            | GameOptionsControl::PrevPage
            | GameOptionsControl::NextPage
            | GameOptionsControl::Ok
            | GameOptionsControl::Pathfinding
            | GameOptionsControl::Slider(_) => None,
        }
    }

    /// Whether checkbox `control` is ticked.
    pub fn checked(mut self, control: GameOptionsControl) -> bool {
        if control == GameOptionsControl::Pathfinding {
            return !self.retail_pathfinding;
        }
        self.check_mut(control).is_some_and(|checked| *checked)
    }
}

/// A slider of the box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameOptionsSlider {
    SuperweaponLimit,
    TechLevel,
    UpgradeCrateLimit,
    ProductionQueueLimit,
    CrateMaximum,
    CrateMinimum,
    CrateRegen,
    TiberiumValuePercent,
    TiberiumGrowthPercent,
}

impl GameOptionsSlider {
    pub const ALL: [Self; 9] = [
        Self::SuperweaponLimit,
        Self::TechLevel,
        Self::UpgradeCrateLimit,
        Self::ProductionQueueLimit,
        Self::CrateMaximum,
        Self::CrateMinimum,
        Self::CrateRegen,
        Self::TiberiumValuePercent,
        Self::TiberiumGrowthPercent,
    ];

    /// The five crate and Tiberium sliders on the dedicated economy page.
    pub const ECONOMY: [Self; 5] = [
        Self::CrateMaximum,
        Self::CrateMinimum,
        Self::CrateRegen,
        Self::TiberiumValuePercent,
        Self::TiberiumGrowthPercent,
    ];

    pub const fn is_economy(self) -> bool {
        matches!(
            self,
            Self::CrateMaximum
                | Self::CrateMinimum
                | Self::CrateRegen
                | Self::TiberiumValuePercent
                | Self::TiberiumGrowthPercent
        )
    }

    pub fn range(self) -> TrackbarRange {
        match self {
            Self::SuperweaponLimit => SUPERWEAPON_LIMIT_RANGE,
            Self::TechLevel => TECH_LEVEL_RANGE,
            Self::UpgradeCrateLimit => UPGRADE_CRATE_LIMIT_RANGE,
            Self::ProductionQueueLimit => {
                TrackbarRange::new(0, PRODUCTION_QUEUE_LIMITS.len() as i32 - 1, 1)
            }
            Self::CrateMaximum | Self::CrateMinimum => {
                TrackbarRange::new(0, CRATE_COUNT_STEPS.len() as i32 - 1, 1)
            }
            Self::CrateRegen => TrackbarRange::new(0, CRATE_REGEN_STEPS.len() as i32 - 1, 1),
            Self::TiberiumValuePercent | Self::TiberiumGrowthPercent => {
                TrackbarRange::new(0, TIBERIUM_PERCENT_STEPS.len() as i32 - 1, 1)
            }
        }
    }
}

/// A control of the open box, by its id in [`DIALOG`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GameOptionsControl {
    Slider(GameOptionsSlider),
    Bases,
    FogOfWar,
    MultiEngineer,
    HarvesterTruce,
    NoHarvesterAutoAttack,
    TerrainDeformation,
    SkirmishCheats,
    ViewerGifts,
    ExtraUpgradeCrates,
    /// Button on the dedicated Superweapons page that resets per-weapon overrides.
    SuperweaponsReset,
    FixOriginalBugs,
    UnitRebalance,
    Pathfinding,
    BuildingProductionQueue,
    AutoRepair,
    DropshipLoadout,
    /// Pager buttons shown when more than one page of controls is pinned.
    PrevPage,
    NextPage,
    /// Save and close from any page, including a profile with no pinned controls.
    Ok,
}

/// Every control in paint order.
const CONTROLS: [GameOptionsControl; 28] = [
    GameOptionsControl::Slider(GameOptionsSlider::SuperweaponLimit),
    GameOptionsControl::Slider(GameOptionsSlider::TechLevel),
    GameOptionsControl::Slider(GameOptionsSlider::UpgradeCrateLimit),
    GameOptionsControl::Slider(GameOptionsSlider::ProductionQueueLimit),
    GameOptionsControl::Slider(GameOptionsSlider::CrateMaximum),
    GameOptionsControl::Slider(GameOptionsSlider::CrateMinimum),
    GameOptionsControl::Slider(GameOptionsSlider::CrateRegen),
    GameOptionsControl::Slider(GameOptionsSlider::TiberiumValuePercent),
    GameOptionsControl::Slider(GameOptionsSlider::TiberiumGrowthPercent),
    GameOptionsControl::Bases,
    GameOptionsControl::FogOfWar,
    GameOptionsControl::MultiEngineer,
    GameOptionsControl::HarvesterTruce,
    GameOptionsControl::NoHarvesterAutoAttack,
    GameOptionsControl::TerrainDeformation,
    GameOptionsControl::SkirmishCheats,
    GameOptionsControl::ViewerGifts,
    GameOptionsControl::ExtraUpgradeCrates,
    GameOptionsControl::FixOriginalBugs,
    GameOptionsControl::Pathfinding,
    GameOptionsControl::UnitRebalance,
    GameOptionsControl::BuildingProductionQueue,
    GameOptionsControl::AutoRepair,
    GameOptionsControl::DropshipLoadout,
    GameOptionsControl::PrevPage,
    GameOptionsControl::NextPage,
    GameOptionsControl::SuperweaponsReset,
    GameOptionsControl::Ok,
];

/// The sliders' caption statics, which show their help too.
const fn slider_label_id(slider: GameOptionsSlider) -> i32 {
    match slider {
        GameOptionsSlider::SuperweaponLimit => 5,
        GameOptionsSlider::TechLevel => 11,
        GameOptionsSlider::UpgradeCrateLimit => 13,
        GameOptionsSlider::ProductionQueueLimit => 27,
        GameOptionsSlider::CrateMaximum => 90,
        GameOptionsSlider::CrateMinimum => 91,
        GameOptionsSlider::CrateRegen => 92,
        GameOptionsSlider::TiberiumValuePercent => 93,
        GameOptionsSlider::TiberiumGrowthPercent => 94,
    }
}

impl GameOptionsControl {
    /// Map a portable [`SkirmishControlKey`] from a Play Profile to its widget control.
    pub const fn from_skirmish_key(key: SkirmishControlKey) -> Self {
        match key {
            SkirmishControlKey::SuperweaponLimit => {
                Self::Slider(GameOptionsSlider::SuperweaponLimit)
            }
            SkirmishControlKey::TechLevel => Self::Slider(GameOptionsSlider::TechLevel),
            SkirmishControlKey::UpgradeCrateLimit => {
                Self::Slider(GameOptionsSlider::UpgradeCrateLimit)
            }
            SkirmishControlKey::ProductionQueueLimit => {
                Self::Slider(GameOptionsSlider::ProductionQueueLimit)
            }
            SkirmishControlKey::Bases => Self::Bases,
            SkirmishControlKey::FogOfWar => Self::FogOfWar,
            SkirmishControlKey::MultiEngineer => Self::MultiEngineer,
            SkirmishControlKey::HarvesterTruce => Self::HarvesterTruce,
            SkirmishControlKey::NoHarvesterAutoAttack => Self::NoHarvesterAutoAttack,
            SkirmishControlKey::TerrainDeformation => Self::TerrainDeformation,
            SkirmishControlKey::SkirmishCheats => Self::SkirmishCheats,
            SkirmishControlKey::ExtraUpgradeCrates => Self::ExtraUpgradeCrates,
            SkirmishControlKey::FixOriginalBugs => Self::FixOriginalBugs,
            SkirmishControlKey::UnitRebalance => Self::UnitRebalance,
            SkirmishControlKey::Pathfinding => Self::Pathfinding,
            SkirmishControlKey::BuildingProductionQueue => Self::BuildingProductionQueue,
            SkirmishControlKey::AutoRepair => Self::AutoRepair,
            SkirmishControlKey::DropshipLoadout => Self::DropshipLoadout,
            SkirmishControlKey::CrateMaximum => {
                Self::Slider(GameOptionsSlider::CrateMaximum)
            }
            SkirmishControlKey::CrateMinimum => {
                Self::Slider(GameOptionsSlider::CrateMinimum)
            }
            SkirmishControlKey::CrateRegen => Self::Slider(GameOptionsSlider::CrateRegen),
            SkirmishControlKey::TiberiumValuePercent => {
                Self::Slider(GameOptionsSlider::TiberiumValuePercent)
            }
            SkirmishControlKey::TiberiumGrowthPercent => {
                Self::Slider(GameOptionsSlider::TiberiumGrowthPercent)
            }
        }
    }

    /// Its widget's id in [`DIALOG`].
    pub const fn id(self) -> i32 {
        match self {
            Self::Slider(GameOptionsSlider::SuperweaponLimit) => 1,
            Self::TerrainDeformation => 2,
            Self::SkirmishCheats => 3,
            Self::ViewerGifts => 33,
            Self::Ok => 4,
            Self::Slider(GameOptionsSlider::TechLevel) => 6,
            Self::Bases => 7,
            Self::FogOfWar => 8,
            Self::MultiEngineer => 9,
            Self::HarvesterTruce => 10,
            Self::NoHarvesterAutoAttack => 12,
            Self::Slider(GameOptionsSlider::UpgradeCrateLimit) => 14,
            Self::Slider(GameOptionsSlider::ProductionQueueLimit) => 28,
            Self::ExtraUpgradeCrates => 15,
            Self::FixOriginalBugs => 16,
            Self::Pathfinding => 18,
            Self::BuildingProductionQueue => 20,
            Self::AutoRepair => 21,
            Self::UnitRebalance => 22,
            Self::PrevPage => 23,
            Self::NextPage => 24,
            Self::DropshipLoadout => 29,
            Self::SuperweaponsReset => 31,
            Self::Slider(GameOptionsSlider::CrateMaximum) => 95,
            Self::Slider(GameOptionsSlider::CrateMinimum) => 96,
            Self::Slider(GameOptionsSlider::CrateRegen) => 97,
            Self::Slider(GameOptionsSlider::TiberiumValuePercent) => 98,
            Self::Slider(GameOptionsSlider::TiberiumGrowthPercent) => 99,
        }
    }

    /// The control widget `id` is, or whose caption it is.
    fn of_id(id: i32) -> Option<Self> {
        if id == SUPERWEAPONS_TITLE_ID
            || superweapon_row_of_label(id).is_some()
            || superweapon_row_of_slider(id).is_some()
        {
            return Some(Self::SuperweaponsReset);
        }
        GameOptionsSlider::ALL
            .into_iter()
            .find(|slider| slider_label_id(*slider) == id)
            .map(Self::Slider)
            .or_else(|| CONTROLS.into_iter().find(|control| control.id() == id))
    }

    /// The default 10 checkboxes, in the canonical order the default box lays them out.
    pub const CHECKBOXES: [Self; 10] = [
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
    ];

    /// Every checkbox control Skirmish Game Options can display across pages.
    pub const ALL_CHECKBOXES: [Self; 15] = [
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
        Self::ViewerGifts,
    ];

    /// The control's caption.
    pub fn label_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Slider(GameOptionsSlider::SuperweaponLimit) => SUPERWEAPON_LIMIT_LABEL,
            Self::Slider(GameOptionsSlider::TechLevel) => TECH_LEVEL_LABEL,
            Self::Slider(GameOptionsSlider::UpgradeCrateLimit) => UPGRADE_CRATE_LIMIT_LABEL,
            Self::Slider(GameOptionsSlider::ProductionQueueLimit) => {
                SkirmishControlKey::ProductionQueueLimit.label_key()
            }
            Self::Slider(GameOptionsSlider::CrateMaximum) => CRATE_MAXIMUM_LABEL,
            Self::Slider(GameOptionsSlider::CrateMinimum) => CRATE_MINIMUM_LABEL,
            Self::Slider(GameOptionsSlider::CrateRegen) => CRATE_REGEN_LABEL,
            Self::Slider(GameOptionsSlider::TiberiumValuePercent) => {
                TIBERIUM_VALUE_PERCENT_LABEL
            }
            Self::Slider(GameOptionsSlider::TiberiumGrowthPercent) => {
                TIBERIUM_GROWTH_PERCENT_LABEL
            }
            Self::Bases => BASES_LABEL,
            Self::FogOfWar => FOG_OF_WAR_LABEL,
            Self::MultiEngineer => MULTI_ENGINEER_LABEL,
            Self::HarvesterTruce => HARVESTER_TRUCE_LABEL,
            Self::NoHarvesterAutoAttack => NO_HARVESTER_AUTO_ATTACK_LABEL,
            Self::TerrainDeformation => TERRAIN_DEFORMATION_LABEL,
            Self::SkirmishCheats => SKIRMISH_CHEATS_LABEL,
            Self::ViewerGifts => "VERA:ViewerGifts",
            Self::ExtraUpgradeCrates => EXTRA_UPGRADE_CRATES_LABEL,
            Self::SuperweaponsReset => superweapons::RESET_LABEL,
            Self::FixOriginalBugs => FIX_ORIGINAL_BUGS_LABEL,
            Self::UnitRebalance => UNIT_REBALANCE_LABEL,
            Self::Pathfinding => PATHFINDING_LABEL,
            Self::BuildingProductionQueue => BUILDING_PRODUCTION_QUEUE_LABEL,
            Self::AutoRepair => AUTO_REPAIR_LABEL,
            Self::DropshipLoadout => DROPSHIP_LOADOUT_LABEL,
            Self::PrevPage => "VERA:Previous",
            Self::NextPage => "VERA:Next",
            Self::Ok => "TXT_OK",
        })
    }

    /// Its status help: VERA's own lines.
    pub fn status_help_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Slider(GameOptionsSlider::SuperweaponLimit) => SUPERWEAPON_LIMIT_HELP,
            Self::Slider(GameOptionsSlider::TechLevel) => TECH_LEVEL_HELP,
            Self::Slider(GameOptionsSlider::UpgradeCrateLimit) => UPGRADE_CRATE_LIMIT_HELP,
            Self::Slider(GameOptionsSlider::ProductionQueueLimit) => {
                SkirmishControlKey::ProductionQueueLimit.help_key()
            }
            Self::Slider(GameOptionsSlider::CrateMaximum) => CRATE_MAXIMUM_HELP,
            Self::Slider(GameOptionsSlider::CrateMinimum) => CRATE_MINIMUM_HELP,
            Self::Slider(GameOptionsSlider::CrateRegen) => CRATE_REGEN_HELP,
            Self::Slider(GameOptionsSlider::TiberiumValuePercent) => {
                TIBERIUM_VALUE_PERCENT_HELP
            }
            Self::Slider(GameOptionsSlider::TiberiumGrowthPercent) => {
                TIBERIUM_GROWTH_PERCENT_HELP
            }
            Self::Bases => BASES_HELP,
            Self::FogOfWar => FOG_OF_WAR_HELP,
            Self::MultiEngineer => MULTI_ENGINEER_HELP,
            Self::HarvesterTruce => HARVESTER_TRUCE_HELP,
            Self::NoHarvesterAutoAttack => NO_HARVESTER_AUTO_ATTACK_HELP,
            Self::TerrainDeformation => TERRAIN_DEFORMATION_HELP,
            Self::SkirmishCheats => SKIRMISH_CHEATS_HELP,
            Self::ViewerGifts => "VERA:ViewerGiftsHelp",
            Self::ExtraUpgradeCrates => EXTRA_UPGRADE_CRATES_HELP,
            Self::SuperweaponsReset => superweapons::HELP,
            Self::FixOriginalBugs => FIX_ORIGINAL_BUGS_HELP,
            Self::UnitRebalance => UNIT_REBALANCE_HELP,
            Self::Pathfinding => PATHFINDING_HELP,
            Self::BuildingProductionQueue => BUILDING_PRODUCTION_QUEUE_HELP,
            Self::AutoRepair => AUTO_REPAIR_HELP,
            Self::DropshipLoadout => DROPSHIP_LOADOUT_HELP,
            Self::PrevPage | Self::NextPage => PAGE_NAV_HELP,
            Self::Ok => return None,
        })
    }
}

/// The open box over the page in the shell controller.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7103);

/// The open box: the rules it shows, optional per-superweapon overrides,
/// which controls the active Play Profile pinned, and the active page index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameOptionsBox {
    pub rules: MatchRules,
    /// Per-superweapon limit overrides shown on the dedicated final page when
    /// `SuperweaponLimit` is pinned and the rules define superweapons.
    superweapons: Option<SuperweaponPage>,
    /// Controls pinned/visible under the active Play Profile.
    visible: Vec<SkirmishControlKey>,
    /// Zero-based page index when controls paginate.
    page: usize,
}

impl GameOptionsBox {
    pub fn new(rules: MatchRules) -> Self {
        Self::with_visible(rules, SkirmishControlKey::DEFAULT_VISIBLE.to_vec())
    }

    pub fn with_visible(rules: MatchRules, visible: Vec<SkirmishControlKey>) -> Self {
        Self::with_visible_and_superweapons(rules, visible, None)
    }

    pub fn with_visible_and_superweapons(
        rules: MatchRules,
        visible: Vec<SkirmishControlKey>,
        superweapons: Option<SuperweaponPage>,
    ) -> Self {
        Self {
            rules,
            superweapons,
            visible,
            page: 0,
        }
    }

    /// Ordered Skirmish controls visible in this box.
    pub fn visible(&self) -> &[SkirmishControlKey] {
        &self.visible
    }

    /// Per-superweapon overrides page state, if rules exposed superweapons.
    pub fn superweapons(&self) -> Option<&SuperweaponPage> {
        self.superweapons.as_ref()
    }

    fn page_0_checkbox_cap(&self) -> usize {
        if self.visible_main_sliders().count() <= 1 {
            COMPACT_CHECKBOXES_PER_PAGE
        } else {
            CHECKBOXES_PER_PAGE
        }
    }

    /// Number of regular option pages (sliders + checkboxes).
    pub fn regular_page_count(&self) -> usize {
        let checkboxes = self.visible_checkboxes().count();
        // A profile showing only the economy sliders goes straight to their
        // page instead of inserting an empty regular page ahead of it.
        if checkboxes == 0 && self.visible_main_sliders().count() == 0 && self.has_economy_page() {
            return 0;
        }
        let first = self.page_0_checkbox_cap();
        if checkboxes <= first {
            1
        } else {
            1 + (checkboxes - first).div_ceil(COMPACT_CHECKBOXES_PER_PAGE)
        }
    }

    /// Whether the dedicated crate/Tiberium economy page is appended after the
    /// regular pages when any of its sliders is visible.
    pub fn has_economy_page(&self) -> bool {
        self.visible.iter().any(|&key| {
            matches!(
                GameOptionsControl::from_skirmish_key(key),
                GameOptionsControl::Slider(slider) if slider.is_economy()
            )
        })
    }

    /// Whether the dedicated per-superweapon overrides page is appended as the
    /// final page (e.g. Page 3 in `Skirmish Sandbox`).
    pub fn has_superweapons_page(&self) -> bool {
        self.visible.contains(&SkirmishControlKey::SuperweaponLimit)
            && self
                .superweapons
                .as_ref()
                .is_some_and(|sw| !sw.rows().is_empty())
    }

    /// Zero-based active page index.
    pub fn page(&self) -> usize {
        self.page.min(self.page_count().saturating_sub(1))
    }

    /// Total pages in this dialog (regular option pages plus optional economy
    /// and Superweapons pages).
    pub fn page_count(&self) -> usize {
        self.regular_page_count()
            + usize::from(self.has_economy_page())
            + usize::from(self.has_superweapons_page())
    }

    /// Whether the active page is the dedicated crate/Tiberium economy page.
    pub fn on_economy_page(&self) -> bool {
        self.has_economy_page() && self.page() == self.regular_page_count()
    }

    /// Whether the active page is the dedicated Superweapons overrides page.
    pub fn on_superweapons_page(&self) -> bool {
        self.has_superweapons_page()
            && self.page() == self.regular_page_count() + usize::from(self.has_economy_page())
    }

    pub fn prev_page(&mut self) {
        self.page = self.page().saturating_sub(1);
    }

    pub fn next_page(&mut self) {
        let last = self.page_count().saturating_sub(1);
        if self.page() < last {
            self.page = self.page() + 1;
        }
    }

    fn set_superweapon_limit(&mut self, index: usize, value: i32) -> bool {
        self.superweapons
            .as_mut()
            .is_some_and(|sw| sw.set(index, value))
    }

    fn reset_superweapons(&mut self) -> bool {
        self.superweapons
            .as_mut()
            .is_some_and(SuperweaponPage::reset)
    }

    fn visible_sliders(&self) -> impl Iterator<Item = GameOptionsSlider> + '_ {
        self.visible.iter().filter_map(|&key| {
            match GameOptionsControl::from_skirmish_key(key) {
                GameOptionsControl::Slider(slider) => Some(slider),
                _ => None,
            }
        })
    }

    /// The four sliders on the regular first page, excluding the dedicated
    /// crate/Tiberium economy page's sliders.
    fn visible_main_sliders(&self) -> impl Iterator<Item = GameOptionsSlider> + '_ {
        self.visible_sliders().filter(|slider| !slider.is_economy())
    }

    fn visible_economy_sliders(&self) -> impl Iterator<Item = GameOptionsSlider> + '_ {
        self.visible_sliders().filter(|slider| slider.is_economy())
    }

    fn visible_checkboxes(&self) -> impl Iterator<Item = GameOptionsControl> + '_ {
        // Keep the local integration outside shared rule profiles. Show it
        // beside Allow cheat codes, or last if a profile hides that option.
        let show = self.rules.viewer_gifts.is_some();
        let separate = show && !self.visible.contains(&SkirmishControlKey::SkirmishCheats);
        self.visible.iter().flat_map(move |&key| {
            let control = GameOptionsControl::from_skirmish_key(key);
            let checkbox = (!matches!(control, GameOptionsControl::Slider(_))).then_some(control);
            let gifts = (show && key == SkirmishControlKey::SkirmishCheats)
                .then_some(GameOptionsControl::ViewerGifts);
            checkbox.into_iter().chain(gifts)
        }).chain(separate.then_some(GameOptionsControl::ViewerGifts))
    }

    /// Sliders displayed on the active page (all regular sliders sit on page 0;
    /// the pinned economy sliders sit on their own page).
    pub fn page_sliders(&self) -> Vec<GameOptionsSlider> {
        if self.on_economy_page() {
            return self.visible_economy_sliders().collect();
        }
        if self.page() == 0 && !self.on_superweapons_page() {
            self.visible_main_sliders().collect()
        } else {
            Vec::new()
        }
    }

    /// Checkboxes displayed on the active page.
    pub fn page_checkboxes(&self) -> Vec<GameOptionsControl> {
        if self.on_superweapons_page() {
            return Vec::new();
        }
        let first = self.page_0_checkbox_cap();
        let (start, take) = match self.page() {
            0 => (0, first),
            page => (
                first + (page - 1) * COMPACT_CHECKBOXES_PER_PAGE,
                COMPACT_CHECKBOXES_PER_PAGE,
            ),
        };
        self.visible_checkboxes().skip(start).take(take).collect()
    }

    /// The slider's position: Superweapon Limit's is 1 while off, else the
    /// limit; a rules Tech Level past the slider's ends sits at the end.
    pub fn slider_value(&self, slider: GameOptionsSlider) -> i32 {
        match slider {
            GameOptionsSlider::SuperweaponLimit => i32::from(self.rules.superweapon_limit.max(1)),
            GameOptionsSlider::TechLevel => self
                .rules
                .session
                .tech_level
                .clamp(TECH_LEVEL_RANGE.min, TECH_LEVEL_RANGE.max),
            GameOptionsSlider::UpgradeCrateLimit => {
                upgrade_crate_limit_position(self.rules.session.upgrade_crate_limit)
            }
            GameOptionsSlider::ProductionQueueLimit => PRODUCTION_QUEUE_LIMITS
                .iter()
                .position(|&total| total == self.rules.production_queue_limit)
                .unwrap_or_default() as i32,
            GameOptionsSlider::CrateMaximum => {
                step_position(&CRATE_COUNT_STEPS, self.rules.crate_maximum)
            }
            GameOptionsSlider::CrateMinimum => {
                step_position(&CRATE_COUNT_STEPS, self.rules.crate_minimum)
            }
            GameOptionsSlider::CrateRegen => {
                step_position(&CRATE_REGEN_STEPS, self.rules.crate_regen_minutes)
            }
            GameOptionsSlider::TiberiumValuePercent => {
                step_position(&TIBERIUM_PERCENT_STEPS, i32::from(self.rules.tiberium_value_percent))
            }
            GameOptionsSlider::TiberiumGrowthPercent => {
                step_position(&TIBERIUM_PERCENT_STEPS, i32::from(self.rules.tiberium_growth_percent))
            }
        }
    }

    /// The slider's plaque.
    pub fn slider_text(&self, slider: GameOptionsSlider) -> String {
        match slider {
            GameOptionsSlider::SuperweaponLimit => {
                superweapon_limit_text(self.rules.superweapon_limit)
            }
            GameOptionsSlider::TechLevel => self.rules.session.tech_level.to_string(),
            GameOptionsSlider::UpgradeCrateLimit => {
                upgrade_crate_limit_text(self.rules.session.upgrade_crate_limit)
            }
            GameOptionsSlider::ProductionQueueLimit => match self.rules.production_queue_limit {
                0 => crate::i18n::tr(SUPERWEAPON_LIMIT_OFF),
                total => total.to_string(),
            },
            // Hand-edited VERA.INI values can sit between steps; the plaque
            // follows the slider's snapped position so both agree.
            GameOptionsSlider::CrateMaximum => crate_count_text(step_value(
                &CRATE_COUNT_STEPS,
                self.slider_value(slider),
            )),
            GameOptionsSlider::CrateMinimum => crate_count_text(step_value(
                &CRATE_COUNT_STEPS,
                self.slider_value(slider),
            )),
            GameOptionsSlider::CrateRegen => crate_regen_text(step_value(
                &CRATE_REGEN_STEPS,
                self.slider_value(slider),
            )),
            GameOptionsSlider::TiberiumValuePercent => tiberium_value_text(step_value(
                &TIBERIUM_PERCENT_STEPS,
                self.slider_value(slider),
            ) as u16),
            GameOptionsSlider::TiberiumGrowthPercent => tiberium_growth_text(step_value(
                &TIBERIUM_PERCENT_STEPS,
                self.slider_value(slider),
            ) as u16),
        }
    }

    /// Stores the slider's new position; whether the rule changed.
    fn set_slider_value(&mut self, slider: GameOptionsSlider, value: i32) -> bool {
        match slider {
            GameOptionsSlider::SuperweaponLimit => {
                let limit = admitted_superweapon_limit(value);
                let changed = std::mem::replace(&mut self.rules.superweapon_limit, limit) != limit;
                if changed && let Some(sw) = self.superweapons.as_mut() {
                    sw.set_followed(limit);
                }
                changed
            }
            GameOptionsSlider::TechLevel => {
                let level = TECH_LEVEL_RANGE.stepped(value);
                std::mem::replace(&mut self.rules.session.tech_level, level) != level
            }
            GameOptionsSlider::UpgradeCrateLimit => {
                let limit = upgrade_crate_limit_at(value);
                std::mem::replace(&mut self.rules.session.upgrade_crate_limit, limit) != limit
            }
            GameOptionsSlider::ProductionQueueLimit => {
                let Some(&total) = PRODUCTION_QUEUE_LIMITS.get(value as usize) else {
                    return false;
                };
                std::mem::replace(&mut self.rules.production_queue_limit, total) != total
            }
            GameOptionsSlider::CrateMaximum => {
                let value = step_value(&CRATE_COUNT_STEPS, value);
                std::mem::replace(&mut self.rules.crate_maximum, value) != value
            }
            GameOptionsSlider::CrateMinimum => {
                let value = step_value(&CRATE_COUNT_STEPS, value);
                std::mem::replace(&mut self.rules.crate_minimum, value) != value
            }
            GameOptionsSlider::CrateRegen => {
                let value = step_value(&CRATE_REGEN_STEPS, value);
                std::mem::replace(&mut self.rules.crate_regen_minutes, value) != value
            }
            GameOptionsSlider::TiberiumValuePercent => {
                let value = step_value(&TIBERIUM_PERCENT_STEPS, value) as u16;
                std::mem::replace(&mut self.rules.tiberium_value_percent, value) != value
            }
            GameOptionsSlider::TiberiumGrowthPercent => {
                let value = step_value(&TIBERIUM_PERCENT_STEPS, value) as u16;
                std::mem::replace(&mut self.rules.tiberium_growth_percent, value) != value
            }
        }
    }

    /// Checkbox `control` toggled to `on`: unticking Bases unticks the
    /// page's Short Game, as C2's Bases click does (`0x0078FAAA`).
    fn toggle(&mut self, control: GameOptionsControl, on: bool) {
        if control == GameOptionsControl::Bases {
            if self.rules.session.bases != on {
                crate::skirmish_launch::click_bases(
                    &mut self.rules.session.bases,
                    &mut self.rules.short_game,
                );
            }
        } else if control == GameOptionsControl::Pathfinding {
            self.rules.retail_pathfinding = !on;
        } else if let Some(checked) = self.rules.check_mut(control) {
            *checked = on;
        }
    }
}

/// The whole pathfinding label accepts a tap. Stay within its 22-pixel row.
pub(crate) fn pathfinding_hit_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |base| RectPx::new(base.x, base.y - 2, base.w, 22))
}

/// The box's widgets, pushed over the page when they are not on top, on
/// `layout` and showing `open`; their root.
pub fn sync(
    controller: &mut DialogController,
    open: &GameOptionsBox,
    layout: &GameOptionsLayout,
) -> Option<NodeId> {
    if controller.top_id() != Some(DIALOG) {
        controller.push(DIALOG);
    }
    controller.set_scale(layout.scale);
    let root = controller.root_in(DIALOG)?;
    let gui = controller.gui_mut();
    page::ensure_built(gui, root, || {
        let labels = GameOptionsSlider::ALL.map(|slider| {
            let control = GameOptionsControl::Slider(slider);
            NodeSpec::new(NodeKind::Text)
                .id(slider_label_id(slider))
                .tooltip(control.status_help_key().unwrap_or_default())
                .with(Prop::Align, Value::Int(0))
                .with(
                    Prop::Text,
                    Value::Text(control.label_key().map(crate::i18n::tr).unwrap_or_default()),
                )
        });
        let controls = CONTROLS.map(|control| {
            let spec = match control {
                GameOptionsControl::Slider(slider) => {
                    let range = slider.range();
                    NodeSpec::new(NodeKind::Trackbar)
                        .with(Prop::RehoverOnRelease, Value::Bool(true))
                        .with(Prop::Min, Value::Int(range.min))
                        .with(Prop::Max, Value::Int(range.max))
                        .with(Prop::Step, Value::Int(range.step))
                }
                GameOptionsControl::SuperweaponsReset
                | GameOptionsControl::PrevPage
                | GameOptionsControl::NextPage
                | GameOptionsControl::Ok => NodeSpec::new(NodeKind::Button).with(
                    Prop::Text,
                    Value::Text(control.label_key().map(crate::i18n::tr).unwrap_or_default()),
                ),
                _ => NodeSpec::new(NodeKind::Checkbox).with(
                    Prop::Text,
                    Value::Text(control.label_key().map(crate::i18n::tr).unwrap_or_default()),
                ),
            };
            let spec = spec.id(control.id());
            match control.status_help_key() {
                Some(key) => spec.tooltip(key),
                None => spec,
            }
        });
        let page_indicator = NodeSpec::new(NodeKind::Text)
            .id(PAGE_INDICATOR_ID)
            .with(Prop::Align, Value::Int(ShellAlign::H_CENTER.0.into()))
            .with(Prop::Visible, Value::Bool(false));
        let superweapons_title = NodeSpec::new(NodeKind::Text)
            .id(SUPERWEAPONS_TITLE_ID)
            .tooltip(superweapons::HELP)
            .with(Prop::Align, Value::Int(0))
            .with(Prop::Text, Value::Text(crate::i18n::tr(superweapons::TITLE_LABEL)))
            .with(Prop::Visible, Value::Bool(false));
        let mut superweapon_rows = Vec::with_capacity(superweapons::MAX_ROWS * 2);
        for index in 0..superweapons::MAX_ROWS {
            superweapon_rows.push(
                NodeSpec::new(NodeKind::Text)
                    .id(superweapon_label_id(index))
                    .tooltip(superweapons::HELP)
                    .with(Prop::Align, Value::Int(0))
                    .with(Prop::Text, Value::Text(String::new()))
                    .with(Prop::Visible, Value::Bool(false)),
            );
            superweapon_rows.push(
                NodeSpec::new(NodeKind::Trackbar)
                    .id(superweapon_slider_id(index))
                    .tooltip(superweapons::HELP)
                    .with(Prop::RehoverOnRelease, Value::Bool(true))
                    .with(Prop::Min, Value::Int(0))
                    .with(Prop::Max, Value::Int(i32::from(SUPERWEAPON_LIMIT_MAX)))
                    .with(Prop::Step, Value::Int(1))
                    .with(Prop::Text, Value::Text(String::new()))
                    .with(Prop::Visible, Value::Bool(false)),
            );
        }
        let empty_hint = NodeSpec::new(NodeKind::Text)
            .id(EMPTY_HINT_ID)
            .with(Prop::Align, Value::Int(ShellAlign::H_CENTER.0.into()))
            .with(Prop::Text, Value::Text(crate::i18n::tr("VERA:GameOptionsEmpty")))
            .with(Prop::Visible, Value::Bool(false));
        NodeSpec::new(NodeKind::Dialog)
            .children(labels)
            .children(controls)
            .child(page_indicator)
            .child(superweapons_title)
            .child(empty_hint)
            .children(superweapon_rows)
    });
    let placement = layout.placement_for(open);
    let paginated = open.page_count() > 1;
    let current_page = open.page();
    let total_pages = open.page_count();
    let on_superweapons = open.on_superweapons_page();
    let show_empty = !on_superweapons
        && !open.on_economy_page()
        && placement.sliders.is_empty()
        && placement.checkboxes.is_empty();
    let superweapon_row_count = if on_superweapons {
        open.superweapons()
            .map_or(0, |sw| sw.rows().len().min(superweapons::MAX_ROWS))
    } else {
        0
    };
    let show_prev = paginated && current_page > 0;
    let show_next = paginated && current_page + 1 < total_pages;

    if paginated {
        let page_text = crate::i18n::tr_fill(
            "VERA:PageOf",
            &[
                ("page", &(current_page + 1).to_string()),
                ("pages", &total_pages.to_string()),
            ],
        );
        page::set(
            gui,
            root,
            PAGE_INDICATOR_ID as u16,
            Prop::Text,
            Value::Text(page_text),
        );
    }

    page::sync_rects(gui, root, |id| {
        let id = i32::from(id);
        if id == PAGE_INDICATOR_ID {
            return paginated.then_some(layout.page_text);
        }
        if id == EMPTY_HINT_ID {
            return show_empty.then_some(layout.empty_hint);
        }
        if id == SUPERWEAPONS_TITLE_ID {
            return on_superweapons.then_some(layout.superweapons_title);
        }
        if let Some(index) = superweapon_row_of_label(id) {
            return (index < superweapon_row_count).then_some(layout.superweapon_labels[index]);
        }
        if let Some(index) = superweapon_row_of_slider(id) {
            return (index < superweapon_row_count).then_some(layout.superweapon_sliders[index]);
        }
        if let Some(slider) = GameOptionsSlider::ALL
            .into_iter()
            .find(|slider| slider_label_id(*slider) == id)
        {
            return placement.slider_label_rect(slider);
        }
        match CONTROLS.into_iter().find(|control| control.id() == id)? {
            GameOptionsControl::Slider(slider) => placement.slider_rect(slider),
            GameOptionsControl::SuperweaponsReset => {
                on_superweapons.then_some(layout.superweapons_reset)
            }
            GameOptionsControl::PrevPage => show_prev.then_some(layout.prev_page),
            GameOptionsControl::NextPage => show_next.then_some(layout.next_page),
            GameOptionsControl::Ok => Some(layout.ok),
            control => placement.checkbox_rect(control),
        }
    });
    for slider in GameOptionsSlider::ALL {
        let id = GameOptionsControl::Slider(slider).id() as u16;
        page::set(
            gui,
            root,
            id,
            Prop::Pos,
            Value::Int(open.slider_value(slider)),
        );
        page::set(
            gui,
            root,
            id,
            Prop::Text,
            Value::Text(open.slider_text(slider)),
        );
    }
    if let Some(sw) = open.superweapons() {
        let off = crate::i18n::tr(superweapons::OFF_LABEL);
        let followed = superweapon_limit_text(sw.followed());
        for index in 0..superweapons::MAX_ROWS {
            let label = sw.rows().get(index).map_or("", |row| row.label.as_str());
            page::set_text(gui, root, superweapon_label_id(index) as u16, Prop::Text, label);
            let slider = superweapon_slider_id(index) as u16;
            if let Some(node) = gui.find_id(root, i32::from(slider)) {
                page::set_if_changed(gui, node, Prop::Pos, Value::Int(sw.slider_value(index)));
            }
            let text = sw.text_for(index, &off, &followed);
            page::set_text(gui, root, slider, Prop::Text, &text);
        }
    }
    for (control, rect) in placement.checkboxes() {
        let id = control.id() as u16;
        page::set(
            gui,
            root,
            id,
            Prop::Checked,
            Value::Bool(open.rules.checked(control)),
        );
        if control == GameOptionsControl::Pathfinding {
            page::set(
                gui,
                root,
                id,
                Prop::HitRect,
                Value::Rect(pathfinding_hit_rect(rect, layout.scale)),
            );
        }
    }
    Some(root)
}

/// The pointer at `x`, `y` over the open box, which takes every press, move
/// and release over the page. Return the cues to play and whether OK or
/// a press outside the popup requested a save and close.
pub fn pointer(
    controller: &mut DialogController,
    state: &mut super::SkirmishShellState,
    layout: &GameOptionsLayout,
    at: super::page::Pointer,
    x: i32,
    y: i32,
) -> (Vec<PageCue>, bool) {
    let mut cues = Vec::new();
    let Some(open) = state.game_options_mut() else {
        return (cues, false);
    };
    if sync(controller, open, layout).is_none() {
        return (cues, false);
    }
    // Clicking or tapping outside the modal frame closes and saves immediately
    // while consuming the press so controls behind the box never activate.
    if at == super::page::Pointer::Down && !layout.dialog.contains(x, y) {
        return (cues, true);
    }
    let mut close = false;
    for event in super::page::route(controller, at, x, y) {
        match event {
            PageEvent::Cue(cue) => cues.push(cue),
            PageEvent::Toggled(id, on) => {
                if let Some(control) = GameOptionsControl::of_id(id.into()) {
                    open.toggle(control, on);
                }
            }
            // A pointer-driven change clicks, as the page's sliders do
            // (`0x0061E6DD`).
            PageEvent::Slid {
                id,
                value,
                final_: false,
            } => {
                if let Some(index) = superweapon_row_of_slider(id.into()) {
                    if open.set_superweapon_limit(index, value) {
                        cues.push(PageCue::ListClick);
                    }
                } else if let Some(GameOptionsControl::Slider(slider)) =
                    GameOptionsControl::of_id(id.into())
                    && open.set_slider_value(slider, value)
                {
                    cues.push(PageCue::ListClick);
                }
            }
            PageEvent::Activated(id)
                if i32::from(id) == GameOptionsControl::SuperweaponsReset.id() =>
            {
                if open.reset_superweapons() {
                    cues.push(PageCue::ListClick);
                }
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::PrevPage.id() => {
                open.prev_page();
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::NextPage.id() => {
                open.next_page();
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::Ok.id() => {
                close = true;
            }
            _ => {}
        }
    }
    (cues, close)
}

/// A key over the open box: Left/Right/PageUp/PageDown turn pages when
/// paginated; Enter or Escape closes and saves the box.
pub fn key(
    controller: &mut DialogController,
    state: &mut super::SkirmishShellState,
    layout: &GameOptionsLayout,
    key: vera20k_gui::Key,
) -> bool {
    let Some(open) = state.game_options_mut() else {
        return false;
    };
    match key {
        vera20k_gui::Key::Left | vera20k_gui::Key::PageUp => {
            open.prev_page();
            let _ = sync(controller, open, layout);
            false
        }
        vera20k_gui::Key::Right | vera20k_gui::Key::PageDown => {
            open.next_page();
            let _ = sync(controller, open, layout);
            false
        }
        vera20k_gui::Key::Escape | vera20k_gui::Key::Enter => {
            sync(controller, open, layout).is_some()
        }
        _ => false,
    }
}

/// The box's control under the pointer, for its status help.
pub fn hovered(gui: &vera20k_gui::Gui) -> Option<GameOptionsControl> {
    GameOptionsControl::of_id(gui.id_of(gui.hovered()?)?)
}

/// The box's rects on screen, in the page's mapping.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GameOptionsLayout {
    pub dialog: RectPx,
    pub superweapon_limit_label: RectPx,
    pub superweapon_limit: RectPx,
    pub tech_level_label: RectPx,
    pub tech_level: RectPx,
    pub upgrade_crate_limit_label: RectPx,
    pub upgrade_crate_limit: RectPx,
    pub production_queue_limit_label: RectPx,
    pub production_queue_limit: RectPx,
    /// (track, label) rects for the five [`GameOptionsSlider::ECONOMY`] sliders.
    economy_slider_slots: [(RectPx, RectPx); GameOptionsSlider::ECONOMY.len()],
    /// [`GameOptionsControl::CHECKBOXES`]' canonical default rects below 2 sliders.
    pub checkboxes: [RectPx; GameOptionsControl::CHECKBOXES.len()],
    /// Canonical default checkboxes tightened directly below 1 top slider (e.g. Default profile).
    one_slider_canonical_checkboxes: [RectPx; GameOptionsControl::CHECKBOXES.len()],
    /// Wide single-column checkbox rects used when a page with 2+ sliders shows 5 or fewer checkboxes.
    single_column_checkboxes: [RectPx; 5],
    /// Two-column checkbox grid (`left(0..5)`, `right(0..5)`) below 2+ sliders.
    two_column_checkboxes: [RectPx; CHECKBOXES_PER_PAGE],
    /// Wide single-column checkbox rects directly below 1 top slider.
    one_slider_single_column_checkboxes: [RectPx; 5],
    /// Two-column checkbox grid directly below 1 top slider (6 rows x 2 cols).
    one_slider_two_column_checkboxes: [RectPx; COMPACT_CHECKBOXES_PER_PAGE],
    /// Top-aligned single-column checkbox rects for sliderless pages (e.g. Classic YR / Page 2).
    top_single_column_checkboxes: [RectPx; 5],
    /// Top-aligned two-column checkbox rects for sliderless pages (6 rows x 2 cols).
    top_two_column_checkboxes: [RectPx; COMPACT_CHECKBOXES_PER_PAGE],
    /// Canonical checkboxes top-aligned when all 10 default checkboxes appear with 0 sliders.
    top_canonical_checkboxes: [RectPx; GameOptionsControl::CHECKBOXES.len()],
    /// Centered message shown when a profile hides every control.
    pub empty_hint: RectPx,
    /// Inline Superweapons page title, row labels, row sliders, and top-right Reset button.
    pub superweapons_title: RectPx,
    pub superweapon_labels: [RectPx; superweapons::MAX_ROWS],
    pub superweapon_sliders: [RectPx; superweapons::MAX_ROWS],
    pub superweapons_reset: RectPx,
    pub prev_page: RectPx,
    pub page_text: RectPx,
    pub next_page: RectPx,
    pub ok: RectPx,
    pub scale: ShellScale,
}

/// Resolved widget rects for one open [`GameOptionsBox`] page.
#[derive(Debug, Clone, Default)]
pub struct PagePlacement {
    sliders: Vec<(GameOptionsSlider, RectPx, RectPx)>,
    checkboxes: Vec<(GameOptionsControl, RectPx)>,
}

impl PagePlacement {
    pub fn slider_rect(&self, slider: GameOptionsSlider) -> Option<RectPx> {
        self.sliders
            .iter()
            .find(|(each, _, _)| *each == slider)
            .map(|(_, track, _)| *track)
    }

    pub fn slider_label_rect(&self, slider: GameOptionsSlider) -> Option<RectPx> {
        self.sliders
            .iter()
            .find(|(each, _, _)| *each == slider)
            .map(|(_, _, label)| *label)
    }

    pub fn checkbox_rect(&self, control: GameOptionsControl) -> Option<RectPx> {
        self.checkboxes
            .iter()
            .find(|(each, _)| *each == control)
            .map(|(_, rect)| *rect)
    }

    pub fn checkboxes(&self) -> impl Iterator<Item = (GameOptionsControl, RectPx)> + '_ {
        self.checkboxes.iter().copied()
    }
}

impl GameOptionsLayout {
    /// The box over the skirmish page `page`, placed as the room places its
    /// Game Options (`MultiplayerSetupLayout::move_options_into_popup`): the
    /// shell's 451x326 menu box on the page's content, the sliders' labels
    /// and sliders in the room's two columns, gamemd's session checkboxes
    /// on the left with Pathfinding below, and the rest on the right. The
    /// last two sliders sit below both columns, above the pager and OK.
    pub fn over(page: &SkirmishShellLayout) -> Self {
        let scale = page.content_scale();
        // The retail page sits in its own window; a fitted one is the
        // 800x600 page, scaled.
        let menu = if scale.is_unscaled() {
            crate::ui::shell::modal::menu_box(page.screen.w, page.screen.h)
                .translate(page.screen.x, page.screen.y)
        } else {
            crate::ui::shell::modal::menu_box(SHELL_BASE_W, SHELL_BASE_H)
        };
        let popup = |x: i32, y: i32, w: i32, h: i32| {
            scale.scale_rect(RectPx::new(menu.x + x, menu.y + y, w, h))
        };
        let left = |row: i32| popup(24, 92 + 22 * row, 185, 17);
        let right = |row: i32| popup(215, 92 + 22 * row, 226, 17);
        let wide = |row: i32| popup(24, 92 + 22 * row, 403, 17);
        let mid_left = |row: i32| popup(24, 66 + 22 * row, 185, 17);
        let mid_right = |row: i32| popup(215, 66 + 22 * row, 226, 17);
        let mid_wide = |row: i32| popup(24, 66 + 22 * row, 403, 17);
        let top_left = |row: i32| popup(24, 32 + 22 * row, 185, 17);
        let top_right = |row: i32| popup(215, 32 + 22 * row, 226, 17);
        let top_wide = |row: i32| popup(24, 32 + 22 * row, 403, 17);
        let mut superweapon_labels = [popup(0, 0, 0, 0); superweapons::MAX_ROWS];
        let mut superweapon_sliders = [popup(0, 0, 0, 0); superweapons::MAX_ROWS];
        for index in 0..superweapons::MAX_ROWS {
            let y = 48 + 22 * index as i32;
            superweapon_labels[index] = popup(24, y, 200, 17);
            superweapon_sliders[index] = popup(230, y - 2, 129, 21);
        }
        let mut economy_slider_slots =
            [(popup(0, 0, 0, 0), popup(0, 0, 0, 0)); GameOptionsSlider::ECONOMY.len()];
        for (index, _) in GameOptionsSlider::ECONOMY.iter().enumerate() {
            let row = index as i32;
            economy_slider_slots[index] = (popup(215, 30 + 22 * row, 129, 21), top_left(row));
        }
        Self {
            dialog: popup(0, 0, menu.w, menu.h),
            superweapon_limit_label: popup(24, 32, 185, 17),
            superweapon_limit: popup(215, 30, 129, 21),
            tech_level_label: popup(24, 62, 185, 17),
            tech_level: popup(215, 60, 129, 21),
            upgrade_crate_limit_label: popup(24, 212, 185, 17),
            upgrade_crate_limit: popup(215, 210, 129, 21),
            production_queue_limit_label: popup(24, 242, 185, 17),
            production_queue_limit: popup(215, 240, 129, 21),
            economy_slider_slots,
            checkboxes: [
                left(0),
                left(1),
                left(2),
                left(3),
                right(0),
                right(1),
                right(2),
                right(3),
                right(4),
                left(4),
            ],
            one_slider_canonical_checkboxes: [
                mid_left(0),
                mid_left(1),
                mid_left(2),
                mid_left(3),
                mid_right(0),
                mid_right(1),
                mid_right(2),
                mid_right(3),
                mid_right(4),
                mid_left(4),
            ],
            single_column_checkboxes: [wide(0), wide(1), wide(2), wide(3), wide(4)],
            two_column_checkboxes: [
                left(0),
                left(1),
                left(2),
                left(3),
                left(4),
                right(0),
                right(1),
                right(2),
                right(3),
                right(4),
            ],
            one_slider_single_column_checkboxes: [
                mid_wide(0),
                mid_wide(1),
                mid_wide(2),
                mid_wide(3),
                mid_wide(4),
            ],
            one_slider_two_column_checkboxes: [
                mid_left(0),
                mid_left(1),
                mid_left(2),
                mid_left(3),
                mid_left(4),
                mid_left(5),
                mid_right(0),
                mid_right(1),
                mid_right(2),
                mid_right(3),
                mid_right(4),
                mid_right(5),
            ],
            top_single_column_checkboxes: [
                top_wide(0),
                top_wide(1),
                top_wide(2),
                top_wide(3),
                top_wide(4),
            ],
            top_two_column_checkboxes: [
                top_left(0),
                top_left(1),
                top_left(2),
                top_left(3),
                top_left(4),
                top_left(5),
                top_right(0),
                top_right(1),
                top_right(2),
                top_right(3),
                top_right(4),
                top_right(5),
            ],
            top_canonical_checkboxes: [
                top_left(0),
                top_left(1),
                top_left(2),
                top_left(3),
                top_right(0),
                top_right(1),
                top_right(2),
                top_right(3),
                top_right(4),
                top_left(4),
            ],
            empty_hint: popup(24, 146, 403, 36),
            superweapons_title: popup(24, 20, 260, 20),
            superweapon_labels,
            superweapon_sliders,
            // Top-right beside the Superweapons heading so it never shares the
            // Next button's bottom-right rect (prevents accidental double-click resets).
            superweapons_reset: popup(299, 16, 128, 24),
            // Keep OK in the same spot even when a page hides a navigation button.
            prev_page: popup(24, 288, 128, 24),
            page_text: popup(156, 268, 139, 17),
            next_page: popup(299, 288, 128, 24),
            ok: popup(161, 288, 129, 24),
            scale,
        }
    }

    /// Compute visible slider and checkbox rects for `open`'s active page.
    pub fn placement_for(&self, open: &GameOptionsBox) -> PagePlacement {
        let mut out = PagePlacement::default();
        if open.on_superweapons_page() {
            return out;
        }
        if open.on_economy_page() {
            for slider in open.page_sliders() {
                let index = GameOptionsSlider::ECONOMY
                    .iter()
                    .position(|&each| each == slider)
                    .unwrap_or(0);
                let (track, label) = self.economy_slider_slots[index];
                out.sliders.push((slider, track, label));
            }
            return out;
        }
        let slider_slots = [
            (self.superweapon_limit, self.superweapon_limit_label),
            (self.tech_level, self.tech_level_label),
            (self.upgrade_crate_limit, self.upgrade_crate_limit_label),
            (
                self.production_queue_limit,
                self.production_queue_limit_label,
            ),
        ];
        let sliders = open.page_sliders();
        let slider_count = sliders.len();
        for (index, slider) in sliders.into_iter().enumerate() {
            if let Some(&(track, label)) = slider_slots.get(index) {
                out.sliders.push((slider, track, label));
            }
        }
        let checkboxes = open.page_checkboxes();
        if open.page() == 0 && checkboxes.as_slice() == GameOptionsControl::CHECKBOXES {
            let slots = match slider_count {
                0 => &self.top_canonical_checkboxes,
                1 => &self.one_slider_canonical_checkboxes,
                _ => &self.checkboxes,
            };
            for (control, &rect) in GameOptionsControl::CHECKBOXES.into_iter().zip(slots.iter()) {
                out.checkboxes.push((control, rect));
            }
        } else if checkboxes.len() <= self.single_column_checkboxes.len() {
            let slots = match slider_count {
                0 => &self.top_single_column_checkboxes,
                1 => &self.one_slider_single_column_checkboxes,
                _ => &self.single_column_checkboxes,
            };
            for (control, &rect) in checkboxes.into_iter().zip(slots.iter()) {
                out.checkboxes.push((control, rect));
            }
        } else {
            let slots: &[RectPx] = match slider_count {
                0 => &self.top_two_column_checkboxes,
                1 => &self.one_slider_two_column_checkboxes,
                _ => &self.two_column_checkboxes,
            };
            for (control, &rect) in checkboxes.into_iter().zip(slots.iter()) {
                out.checkboxes.push((control, rect));
            }
        }
        out
    }

    /// Each checkbox with its rect.
    pub fn checkboxes(&self) -> impl Iterator<Item = (GameOptionsControl, RectPx)> {
        GameOptionsControl::CHECKBOXES
            .into_iter()
            .zip(self.checkboxes)
    }

    /// The slider's track.
    pub fn slider(&self, slider: GameOptionsSlider) -> RectPx {
        match slider {
            GameOptionsSlider::SuperweaponLimit => self.superweapon_limit,
            GameOptionsSlider::TechLevel => self.tech_level,
            GameOptionsSlider::UpgradeCrateLimit => self.upgrade_crate_limit,
            GameOptionsSlider::ProductionQueueLimit => self.production_queue_limit,
            economy => {
                let index = GameOptionsSlider::ECONOMY
                    .iter()
                    .position(|&each| each == economy)
                    .unwrap_or(0);
                self.economy_slider_slots[index].0
            }
        }
    }

    /// The text left of the slider.
    pub fn slider_label(&self, slider: GameOptionsSlider) -> RectPx {
        match slider {
            GameOptionsSlider::SuperweaponLimit => self.superweapon_limit_label,
            GameOptionsSlider::TechLevel => self.tech_level_label,
            GameOptionsSlider::UpgradeCrateLimit => self.upgrade_crate_limit_label,
            GameOptionsSlider::ProductionQueueLimit => self.production_queue_limit_label,
            economy => {
                let index = GameOptionsSlider::ECONOMY
                    .iter()
                    .position(|&each| each == economy)
                    .unwrap_or(0);
                self.economy_slider_slots[index].1
            }
        }
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;
    use crate::ui::skirmish_shell::page::Pointer;
    use crate::ui::skirmish_shell::{SkirmishShellState, checkbox_icon_rect};

    fn layout() -> GameOptionsLayout {
        GameOptionsLayout::over(&crate::ui::skirmish_shell::compute_layout(800, 600))
    }

    /// The box open over a page, driven as the app drives it.
    struct Open(DialogController, SkirmishShellState);

    impl Open {
        fn all_visible(rules: MatchRules) -> Self {
            let mut state = SkirmishShellState::default();
            state.set_game_options(Some(GameOptionsBox::with_visible(
                rules,
                SkirmishControlKey::ALL.to_vec(),
            )));
            Open(DialogController::default(), state)
        }
        fn at(&mut self, at: Pointer, x: i32, y: i32) -> (Vec<PageCue>, bool) {
            pointer(&mut self.0, &mut self.1, &layout(), at, x, y)
        }
        fn mouse_down(&mut self, x: i32, y: i32) -> Vec<PageCue> {
            self.at(Pointer::Move, x, y);
            self.at(Pointer::Down, x, y).0
        }
        fn mouse_up(&mut self, x: i32, y: i32) -> bool {
            self.at(Pointer::Move, x, y);
            self.at(Pointer::Up, x, y).1
        }
        fn rules(&self) -> MatchRules {
            self.1.game_options().unwrap().rules
        }
    }

    #[test]
    fn viewer_gifts_checkbox_toggles_without_changing_cheats() {
        let mut open = Open::all_visible(MatchRules {
            viewer_gifts: Some(false),
            ..Default::default()
        });
        let control = GameOptionsControl::ViewerGifts;
        let rect = layout()
            .placement_for(open.1.game_options().unwrap())
            .checkbox_rect(control)
            .unwrap();
        for enabled in [true, false] {
            let (x, y) = (rect.x + 4, rect.y + 8);
            assert_eq!(open.mouse_down(x, y), [PageCue::Checkbox]);
            open.mouse_up(x, y);
            assert_eq!(open.rules().viewer_gifts, Some(enabled));
            assert!(!open.rules().skirmish_cheats);
        }
        let other = Open::all_visible(MatchRules::default());
        assert!(
            layout()
                .placement_for(other.1.game_options().unwrap())
                .checkbox_rect(control)
                .is_none()
        );
    }

    #[test]
    fn pathfinder_checkbox_starts_checked_and_toggles_from_its_lamp_or_label() {
        let mut open = Open::all_visible(MatchRules::default());
        let control = GameOptionsControl::Pathfinding;
        let rect = layout()
            .placement_for(open.1.game_options().unwrap())
            .checkbox_rect(control)
            .unwrap();
        assert!(open.rules().checked(control));
        for (dx, dy, enabled) in [
            (5, 8, false),
            (50, 8, true),
            (50, -1, false),
            (50, 18, true),
        ] {
            let (x, y) = (rect.x + dx, rect.y + dy);
            assert_eq!(open.mouse_down(x, y), [PageCue::Checkbox]);
            assert!(!open.mouse_up(x, y));
            assert_eq!(open.rules().retail_pathfinding, !enabled);
            assert_eq!(open.rules().checked(control), enabled);
            assert_eq!(
                hovered(open.0.gui()).and_then(GameOptionsControl::status_help_key),
                Some(PATHFINDING_HELP)
            );
            let root = open.0.root_in(DIALOG).unwrap();
            let gui = open.0.gui();
            let node = gui.find_id(root, control.id()).unwrap();
            assert_eq!(
                gui.get(node, Prop::Checked).unwrap(),
                Some(&Value::Bool(enabled))
            );
        }
    }

    /// The slider stores what the profile and the room read: off at its
    /// left end, then the limit itself; Terrain Deformation's box toggles.
    #[test]
    fn the_box_stores_off_at_the_left_end_and_the_limit_beyond() {
        let layout = layout();
        let rect = |control| {
            layout
                .checkboxes()
                .find(|(each, _)| *each == control)
                .map(|(_, rect)| rect)
                .unwrap()
        };
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::with_visible(
            MatchRules {
                superweapon_limit: 6,
                ..Default::default()
            },
            SkirmishControlKey::ALL.to_vec(),
        )));
        let mut open = Open(DialogController::default(), state);
        let bar = layout
            .placement_for(open.1.game_options().unwrap())
            .slider_rect(GameOptionsSlider::SuperweaponLimit)
            .unwrap();
        let row = bar.y + bar.h - 4;
        assert_eq!(open.mouse_down(bar.x + 1, row), [PageCue::ListClick]);
        assert_eq!(open.rules().superweapon_limit, 0);
        open.mouse_up(bar.x + 1, row);
        // The plaque's 50 pixels stay off the track: its far end is the
        // most the limit allows.
        open.mouse_down(bar.x + bar.w - 51, row);
        assert_eq!(open.rules().superweapon_limit, SUPERWEAPON_LIMIT_MAX);
        open.mouse_up(bar.x + bar.w - 51, row);

        let check = checkbox_icon_rect(rect(GameOptionsControl::TerrainDeformation), layout.scale);
        assert_eq!(
            open.mouse_down(check.x + 2, check.y + 2),
            [PageCue::Checkbox]
        );
        assert!(open.rules().terrain_deformation);

        let check = checkbox_icon_rect(rect(GameOptionsControl::FixOriginalBugs), layout.scale);
        let (x, y) = (check.x + 2, check.y + 2);
        open.at(Pointer::Move, x, y);
        assert_eq!(
            hovered(open.0.gui()).and_then(GameOptionsControl::status_help_key),
            Some(FIX_ORIGINAL_BUGS_HELP),
        );
        assert!(!open.rules().fix_original_bugs);
        open.mouse_down(x, y);
        open.mouse_up(x, y);
        assert!(open.rules().fix_original_bugs);

        let check = checkbox_icon_rect(rect(GameOptionsControl::SkirmishCheats), layout.scale);
        let (x, y) = (check.x + 2, check.y + 2);
        open.at(Pointer::Move, x, y);
        assert_eq!(
            hovered(open.0.gui()).and_then(GameOptionsControl::status_help_key),
            Some(SKIRMISH_CHEATS_HELP),
        );
        assert!(!open.rules().skirmish_cheats);
        open.mouse_down(x, y);
        assert!(open.rules().skirmish_cheats);
    }

    /// Tech Level's slider runs from 1 to 10 below Superweapon Limit's, and
    /// the session checkboxes tick the page's session options; unticking
    /// Bases unticks the page's Short Game, as C2 does.
    #[test]
    fn the_box_sets_the_session_options() {
        let layout = layout();
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::with_visible(
            MatchRules {
                short_game: true,
                ..Default::default()
            },
            SkirmishControlKey::ALL.to_vec(),
        )));
        let mut open = Open(DialogController::default(), state);
        assert_eq!(open.rules().session.tech_level, 10);
        let bar = layout
            .placement_for(open.1.game_options().unwrap())
            .slider_rect(GameOptionsSlider::TechLevel)
            .unwrap();
        let row = bar.y + bar.h - 4;
        open.at(Pointer::Move, bar.x + 1, row);
        assert_eq!(
            hovered(open.0.gui()),
            Some(GameOptionsControl::Slider(GameOptionsSlider::TechLevel))
        );
        open.mouse_down(bar.x + 1, row);
        open.mouse_up(bar.x + 1, row);
        assert_eq!(open.rules().session.tech_level, 1);
        assert_eq!(open.rules().superweapon_limit, 0);
        for (control, rect) in layout.checkboxes().take(5) {
            let check = checkbox_icon_rect(rect, layout.scale);
            let before = open.rules().checked(control);
            open.mouse_down(check.x + 2, check.y + 2);
            open.mouse_up(check.x + 2, check.y + 2);
            assert_ne!(open.rules().checked(control), before, "{control:?}");
        }
        let session = open.rules().session;
        assert!(!session.bases && session.fog_of_war && session.multi_engineer);
        assert!(session.harvester_truce && session.no_harvester_auto_attack);
        assert!(!open.rules().short_game);
    }

    /// The Upgrade Crate Limit slider sits below the checkboxes: its left
    /// end stores gamemd's own (0, "Off"), each step right doubles the
    /// limit from 2 up to 1024.
    #[test]
    fn the_upgrade_crate_limit_slider_doubles_from_off() {
        assert_eq!(upgrade_crate_limit_at(0), 0);
        assert_eq!(upgrade_crate_limit_at(1), 2);
        assert_eq!(upgrade_crate_limit_at(10), 1024);
        assert_eq!(upgrade_crate_limit_position(0), 0);
        assert_eq!(upgrade_crate_limit_position(4), 2);
        // A limit a spawn file or VERA.INI gave between two steps shows at
        // the step below it.
        assert_eq!(upgrade_crate_limit_position(100), 6);
        let layout = layout();
        assert!(
            layout
                .checkboxes
                .iter()
                .all(|rect| rect.y + rect.h <= layout.upgrade_crate_limit.y)
        );
        let mut open = Open::all_visible(MatchRules::default());
        let bar = layout
            .placement_for(open.1.game_options().unwrap())
            .slider_rect(GameOptionsSlider::UpgradeCrateLimit)
            .unwrap();
        let row = bar.y + bar.h - 4;
        open.at(Pointer::Move, bar.x + 1, row);
        assert_eq!(
            hovered(open.0.gui()),
            Some(GameOptionsControl::Slider(
                GameOptionsSlider::UpgradeCrateLimit
            ))
        );
        open.mouse_down(bar.x + bar.w - 51, row);
        open.mouse_up(bar.x + bar.w - 51, row);
        assert_eq!(open.rules().session.upgrade_crate_limit, 1024);
        open.mouse_down(bar.x + 1, row);
        open.mouse_up(bar.x + 1, row);
        assert_eq!(open.rules().session.upgrade_crate_limit, 0);
    }

    #[test]
    fn production_queue_limit_fits_on_the_first_page_and_saves_the_total() {
        let layout = layout();
        let slider = GameOptionsSlider::ProductionQueueLimit;
        let mut open = Open::all_visible(MatchRules::default());
        let shown = layout.placement_for(open.1.game_options().unwrap());
        let bar = shown.slider_rect(slider).unwrap();
        let label = shown.slider_label_rect(slider).unwrap();
        assert!(layout.upgrade_crate_limit.y + layout.upgrade_crate_limit.h <= bar.y);
        assert!(label.x + label.w <= bar.x);
        assert!(bar.y + bar.h <= layout.page_text.y);
        let y = bar.y + bar.h - 4;
        open.at(Pointer::Move, bar.x + 1, y);
        assert_eq!(
            hovered(open.0.gui()),
            Some(GameOptionsControl::Slider(slider))
        );
        for (x, total) in [(bar.x + bar.w - 51, 1000), (bar.x + 1, 0)] {
            open.mouse_down(x, y);
            open.mouse_up(x, y);
            assert_eq!(open.rules().production_queue_limit, total);
            assert!(!open.rules().building_production_queue);
        }
        let mut just_queue = GameOptionsBox::with_visible(
            MatchRules::default(),
            vec![SkirmishControlKey::ProductionQueueLimit],
        );
        assert_eq!(
            layout.placement_for(&just_queue).slider_rect(slider),
            Some(layout.superweapon_limit)
        );
        for (position, &total) in PRODUCTION_QUEUE_LIMITS.iter().enumerate() {
            just_queue.set_slider_value(slider, position as i32);
            assert_eq!(just_queue.rules.production_queue_limit, total);
            assert_eq!(just_queue.slider_value(slider), position as i32);
            if total != 0 {
                assert_eq!(just_queue.slider_text(slider), total.to_string());
            }
        }
        assert!(!just_queue.set_slider_value(slider, -1));
        assert!(!just_queue.set_slider_value(slider, i32::MAX));
        assert_eq!(just_queue.rules.production_queue_limit, 1000);
    }

    #[test]
    fn ok_closes_on_release_and_keeps_edits_on_every_page() {
        let layout = layout();
        let (x, y) = (layout.ok.x + layout.ok.w / 2, layout.ok.y + layout.ok.h / 2);
        let mut open = Open::all_visible(MatchRules::default());
        let dialog = open.1.game_options_mut().unwrap();
        let entries = [("Test".to_owned(), "Test".to_owned())];
        dialog.superweapons = Some(SuperweaponPage::new(&entries, &Default::default(), 0));
        let fog = layout
            .placement_for(dialog)
            .checkbox_rect(GameOptionsControl::FogOfWar)
            .unwrap();
        open.mouse_down(fog.x + 5, fog.y + 5);
        assert!(!open.mouse_up(fog.x + 5, fog.y + 5));
        assert!(open.rules().session.fog_of_war);

        // A drag off the button cancels the click.
        assert!(!open.at(Pointer::Down, x, y).1);
        assert!(!open.mouse_up(x, layout.page_text.y));
        assert_eq!(open.1.game_options().unwrap().page_count(), 4);
        for page in 0..4 {
            open.at(Pointer::Move, x, y);
            assert_eq!(hovered(open.0.gui()), Some(GameOptionsControl::Ok));
            assert!(!open.at(Pointer::Down, x, y).1);
            assert!(open.mouse_up(x, y));
            assert!(open.rules().session.fog_of_war);
            assert_eq!(open.1.game_options().unwrap().page(), page);
            open.1.game_options_mut().unwrap().next_page();
        }
    }

    #[test]
    fn ok_and_pager_fit_below_a_full_superweapons_page() {
        use crate::ui::shell::geom::fit_window;
        use crate::ui::skirmish_shell::{compute_layout, compute_wide_layout};

        for page in [
            compute_layout(640, 480),
            compute_layout(800, 600),
            fit_window(1366, 768, compute_layout),
            compute_wide_layout(1920, 1080).unwrap(),
        ] {
            let layout = GameOptionsLayout::over(&page);
            let last = layout.superweapon_sliders.last().unwrap();
            assert!(last.y + last.h <= layout.page_text.y);
            assert!(layout.page_text.y + layout.page_text.h <= layout.ok.y);
            assert!(layout.prev_page.x + layout.prev_page.w <= layout.ok.x);
            assert!(layout.ok.x + layout.ok.w <= layout.next_page.x);
            assert_eq!(layout.dialog.intersect(layout.ok), layout.ok);
        }
    }

    /// Clicking outside the popup frame or pressing Escape/Enter closes the box.
    #[test]
    fn clicking_outside_or_pressing_escape_or_enter_closes_the_box() {
        let box_rect = layout().dialog;
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::new(MatchRules::default())));
        let mut open = Open(DialogController::default(), state);
        // Pressing inside blank area of the dialog keeps it open.
        assert!(!open.at(Pointer::Down, box_rect.x + 6, box_rect.y + 6).1);
        assert!(!open.at(Pointer::Up, box_rect.x + 6, box_rect.y + 6).1);
        // Pressing outside the dialog closes immediately.
        assert!(open.at(Pointer::Down, box_rect.x - 10, box_rect.y + 10).1);
        assert!(key(&mut open.0, &mut open.1, &layout(), vera20k_gui::Key::Escape));
        assert!(key(&mut open.0, &mut open.1, &layout(), vera20k_gui::Key::Enter));
    }

    #[test]
    fn classic_visibility_hides_unpinned_controls_and_stays_single_page() {
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::with_visible(
            MatchRules::default(),
            SkirmishControlKey::CLASSIC_VISIBLE.to_vec(),
        )));
        let mut open = Open(DialogController::default(), state);
        let layout = layout();
        assert_eq!(open.1.game_options().unwrap().page_count(), 1);
        let placement = layout.placement_for(open.1.game_options().unwrap());
        // Classic preset hides TechLevel and SuperweaponLimit sliders, showing 5 checkboxes.
        assert!(
            placement
                .slider_rect(GameOptionsSlider::TechLevel)
                .is_none()
        );
        assert!(
            placement
                .slider_rect(GameOptionsSlider::SuperweaponLimit)
                .is_none()
        );
        assert!(
            placement
                .checkbox_rect(GameOptionsControl::Bases)
                .is_some()
        );
        assert!(
            placement
                .checkbox_rect(GameOptionsControl::TerrainDeformation)
                .is_none()
        );
        // Clicking the hidden TerrainDeformation position must not toggle it.
        let hidden = layout
            .checkboxes()
            .find(|(c, _)| *c == GameOptionsControl::TerrainDeformation)
            .unwrap()
            .1;
        let check = checkbox_icon_rect(hidden, layout.scale);
        open.mouse_down(check.x + 2, check.y + 2);
        open.mouse_up(check.x + 2, check.y + 2);
        assert!(!open.rules().terrain_deformation);

        // Single-page layouts without SuperweaponLimit hide Previous, Next, Page X / Y,
        // and all Superweapons page controls completely.
        let root = open.0.root_in(DIALOG).unwrap();
        let gui = open.0.gui();
        for hidden_id in [
            GameOptionsControl::PrevPage.id(),
            GameOptionsControl::NextPage.id(),
            GameOptionsControl::SuperweaponsReset.id(),
            PAGE_INDICATOR_ID,
            SUPERWEAPONS_TITLE_ID,
            superweapon_label_id(0),
            superweapon_slider_id(0),
        ] {
            let node = gui.find_id(root, hidden_id).unwrap();
            assert_eq!(gui.get(node, Prop::Visible).unwrap(), Some(&Value::Bool(false)));
        }
    }

    #[test]
    fn sandbox_visibility_paginates_across_four_pages_with_superweapons_on_page_4() {
        let entries = vec![
            ("NukeSpecial".to_string(), "Nuclear Missile".to_string()),
            ("IronCurtainSpecial".to_string(), "Iron Curtain".to_string()),
        ];
        let sw_page = SuperweaponPage::new(&entries, &std::collections::BTreeMap::new(), 0);
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::with_visible_and_superweapons(
            MatchRules::default(),
            SkirmishControlKey::ALL.to_vec(),
            Some(sw_page),
        )));
        let mut open = Open(DialogController::default(), state);
        let layout = layout();
        assert_eq!(open.1.game_options().unwrap().page_count(), 4);
        assert_eq!(open.1.game_options().unwrap().page(), 0);
        assert!(!open.1.game_options().unwrap().on_superweapons_page());

        // On page 1 of 4, Previous & Superweapons controls are hidden and Next is visible.
        let root = sync(&mut open.0, open.1.game_options().unwrap(), &layout).unwrap();
        for (id, expected) in [
            (GameOptionsControl::PrevPage.id(), false),
            (GameOptionsControl::NextPage.id(), true),
            (GameOptionsControl::SuperweaponsReset.id(), false),
            (SUPERWEAPONS_TITLE_ID, false),
            (superweapon_slider_id(0), false),
        ] {
            let node = open.0.gui().find_id(root, id).unwrap();
            assert_eq!(
                open.0.gui().get(node, Prop::Visible).unwrap(),
                Some(&Value::Bool(expected)),
                "page 1 visibility mismatch for id {id}"
            );
        }

        // Adjust global Superweapon Limit on page 1 and verify untouched rows on page 3 follow it.
        let sw_bar = layout
            .placement_for(open.1.game_options().unwrap())
            .slider_rect(GameOptionsSlider::SuperweaponLimit)
            .unwrap();
        let sw_row = sw_bar.y + sw_bar.h - 4;
        open.mouse_down(sw_bar.x + sw_bar.w - 51, sw_row);
        open.mouse_up(sw_bar.x + sw_bar.w - 51, sw_row);
        assert_eq!(open.rules().superweapon_limit, SUPERWEAPON_LIMIT_MAX);

        // Click Next to reach page 2 of 4 (UnitRebalance, BuildingProductionQueue, AutoRepair, Dropships).
        open.mouse_down(layout.next_page.x + 5, layout.next_page.y + 5);
        open.mouse_up(layout.next_page.x + 5, layout.next_page.y + 5);
        assert_eq!(open.1.game_options().unwrap().page(), 1);
        assert!(!open.1.game_options().unwrap().on_superweapons_page());

        // On page 2 of 4, both Previous and Next are visible while Superweapons stays hidden.
        let root = sync(&mut open.0, open.1.game_options().unwrap(), &layout).unwrap();
        for (id, expected) in [
            (GameOptionsControl::PrevPage.id(), true),
            (GameOptionsControl::NextPage.id(), true),
            (GameOptionsControl::SuperweaponsReset.id(), false),
            (SUPERWEAPONS_TITLE_ID, false),
        ] {
            let node = open.0.gui().find_id(root, id).unwrap();
            assert_eq!(
                open.0.gui().get(node, Prop::Visible).unwrap(),
                Some(&Value::Bool(expected)),
                "page 2 visibility mismatch for id {id}"
            );
        }

        let placement = layout.placement_for(open.1.game_options().unwrap());
        for control in [
            GameOptionsControl::UnitRebalance,
            GameOptionsControl::BuildingProductionQueue,
            GameOptionsControl::AutoRepair,
            GameOptionsControl::DropshipLoadout,
        ] {
            let rect = placement.checkbox_rect(control).unwrap();
            let check = checkbox_icon_rect(rect, layout.scale);
            open.mouse_down(check.x + 2, check.y + 2);
            open.mouse_up(check.x + 2, check.y + 2);
        }
        assert!(open.rules().unit_rebalance);
        assert!(open.rules().building_production_queue);
        assert!(open.rules().auto_repair);
        assert!(open.rules().dropship_loadout);

        // Click Next again to reach page 3 of 4 (crate/Tiberium economy).
        open.mouse_down(layout.next_page.x + 5, layout.next_page.y + 5);
        open.mouse_up(layout.next_page.x + 5, layout.next_page.y + 5);
        assert_eq!(open.1.game_options().unwrap().page(), 2);
        assert!(open.1.game_options().unwrap().on_economy_page());
        assert!(!open.1.game_options().unwrap().on_superweapons_page());

        // Click Next once more to reach page 4 of 4 (Superweapons).
        open.mouse_down(layout.next_page.x + 5, layout.next_page.y + 5);
        open.mouse_up(layout.next_page.x + 5, layout.next_page.y + 5);
        assert_eq!(open.1.game_options().unwrap().page(), 3);
        assert!(open.1.game_options().unwrap().on_superweapons_page());
        assert_eq!(
            open.1.game_options().unwrap().superweapons().unwrap().followed(),
            SUPERWEAPON_LIMIT_MAX
        );

        // On page 4 of 4, Previous, Superweapons title, Reset, and active rows are visible;
        // Next, regular checkboxes, and unused superweapon rows stay hidden.
        let root = sync(&mut open.0, open.1.game_options().unwrap(), &layout).unwrap();
        for (id, expected) in [
            (GameOptionsControl::PrevPage.id(), true),
            (GameOptionsControl::NextPage.id(), false),
            (GameOptionsControl::SuperweaponsReset.id(), true),
            (SUPERWEAPONS_TITLE_ID, true),
            (superweapon_label_id(0), true),
            (superweapon_slider_id(0), true),
            (superweapon_label_id(1), true),
            (superweapon_slider_id(1), true),
            (superweapon_label_id(2), false),
            (superweapon_slider_id(2), false),
            (GameOptionsControl::AutoRepair.id(), false),
        ] {
            let node = open.0.gui().find_id(root, id).unwrap();
            assert_eq!(
                open.0.gui().get(node, Prop::Visible).unwrap(),
                Some(&Value::Bool(expected)),
                "page 4 visibility mismatch for id {id}"
            );
        }

        // Drag row 0 slider to Off (0), then click Reset to return to global limit.
        let row0_bar = layout.superweapon_sliders[0];
        let row0_y = row0_bar.y + row0_bar.h - 4;
        open.mouse_down(row0_bar.x + 1, row0_y);
        open.mouse_up(row0_bar.x + 1, row0_y);
        assert_eq!(
            open.1.game_options().unwrap().superweapons().unwrap().row_value(0),
            Some(0)
        );
        open.mouse_down(layout.superweapons_reset.x + 5, layout.superweapons_reset.y + 5);
        open.mouse_up(layout.superweapons_reset.x + 5, layout.superweapons_reset.y + 5);
        assert!(
            open.1.game_options().unwrap().superweapons().unwrap().values().is_empty()
        );

        // Superweapons Reset does not overlap Next (prevents accidental double-click resets).
        assert_ne!(layout.superweapons_reset, layout.next_page);

        // Keyboard paging turns pages cleanly without closing the box (currently on page 4).
        assert!(!key(&mut open.0, &mut open.1, &layout, vera20k_gui::Key::Left));
        assert_eq!(open.1.game_options().unwrap().page(), 2);
        assert!(!key(&mut open.0, &mut open.1, &layout, vera20k_gui::Key::PageUp));
        assert_eq!(open.1.game_options().unwrap().page(), 1);
        assert!(!key(&mut open.0, &mut open.1, &layout, vera20k_gui::Key::Right));
        assert_eq!(open.1.game_options().unwrap().page(), 2);
        assert!(!key(&mut open.0, &mut open.1, &layout, vera20k_gui::Key::PageDown));
        assert_eq!(open.1.game_options().unwrap().page(), 3);
    }

    #[test]
    fn unit_rebalance_checkbox_fits_single_page_and_toggles_cleanly() {
        let mut visible = SkirmishControlKey::DEFAULT_VISIBLE.to_vec();
        visible.push(SkirmishControlKey::UnitRebalance);
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::with_visible(
            MatchRules::default(),
            visible,
        )));
        let mut open = Open(DialogController::default(), state);
        assert_eq!(open.1.game_options().unwrap().page_count(), 1);
        let rect = layout()
            .placement_for(open.1.game_options().unwrap())
            .checkbox_rect(GameOptionsControl::UnitRebalance)
            .unwrap();
        let check = checkbox_icon_rect(rect, layout().scale);
        let (x, y) = (check.x + 2, check.y + 2);
        open.at(Pointer::Move, x, y);
        assert_eq!(
            hovered(open.0.gui()).and_then(GameOptionsControl::status_help_key),
            Some(UNIT_REBALANCE_HELP),
        );
        assert!(!open.rules().unit_rebalance);
        assert_eq!(open.mouse_down(x, y), [PageCue::Checkbox]);
        assert!(!open.mouse_up(x, y));
        assert!(open.rules().unit_rebalance);
    }

    #[test]
    fn economy_page_shows_five_stepped_sliders_and_stores_their_rules() {
        let layout = layout();
        let mut open = Open::all_visible(MatchRules::default());
        assert_eq!(open.1.game_options().unwrap().regular_page_count(), 2);
        assert_eq!(open.1.game_options().unwrap().page_count(), 3);
        assert_eq!(open.1.game_options().unwrap().page_sliders().len(), 4);
        for _ in 0..2 {
            open.1.game_options_mut().unwrap().next_page();
        }
        assert!(open.1.game_options().unwrap().on_economy_page());
        assert_eq!(
            open.1.game_options().unwrap().page_sliders(),
            GameOptionsSlider::ECONOMY.to_vec()
        );
        assert_eq!(
            open.1.game_options().unwrap().slider_text(GameOptionsSlider::CrateMaximum),
            crate_count_text(0)
        );
        assert_eq!(
            open.1.game_options().unwrap().slider_text(GameOptionsSlider::TiberiumValuePercent),
            tiberium_value_text(100)
        );
        assert_eq!(
            open.1.game_options().unwrap().slider_text(GameOptionsSlider::TiberiumGrowthPercent),
            tiberium_growth_text(100)
        );

        let placement = layout.placement_for(open.1.game_options().unwrap());
        assert!(placement.checkboxes.is_empty());
        for slider in GameOptionsSlider::ECONOMY {
            let bar = placement.slider_rect(slider).unwrap();
            let label = placement.slider_label_rect(slider).unwrap();
            assert!(label.x + label.w <= bar.x);
            assert!(bar.y + bar.h <= layout.page_text.y);
            let row = bar.y + bar.h - 4;
            open.at(Pointer::Move, bar.x + 1, row);
            assert_eq!(
                hovered(open.0.gui()),
                Some(GameOptionsControl::Slider(slider))
            );
        }

        let crate_bar = placement.slider_rect(GameOptionsSlider::CrateMaximum).unwrap();
        let crate_row = crate_bar.y + crate_bar.h - 4;
        open.mouse_down(crate_bar.x + crate_bar.w - 51, crate_row);
        open.mouse_up(crate_bar.x + crate_bar.w - 51, crate_row);
        assert_eq!(open.rules().crate_maximum, *CRATE_COUNT_STEPS.last().unwrap());

        let growth_bar = placement
            .slider_rect(GameOptionsSlider::TiberiumGrowthPercent)
            .unwrap();
        let growth_row = growth_bar.y + growth_bar.h - 4;
        open.mouse_down(growth_bar.x + 1, growth_row);
        open.mouse_up(growth_bar.x + 1, growth_row);
        assert_eq!(open.rules().tiberium_growth_percent, 0);
        assert_eq!(
            open.1.game_options().unwrap().slider_text(GameOptionsSlider::TiberiumGrowthPercent),
            tiberium_growth_text(0)
        );

        // Each slider stores its exact step table value, including the 0% off end.
        let mut economy = GameOptionsBox::with_visible(
            MatchRules::default(),
            vec![
                SkirmishControlKey::CrateMaximum,
                SkirmishControlKey::CrateMinimum,
                SkirmishControlKey::CrateRegen,
                SkirmishControlKey::TiberiumValuePercent,
                SkirmishControlKey::TiberiumGrowthPercent,
            ],
        );
        assert_eq!(economy.page_count(), 1);
        assert!(economy.on_economy_page());
        for (slider, steps) in [
            (GameOptionsSlider::CrateMaximum, &CRATE_COUNT_STEPS[..]),
            (GameOptionsSlider::CrateMinimum, &CRATE_COUNT_STEPS[..]),
            (GameOptionsSlider::CrateRegen, &CRATE_REGEN_STEPS[..]),
            (GameOptionsSlider::TiberiumValuePercent, &TIBERIUM_PERCENT_STEPS[..]),
            (GameOptionsSlider::TiberiumGrowthPercent, &TIBERIUM_PERCENT_STEPS[..]),
        ] {
            for (position, &value) in steps.iter().enumerate() {
                economy.set_slider_value(slider, position as i32);
                assert_eq!(economy.slider_value(slider), position as i32);
                match slider {
                    GameOptionsSlider::CrateMaximum => assert_eq!(economy.rules.crate_maximum, value),
                    GameOptionsSlider::CrateMinimum => assert_eq!(economy.rules.crate_minimum, value),
                    GameOptionsSlider::CrateRegen => assert_eq!(economy.rules.crate_regen_minutes, value),
                    GameOptionsSlider::TiberiumValuePercent => {
                        assert_eq!(economy.rules.tiberium_value_percent, value as u16)
                    }
                    GameOptionsSlider::TiberiumGrowthPercent => {
                        assert_eq!(economy.rules.tiberium_growth_percent, value as u16)
                    }
                    _ => unreachable!(),
                }
            }
            economy.set_slider_value(slider, -1);
            assert_eq!(economy.slider_value(slider), 0);
            economy.set_slider_value(slider, i32::MAX);
            assert_eq!(economy.slider_value(slider), slider.range().max);
        }
    }

    #[test]
    fn economy_page_respects_pinned_visibility_and_snaps_hand_edited_plaque() {
        let mut economy = GameOptionsBox::with_visible(
            MatchRules::default(),
            vec![
                SkirmishControlKey::CrateRegen,
                SkirmishControlKey::TiberiumGrowthPercent,
            ],
        );
        assert_eq!(economy.page_count(), 1);
        assert!(economy.on_economy_page());
        assert_eq!(
            economy.page_sliders(),
            vec![
                GameOptionsSlider::CrateRegen,
                GameOptionsSlider::TiberiumGrowthPercent,
            ]
        );
        let placement = layout().placement_for(&economy);
        assert_eq!(placement.sliders.len(), 2);
        assert_eq!(placement.sliders[0].0, GameOptionsSlider::CrateRegen);
        assert_eq!(
            placement.sliders[1].0,
            GameOptionsSlider::TiberiumGrowthPercent
        );
        assert_eq!(
            placement.sliders[0].1,
            layout().slider(GameOptionsSlider::CrateRegen)
        );
        assert_eq!(
            placement.sliders[1].1,
            layout().slider(GameOptionsSlider::TiberiumGrowthPercent)
        );

        // A hand-edited, off-step VERA.INI value still snaps its plaque to the
        // same step as the slider position.
        economy.rules.crate_maximum = 40;
        economy.rules.tiberium_value_percent = 180;
        assert_eq!(economy.slider_value(GameOptionsSlider::CrateMaximum), 6);
        assert_eq!(
            economy.slider_text(GameOptionsSlider::CrateMaximum),
            crate_count_text(32)
        );
        assert_eq!(
            economy.slider_text(GameOptionsSlider::TiberiumValuePercent),
            tiberium_value_text(200)
        );
    }

    #[test]
    fn empty_visibility_shows_fallback_hint_instead_of_blank_box() {
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::with_visible(
            MatchRules::default(),
            Vec::new(),
        )));
        let mut controller = DialogController::default();
        let layout = layout();
        let root = sync(&mut controller, state.game_options().unwrap(), &layout).unwrap();
        let node = controller.gui().find_id(root, EMPTY_HINT_ID).unwrap();
        let ok = controller.gui().find_id(root, GameOptionsControl::Ok.id()).unwrap();
        assert_eq!(controller.gui().get(ok, Prop::Visible).unwrap(), Some(&Value::Bool(true)));
        assert_eq!(
            controller.gui().get(node, Prop::Visible).unwrap(),
            Some(&Value::Bool(true))
        );
    }

    #[test]
    fn default_visibility_shows_four_core_checkboxes_on_one_clean_page() {
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::new(MatchRules::default())));
        let mut controller = DialogController::default();
        let layout = layout();
        let open = state.game_options().unwrap();
        assert_eq!(open.page_count(), 1);
        assert!(open.page_sliders().is_empty());
        assert_eq!(
            open.page_checkboxes(),
            vec![
                GameOptionsControl::Bases,
                GameOptionsControl::FogOfWar,
                GameOptionsControl::MultiEngineer,
                GameOptionsControl::HarvesterTruce,
            ]
        );
        let root = sync(&mut controller, open, &layout).unwrap();
        let gui = controller.gui();
        let ok = gui.find_id(root, GameOptionsControl::Ok.id()).unwrap();
        assert_eq!(gui.get(ok, Prop::Visible).unwrap(), Some(&Value::Bool(true)));
        assert_eq!(
            gui.get(ok, Prop::Text).unwrap(),
            Some(&Value::Text(crate::i18n::tr("TXT_OK")))
        );
        for hidden_id in [
            GameOptionsControl::PrevPage.id(),
            GameOptionsControl::NextPage.id(),
            GameOptionsControl::SuperweaponsReset.id(),
            PAGE_INDICATOR_ID,
            SUPERWEAPONS_TITLE_ID,
        ] {
            let node = gui.find_id(root, hidden_id).unwrap();
            assert_eq!(
                gui.get(node, Prop::Visible).unwrap(),
                Some(&Value::Bool(false)),
                "default single-page layout must hide control id {hidden_id}"
            );
        }
    }
}
