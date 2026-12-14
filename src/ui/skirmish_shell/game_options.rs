//! VERA's Game Options box on the skirmish page (`0x102`). OK, Enter or Esc
//! closes the box: VERA's own settings go under `[VERA]`, and the session
//! options gamemd keeps but YR's page never shows (Tech Level, Bases, Fog of
//! War, Multi-Engineer and Harvester Truce), with VERA's No Harvester
//! Auto-Attack and Upgrade Crate Limit, back to the page, which keeps them
//! with its other options.
//! Superweapon Limit, Terrain Deformation and Fix Original Gameplay Bugs also
//! seed a host's network room.
//! Allow cheat codes applies only to typed commands during offline skirmish.

use vera20k_gui::{NodeId, NodeKind, NodeSpec, Prop, Value};

use crate::rules::personal_rules::{SUPERWEAPON_LIMIT_MAX, admitted_superweapon_limit};
use crate::skirmish_launch::SessionOptions;
use crate::ui::shell::controller::DialogController;
use crate::ui::shell::descriptor::DialogResourceId;
use crate::ui::shell::geom::{RectPx, SHELL_BASE_H, SHELL_BASE_W, ShellAlign, ShellScale};
use crate::ui::shell::page::{self, PageCue, PageEvent};
use crate::util::play_profiles::SkirmishControlKey;
use vera20k_gui::shell::trackbar::TrackbarRange;

use super::SkirmishShellLayout;

/// The page's button: the room's button text.
pub const GAME_OPTIONS_LABEL: &str = "GUI:GameOptions";
pub const GAME_OPTIONS_HELP: &str = "VERA:SkirmishGameOptionsHelp";
/// `docs/en/terrain-deformation.md`.
pub const TERRAIN_DEFORMATION_LABEL: &str = "VERA:TerrainDeformation";
pub const TERRAIN_DEFORMATION_HELP: &str = "VERA:TerrainDeformationHelp";
/// `docs/en/original-bug-fixes.md`.
pub const FIX_ORIGINAL_BUGS_LABEL: &str = "VERA:FixOriginalBugs";
pub const FIX_ORIGINAL_BUGS_HELP: &str = "VERA:FixOriginalBugsHelp";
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
pub const ORIGINAL_AI_LABEL: &str = "VERA:OriginalAI";
pub const ORIGINAL_AI_HELP: &str = "VERA:OriginalAIHelp";
pub const BUILDING_PRODUCTION_QUEUE_LABEL: &str = "VERA:BuildingProductionQueue";
pub const BUILDING_PRODUCTION_QUEUE_HELP: &str = "VERA:BuildingProductionQueueHelp";
pub const AUTO_REPAIR_LABEL: &str = "VERA:AutoRepair";
pub const AUTO_REPAIR_HELP: &str = "VERA:AutoRepairHelp";
/// Footer button that opens Play Profiles to switch or customize visible options.
pub const PROFILES_LABEL: &str = "VERA:Profiles";
pub const PROFILES_HELP: &str = "VERA:ProfilesHelp";
pub const PAGE_NAV_HELP: &str = "VERA:ProfilesPageHelp";
/// Static text showing `"Page X/Y"` when pinned controls span multiple pages.
pub const PAGE_INDICATOR_ID: i32 = 25;

/// Maximum checkboxes shown on a single Game Options page.
const CHECKBOXES_PER_PAGE: usize = 10;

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

/// The rules the box shows: VERA's own, as the profile stores them, and the
/// page's session options.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct MatchRules {
    /// 0 while off, else 2 up ([`admitted_superweapon_limit`]).
    pub superweapon_limit: u8,
    pub terrain_deformation: bool,
    pub fix_original_bugs: bool,
    pub retail_pathfinding: bool,
    pub skirmish_cheats: bool,
    pub original_ai: bool,
    pub building_production_queue: bool,
    pub auto_repair: bool,
    /// `SkirmishShellState::session`.
    pub session: SessionOptions,
    /// The page's Short Game, which unticking Bases unticks.
    pub short_game: bool,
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
            GameOptionsControl::SkirmishCheats => Some(&mut self.skirmish_cheats),
            GameOptionsControl::OriginalAi => Some(&mut self.original_ai),
            GameOptionsControl::BuildingProductionQueue => {
                Some(&mut self.building_production_queue)
            }
            GameOptionsControl::AutoRepair => Some(&mut self.auto_repair),
            GameOptionsControl::Superweapons
            | GameOptionsControl::Profiles
            | GameOptionsControl::PrevPage
            | GameOptionsControl::NextPage
            | GameOptionsControl::Pathfinding
            | GameOptionsControl::Slider(_)
            | GameOptionsControl::Ok => None,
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
}

impl GameOptionsSlider {
    pub const ALL: [Self; 3] = [
        Self::SuperweaponLimit,
        Self::TechLevel,
        Self::UpgradeCrateLimit,
    ];

    pub fn range(self) -> TrackbarRange {
        match self {
            Self::SuperweaponLimit => SUPERWEAPON_LIMIT_RANGE,
            Self::TechLevel => TECH_LEVEL_RANGE,
            Self::UpgradeCrateLimit => UPGRADE_CRATE_LIMIT_RANGE,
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
    ExtraUpgradeCrates,
    /// The button that opens VERA's Superweapons page.
    Superweapons,
    FixOriginalBugs,
    Pathfinding,
    OriginalAi,
    BuildingProductionQueue,
    AutoRepair,
    /// The button that opens Play Profiles to switch or customize visible options.
    Profiles,
    /// Pager buttons shown when more than one page of controls is pinned.
    PrevPage,
    NextPage,
    Ok,
}

/// Every control in paint order: the sliders, the checkboxes, pager, then footer.
const CONTROLS: [GameOptionsControl; 21] = [
    GameOptionsControl::Slider(GameOptionsSlider::SuperweaponLimit),
    GameOptionsControl::Slider(GameOptionsSlider::TechLevel),
    GameOptionsControl::Slider(GameOptionsSlider::UpgradeCrateLimit),
    GameOptionsControl::Bases,
    GameOptionsControl::FogOfWar,
    GameOptionsControl::MultiEngineer,
    GameOptionsControl::HarvesterTruce,
    GameOptionsControl::NoHarvesterAutoAttack,
    GameOptionsControl::TerrainDeformation,
    GameOptionsControl::SkirmishCheats,
    GameOptionsControl::ExtraUpgradeCrates,
    GameOptionsControl::FixOriginalBugs,
    GameOptionsControl::Pathfinding,
    GameOptionsControl::OriginalAi,
    GameOptionsControl::BuildingProductionQueue,
    GameOptionsControl::AutoRepair,
    GameOptionsControl::PrevPage,
    GameOptionsControl::NextPage,
    GameOptionsControl::Superweapons,
    GameOptionsControl::Profiles,
    GameOptionsControl::Ok,
];

/// The sliders' caption statics, which show their help too.
const fn slider_label_id(slider: GameOptionsSlider) -> i32 {
    match slider {
        GameOptionsSlider::SuperweaponLimit => 5,
        GameOptionsSlider::TechLevel => 11,
        GameOptionsSlider::UpgradeCrateLimit => 13,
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
            SkirmishControlKey::Bases => Self::Bases,
            SkirmishControlKey::FogOfWar => Self::FogOfWar,
            SkirmishControlKey::MultiEngineer => Self::MultiEngineer,
            SkirmishControlKey::HarvesterTruce => Self::HarvesterTruce,
            SkirmishControlKey::NoHarvesterAutoAttack => Self::NoHarvesterAutoAttack,
            SkirmishControlKey::TerrainDeformation => Self::TerrainDeformation,
            SkirmishControlKey::SkirmishCheats => Self::SkirmishCheats,
            SkirmishControlKey::ExtraUpgradeCrates => Self::ExtraUpgradeCrates,
            SkirmishControlKey::FixOriginalBugs => Self::FixOriginalBugs,
            SkirmishControlKey::Pathfinding => Self::Pathfinding,
            SkirmishControlKey::OriginalAi => Self::OriginalAi,
            SkirmishControlKey::BuildingProductionQueue => Self::BuildingProductionQueue,
            SkirmishControlKey::AutoRepair => Self::AutoRepair,
        }
    }

    /// Its widget's id in [`DIALOG`].
    pub const fn id(self) -> i32 {
        match self {
            Self::Slider(GameOptionsSlider::SuperweaponLimit) => 1,
            Self::TerrainDeformation => 2,
            Self::SkirmishCheats => 3,
            Self::Ok => 4,
            Self::Slider(GameOptionsSlider::TechLevel) => 6,
            Self::Bases => 7,
            Self::FogOfWar => 8,
            Self::MultiEngineer => 9,
            Self::HarvesterTruce => 10,
            Self::NoHarvesterAutoAttack => 12,
            Self::Slider(GameOptionsSlider::UpgradeCrateLimit) => 14,
            Self::ExtraUpgradeCrates => 15,
            Self::FixOriginalBugs => 16,
            Self::Superweapons => 17,
            Self::Pathfinding => 18,
            Self::OriginalAi => 19,
            Self::BuildingProductionQueue => 20,
            Self::AutoRepair => 21,
            Self::Profiles => 22,
            Self::PrevPage => 23,
            Self::NextPage => 24,
        }
    }

    /// The control widget `id` is, or whose caption it is.
    fn of_id(id: i32) -> Option<Self> {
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
    pub const ALL_CHECKBOXES: [Self; 13] = [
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

    /// The text beside it; OK draws its own.
    pub fn label_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Slider(GameOptionsSlider::SuperweaponLimit) => SUPERWEAPON_LIMIT_LABEL,
            Self::Slider(GameOptionsSlider::TechLevel) => TECH_LEVEL_LABEL,
            Self::Slider(GameOptionsSlider::UpgradeCrateLimit) => UPGRADE_CRATE_LIMIT_LABEL,
            Self::Bases => BASES_LABEL,
            Self::FogOfWar => FOG_OF_WAR_LABEL,
            Self::MultiEngineer => MULTI_ENGINEER_LABEL,
            Self::HarvesterTruce => HARVESTER_TRUCE_LABEL,
            Self::NoHarvesterAutoAttack => NO_HARVESTER_AUTO_ATTACK_LABEL,
            Self::TerrainDeformation => TERRAIN_DEFORMATION_LABEL,
            Self::SkirmishCheats => SKIRMISH_CHEATS_LABEL,
            Self::ExtraUpgradeCrates => EXTRA_UPGRADE_CRATES_LABEL,
            Self::Superweapons => crate::ui::skirmish_shell::superweapons::TITLE_LABEL,
            Self::FixOriginalBugs => FIX_ORIGINAL_BUGS_LABEL,
            Self::Pathfinding => PATHFINDING_LABEL,
            Self::OriginalAi => ORIGINAL_AI_LABEL,
            Self::BuildingProductionQueue => BUILDING_PRODUCTION_QUEUE_LABEL,
            Self::AutoRepair => AUTO_REPAIR_LABEL,
            Self::Profiles => PROFILES_LABEL,
            Self::PrevPage => "VERA:Previous",
            Self::NextPage => "VERA:Next",
            Self::Ok => return None,
        })
    }

    /// Its status help: VERA's own lines; OK has none, as the shell's
    /// message boxes give theirs none.
    pub fn status_help_key(self) -> Option<&'static str> {
        Some(match self {
            Self::Slider(GameOptionsSlider::SuperweaponLimit) => SUPERWEAPON_LIMIT_HELP,
            Self::Slider(GameOptionsSlider::TechLevel) => TECH_LEVEL_HELP,
            Self::Slider(GameOptionsSlider::UpgradeCrateLimit) => UPGRADE_CRATE_LIMIT_HELP,
            Self::Bases => BASES_HELP,
            Self::FogOfWar => FOG_OF_WAR_HELP,
            Self::MultiEngineer => MULTI_ENGINEER_HELP,
            Self::HarvesterTruce => HARVESTER_TRUCE_HELP,
            Self::NoHarvesterAutoAttack => NO_HARVESTER_AUTO_ATTACK_HELP,
            Self::TerrainDeformation => TERRAIN_DEFORMATION_HELP,
            Self::SkirmishCheats => SKIRMISH_CHEATS_HELP,
            Self::ExtraUpgradeCrates => EXTRA_UPGRADE_CRATES_HELP,
            Self::Superweapons => crate::ui::skirmish_shell::superweapons::HELP,
            Self::FixOriginalBugs => FIX_ORIGINAL_BUGS_HELP,
            Self::Pathfinding => PATHFINDING_HELP,
            Self::OriginalAi => ORIGINAL_AI_HELP,
            Self::BuildingProductionQueue => BUILDING_PRODUCTION_QUEUE_HELP,
            Self::AutoRepair => AUTO_REPAIR_HELP,
            Self::Profiles => PROFILES_HELP,
            Self::PrevPage | Self::NextPage => PAGE_NAV_HELP,
            Self::Ok => return None,
        })
    }
}

/// The open box over the page in the shell controller.
pub const DIALOG: DialogResourceId = DialogResourceId(0x7103);

/// The open box: the rules it shows, which controls the active Play Profile
/// pinned, and the current page when pinned controls exceed one page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameOptionsBox {
    pub rules: MatchRules,
    /// The Superweapons button asked for its page: the app opens it, which
    /// needs the rules this box does not hold.
    pub open_superweapons: bool,
    /// The Profiles button asked for the Play Profiles page.
    pub open_profiles: bool,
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
        Self {
            rules,
            open_superweapons: false,
            open_profiles: false,
            visible,
            page: 0,
        }
    }

    /// Ordered Skirmish controls visible in this box.
    pub fn visible(&self) -> &[SkirmishControlKey] {
        &self.visible
    }

    /// Zero-based active page index.
    pub fn page(&self) -> usize {
        self.page.min(self.page_count().saturating_sub(1))
    }

    /// Total pages required to show all pinned checkboxes.
    pub fn page_count(&self) -> usize {
        let checkboxes = self.visible_checkboxes().count();
        checkboxes.div_ceil(CHECKBOXES_PER_PAGE).max(1)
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

    /// Whether the Superweapons per-weapon override button should appear in
    /// the footer (only shown when the active profile pins `SuperweaponLimit`).
    pub fn shows_superweapons_button(&self) -> bool {
        self.visible.contains(&SkirmishControlKey::SuperweaponLimit)
    }

    fn visible_sliders(&self) -> impl Iterator<Item = GameOptionsSlider> + '_ {
        self.visible.iter().filter_map(|&key| {
            match GameOptionsControl::from_skirmish_key(key) {
                GameOptionsControl::Slider(slider) => Some(slider),
                _ => None,
            }
        })
    }

    fn visible_checkboxes(&self) -> impl Iterator<Item = GameOptionsControl> + '_ {
        self.visible.iter().filter_map(|&key| {
            let control = GameOptionsControl::from_skirmish_key(key);
            matches!(control, GameOptionsControl::Slider(_)).then_some(()).is_none().then_some(control)
        })
    }

    /// Sliders displayed on the active page (all visible sliders sit on page 0).
    pub fn page_sliders(&self) -> Vec<GameOptionsSlider> {
        if self.page() == 0 {
            self.visible_sliders().collect()
        } else {
            Vec::new()
        }
    }

    /// Checkboxes displayed on the active page (up to [`CHECKBOXES_PER_PAGE`]).
    pub fn page_checkboxes(&self) -> Vec<GameOptionsControl> {
        let start = self.page() * CHECKBOXES_PER_PAGE;
        self.visible_checkboxes()
            .skip(start)
            .take(CHECKBOXES_PER_PAGE)
            .collect()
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
        }
    }

    /// Stores the slider's new position; whether the rule changed.
    fn set_slider_value(&mut self, slider: GameOptionsSlider, value: i32) -> bool {
        match slider {
            GameOptionsSlider::SuperweaponLimit => {
                let limit = admitted_superweapon_limit(value);
                std::mem::replace(&mut self.rules.superweapon_limit, limit) != limit
            }
            GameOptionsSlider::TechLevel => {
                let level = TECH_LEVEL_RANGE.stepped(value);
                std::mem::replace(&mut self.rules.session.tech_level, level) != level
            }
            GameOptionsSlider::UpgradeCrateLimit => {
                let limit = upgrade_crate_limit_at(value);
                std::mem::replace(&mut self.rules.session.upgrade_crate_limit, limit) != limit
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
                // VERA's box closes on Enter or Escape as on OK, as the
                // room's does.
                GameOptionsControl::Ok => NodeSpec::new(NodeKind::Button)
                    .with(Prop::Default, Value::Bool(true))
                    .with(Prop::Cancel, Value::Bool(true)),
                GameOptionsControl::Superweapons
                | GameOptionsControl::Profiles
                | GameOptionsControl::PrevPage
                | GameOptionsControl::NextPage => NodeSpec::new(NodeKind::Button).with(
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
        NodeSpec::new(NodeKind::Dialog)
            .children(labels)
            .children(controls)
            .child(page_indicator)
    });
    let placement = layout.placement_for(open);
    let paginated = open.page_count() > 1;
    let current_page = open.page();
    let total_pages = open.page_count();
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
        if let Some(slider) = GameOptionsSlider::ALL
            .into_iter()
            .find(|slider| slider_label_id(*slider) == id)
        {
            return placement.slider_label_rect(slider);
        }
        match CONTROLS.into_iter().find(|control| control.id() == id)? {
            GameOptionsControl::Slider(slider) => placement.slider_rect(slider),
            GameOptionsControl::Ok => Some(layout.ok),
            GameOptionsControl::Superweapons => {
                open.shows_superweapons_button().then_some(layout.superweapons)
            }
            GameOptionsControl::Profiles => Some(if open.shows_superweapons_button() {
                layout.profiles
            } else {
                layout.profiles_solo
            }),
            GameOptionsControl::PrevPage => show_prev.then_some(layout.prev_page),
            GameOptionsControl::NextPage => show_next.then_some(layout.next_page),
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
/// and release over the page: the cues to play, and true when OK came up
/// over its own press and the box closes.
pub fn pointer(
    controller: &mut DialogController,
    state: &mut super::SkirmishShellState,
    layout: &GameOptionsLayout,
    at: super::page::Pointer,
    x: i32,
    y: i32,
) -> (Vec<PageCue>, bool) {
    let (mut cues, mut close) = (Vec::new(), false);
    let Some(open) = state.game_options_mut() else {
        return (cues, close);
    };
    if sync(controller, open, layout).is_none() {
        return (cues, close);
    }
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
                if let Some(GameOptionsControl::Slider(slider)) =
                    GameOptionsControl::of_id(id.into())
                    && open.set_slider_value(slider, value)
                {
                    cues.push(PageCue::ListClick);
                }
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::Ok.id() => {
                close = true
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::Superweapons.id() => {
                open.open_superweapons = true
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::Profiles.id() => {
                open.open_profiles = true
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::PrevPage.id() => {
                open.prev_page();
            }
            PageEvent::Activated(id) if i32::from(id) == GameOptionsControl::NextPage.id() => {
                open.next_page();
            }
            _ => {}
        }
    }
    (cues, close)
}

/// A key over the open box, which takes every key: true when it activated
/// OK (Enter or Escape) and the box closes.
pub fn key(
    controller: &mut DialogController,
    state: &mut super::SkirmishShellState,
    layout: &GameOptionsLayout,
    key: vera20k_gui::Key,
) -> bool {
    let Some(open) = state.game_options() else {
        return false;
    };
    if sync(controller, open, layout).is_none() {
        return false;
    }
    controller.on_input(vera20k_gui::InputEvent::Key(key));
    let raw = controller.drain_events();
    page::page_events(controller.gui(), raw)
        .contains(&PageEvent::Activated(GameOptionsControl::Ok.id() as u16))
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
    /// [`GameOptionsControl::CHECKBOXES`]' canonical default rects, in that order.
    pub checkboxes: [RectPx; GameOptionsControl::CHECKBOXES.len()],
    /// Wide single-column checkbox rects used when a page shows 5 or fewer checkboxes.
    single_column_checkboxes: [RectPx; 5],
    /// Two-column checkbox grid (`left(0..5)`, `right(0..5)`) for custom/paginated pages.
    two_column_checkboxes: [RectPx; CHECKBOXES_PER_PAGE],
    pub prev_page: RectPx,
    pub page_text: RectPx,
    pub next_page: RectPx,
    pub ok: RectPx,
    /// The button that opens the Superweapons page (when SuperweaponLimit is pinned).
    pub superweapons: RectPx,
    /// The button that opens Play Profiles (centered when Superweapons is shown).
    pub profiles: RectPx,
    /// Flush-left Play Profiles button when Superweapons is hidden.
    pub profiles_solo: RectPx,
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
    /// on the left with Pathfinding below, and the rest on the right (No Harvester
    /// Auto-Attack first, in the wider column its label needs, and Fix
    /// Original Gameplay Bugs last), the Upgrade Crate Limit slider below
    /// both columns, and OK in the room's place.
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
        Self {
            dialog: popup(0, 0, menu.w, menu.h),
            superweapon_limit_label: popup(24, 32, 185, 17),
            superweapon_limit: popup(215, 30, 129, 21),
            tech_level_label: popup(24, 62, 185, 17),
            tech_level: popup(215, 60, 129, 21),
            upgrade_crate_limit_label: popup(24, 212, 185, 17),
            upgrade_crate_limit: popup(215, 210, 129, 21),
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
            prev_page: popup(24, 252, 92, 22),
            page_text: popup(124, 255, 176, 17),
            next_page: popup(308, 252, 92, 22),
            ok: popup(276, 292, 124, 24),
            superweapons: popup(24, 292, 134, 24),
            profiles: popup(166, 292, 102, 24),
            profiles_solo: popup(24, 292, 124, 24),
            scale,
        }
    }

    /// Compute visible slider and checkbox rects for `open`'s active page.
    pub fn placement_for(&self, open: &GameOptionsBox) -> PagePlacement {
        let mut out = PagePlacement::default();
        let slider_slots = [
            (self.superweapon_limit, self.superweapon_limit_label),
            (self.tech_level, self.tech_level_label),
            (self.upgrade_crate_limit, self.upgrade_crate_limit_label),
        ];
        let sliders = open.page_sliders();
        for (index, slider) in sliders.into_iter().enumerate() {
            if let Some(&(track, label)) = slider_slots.get(index) {
                out.sliders.push((slider, track, label));
            }
        }
        let checkboxes = open.page_checkboxes();
        if open.page() == 0 && checkboxes.as_slice() == GameOptionsControl::CHECKBOXES {
            out.checkboxes.extend(self.checkboxes());
        } else if checkboxes.len() <= self.single_column_checkboxes.len() {
            for (control, &rect) in checkboxes
                .into_iter()
                .zip(self.single_column_checkboxes.iter())
            {
                out.checkboxes.push((control, rect));
            }
        } else {
            for (control, &rect) in checkboxes
                .into_iter()
                .zip(self.two_column_checkboxes.iter())
            {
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
        }
    }

    /// The text left of the slider.
    pub fn slider_label(&self, slider: GameOptionsSlider) -> RectPx {
        match slider {
            GameOptionsSlider::SuperweaponLimit => self.superweapon_limit_label,
            GameOptionsSlider::TechLevel => self.tech_level_label,
            GameOptionsSlider::UpgradeCrateLimit => self.upgrade_crate_limit_label,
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
        fn new(rules: MatchRules) -> Self {
            let mut state = SkirmishShellState::default();
            state.set_game_options(Some(GameOptionsBox::new(rules)));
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
    fn pathfinder_checkbox_starts_checked_and_toggles_from_its_lamp_or_label() {
        let mut open = Open::new(MatchRules::default());
        let control = GameOptionsControl::Pathfinding;
        let (_, rect) = layout()
            .checkboxes()
            .find(|&(key, _)| key == control)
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
        let mut open = Open::new(MatchRules {
            short_game: true,
            ..Default::default()
        });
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
        let mut open = Open::new(MatchRules::default());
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

    /// OK closes the box only when the press and the release are both on it.
    #[test]
    fn ok_closes_only_on_a_release_over_its_own_press() {
        let ok = layout().ok;
        let mut open = Open::new(MatchRules::default());
        assert_eq!(open.mouse_down(ok.x + 2, ok.y + 2), [PageCue::Button]);
        assert!(!open.mouse_up(ok.x - 2, ok.y + 2));
        open.mouse_down(ok.x - 2, ok.y + 2);
        assert!(!open.mouse_up(ok.x + 2, ok.y + 2));
        open.mouse_down(ok.x + 2, ok.y + 2);
        assert!(open.mouse_up(ok.x + 2, ok.y + 2));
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
        // Classic preset has 1 slider (TechLevel) and 5 checkboxes.
        assert!(placement.slider_rect(GameOptionsSlider::TechLevel).is_some());
        assert!(
            placement
                .slider_rect(GameOptionsSlider::SuperweaponLimit)
                .is_none()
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
        // and the Superweapons per-weapon button completely.
        let root = open.0.root_in(DIALOG).unwrap();
        let gui = open.0.gui();
        for hidden_id in [
            GameOptionsControl::PrevPage.id(),
            GameOptionsControl::NextPage.id(),
            GameOptionsControl::Superweapons.id(),
            PAGE_INDICATOR_ID,
        ] {
            let node = gui.find_id(root, hidden_id).unwrap();
            assert_eq!(gui.get(node, Prop::Visible).unwrap(), Some(&Value::Bool(false)));
        }
    }

    #[test]
    fn sandbox_visibility_paginates_and_toggles_second_page_controls() {
        let mut state = SkirmishShellState::default();
        state.set_game_options(Some(GameOptionsBox::with_visible(
            MatchRules::default(),
            SkirmishControlKey::ALL.to_vec(),
        )));
        let mut open = Open(DialogController::default(), state);
        let layout = layout();
        assert_eq!(open.1.game_options().unwrap().page_count(), 2);
        assert_eq!(open.1.game_options().unwrap().page(), 0);

        // On page 1 of 2, Previous is hidden and Next is visible (no greyed-out button clutter).
        let root = sync(&mut open.0, open.1.game_options().unwrap(), &layout).unwrap();
        let prev_node = open.0.gui().find_id(root, GameOptionsControl::PrevPage.id()).unwrap();
        let next_node = open.0.gui().find_id(root, GameOptionsControl::NextPage.id()).unwrap();
        assert_eq!(open.0.gui().get(prev_node, Prop::Visible).unwrap(), Some(&Value::Bool(false)));
        assert_eq!(open.0.gui().get(next_node, Prop::Visible).unwrap(), Some(&Value::Bool(true)));

        // Click Next to reach page 2 (OriginalAi, BuildingProductionQueue, AutoRepair).
        open.mouse_down(layout.next_page.x + 5, layout.next_page.y + 5);
        open.mouse_up(layout.next_page.x + 5, layout.next_page.y + 5);
        assert_eq!(open.1.game_options().unwrap().page(), 1);

        // On page 2 of 2, Previous is visible and Next is hidden.
        let root = sync(&mut open.0, open.1.game_options().unwrap(), &layout).unwrap();
        let prev_node = open.0.gui().find_id(root, GameOptionsControl::PrevPage.id()).unwrap();
        let next_node = open.0.gui().find_id(root, GameOptionsControl::NextPage.id()).unwrap();
        assert_eq!(open.0.gui().get(prev_node, Prop::Visible).unwrap(), Some(&Value::Bool(true)));
        assert_eq!(open.0.gui().get(next_node, Prop::Visible).unwrap(), Some(&Value::Bool(false)));

        let placement = layout.placement_for(open.1.game_options().unwrap());
        for control in [
            GameOptionsControl::OriginalAi,
            GameOptionsControl::BuildingProductionQueue,
            GameOptionsControl::AutoRepair,
        ] {
            let rect = placement.checkbox_rect(control).unwrap();
            let check = checkbox_icon_rect(rect, layout.scale);
            open.mouse_down(check.x + 2, check.y + 2);
            open.mouse_up(check.x + 2, check.y + 2);
        }
        assert!(open.rules().original_ai);
        assert!(open.rules().building_production_queue);
        assert!(open.rules().auto_repair);

        // Click Previous to return to page 1.
        open.mouse_down(layout.prev_page.x + 5, layout.prev_page.y + 5);
        open.mouse_up(layout.prev_page.x + 5, layout.prev_page.y + 5);
        assert_eq!(open.1.game_options().unwrap().page(), 0);
    }

    #[test]
    fn profiles_button_requests_profiles_page() {
        let layout = layout();
        let mut open = Open::new(MatchRules::default());
        assert!(!open.1.game_options().unwrap().shows_superweapons_button());
        open.mouse_down(layout.profiles_solo.x + 4, layout.profiles_solo.y + 4);
        let closed = open.mouse_up(layout.profiles_solo.x + 4, layout.profiles_solo.y + 4);
        assert!(!closed);
        assert!(open.1.game_options().unwrap().open_profiles);
    }
}
