//! Pure state, layout, hit-testing, and widget logic for the floating in-game
//! RA2: Yuri's Revenge Cheat Console (offline Skirmish & Campaign only, gated
//! on Allow cheat codes).
//!
//! This module lives at `Layer::Leaf`: it owns no `AppState` or `SimRuntime`
//! references and returns typed [`CheatPanelAction`] values for
//! `app::cheat_panel_runtime` to validate and apply against the simulation.

mod dock;
pub mod streamer;
pub mod view;

use winit::event::MouseButton;
use winit::keyboard::{Key, NamedKey};

use crate::assets::csf_file::CsfFile;
use crate::i18n::{tr, tr_fill};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cheats::{
    CheatFlags, MAX_DAMAGE_SCALE, MAX_MONEY_TARGET, TrainerAction, trainer_superweapon_launchable,
};
use crate::sim::house_state::HouseDifficulty;
use crate::sim::skirmish_cheats::MAX_SPAWN_COUNT;
use crate::util::time::{Duration, Instant};

pub const SPAWN_VISIBLE_ROWS: usize = 7;
pub const SUPER_VISIBLE_ROWS: usize = 6;
/// The panel's fixed logical height fits this many computer rows; the rest are not drawn and the list does not scroll.
pub const AI_VISIBLE_ROWS: usize = 8;
/// The three difficulty buttons left to right. Layout, hit testing and drawing all index this array, so they cannot disagree about which button is which.
pub const AI_DIFFICULTY_ORDER: [HouseDifficulty; 3] = [
    HouseDifficulty::Easy,
    HouseDifficulty::Normal,
    HouseDifficulty::Hard,
];

pub fn ai_difficulty_label(difficulty: HouseDifficulty) -> String {
    tr(match difficulty {
        HouseDifficulty::Easy => "VERA:DifficultyEasy",
        HouseDifficulty::Normal => "VERA:DifficultyNormal",
        HouseDifficulty::Hard => "VERA:DifficultyHard",
    })
}

const PANEL_LOGICAL_W: f32 = 444.0;
const PANEL_LOGICAL_H: f32 = if crate::app::cheat_rpc::SUPPORTED { 486.0 } else { 426.0 };
const BANNER_EXTRA_H: f32 = 30.0;
const CHIP_LOGICAL_W: f32 = 114.0;
const CHIP_LOGICAL_H: f32 = 26.0;
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(420);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheatPanelTheme {
    #[default]
    Allied,
    Soviet,
    Yuri,
}

impl CheatPanelTheme {
    pub fn title(self) -> String {
        tr(match self {
            Self::Allied => "VERA:CheatAllied",
            Self::Soviet => "VERA:CheatSoviet",
            Self::Yuri => "VERA:CheatYuri",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PanelRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PanelRect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn right(self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub fn inset(self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.x + dx,
            self.y + dy,
            (self.w - 2.0 * dx).max(0.0),
            (self.h - 2.0 * dy).max(0.0),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheatTab {
    #[default]
    General,
    Combat,
    Superweapons,
    Spawn,
    Ai,
    Streamer,
}

impl CheatTab {
    pub const ALL: [Self; 5] = [
        Self::General,
        Self::Combat,
        Self::Superweapons,
        Self::Spawn,
        Self::Ai,
    ];

    pub fn label(self) -> String {
        tr(match self {
            Self::General => "VERA:General",
            Self::Combat => "VERA:CheatCombat",
            Self::Superweapons => "VERA:Superweapons",
            Self::Spawn => "VERA:CheatSpawner",
            Self::Ai => "VERA:CheatAi",
            Self::Streamer => "VERA:StreamTab",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SpawnFilter {
    #[default]
    All,
    Infantry,
    Vehicle,
    Ship,
    Aircraft,
    Building,
}

impl SpawnFilter {
    pub const ALL: [Self; 6] = [
        Self::All,
        Self::Infantry,
        Self::Vehicle,
        Self::Ship,
        Self::Aircraft,
        Self::Building,
    ];

    pub fn label(self) -> String {
        tr(match self {
            Self::All => "VERA:CheatAll",
            Self::Infantry => "VERA:CheatInfantry",
            Self::Vehicle => "VERA:CheatVehicles",
            Self::Ship => "VERA:CheatNaval",
            Self::Aircraft => "VERA:CheatAircraft",
            Self::Building => "VERA:CheatBuildings",
        })
    }

    pub fn short_tag(self) -> String {
        tr(match self {
            Self::All => "VERA:CheatAllTag",
            Self::Infantry => "VERA:CheatInfantryTag",
            Self::Vehicle => "VERA:CheatVehiclesTag",
            Self::Ship => "VERA:CheatNavalTag",
            Self::Aircraft => "VERA:CheatAircraftTag",
            Self::Building => "VERA:CheatBuildingsTag",
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextFieldId {
    MoneyAmount,
    DamageScale,
    SuperSearch,
    SpawnSearch,
    SpawnCount,
    Stream(streamer::Field),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheatToggle {
    InfiniteMoney,
    InfinitePower,
    InstantBuild,
    BuildAnywhere,
    TechAll,
    TechBoost,
    RevealMap,
    Invincible,
    InstantSuperweapons,
}

impl CheatToggle {
    pub const ALL: [Self; 8] = [
        Self::InfiniteMoney,
        Self::InfinitePower,
        Self::InstantBuild,
        Self::BuildAnywhere,
        Self::TechAll,
        Self::TechBoost,
        Self::RevealMap,
        Self::Invincible,
    ];

    pub fn label(self) -> String {
        tr(match self {
            Self::InfiniteMoney => "VERA:CheatInfiniteMoney",
            Self::InfinitePower => "VERA:CheatInfinitePower",
            Self::InstantBuild => "VERA:CheatInstantBuild",
            Self::BuildAnywhere => "VERA:CheatBuildAnywhere",
            Self::TechAll => "VERA:CheatTechAll",
            Self::TechBoost => "VERA:CheatTechBoost",
            Self::RevealMap => "VERA:CheatReveal",
            Self::Invincible => "VERA:CheatGodmode",
            Self::InstantSuperweapons => "VERA:CheatRecharge",
        })
    }

    pub const fn is_set(self, flags: &CheatFlags) -> bool {
        match self {
            Self::InfiniteMoney => flags.infinite_money,
            Self::InfinitePower => flags.infinite_power,
            Self::InstantBuild => flags.instant_build,
            Self::BuildAnywhere => flags.build_anywhere,
            Self::TechAll => flags.tech_all,
            Self::TechBoost => flags.tech_boost,
            Self::RevealMap => flags.reveal_map,
            Self::Invincible => flags.invincible,
            Self::InstantSuperweapons => flags.instant_superweapons,
        }
    }

    pub fn flip(self, flags: &mut CheatFlags, money_target: i32) {
        match self {
            Self::InfiniteMoney => {
                flags.infinite_money = !flags.infinite_money;
                if flags.infinite_money {
                    flags.money_target = money_target.clamp(1_000, MAX_MONEY_TARGET);
                }
            }
            Self::InfinitePower => flags.infinite_power = !flags.infinite_power,
            Self::InstantBuild => flags.instant_build = !flags.instant_build,
            Self::BuildAnywhere => flags.build_anywhere = !flags.build_anywhere,
            Self::TechAll => flags.tech_all = !flags.tech_all,
            Self::TechBoost => flags.tech_boost = !flags.tech_boost,
            Self::RevealMap => flags.reveal_map = !flags.reveal_map,
            Self::Invincible => flags.invincible = !flags.invincible,
            Self::InstantSuperweapons => {
                flags.instant_superweapons = !flags.instant_superweapons;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PanelButton {
    Stream(streamer::Button),
    MoneyAdd,
    MoneySet,
    MoneyQuick50k,
    MoneyQuick500k,
    DamageMinus,
    DamagePlus,
    DamagePreset(u16),
    HealAll,
    VeteranAll,
    PromoteSelected,
    SuperweaponsReady,
    RevealOnce,
    SuperGrantAll,
    SuperClearGranted,
    SuperSearchClear,
    SuperRow(usize),
    SuperScrollUp,
    SuperScrollDown,
    SuperScrollTrack,
    SuperFireSelected,
    SuperGrantSelected,
    SuperRevokeSelected,
    SpawnSearchClear,
    SpawnFilter(SpawnFilter),
    SpawnRow(usize),
    SpawnScrollUp,
    SpawnScrollDown,
    SpawnScrollTrack,
    SpawnOwnerPrev,
    SpawnOwnerNext,
    SpawnOwnerResetMe,
    SpawnCountPreset(u16),
    SpawnClickMap,
    SpawnAtBase,
    ToggleRpc,
    CopyRpcToken,
    CancelSpawn,
    AiDifficulty(usize, HouseDifficulty),
    ResetAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HitTarget {
    CollapsedChip,
    Tools,
    ViewerGifts,
    QuickPause(bool),
    TitleBar,
    CloseButton,
    Tab(CheatTab),
    TextField(TextFieldId),
    Toggle(CheatToggle),
    Button(PanelButton),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnCatalogEntry {
    pub id: String,
    pub display_name: String,
    pub category: SpawnFilter,
    search_haystack: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpawnHouseEntry {
    /// Canonical house name in `Simulation::houses()`.
    pub house_key: String,
    /// Player-facing label shown in the "Give to:" selector.
    pub display_name: String,
    /// House colour swatch `[r, g, b]` from the match's `[Colors]` palette.
    pub color_rgb: [u8; 3],
    pub is_local: bool,
}

/// One computer house on the AI tab.
///
/// `house_key` is the canonical key the trainer resolves; `display_name` is for the panel only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AiComputerEntry {
    pub house_key: String,
    pub display_name: String,
    pub color_rgb: [u8; 3],
    pub difficulty: HouseDifficulty,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperweaponCatalogEntry {
    pub id: String,
    pub display_name: String,
    search_haystack: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuperweaponStatusEntry {
    pub id: String,
    pub active: bool,
    pub ready: bool,
    pub suspended: bool,
    pub progress_pct: u8,
    pub trainer_granted: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct CheatPanelSnapshot {
    pub theme: CheatPanelTheme,
    pub flags: CheatFlags,
    pub credits: i32,
    pub selected_units: usize,
    pub active_spawn_prompt: Option<String>,
    /// Only the address can enter the display state.
    pub rpc_endpoint: Option<std::net::SocketAddr>,
    pub houses: Vec<SpawnHouseEntry>,
    pub superweapons: Vec<SuperweaponStatusEntry>,
    /// Living, non-observer computer houses the AI tab can retune.
    pub ai_computers: Vec<AiComputerEntry>,
    /// Tactical battlefield area in window pixels (used to anchor the collapsed
    /// `[CHEATS]` chip next to the sidebar and default panel placement).
    pub viewport: PanelRect,
    /// Scaled battle-frame bounds in window pixels (used to scale and clamp the
    /// panel clear of zoomed letterbox bars).
    pub frame_bounds: PanelRect,
    /// Full window bounds in window pixels.
    pub window_size: [f32; 2],
    /// Window pixels per logical panel pixel.
    pub scale: f32,
}

impl Default for CheatPanelSnapshot {
    fn default() -> Self {
        Self {
            theme: CheatPanelTheme::Allied,
            flags: CheatFlags::default(),
            credits: 0,
            selected_units: 0,
            active_spawn_prompt: None,
            rpc_endpoint: None,
            houses: Vec::new(),
            superweapons: Vec::new(),
            ai_computers: Vec::new(),
            viewport: PanelRect::new(0.0, 0.0, 800.0, 600.0),
            frame_bounds: PanelRect::new(0.0, 0.0, 800.0, 600.0),
            window_size: [800.0, 600.0],
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheatPanelAction {
    StreamSpawn(streamer::Spawn),
    ToggleFlag {
        toggle: CheatToggle,
        money_target: i32,
    },
    SetDamageScale(u16),
    SetMoneyTarget(i32),
    Action(TrainerAction),
    AddCredits(i32),
    SetCredits(i32),
    FireSuperweapon {
        sw_id: String,
    },
    GrantSuperweapon {
        sw_id: String,
    },
    RevokeSuperweapon {
        sw_id: String,
    },
    GrantAllSuperweapons,
    ClearGrantedSuperweapons,
    ArmMapSpawn {
        type_id: String,
        count: u16,
        target_house: Option<String>,
        target_label: Option<String>,
    },
    SpawnAtBase {
        type_id: String,
        count: u16,
        target_house: Option<String>,
        target_label: Option<String>,
    },
    CancelMapSpawn,
    ToggleRpc,
    CopyRpcToken,
    SetAiDifficulty {
        house_key: String,
        display_name: String,
        difficulty: HouseDifficulty,
    },
    ResetAll,
}

/// Complete geometry of every interactive control for one frame. Both rendering
/// (`view.rs`) and pointer hit-testing read this exact layout so visual bounds
/// and click rects never diverge.
pub struct PanelLayout {
    pub scale: f32,
    pub collapsed_chip: PanelRect,
    pub collapsed_banner: PanelRect,
    pub panel: PanelRect,
    pub title_bar: PanelRect,
    pub credits_meter: PanelRect,
    pub close_btn: PanelRect,
    pub tabs: [(CheatTab, PanelRect); 5],
    dock: Option<dock::Dock>,
    // General tab
    pub money_group: PanelRect,
    pub money_group_header: PanelRect,
    pub money_field: PanelRect,
    pub money_add_btn: PanelRect,
    pub money_set_btn: PanelRect,
    pub money_50k_btn: PanelRect,
    pub money_500k_btn: PanelRect,
    pub toggles_group: PanelRect,
    pub toggles_group_header: PanelRect,
    pub general_toggles: [(CheatToggle, PanelRect); 8],
    pub rpc_group: PanelRect,
    pub rpc_group_header: PanelRect,
    pub rpc_toggle_btn: PanelRect,
    pub rpc_copy_btn: PanelRect,
    pub rpc_endpoint_text: PanelRect,
    // Combat tab
    pub damage_group: PanelRect,
    pub damage_group_header: PanelRect,
    pub damage_minus_btn: PanelRect,
    pub damage_field: PanelRect,
    pub damage_plus_btn: PanelRect,
    pub combat_godmode_toggle: PanelRect,
    pub damage_presets: [(u16, PanelRect); 6],
    pub actions_group: PanelRect,
    pub actions_group_header: PanelRect,
    pub heal_all_btn: PanelRect,
    pub superweapons_btn: PanelRect,
    pub veteran_all_btn: PanelRect,
    pub promote_selected_btn: PanelRect,
    pub reveal_once_btn: PanelRect,
    pub combat_godmode_card: PanelRect,
    // Superweapons tab
    pub super_controls_group: PanelRect,
    pub super_controls_header: PanelRect,
    pub super_instant_toggle: PanelRect,
    pub super_charge_all_btn: PanelRect,
    pub super_grant_all_btn: PanelRect,
    pub super_clear_btn: PanelRect,
    pub super_search_field: PanelRect,
    pub super_search_clear_btn: PanelRect,
    pub super_list_box: PanelRect,
    pub super_rows: [PanelRect; SUPER_VISIBLE_ROWS],
    pub super_scroll_up_btn: PanelRect,
    pub super_scroll_track: PanelRect,
    pub super_scroll_down_btn: PanelRect,
    pub super_fire_btn: PanelRect,
    pub super_grant_btn: PanelRect,
    pub super_revoke_btn: PanelRect,
    // Spawn tab
    pub spawn_search_field: PanelRect,
    pub spawn_search_clear_btn: PanelRect,
    pub spawn_filters: [(SpawnFilter, PanelRect); 6],
    pub spawn_list_box: PanelRect,
    pub spawn_rows: [PanelRect; SPAWN_VISIBLE_ROWS],
    pub spawn_scroll_up_btn: PanelRect,
    pub spawn_scroll_track: PanelRect,
    pub spawn_scroll_down_btn: PanelRect,
    pub spawn_owner_label: PanelRect,
    pub spawn_owner_prev_btn: PanelRect,
    pub spawn_owner_pill: PanelRect,
    pub spawn_owner_next_btn: PanelRect,
    pub spawn_owner_me_btn: PanelRect,
    pub spawn_count_label: PanelRect,
    pub spawn_count_field: PanelRect,
    pub spawn_count_presets: [(u16, PanelRect); 6],
    pub spawn_click_map_btn: PanelRect,
    pub spawn_at_base_btn: PanelRect,
    // AI tab
    pub ai_group: PanelRect,
    pub ai_group_header: PanelRect,
    /// Name bar of each visible computer row, top to bottom.
    pub ai_rows: [PanelRect; AI_VISIBLE_ROWS],
    /// Difficulty buttons: `[row][index into AI_DIFFICULTY_ORDER]`.
    pub ai_difficulty_btns: [[PanelRect; 3]; AI_VISIBLE_ROWS],
    // Shared overlays/footer
    pub spawn_banner: PanelRect,
    pub cancel_spawn_btn: PanelRect,
    pub footer: PanelRect,
    pub reset_btn: PanelRect,
}

pub struct CheatPanelState {
    data: CheatPanelData,
    view: view::CheatPanelView,
}

pub(super) struct CheatPanelData {
    streamer: streamer::Streamer,
    cheats: bool,
    last_cheat_tab: CheatTab,
    dock: Option<dock::Dock>,
    pub(super) admitted: bool,
    pub(super) open: bool,
    pub(super) tab: CheatTab,
    pos_override: Option<[f32; 2]>,
    chip_pos_override: Option<[f32; 2]>,
    pub(super) dragging: Option<([f32; 2], [f32; 2])>,
    chip_drag_pending: Option<([f32; 2], [f32; 2])>,
    chip_dragging: Option<[f32; 2]>,
    dragging_scrollbar: bool,
    dragging_super_scrollbar: bool,
    pub(super) focused_field: Option<TextFieldId>,
    pub(super) hovered: Option<HitTarget>,
    pub(super) pressed: Option<HitTarget>,
    consumed_buttons: u8,
    pub(super) money_input: String,
    pub(super) damage_input: String,
    pub(super) super_search: String,
    pub(super) super_scroll: usize,
    pub(super) selected_super_id: Option<String>,
    last_super_row_click: Option<(usize, Instant)>,
    pub(super) super_catalog: Vec<SuperweaponCatalogEntry>,
    pub(super) filtered_super_indices: Vec<usize>,
    pub(super) spawn_search: String,
    pub(super) spawn_count_input: String,
    pub(super) spawn_filter: SpawnFilter,
    pub(super) spawn_scroll: usize,
    pub(super) selected_spawn_id: Option<String>,
    pub(super) selected_spawn_owner: Option<String>,
    last_row_click: Option<(usize, Instant)>,
    last_title_click: Option<Instant>,
    pub(super) catalog: Vec<SpawnCatalogEntry>,
    catalog_rules_hash: Option<u64>,
    pub(super) filtered_indices: Vec<usize>,
    pub(super) snapshot: CheatPanelSnapshot,
    pub(super) status_message: String,
    pub(super) revision: u64,
    pending_actions: Vec<CheatPanelAction>,
}

impl Default for CheatPanelState {
    fn default() -> Self {
        Self::new()
    }
}

fn button_bit(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1 << 0,
        MouseButton::Right => 1 << 1,
        MouseButton::Middle => 1 << 2,
        MouseButton::Back => 1 << 3,
        MouseButton::Forward => 1 << 4,
        MouseButton::Other(_) => 1 << 5,
    }
}

impl CheatPanelState {
    pub fn new() -> Self {
        Self {
            data: CheatPanelData::new(),
            view: view::CheatPanelView::new(),
        }
    }

    pub fn admitted(&self) -> bool {
        self.data.admitted
    }

    pub fn is_open(&self) -> bool {
        self.data.is_open()
    }

    pub fn active_tab(&self) -> CheatTab {
        self.data.tab
    }

    pub fn is_typing(&self) -> bool {
        self.data.is_typing()
    }

    pub fn is_dragging(&self) -> bool {
        self.data.is_dragging()
    }

    pub fn revision(&self) -> u64 {
        self.data.revision()
    }

    pub fn queue_action(&mut self, action: CheatPanelAction) {
        self.data.pending_actions.push(action);
        self.data.touch();
    }

    pub fn has_pending_actions(&self) -> bool {
        !self.data.pending_actions.is_empty()
    }

    pub fn take_pending_actions(&mut self) -> Vec<CheatPanelAction> {
        std::mem::take(&mut self.data.pending_actions)
    }

    pub fn reset_for_new_match(&mut self) {
        self.data.reset_for_new_match();
        self.view.clear_cache();
    }

    pub fn set_admitted(&mut self, admitted: bool) {
        if self.data.set_admitted(admitted) {
            self.view.clear_cache();
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_open(&mut self, open: bool) {
        self.data.set_open(open);
    }

    pub fn toggle_open(&mut self) -> bool {
        self.data.toggle_open()
    }

    pub fn cancel_gesture(&mut self) {
        self.data.cancel_gesture();
    }

    pub fn set_status(&mut self, message: impl Into<String>) {
        self.data.set_status(message);
    }

    pub fn snapshot(&self) -> &CheatPanelSnapshot {
        &self.data.snapshot
    }

    pub fn status_message(&self) -> &str {
        &self.data.status_message
    }

    pub fn sync_snapshot(&mut self, snapshot: CheatPanelSnapshot) {
        self.data.sync_snapshot(snapshot);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn sync_collapsed_snapshot(
        &mut self,
        theme: CheatPanelTheme,
        flags: CheatFlags,
        active_spawn_prompt: Option<String>,
        viewport: PanelRect,
        frame_bounds: PanelRect,
        window_size: [f32; 2],
        scale: f32,
    ) {
        self.data.sync_collapsed_snapshot(
            theme,
            flags,
            active_spawn_prompt,
            viewport,
            frame_bounds,
            window_size,
            scale,
        );
    }

    pub fn needs_catalog(&self, rules_hash: u64) -> bool {
        self.data.needs_catalog(rules_hash)
    }

    pub fn install_catalog(
        &mut self,
        catalog: Vec<SpawnCatalogEntry>,
        super_catalog: Vec<SuperweaponCatalogEntry>,
        rules_hash: u64,
    ) {
        self.data.install_catalog(catalog, super_catalog, rules_hash);
    }

    #[cfg(test)]
    pub fn ensure_catalog(&mut self, rules: &RuleSet, csf: Option<&CsfFile>) {
        self.data.ensure_catalog(rules, csf);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn layout(&self) -> PanelLayout {
        self.data.layout()
    }

    pub fn contains_point(&self, px: f32, py: f32) -> bool {
        self.data.contains_point(px, py)
    }

    pub fn focused_field_rect(&self) -> Option<PanelRect> {
        self.data.focused_field_rect()
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn focused_field_ime_state(&self) -> Option<(&str, usize, bool)> {
        self.data.focused_field_ime_state()
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub fn backspace_focused(&mut self) {
        self.data.backspace_focused();
    }

    pub fn pointer_moved(&mut self, px: f32, py: f32) -> bool {
        self.data.pointer_moved(px, py)
    }

    pub fn pointer_button(
        &mut self,
        px: f32,
        py: f32,
        button: MouseButton,
        pressed: bool,
    ) -> (bool, Option<CheatPanelAction>) {
        self.data.pointer_button(px, py, button, pressed)
    }

    pub fn mouse_wheel(&mut self, px: f32, py: f32, lines: f32) -> bool {
        self.data.mouse_wheel(px, py, lines)
    }

    pub fn key_escape(&mut self) -> bool {
        self.data.key_escape()
    }

    pub fn key_press(
        &mut self,
        logical: &Key,
        text: Option<&str>,
        ctrl_or_meta: bool,
    ) -> (bool, Option<CheatPanelAction>) {
        self.data.key_press(logical, text, ctrl_or_meta)
    }

    pub fn insert_text(&mut self, text: &str) -> bool {
        self.data.insert_text(text)
    }
}

impl CheatPanelData {
    fn new() -> Self {
        Self {
            streamer: streamer::Streamer::default(),
            cheats: true,
            last_cheat_tab: CheatTab::General,
            dock: None,
            admitted: false,
            open: false,
            tab: CheatTab::General,
            pos_override: None,
            chip_pos_override: None,
            dragging: None,
            chip_drag_pending: None,
            chip_dragging: None,
            dragging_scrollbar: false,
            dragging_super_scrollbar: false,
            focused_field: None,
            hovered: None,
            pressed: None,
            consumed_buttons: 0,
            money_input: "50000".to_owned(),
            damage_input: "1".to_owned(),
            super_search: String::new(),
            super_scroll: 0,
            selected_super_id: None,
            last_super_row_click: None,
            super_catalog: Vec::new(),
            filtered_super_indices: Vec::new(),
            spawn_search: String::new(),
            spawn_count_input: "10".to_owned(),
            spawn_filter: SpawnFilter::All,
            spawn_scroll: 0,
            selected_spawn_id: None,
            selected_spawn_owner: None,
            last_row_click: None,
            last_title_click: None,
            catalog: Vec::new(),
            catalog_rules_hash: None,
            filtered_indices: Vec::new(),
            snapshot: CheatPanelSnapshot::default(),
            status_message: String::new(),
            revision: 1,
            pending_actions: Vec::new(),
        }
    }

    fn is_open(&self) -> bool {
        self.admitted && self.open
    }

    fn is_typing(&self) -> bool {
        self.is_open() && self.focused_field.is_some()
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.admitted
            && (self.dragging.is_some()
                || self.chip_dragging.is_some()
                || self.dragging_scrollbar
                || self.dragging_super_scrollbar)
    }

    fn revision(&self) -> u64 {
        if self.admitted { self.revision } else { 0 }
    }

    fn touch(&mut self) {
        self.revision = self.revision.wrapping_add(1).max(1);
    }

    fn blur_focused_field(&mut self) -> bool {
        let Some(prev) = self.focused_field.take() else {
            return false;
        };
        if prev == TextFieldId::DamageScale {
            self.damage_input = self.snapshot.flags.damage_scale.max(1).to_string();
        }
        true
    }

    fn cancel_gesture(&mut self) {
        let changed = self.dragging.take().is_some()
            | self.chip_drag_pending.take().is_some()
            | self.chip_dragging.take().is_some()
            | std::mem::take(&mut self.dragging_scrollbar)
            | std::mem::take(&mut self.dragging_super_scrollbar)
            | self.pressed.take().is_some()
            | (self.consumed_buttons != 0)
            | self.blur_focused_field();
        self.consumed_buttons = 0;
        self.last_title_click = None;
        if changed {
            self.touch();
        }
    }

    fn reset_for_new_match(&mut self) {
        self.streamer = streamer::Streamer::default();
        self.cheats = true;
        self.last_cheat_tab = CheatTab::General;
        self.dock = None;
        self.admitted = false;
        self.open = false;
        self.tab = CheatTab::General;
        self.dragging = None;
        self.chip_drag_pending = None;
        self.chip_dragging = None;
        self.dragging_scrollbar = false;
        self.dragging_super_scrollbar = false;
        self.focused_field = None;
        self.hovered = None;
        self.pressed = None;
        self.consumed_buttons = 0;
        self.money_input = "50000".to_owned();
        self.damage_input = "1".to_owned();
        self.super_search.clear();
        self.super_scroll = 0;
        self.selected_super_id = None;
        self.last_super_row_click = None;
        self.super_catalog.clear();
        self.filtered_super_indices.clear();
        self.spawn_search.clear();
        self.spawn_count_input = "10".to_owned();
        self.spawn_filter = SpawnFilter::All;
        self.spawn_scroll = 0;
        self.selected_spawn_owner = None;
        self.last_row_click = None;
        self.last_title_click = None;
        self.catalog.clear();
        self.catalog_rules_hash = None;
        self.filtered_indices.clear();
        self.selected_spawn_id = None;
        self.pending_actions.clear();
        self.snapshot = CheatPanelSnapshot::default();
        self.status_message.clear();
        self.touch();
    }

    fn set_admitted(&mut self, admitted: bool) -> bool {
        if self.admitted == admitted {
            return false;
        }
        self.admitted = admitted;
        let cleared = !admitted;
        if cleared {
            self.streamer = streamer::Streamer::default();
            self.dock = None;
            if self.tab == CheatTab::Streamer {
                self.tab = CheatTab::General;
            }
            self.open = false;
            self.dragging = None;
            self.chip_drag_pending = None;
            self.chip_dragging = None;
            self.dragging_scrollbar = false;
            self.dragging_super_scrollbar = false;
            self.blur_focused_field();
            self.hovered = None;
            self.pressed = None;
            self.consumed_buttons = 0;
            self.pending_actions.clear();
        }
        self.touch();
        cleared
    }

    fn set_open(&mut self, open: bool) {
        if !self.admitted {
            return;
        }
        if self.open != open {
            self.open = open;
            if !open {
                self.blur_focused_field();
                self.dragging = None;
                self.chip_drag_pending = None;
                self.chip_dragging = None;
                self.dragging_scrollbar = false;
                self.dragging_super_scrollbar = false;
                self.pressed = None;
                self.hovered = None;
                self.consumed_buttons = 0;
            }
            self.touch();
        }
    }

    fn toggle_open(&mut self) -> bool {
        if !self.admitted || !self.cheats {
            return false;
        }
        if self.tab == CheatTab::Streamer {
            self.cancel_gesture();
            self.tab = self.last_cheat_tab;
            self.status_message.clear();
            self.set_open(true);
            self.touch();
            return true;
        }
        let next = !self.open;
        self.set_open(next);
        next
    }

    fn set_status(&mut self, message: impl Into<String>) {
        let message = message.into();
        if self.status_message != message {
            self.status_message = message;
            self.touch();
        }
    }

    fn sync_snapshot(&mut self, snapshot: CheatPanelSnapshot) {
        let damage_changed = self.snapshot.flags.damage_scale != snapshot.flags.damage_scale;
        if self.snapshot != snapshot {
            if self.snapshot.rpc_endpoint != snapshot.rpc_endpoint {
                // A Stop click belongs to the old listener. Never turn it into
                // Start, even if the listener exits between press and release.
                self.pending_actions.retain(|action| {
                    !matches!(action, CheatPanelAction::ToggleRpc | CheatPanelAction::CopyRpcToken)
                });
                if matches!(
                    self.pressed,
                    Some(HitTarget::Button(PanelButton::ToggleRpc | PanelButton::CopyRpcToken))
                ) {
                    // Keep the release captured so it cannot reach the map.
                    self.pressed = None;
                }
            }
            self.snapshot = snapshot;
            if damage_changed && self.focused_field != Some(TextFieldId::DamageScale) {
                self.damage_input = self.snapshot.flags.damage_scale.max(1).to_string();
            }
            if let Some(selected) = self.selected_spawn_owner.as_deref()
                && !self
                    .snapshot
                    .houses
                    .iter()
                    .any(|h| h.house_key.eq_ignore_ascii_case(selected))
            {
                self.selected_spawn_owner = None;
            }
            self.touch();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn sync_collapsed_snapshot(
        &mut self,
        theme: CheatPanelTheme,
        flags: CheatFlags,
        active_spawn_prompt: Option<String>,
        viewport: PanelRect,
        frame_bounds: PanelRect,
        window_size: [f32; 2],
        scale: f32,
    ) {
        let damage_changed = self.snapshot.flags.damage_scale != flags.damage_scale;
        let changed = self.snapshot.theme != theme
            || self.snapshot.flags != flags
            || self.snapshot.active_spawn_prompt != active_spawn_prompt
            || self.snapshot.viewport != viewport
            || self.snapshot.frame_bounds != frame_bounds
            || self.snapshot.window_size != window_size
            || self.snapshot.scale != scale;
        if changed {
            self.snapshot.theme = theme;
            self.snapshot.flags = flags;
            self.snapshot.active_spawn_prompt = active_spawn_prompt;
            self.snapshot.viewport = viewport;
            self.snapshot.frame_bounds = frame_bounds;
            self.snapshot.window_size = window_size;
            self.snapshot.scale = scale;
            if damage_changed && self.focused_field != Some(TextFieldId::DamageScale) {
                self.damage_input = self.snapshot.flags.damage_scale.max(1).to_string();
            }
            self.touch();
        }
    }

    fn needs_catalog(&self, rules_hash: u64) -> bool {
        self.catalog_rules_hash != Some(rules_hash)
    }

    fn install_catalog(
        &mut self,
        catalog: Vec<SpawnCatalogEntry>,
        super_catalog: Vec<SuperweaponCatalogEntry>,
        rules_hash: u64,
    ) {
        self.catalog = catalog;
        self.super_catalog = super_catalog;
        self.catalog_rules_hash = Some(rules_hash);
        self.rebuild_filtered_spawn();
        self.rebuild_filtered_super();
        self.touch();
    }

    #[cfg(test)]
    fn ensure_catalog(&mut self, rules: &RuleSet, csf: Option<&CsfFile>) {
        let hash = rules.simulation_config_hash();
        if !self.needs_catalog(hash) {
            return;
        }
        self.install_catalog(
            build_spawn_catalog(rules, csf),
            build_superweapon_catalog(rules, csf),
            hash,
        );
    }

    pub(super) fn active_toggle_count(&self) -> usize {
        let f = self.snapshot.flags;
        usize::from(f.infinite_money)
            + usize::from(f.infinite_power)
            + usize::from(f.instant_build)
            + usize::from(f.invincible)
            + usize::from(f.damage_scale > 1)
            + usize::from(f.reveal_map)
            + usize::from(f.tech_all)
            + usize::from(f.tech_boost)
            + usize::from(f.build_anywhere)
            + usize::from(f.instant_superweapons)
            + usize::from(f.infinite_ore)
            + usize::from(f.auto_repair)
            + usize::from(f.ai_income_pct.is_some())
    }

    pub(super) fn active_spawn_owner(&self) -> Option<&SpawnHouseEntry> {
        if let Some(selected) = self.selected_spawn_owner.as_deref()
            && let Some(entry) = self
                .snapshot
                .houses
                .iter()
                .find(|h| h.house_key.eq_ignore_ascii_case(selected))
        {
            return Some(entry);
        }
        self.snapshot
            .houses
            .iter()
            .find(|h| h.is_local)
            .or_else(|| self.snapshot.houses.first())
    }

    fn spawn_target_house_and_label(&self) -> (Option<String>, Option<String>) {
        match self.active_spawn_owner() {
            Some(entry) if !entry.is_local => (
                Some(entry.house_key.clone()),
                Some(entry.display_name.clone()),
            ),
            _ => (None, None),
        }
    }

    fn step_spawn_owner(&mut self, delta: isize) {
        let len = self.snapshot.houses.len();
        if len <= 1 {
            return;
        }
        let current_idx = self
            .selected_spawn_owner
            .as_deref()
            .and_then(|sel| {
                self.snapshot
                    .houses
                    .iter()
                    .position(|h| h.house_key.eq_ignore_ascii_case(sel))
            })
            .or_else(|| self.snapshot.houses.iter().position(|h| h.is_local))
            .unwrap_or(0);
        let next_idx = ((current_idx as isize + delta).rem_euclid(len as isize)) as usize;
        let next = &self.snapshot.houses[next_idx];
        self.selected_spawn_owner = if next.is_local {
            None
        } else {
            Some(next.house_key.clone())
        };
    }

    fn parsed_money_add(&self) -> i32 {
        self.money_input
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|&v| v > 0)
            .unwrap_or(50_000)
            .clamp(1, MAX_MONEY_TARGET)
    }

    fn parsed_money_set(&self) -> i32 {
        self.money_input
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|&v| v >= 0)
            .unwrap_or(50_000)
            .clamp(0, MAX_MONEY_TARGET)
    }

    fn parsed_damage_scale(&self) -> u16 {
        self.damage_input
            .trim()
            .parse::<u16>()
            .unwrap_or(1)
            .clamp(1, MAX_DAMAGE_SCALE)
    }

    pub(super) fn parsed_spawn_count(&self) -> u16 {
        self.spawn_count_input
            .trim()
            .parse::<u16>()
            .unwrap_or(10)
            .clamp(1, MAX_SPAWN_COUNT)
    }

    pub(super) fn resolved_spawn_id(&self) -> Option<&str> {
        if let Some(selected) = self.selected_spawn_id.as_deref()
            && self
                .filtered_indices
                .iter()
                .any(|&idx| self.catalog[idx].id.eq_ignore_ascii_case(selected))
        {
            return Some(selected);
        }
        if let Some(&first) = self.filtered_indices.first() {
            return Some(self.catalog[first].id.as_str());
        }
        let typed = self.spawn_search.trim();
        if !typed.is_empty() {
            if let Some(exact) = self
                .catalog
                .iter()
                .find(|entry| entry.id.eq_ignore_ascii_case(typed))
            {
                return Some(exact.id.as_str());
            }
            return Some(typed);
        }
        None
    }

    fn rebuild_filtered_spawn(&mut self) {
        let query = self.spawn_search.trim().to_ascii_lowercase();
        let filter = self.spawn_filter;
        self.filtered_indices.clear();
        for (idx, entry) in self.catalog.iter().enumerate() {
            if filter != SpawnFilter::All && entry.category != filter {
                continue;
            }
            if !query.is_empty() && !entry.search_haystack.contains(&query) {
                continue;
            }
            self.filtered_indices.push(idx);
        }
        let max_scroll = self
            .filtered_indices
            .len()
            .saturating_sub(SPAWN_VISIBLE_ROWS);
        self.spawn_scroll = self.spawn_scroll.min(max_scroll);
        let exact_filtered = (!query.is_empty())
            .then(|| {
                self.filtered_indices
                    .iter()
                    .copied()
                    .find(|&i| self.catalog[i].id.eq_ignore_ascii_case(&query))
            })
            .flatten();
        if let Some(exact_idx) = exact_filtered {
            self.selected_spawn_id = Some(self.catalog[exact_idx].id.clone());
        } else if self.selected_spawn_id.as_deref().is_none_or(|sel| {
            !self
                .filtered_indices
                .iter()
                .any(|&i| self.catalog[i].id.eq_ignore_ascii_case(sel))
        }) {
            self.selected_spawn_id = self
                .filtered_indices
                .first()
                .map(|&i| self.catalog[i].id.clone());
        }
    }

    fn scroll_to_track_y(&mut self, py: f32) {
        let max_scroll = self
            .filtered_indices
            .len()
            .saturating_sub(SPAWN_VISIBLE_ROWS);
        if max_scroll == 0 {
            return;
        }
        let track = self.layout().spawn_scroll_track;
        if track.h <= 1.0 {
            return;
        }
        let frac = ((py - track.y) / track.h).clamp(0.0, 1.0);
        let next = (frac * max_scroll as f32).round() as usize;
        let next = next.min(max_scroll);
        if next != self.spawn_scroll {
            self.spawn_scroll = next;
            self.touch();
        }
    }

    pub(super) fn resolved_super_entry(&self) -> Option<&SuperweaponCatalogEntry> {
        if let Some(selected) = self.selected_super_id.as_deref()
            && let Some(&idx) = self
                .filtered_super_indices
                .iter()
                .find(|&&i| self.super_catalog[i].id.eq_ignore_ascii_case(selected))
        {
            return Some(&self.super_catalog[idx]);
        }
        if let Some(&first) = self.filtered_super_indices.first() {
            return Some(&self.super_catalog[first]);
        }
        let typed = self.super_search.trim();
        if !typed.is_empty() {
            return self
                .super_catalog
                .iter()
                .find(|entry| entry.id.eq_ignore_ascii_case(typed));
        }
        None
    }

    pub(super) fn super_status(&self, id: &str) -> Option<&SuperweaponStatusEntry> {
        self.snapshot
            .superweapons
            .iter()
            .find(|entry| entry.id.eq_ignore_ascii_case(id))
    }

    fn rebuild_filtered_super(&mut self) {
        let query = self.super_search.trim().to_ascii_lowercase();
        self.filtered_super_indices.clear();
        for (idx, entry) in self.super_catalog.iter().enumerate() {
            if !query.is_empty() && !entry.search_haystack.contains(&query) {
                continue;
            }
            self.filtered_super_indices.push(idx);
        }
        let max_scroll = self
            .filtered_super_indices
            .len()
            .saturating_sub(SUPER_VISIBLE_ROWS);
        self.super_scroll = self.super_scroll.min(max_scroll);
        let exact_filtered = (!query.is_empty())
            .then(|| {
                self.filtered_super_indices
                    .iter()
                    .copied()
                    .find(|&i| self.super_catalog[i].id.eq_ignore_ascii_case(&query))
            })
            .flatten();
        if let Some(exact_idx) = exact_filtered {
            self.selected_super_id = Some(self.super_catalog[exact_idx].id.clone());
        } else if self.selected_super_id.as_deref().is_none_or(|sel| {
            !self
                .filtered_super_indices
                .iter()
                .any(|&i| self.super_catalog[i].id.eq_ignore_ascii_case(sel))
        }) {
            self.selected_super_id = self
                .filtered_super_indices
                .first()
                .map(|&i| self.super_catalog[i].id.clone());
        }
    }

    fn scroll_super_to_track_y(&mut self, py: f32) {
        let max_scroll = self
            .filtered_super_indices
            .len()
            .saturating_sub(SUPER_VISIBLE_ROWS);
        if max_scroll == 0 {
            return;
        }
        let track = self.layout().super_scroll_track;
        if track.h <= 1.0 {
            return;
        }
        let frac = ((py - track.y) / track.h).clamp(0.0, 1.0);
        let next = (frac * max_scroll as f32).round() as usize;
        let next = next.min(max_scroll);
        if next != self.super_scroll {
            self.super_scroll = next;
            self.touch();
        }
    }

    fn fire_selected_superweapon(&self) -> Option<CheatPanelAction> {
        let entry = self.resolved_super_entry()?;
        Some(CheatPanelAction::FireSuperweapon {
            sw_id: entry.id.clone(),
        })
    }

    fn layout_metrics(&self) -> (PanelRect, f32, f32) {
        let vp = self.snapshot.viewport;
        let win_w = self.snapshot.window_size[0].max(vp.right()).max(320.0);
        let win_h = self.snapshot.window_size[1].max(vp.bottom()).max(240.0);
        let bounds = if self.snapshot.frame_bounds.w > 0.0 && self.snapshot.frame_bounds.h > 0.0 {
            self.snapshot.frame_bounds
        } else {
            PanelRect::new(0.0, 0.0, win_w, win_h)
        };
        let logical_h = PANEL_LOGICAL_H
            + if self.snapshot.active_spawn_prompt.is_some() {
                BANNER_EXTRA_H
            } else {
                0.0
            };
        let margin = 8.0;
        let avail_w = (bounds.w - 2.0 * margin).max(200.0);
        let avail_h = (bounds.h - 2.0 * margin).max(200.0);
        let requested_s = self.snapshot.scale.clamp(0.75, 2.25);
        let max_fit_s = (avail_w / PANEL_LOGICAL_W).min(avail_h / logical_h);
        let s = requested_s.min(max_fit_s).max(0.5);
        (bounds, s, logical_h)
    }

    fn clamp_chip_pos(&self, raw: [f32; 2]) -> [f32; 2] {
        let (bounds, s, _) = self.layout_metrics();
        let chip_w = CHIP_LOGICAL_W * s;
        let chip_h = CHIP_LOGICAL_H * s;
        let chip_min_x = bounds.x + 4.0;
        let chip_max_x = (bounds.right() - chip_w - 4.0).max(chip_min_x);
        let chip_min_y = bounds.y + 4.0;
        let chip_max_y = (bounds.bottom() - chip_h - 4.0).max(chip_min_y);
        [
            raw[0].clamp(chip_min_x, chip_max_x),
            raw[1].clamp(chip_min_y, chip_max_y),
        ]
    }

    fn clamp_panel_pos(&self, raw: [f32; 2]) -> [f32; 2] {
        let (bounds, s, logical_h) = self.layout_metrics();
        let panel_w = PANEL_LOGICAL_W * s;
        let panel_h = logical_h * s;
        // Free movement across the entire battle frame (including over
        // the sidebar and partially tucked past left/right/bottom edges)
        // while always keeping a grabbable portion of the title bar on screen.
        let keep_x = (110.0 * s).min(panel_w);
        let keep_y = (36.0 * s).min(panel_h);
        let free_min_x = bounds.x + keep_x - panel_w;
        let free_max_x = bounds.right() - keep_x;
        let free_min_y = bounds.y;
        let free_max_y = (bounds.bottom() - keep_y).max(free_min_y);
        [
            raw[0].clamp(free_min_x, free_max_x),
            raw[1].clamp(free_min_y, free_max_y),
        ]
    }

    pub(super) fn layout(&self) -> PanelLayout {
        let vp = self.snapshot.viewport;
        let (bounds, s, logical_h) = self.layout_metrics();

        let chip_w = CHIP_LOGICAL_W * s;
        let chip_h = CHIP_LOGICAL_H * s;
        let default_chip = self.clamp_chip_pos([vp.right() - chip_w - 8.0 * s, vp.y + 8.0 * s]);
        let [chip_x, chip_y] = self.clamp_chip_pos(self.chip_pos_override.unwrap_or(default_chip));
        let collapsed_chip = PanelRect::new(chip_x, chip_y, chip_w, chip_h);
        let banner_h = 24.0 * s;
        let banner_w = (360.0 * s).min((bounds.w - 8.0).max(40.0));
        let banner_min_x = bounds.x + 4.0;
        let banner_max_x = (bounds.right() - banner_w - 4.0).max(banner_min_x);
        let banner_x = (chip_x + chip_w - banner_w).clamp(banner_min_x, banner_max_x);
        let below_y = chip_y + chip_h + 4.0 * s;
        let banner_y = if below_y + banner_h <= bounds.bottom() - 4.0 {
            below_y
        } else {
            (chip_y - banner_h - 4.0 * s).max(bounds.y + 4.0)
        };
        let collapsed_banner = PanelRect::new(banner_x, banner_y, banner_w, banner_h);

        let panel_w = PANEL_LOGICAL_W * s;
        let panel_h = logical_h * s;
        let fit_min_x = bounds.x + 4.0;
        let fit_max_x = (bounds.right() - panel_w - 4.0).max(fit_min_x);
        let fit_min_y = bounds.y + 4.0;
        let fit_max_y = (bounds.bottom() - panel_h - 4.0).max(fit_min_y);
        let default_x = (vp.right() - panel_w - 10.0 * s).clamp(fit_min_x, fit_max_x);
        let default_y = (vp.y + 10.0 * s).clamp(fit_min_y, fit_max_y);
        let [panel_x, panel_y] = match self.pos_override {
            None => [default_x, default_y],
            Some(raw) => self.clamp_panel_pos(raw),
        };
        let panel = PanelRect::new(panel_x, panel_y, panel_w, panel_h);

        let pad = 12.0 * s;
        let inner_x = panel.x + pad;
        let inner_w = panel.w - 2.0 * pad; // 420 * s

        // Title bar (RA2 command header).
        let title_h = 30.0 * s;
        let title_bar = PanelRect::new(panel.x + 4.0 * s, panel.y + 4.0 * s, panel.w - 8.0 * s, title_h);
        let close_w = 24.0 * s;
        let close_btn = PanelRect::new(
            title_bar.right() - close_w - 4.0 * s,
            title_bar.y + 4.0 * s,
            close_w,
            title_h - 8.0 * s,
        );
        let meter_w = 112.0 * s;
        let credits_meter = PanelRect::new(
            close_btn.x - meter_w - 6.0 * s,
            title_bar.y + 4.0 * s,
            meter_w,
            title_h - 8.0 * s,
        );

        // Tabs row.
        let tabs_y = title_bar.bottom() + 4.0 * s;
        let tab_h = 26.0 * s;
        let tabs = std::array::from_fn(|i| {
            let x = inner_x + i as f32 * 85.0 * s;
            (CheatTab::ALL[i], PanelRect::new(x, tabs_y, 80.0 * s, tab_h))
        });

        let body_y = tabs_y + tab_h + 8.0 * s; // panel.y + 72 * s
        let footer_h = 30.0 * s;
        let footer = PanelRect::new(
            panel.x + 4.0 * s,
            panel.bottom() - footer_h - 4.0 * s,
            panel.w - 8.0 * s,
            footer_h,
        );
        let reset_w = 88.0 * s;
        let reset_btn = PanelRect::new(
            footer.right() - reset_w - 6.0 * s,
            footer.y + 4.0 * s,
            reset_w,
            footer_h - 8.0 * s,
        );
        let spawn_banner = PanelRect::new(inner_x, footer.y - 30.0 * s, inner_w, 26.0 * s);
        let cancel_w = 64.0 * s;
        let cancel_spawn_btn = PanelRect::new(
            spawn_banner.right() - cancel_w - 4.0 * s,
            spawn_banner.y + 3.0 * s,
            cancel_w,
            spawn_banner.h - 6.0 * s,
        );

        // --- General Tab ---
        let g_pad = 8.0 * s;
        let g_inner_x = inner_x + g_pad;
        let g_inner_w = inner_w - 2.0 * g_pad; // 404 * s

        let money_group = PanelRect::new(inner_x, body_y, inner_w, 68.0 * s);
        let money_group_header = PanelRect::new(g_inner_x, money_group.y + 5.0 * s, g_inner_w, 16.0 * s);
        let m_row_y = money_group.y + 27.0 * s;
        let m_row_h = 28.0 * s;
        let gap = 6.0 * s;
        let add_w = 60.0 * s;
        let set_w = 50.0 * s;
        let q50_w = 62.0 * s;
        let q500_w = 66.0 * s;
        let money_field_w = g_inner_w - add_w - set_w - q50_w - q500_w - 4.0 * gap;
        let money_field = PanelRect::new(g_inner_x, m_row_y, money_field_w, m_row_h);
        let money_add_btn = PanelRect::new(money_field.right() + gap, m_row_y, add_w, m_row_h);
        let money_set_btn = PanelRect::new(money_add_btn.right() + gap, m_row_y, set_w, m_row_h);
        let money_50k_btn = PanelRect::new(money_set_btn.right() + gap, m_row_y, q50_w, m_row_h);
        let money_500k_btn = PanelRect::new(money_50k_btn.right() + gap, m_row_y, q500_w, m_row_h);

        let toggles_group = PanelRect::new(inner_x, money_group.bottom() + 8.0 * s, inner_w, 228.0 * s);
        let toggles_group_header =
            PanelRect::new(g_inner_x, toggles_group.y + 5.0 * s, g_inner_w, 16.0 * s);
        let col_gap = 8.0 * s;
        let row_gap = 8.0 * s;
        let col_w = (g_inner_w - col_gap) * 0.5; // 198 * s
        let card_h = 38.0 * s;
        let grid_y = toggles_group.y + 27.0 * s;
        let general_toggles = std::array::from_fn(|i| {
            let col = i % 2;
            let row = i / 2;
            (
                CheatToggle::ALL[i],
                PanelRect::new(
                    g_inner_x + col as f32 * (col_w + col_gap),
                    grid_y + row as f32 * (card_h + row_gap),
                    col_w,
                    card_h,
                ),
            )
        });

        let rpc_group = PanelRect::new(inner_x, toggles_group.bottom() + 8.0 * s, inner_w, 52.0 * s);
        let rpc_group_header = PanelRect::new(g_inner_x, rpc_group.y + 5.0 * s, g_inner_w, 16.0 * s);
        let rpc_y = rpc_group.y + 25.0 * s;
        let rpc_toggle_btn = PanelRect::new(g_inner_x, rpc_y, 112.0 * s, 22.0 * s);
        let rpc_copy_btn = PanelRect::new(rpc_toggle_btn.right() + gap, rpc_y, 132.0 * s, 22.0 * s);
        let endpoint_x = rpc_copy_btn.right() + gap;
        let rpc_endpoint_text =
            PanelRect::new(endpoint_x, rpc_y, g_inner_x + g_inner_w - endpoint_x, 22.0 * s);

        // --- Combat Tab ---
        let damage_group = PanelRect::new(inner_x, body_y, inner_w, 98.0 * s);
        let damage_group_header = PanelRect::new(g_inner_x, damage_group.y + 5.0 * s, g_inner_w, 16.0 * s);
        let d_row_y = damage_group.y + 27.0 * s;
        let d_row_h = 28.0 * s;
        let step_w = 32.0 * s;
        let dmg_field_w = 70.0 * s;
        let damage_minus_btn = PanelRect::new(g_inner_x, d_row_y, step_w, d_row_h);
        let damage_field = PanelRect::new(damage_minus_btn.right() + gap, d_row_y, dmg_field_w, d_row_h);
        let damage_plus_btn = PanelRect::new(damage_field.right() + gap, d_row_y, step_w, d_row_h);
        let god_x = damage_plus_btn.right() + 12.0 * s;
        let combat_godmode_toggle = PanelRect::new(
            god_x,
            d_row_y,
            (g_inner_x + g_inner_w - god_x).max(80.0 * s),
            d_row_h,
        );

        let dp_y = d_row_y + d_row_h + 6.0 * s;
        let dp_h = 26.0 * s;
        let dp_w = (g_inner_w - 5.0 * gap) / 6.0;
        let mut damage_presets = [1_u16, 2, 5, 10, 50, 100].map(|p| (p, PanelRect::default()));
        for (i, (_, rect)) in damage_presets.iter_mut().enumerate() {
            *rect = PanelRect::new(g_inner_x + i as f32 * (dp_w + gap), dp_y, dp_w, dp_h);
        }

        let actions_group = PanelRect::new(inner_x, damage_group.bottom() + 8.0 * s, inner_w, 198.0 * s);
        let actions_group_header =
            PanelRect::new(g_inner_x, actions_group.y + 5.0 * s, g_inner_w, 16.0 * s);
        let act_y = actions_group.y + 28.0 * s;
        let act_h = 44.0 * s;
        let act_gap = 10.0 * s;
        let act_cell = |col: usize, row: usize| {
            PanelRect::new(
                g_inner_x + col as f32 * (col_w + col_gap),
                act_y + row as f32 * (act_h + act_gap),
                col_w,
                act_h,
            )
        };
        let heal_all_btn = act_cell(0, 0);
        let superweapons_btn = act_cell(1, 0);
        let veteran_all_btn = act_cell(0, 1);
        let promote_selected_btn = act_cell(1, 1);
        let reveal_once_btn = act_cell(0, 2);
        let combat_godmode_card = act_cell(1, 2);

        // --- Superweapons Tab ---
        let super_controls_group = PanelRect::new(inner_x, body_y, inner_w, 74.0 * s);
        let super_controls_header =
            PanelRect::new(g_inner_x, super_controls_group.y + 5.0 * s, g_inner_w, 16.0 * s);
        let sc_row_y = super_controls_group.y + 27.0 * s;
        let sc_row_h = 36.0 * s;
        let sc_gap = 5.0 * s;
        let super_instant_toggle = PanelRect::new(g_inner_x, sc_row_y, 198.0 * s, sc_row_h);
        let super_charge_all_btn =
            PanelRect::new(super_instant_toggle.right() + gap, sc_row_y, 64.0 * s, sc_row_h);
        let super_grant_all_btn =
            PanelRect::new(super_charge_all_btn.right() + sc_gap, sc_row_y, 72.0 * s, sc_row_h);
        let super_clear_btn = PanelRect::new(
            super_grant_all_btn.right() + sc_gap,
            sc_row_y,
            (g_inner_x + g_inner_w - (super_grant_all_btn.right() + sc_gap)).max(44.0 * s),
            sc_row_h,
        );

        let super_search_y = super_controls_group.bottom() + 8.0 * s;
        let search_h = 26.0 * s;
        let clear_w = 54.0 * s;
        let super_search_field =
            PanelRect::new(inner_x, super_search_y, inner_w - clear_w - gap, search_h);
        let super_search_clear_btn =
            PanelRect::new(super_search_field.right() + gap, super_search_y, clear_w, search_h);

        let super_list_y = super_search_field.bottom() + 6.0 * s;
        let super_row_h = 25.0 * s;
        let super_list_h = super_row_h * SUPER_VISIBLE_ROWS as f32 + 6.0 * s;
        let super_list_box = PanelRect::new(inner_x, super_list_y, inner_w, super_list_h);
        let sb_w = 20.0 * s;
        let sb_btn_h = 20.0 * s;
        let super_sb_x = super_list_box.right() - sb_w - 2.0 * s;
        let super_scroll_up_btn =
            PanelRect::new(super_sb_x, super_list_box.y + 2.0 * s, sb_w, sb_btn_h);
        let super_scroll_down_btn = PanelRect::new(
            super_sb_x,
            super_list_box.bottom() - sb_btn_h - 2.0 * s,
            sb_w,
            sb_btn_h,
        );
        let super_scroll_track = PanelRect::new(
            super_sb_x,
            super_scroll_up_btn.bottom() + 2.0 * s,
            sb_w,
            (super_scroll_down_btn.y - super_scroll_up_btn.bottom() - 4.0 * s).max(16.0 * s),
        );
        let super_row_w = (inner_w - sb_w - 7.0 * s).max(60.0);
        let super_rows = std::array::from_fn(|i| {
            PanelRect::new(
                super_list_box.x + 3.0 * s,
                super_list_box.y + 3.0 * s + i as f32 * super_row_h,
                super_row_w,
                super_row_h,
            )
        });

        let super_bar_y = super_list_box.bottom() + 8.0 * s;
        let super_bar_h = 34.0 * s;
        let super_fire_btn = PanelRect::new(inner_x, super_bar_y, 216.0 * s, super_bar_h);
        let super_grant_btn =
            PanelRect::new(super_fire_btn.right() + gap, super_bar_y, 114.0 * s, super_bar_h);
        let super_revoke_btn = PanelRect::new(
            super_grant_btn.right() + gap,
            super_bar_y,
            (inner_x + inner_w - (super_grant_btn.right() + gap)).max(60.0 * s),
            super_bar_h,
        );

        // --- Spawn Tab ---
        let spawn_search_field = PanelRect::new(inner_x, body_y, inner_w - clear_w - gap, search_h);
        let spawn_search_clear_btn =
            PanelRect::new(spawn_search_field.right() + gap, body_y, clear_w, search_h);

        let filter_y = spawn_search_field.bottom() + 6.0 * s;
        let filter_h = 24.0 * s;
        let filter_gap = 5.0 * s;
        let filter_w = (inner_w - 5.0 * filter_gap) / 6.0;
        let spawn_filters = std::array::from_fn(|i| {
            (
                SpawnFilter::ALL[i],
                PanelRect::new(
                    inner_x + i as f32 * (filter_w + filter_gap),
                    filter_y,
                    filter_w,
                    filter_h,
                ),
            )
        });

        let list_y = filter_y + filter_h + 6.0 * s;
        let row_h = 21.0 * s;
        let list_h = row_h * SPAWN_VISIBLE_ROWS as f32 + 5.0 * s;
        let spawn_list_box = PanelRect::new(inner_x, list_y, inner_w, list_h);
        let sb_x = spawn_list_box.right() - sb_w - 2.0 * s;
        let spawn_scroll_up_btn = PanelRect::new(sb_x, spawn_list_box.y + 2.0 * s, sb_w, sb_btn_h);
        let spawn_scroll_down_btn = PanelRect::new(
            sb_x,
            spawn_list_box.bottom() - sb_btn_h - 2.0 * s,
            sb_w,
            sb_btn_h,
        );
        let spawn_scroll_track = PanelRect::new(
            sb_x,
            spawn_scroll_up_btn.bottom() + 2.0 * s,
            sb_w,
            (spawn_scroll_down_btn.y - spawn_scroll_up_btn.bottom() - 4.0 * s).max(16.0 * s),
        );
        let row_w = (inner_w - sb_w - 7.0 * s).max(60.0);
        let spawn_rows = std::array::from_fn(|i| {
            PanelRect::new(
                spawn_list_box.x + 3.0 * s,
                spawn_list_box.y + 2.5 * s + i as f32 * row_h,
                row_w,
                row_h,
            )
        });

        // Give-to / House owner row.
        let owner_y = spawn_list_box.bottom() + 6.0 * s;
        let owner_h = 26.0 * s;
        let small_gap = 4.0 * s;
        let spawn_owner_label = PanelRect::new(inner_x, owner_y, 58.0 * s, owner_h);
        let arrow_w = 26.0 * s;
        let me_w = 46.0 * s;
        let spawn_owner_prev_btn = PanelRect::new(spawn_owner_label.right() + small_gap, owner_y, arrow_w, owner_h);
        let pill_w = inner_w - spawn_owner_label.w - 2.0 * arrow_w - me_w - 3.0 * small_gap - gap;
        let spawn_owner_pill = PanelRect::new(spawn_owner_prev_btn.right() + small_gap, owner_y, pill_w, owner_h);
        let spawn_owner_next_btn = PanelRect::new(spawn_owner_pill.right() + small_gap, owner_y, arrow_w, owner_h);
        let spawn_owner_me_btn = PanelRect::new(spawn_owner_next_btn.right() + gap, owner_y, me_w, owner_h);

        // Count row (1..=2000).
        let count_y = owner_y + owner_h + 6.0 * s;
        let count_h = 26.0 * s;
        let spawn_count_label = PanelRect::new(inner_x, count_y, 48.0 * s, count_h);
        let spawn_count_field =
            PanelRect::new(spawn_count_label.right() + small_gap, count_y, 58.0 * s, count_h);
        let cp_x = spawn_count_field.right() + gap;
        let cp_w = ((inner_x + inner_w - cp_x) - 5.0 * small_gap) / 6.0;
        let mut spawn_count_presets =
            [1_u16, 10, 50, 200, 1_000, MAX_SPAWN_COUNT].map(|c| (c, PanelRect::default()));
        for (i, (_, rect)) in spawn_count_presets.iter_mut().enumerate() {
            *rect = PanelRect::new(cp_x + i as f32 * (cp_w + small_gap), count_y, cp_w, count_h);
        }

        // Launch buttons row.
        let spawn_btn_y = count_y + count_h + 6.0 * s;
        let spawn_btn_h = 30.0 * s;
        let at_base_w = 134.0 * s;
        let spawn_click_map_btn =
            PanelRect::new(inner_x, spawn_btn_y, inner_w - at_base_w - 8.0 * s, spawn_btn_h);
        let spawn_at_base_btn =
            PanelRect::new(spawn_click_map_btn.right() + 8.0 * s, spawn_btn_y, at_base_w, spawn_btn_h);

        // AI tab: one row per computer, a name bar on the left and the three
        // difficulty buttons on the right. The pitch and button height follow
        // the Combat tab's action grid so both read as the same controls. Eight
        // rows plus the group header still clear the spawn banner when it opens.
        let ai_row_pitch = 26.0 * s;
        let ai_row_h = 24.0 * s;
        let ai_btn_w = 52.0 * s;
        let ai_btn_gap = 4.0 * s;
        let ai_btn_h = 22.0 * s;
        let ai_row_y = body_y + 27.0 * s;
        let ai_buttons_w = 3.0 * ai_btn_w + 2.0 * ai_btn_gap;
        let ai_name_w = (g_inner_w - ai_buttons_w - ai_btn_gap).max(80.0 * s);
        let ai_group = PanelRect::new(
            inner_x,
            body_y,
            inner_w,
            27.0 * s + ai_row_pitch * (AI_VISIBLE_ROWS - 1) as f32 + ai_row_h + 5.0 * s,
        );
        let ai_group_header = PanelRect::new(g_inner_x, ai_group.y + 5.0 * s, g_inner_w, 16.0 * s);
        let ai_rows: [PanelRect; AI_VISIBLE_ROWS] = std::array::from_fn(|i| {
            PanelRect::new(
                g_inner_x,
                ai_row_y + i as f32 * ai_row_pitch,
                ai_name_w,
                ai_row_h,
            )
        });
        let ai_difficulty_btns: [[PanelRect; 3]; AI_VISIBLE_ROWS] = std::array::from_fn(|i| {
            let row_y = ai_row_y + i as f32 * ai_row_pitch;
            let btn_y = row_y + (ai_row_h - ai_btn_h) * 0.5;
            std::array::from_fn(|d| {
                PanelRect::new(
                    g_inner_x + ai_name_w + ai_btn_gap + d as f32 * (ai_btn_w + ai_btn_gap),
                    btn_y,
                    ai_btn_w,
                    ai_btn_h,
                )
            })
        });

        PanelLayout {
            scale: s,
            collapsed_chip,
            collapsed_banner,
            panel,
            title_bar,
            credits_meter,
            close_btn,
            tabs,
            dock: self.dock,
            money_group,
            money_group_header,
            money_field,
            money_add_btn,
            money_set_btn,
            money_50k_btn,
            money_500k_btn,
            toggles_group,
            toggles_group_header,
            general_toggles,
            rpc_group,
            rpc_group_header,
            rpc_toggle_btn,
            rpc_copy_btn,
            rpc_endpoint_text,
            damage_group,
            damage_group_header,
            damage_minus_btn,
            damage_field,
            damage_plus_btn,
            combat_godmode_toggle,
            damage_presets,
            actions_group,
            actions_group_header,
            heal_all_btn,
            superweapons_btn,
            veteran_all_btn,
            promote_selected_btn,
            reveal_once_btn,
            combat_godmode_card,
            super_controls_group,
            super_controls_header,
            super_instant_toggle,
            super_charge_all_btn,
            super_grant_all_btn,
            super_clear_btn,
            super_search_field,
            super_search_clear_btn,
            super_list_box,
            super_rows,
            super_scroll_up_btn,
            super_scroll_track,
            super_scroll_down_btn,
            super_fire_btn,
            super_grant_btn,
            super_revoke_btn,
            spawn_search_field,
            spawn_search_clear_btn,
            spawn_filters,
            spawn_list_box,
            spawn_rows,
            spawn_scroll_up_btn,
            spawn_scroll_track,
            spawn_scroll_down_btn,
            spawn_owner_label,
            spawn_owner_prev_btn,
            spawn_owner_pill,
            spawn_owner_next_btn,
            spawn_owner_me_btn,
            spawn_count_label,
            spawn_count_field,
            spawn_count_presets,
            spawn_click_map_btn,
            spawn_at_base_btn,
            ai_group,
            ai_group_header,
            ai_rows,
            ai_difficulty_btns,
            spawn_banner,
            cancel_spawn_btn,
            footer,
            reset_btn,
        }
    }

    /// Whether window-pixel point `(px, py)` lies on the visible chip or panel.
    fn contains_point(&self, px: f32, py: f32) -> bool {
        if !self.admitted {
            return false;
        }
        let layout = self.layout();
        (self.open && layout.panel.contains(px, py)) || match layout.dock {
            Some(dock) => dock.hit(self, px, py).is_some(),
            None => !self.open && self.cheats && layout.collapsed_chip.contains(px, py),
        }
    }

    fn focused_field_rect(&self) -> Option<PanelRect> {
        if !self.is_typing() {
            return None;
        }
        let layout = self.layout();
        match self.focused_field? {
            TextFieldId::Stream(field) => (self.tab == CheatTab::Streamer)
                .then(|| streamer::Layout::new(&layout).field(field)),
            TextFieldId::MoneyAmount => {
                (self.tab == CheatTab::General).then_some(layout.money_field)
            }
            TextFieldId::DamageScale => {
                (self.tab == CheatTab::Combat).then_some(layout.damage_field)
            }
            TextFieldId::SuperSearch => {
                (self.tab == CheatTab::Superweapons).then_some(layout.super_search_field)
            }
            TextFieldId::SpawnSearch => {
                (self.tab == CheatTab::Spawn).then_some(layout.spawn_search_field)
            }
            TextFieldId::SpawnCount => {
                (self.tab == CheatTab::Spawn).then_some(layout.spawn_count_field)
            }
        }
    }

    fn focused_field_ime_state(&self) -> Option<(&str, usize, bool)> {
        if !self.is_typing() {
            return None;
        }
        let field = self.focused_field?;
        let text = match field {
            TextFieldId::Stream(field) => match field {
                streamer::Field::Gift => self.streamer.edit.gift.as_str(),
                streamer::Field::Unit => self.streamer.edit.unit.as_str(),
                streamer::Field::Count => self.streamer.edit.count.as_str(),
            },
            TextFieldId::MoneyAmount => self.money_input.as_str(),
            TextFieldId::DamageScale => self.damage_input.as_str(),
            TextFieldId::SuperSearch => self.super_search.as_str(),
            TextFieldId::SpawnSearch => self.spawn_search.as_str(),
            TextFieldId::SpawnCount => self.spawn_count_input.as_str(),
        };
        let numeric = matches!(
            field,
            TextFieldId::MoneyAmount | TextFieldId::DamageScale | TextFieldId::SpawnCount
                | TextFieldId::Stream(streamer::Field::Count)
        );
        Some((text, text.chars().count(), numeric))
    }

    fn backspace_focused(&mut self) {
        let Some(field) = self.focused_field else {
            return;
        };
        if self.field_mut(field).pop().is_some() {
            if field == TextFieldId::SpawnSearch {
                self.rebuild_filtered_spawn();
            } else if field == TextFieldId::SuperSearch {
                self.rebuild_filtered_super();
            }
            self.touch();
        }
    }

    fn hit_test(&self, px: f32, py: f32) -> Option<HitTarget> {
        if !self.admitted {
            return None;
        }
        let layout = self.layout();
        if (!self.open || !layout.panel.contains(px, py))
            && let Some(dock) = layout.dock
        {
            return dock.hit(self, px, py);
        }
        if !self.open {
            if !self.cheats {
                return None;
            }
            return layout
                .collapsed_chip
                .contains(px, py)
                .then_some(HitTarget::CollapsedChip);
        }
        if !layout.panel.contains(px, py) {
            return None;
        }
        if layout.close_btn.contains(px, py) {
            return Some(HitTarget::CloseButton);
        }
        if layout.title_bar.contains(px, py) {
            return Some(HitTarget::TitleBar);
        }
        if self.snapshot.active_spawn_prompt.is_some() && layout.cancel_spawn_btn.contains(px, py) {
            return Some(HitTarget::Button(PanelButton::CancelSpawn));
        }
        if self.tab != CheatTab::Streamer {
            for &(tab, rect) in &layout.tabs {
                if rect.contains(px, py) {
                    return Some(HitTarget::Tab(tab));
                }
            }
            if layout.reset_btn.contains(px, py) {
                return Some(HitTarget::Button(PanelButton::ResetAll));
            }
        }
        match self.tab {
            CheatTab::Streamer => {
                return streamer::Layout::new(&layout).hit(&self.streamer, px, py);
            }
            CheatTab::General => {
                if layout.money_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::MoneyAmount));
                }
                for (rect, btn) in [
                    (layout.money_add_btn, PanelButton::MoneyAdd),
                    (layout.money_set_btn, PanelButton::MoneySet),
                    (layout.money_50k_btn, PanelButton::MoneyQuick50k),
                    (layout.money_500k_btn, PanelButton::MoneyQuick500k),
                ] {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(btn));
                    }
                }
                for &(toggle, rect) in &layout.general_toggles {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Toggle(toggle));
                    }
                }
                if crate::app::cheat_rpc::SUPPORTED {
                    if layout.rpc_toggle_btn.contains(px, py) {
                        return Some(HitTarget::Button(PanelButton::ToggleRpc));
                    }
                    if self.snapshot.rpc_endpoint.is_some() && layout.rpc_copy_btn.contains(px, py) {
                        return Some(HitTarget::Button(PanelButton::CopyRpcToken));
                    }
                }
            }
            CheatTab::Combat => {
                if layout.damage_minus_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::DamageMinus));
                }
                if layout.damage_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::DamageScale));
                }
                if layout.damage_plus_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::DamagePlus));
                }
                if layout.combat_godmode_toggle.contains(px, py)
                    || layout.combat_godmode_card.contains(px, py)
                {
                    return Some(HitTarget::Toggle(CheatToggle::Invincible));
                }
                for &(preset, rect) in &layout.damage_presets {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(PanelButton::DamagePreset(preset)));
                    }
                }
                for (rect, btn) in [
                    (layout.heal_all_btn, PanelButton::HealAll),
                    (layout.superweapons_btn, PanelButton::SuperweaponsReady),
                    (layout.veteran_all_btn, PanelButton::VeteranAll),
                    (layout.promote_selected_btn, PanelButton::PromoteSelected),
                    (layout.reveal_once_btn, PanelButton::RevealOnce),
                ] {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(btn));
                    }
                }
            }
            CheatTab::Superweapons => {
                if layout.super_instant_toggle.contains(px, py) {
                    return Some(HitTarget::Toggle(CheatToggle::InstantSuperweapons));
                }
                for (rect, btn) in [
                    (layout.super_charge_all_btn, PanelButton::SuperweaponsReady),
                    (layout.super_grant_all_btn, PanelButton::SuperGrantAll),
                    (layout.super_clear_btn, PanelButton::SuperClearGranted),
                    (layout.super_search_clear_btn, PanelButton::SuperSearchClear),
                    (layout.super_scroll_up_btn, PanelButton::SuperScrollUp),
                    (layout.super_scroll_down_btn, PanelButton::SuperScrollDown),
                    (layout.super_scroll_track, PanelButton::SuperScrollTrack),
                    (layout.super_fire_btn, PanelButton::SuperFireSelected),
                    (layout.super_grant_btn, PanelButton::SuperGrantSelected),
                    (layout.super_revoke_btn, PanelButton::SuperRevokeSelected),
                ] {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(btn));
                    }
                }
                if layout.super_search_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::SuperSearch));
                }
                for (slot, &rect) in layout.super_rows.iter().enumerate() {
                    if rect.contains(px, py)
                        && self.super_scroll + slot < self.filtered_super_indices.len()
                    {
                        return Some(HitTarget::Button(PanelButton::SuperRow(slot)));
                    }
                }
            }
            CheatTab::Spawn => {
                if layout.spawn_search_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::SpawnSearch));
                }
                if layout.spawn_search_clear_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnSearchClear));
                }
                for &(filter, rect) in &layout.spawn_filters {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(PanelButton::SpawnFilter(filter)));
                    }
                }
                if layout.spawn_scroll_up_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnScrollUp));
                }
                if layout.spawn_scroll_down_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnScrollDown));
                }
                if layout.spawn_scroll_track.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnScrollTrack));
                }
                for (slot, &rect) in layout.spawn_rows.iter().enumerate() {
                    if rect.contains(px, py)
                        && self.spawn_scroll + slot < self.filtered_indices.len()
                    {
                        return Some(HitTarget::Button(PanelButton::SpawnRow(slot)));
                    }
                }
                if layout.spawn_owner_prev_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnOwnerPrev));
                }
                if layout.spawn_owner_pill.contains(px, py)
                    || layout.spawn_owner_next_btn.contains(px, py)
                {
                    return Some(HitTarget::Button(PanelButton::SpawnOwnerNext));
                }
                if layout.spawn_owner_me_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnOwnerResetMe));
                }
                if layout.spawn_count_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::SpawnCount));
                }
                for &(preset, rect) in &layout.spawn_count_presets {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(PanelButton::SpawnCountPreset(preset)));
                    }
                }
                if layout.spawn_click_map_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnClickMap));
                }
                if layout.spawn_at_base_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::SpawnAtBase));
                }
            }
            CheatTab::Ai => {
                for (slot, buttons) in layout.ai_difficulty_btns.iter().enumerate() {
                    // A row past the filled list cannot be clicked; an empty row falls through as panel drag background.
                    if slot >= self.snapshot.ai_computers.len() {
                        break;
                    }
                    for (index, &rect) in buttons.iter().enumerate() {
                        if rect.contains(px, py) {
                            return Some(HitTarget::Button(PanelButton::AiDifficulty(
                                slot,
                                AI_DIFFICULTY_ORDER[index],
                            )));
                        }
                    }
                }
            }
        }
        None
    }

    /// Update hover state, panel/chip dragging, or scrollbar thumb dragging.
    /// Returns `true` only while actively dragging so hovering never freezes
    /// an ongoing battlefield selection drag or right-drag camera pan.
    fn pointer_moved(&mut self, px: f32, py: f32) -> bool {
        if !self.admitted {
            return false;
        }
        if let Some(([dx, dy], [start_x, start_y])) = self.dragging {
            let threshold = 4.0 * self.layout_metrics().1;
            if (px - start_x).abs() > threshold || (py - start_y).abs() > threshold {
                self.last_title_click = None;
            }
            let next = self.clamp_panel_pos([px - dx, py - dy]);
            if self.pos_override != Some(next) {
                self.pos_override = Some(next);
                self.touch();
            }
            return true;
        }
        if let Some([dx, dy]) = self.chip_dragging {
            let next = self.clamp_chip_pos([px - dx, py - dy]);
            if self.chip_pos_override != Some(next) {
                self.chip_pos_override = Some(next);
                self.touch();
            }
            return true;
        }
        if let Some(([start_x, start_y], [origin_x, origin_y])) = self.chip_drag_pending {
            let threshold = 4.0 * self.layout_metrics().1;
            if (px - start_x).abs() > threshold || (py - start_y).abs() > threshold {
                self.chip_drag_pending = None;
                self.pressed = None;
                let offset = [start_x - origin_x, start_y - origin_y];
                self.chip_dragging = Some(offset);
                self.chip_pos_override = Some(self.clamp_chip_pos([px - offset[0], py - offset[1]]));
                self.touch();
                return true;
            }
        }
        if self.dragging_scrollbar {
            self.scroll_to_track_y(py);
            return true;
        }
        if self.dragging_super_scrollbar {
            self.scroll_super_to_track_y(py);
            return true;
        }
        let next_hover = self.hit_test(px, py);
        if self.hovered != next_hover {
            self.hovered = next_hover;
            self.touch();
        }
        false
    }

    /// Handle a pointer button press/release at window pixel `(px, py)`.
    /// Returns `(consumed, Option<CheatPanelAction>)`.
    fn pointer_button(
        &mut self,
        px: f32,
        py: f32,
        button: MouseButton,
        pressed: bool,
    ) -> (bool, Option<CheatPanelAction>) {
        if !self.admitted {
            return (false, None);
        }
        let bit = button_bit(button);
        if pressed {
            if self.is_dragging() && button != MouseButton::Left {
                self.consumed_buttons |= bit;
                return (true, None);
            }
            let inside = self.contains_point(px, py);
            if !inside {
                self.consumed_buttons &= !bit;
                self.last_title_click = None;
                if self.blur_focused_field() {
                    self.touch();
                }
                if button == MouseButton::Left {
                    self.pressed = None;
                    self.chip_drag_pending = None;
                }
                return (false, None);
            }
            self.consumed_buttons |= bit;
            if button != MouseButton::Left {
                self.last_title_click = None;
                if self.blur_focused_field() {
                    self.touch();
                }
                return (true, None);
            }
            let hit = self.hit_test(px, py);
            self.hovered = hit;
            self.pressed = hit;
            if hit != Some(HitTarget::TitleBar) {
                self.last_title_click = None;
            }
            match hit {
                Some(HitTarget::CollapsedChip) => {
                    let chip = self.layout().collapsed_chip;
                    self.chip_drag_pending = Some(([px, py], [chip.x, chip.y]));
                }
                Some(HitTarget::TitleBar) => {
                    let now = Instant::now();
                    let double_clicked = self.last_title_click.is_some_and(|at| {
                        now.saturating_duration_since(at) <= DOUBLE_CLICK_WINDOW
                    });
                    if double_clicked {
                        self.last_title_click = None;
                        self.pos_override = None;
                        self.dragging = None;
                        self.blur_focused_field();
                    } else {
                        self.last_title_click = Some(now);
                        let panel = self.layout().panel;
                        self.dragging = Some(([px - panel.x, py - panel.y], [px, py]));
                        self.blur_focused_field();
                    }
                }
                None if self.open => {
                    // Dragging any non-interactive panel surface (borders, group
                    // headers, empty background, footer) moves the console freely.
                    let panel = self.layout().panel;
                    self.dragging = Some(([px - panel.x, py - panel.y], [px, py]));
                    self.blur_focused_field();
                }
                Some(HitTarget::Button(PanelButton::SpawnScrollTrack)) => {
                    self.dragging_scrollbar = true;
                    self.blur_focused_field();
                    self.scroll_to_track_y(py);
                }
                Some(HitTarget::Button(PanelButton::SuperScrollTrack)) => {
                    self.dragging_super_scrollbar = true;
                    self.blur_focused_field();
                    self.scroll_super_to_track_y(py);
                }
                Some(HitTarget::TextField(field)) => {
                    if self.focused_field != Some(field) {
                        self.blur_focused_field();
                        self.focused_field = Some(field);
                    }
                }
                _ => {
                    self.blur_focused_field();
                }
            }
            self.touch();
            return (true, None);
        }

        // Release: consume iff this button press originated on the panel.
        let owned = (self.consumed_buttons & bit) != 0;
        self.consumed_buttons &= !bit;
        if button != MouseButton::Left {
            return (owned, None);
        }
        self.chip_drag_pending = None;
        let was_dragging = self.dragging.take().is_some()
            | self.chip_dragging.take().is_some()
            | std::mem::take(&mut self.dragging_scrollbar)
            | std::mem::take(&mut self.dragging_super_scrollbar);
        let started = self.pressed.take();
        let hit = self.hit_test(px, py);
        if self.hovered != hit {
            self.hovered = hit;
            self.touch();
        }
        if !owned && !was_dragging && started.is_none() {
            return (false, None);
        }
        if was_dragging {
            self.touch();
            return (true, None);
        }
        let Some(target) = started else {
            return (true, None);
        };
        let action = if Some(target) == hit {
            self.activate(target)
        } else {
            None
        };
        self.touch();
        (true, action)
    }

    /// Scroll the Spawn tab's unit list when the pointer is over the panel.
    fn mouse_wheel(&mut self, px: f32, py: f32, lines: f32) -> bool {
        if !self.is_open() {
            return false;
        }
        if !self.contains_point(px, py) {
            return false;
        }
        if self.tab == CheatTab::Streamer {
            if self.streamer.activity_open {
                return true;
            }
            self.streamer.scroll(if lines > 0.0 { -1 } else { 1 });
            self.touch();
        } else if self.tab == CheatTab::Spawn && !self.filtered_indices.is_empty() {
            let max_scroll = self
                .filtered_indices
                .len()
                .saturating_sub(SPAWN_VISIBLE_ROWS);
            let step = (lines.abs().round() as usize).max(1);
            let next = if lines > 0.0 {
                self.spawn_scroll.saturating_sub(step)
            } else {
                (self.spawn_scroll + step).min(max_scroll)
            };
            if next != self.spawn_scroll {
                self.spawn_scroll = next;
                self.touch();
            }
        } else if self.tab == CheatTab::Superweapons && !self.filtered_super_indices.is_empty() {
            let max_scroll = self
                .filtered_super_indices
                .len()
                .saturating_sub(SUPER_VISIBLE_ROWS);
            let step = (lines.abs().round() as usize).max(1);
            let next = if lines > 0.0 {
                self.super_scroll.saturating_sub(step)
            } else {
                (self.super_scroll + step).min(max_scroll)
            };
            if next != self.super_scroll {
                self.super_scroll = next;
                self.touch();
            }
        }
        true
    }

    /// Handle Escape while the panel is open: unfocuses an active text box
    /// first, otherwise closes the panel.
    fn key_escape(&mut self) -> bool {
        if !self.is_open() {
            return false;
        }
        if self.blur_focused_field() {
            self.touch();
            return true;
        }
        self.set_open(false);
        true
    }

    /// Handle a key press while a text field in the panel is focused.
    /// Returns `(consumed, Option<CheatPanelAction>)`.
    fn key_press(
        &mut self,
        logical: &Key,
        text: Option<&str>,
        ctrl_or_meta: bool,
    ) -> (bool, Option<CheatPanelAction>) {
        if !self.is_open() {
            return (false, None);
        }
        let Some(field) = self.focused_field else {
            return (false, None);
        };
        match logical {
            Key::Named(NamedKey::Escape) => {
                self.blur_focused_field();
                self.touch();
                (true, None)
            }
            Key::Named(NamedKey::Tab) => {
                let next = next_field(self.tab, field);
                if next != field {
                    self.blur_focused_field();
                    self.focused_field = Some(next);
                }
                self.touch();
                (true, None)
            }
            Key::Named(NamedKey::Enter) => {
                let action = self.submit_field(field);
                self.touch();
                (true, action)
            }
            Key::Named(NamedKey::Backspace) => {
                let buf = self.field_mut(field);
                if ctrl_or_meta {
                    buf.clear();
                } else {
                    buf.pop();
                }
                if field == TextFieldId::SpawnSearch {
                    self.rebuild_filtered_spawn();
                } else if field == TextFieldId::SuperSearch {
                    self.rebuild_filtered_super();
                }
                self.touch();
                (true, None)
            }
            Key::Named(NamedKey::Delete) => {
                self.field_mut(field).clear();
                if field == TextFieldId::SpawnSearch {
                    self.rebuild_filtered_spawn();
                } else if field == TextFieldId::SuperSearch {
                    self.rebuild_filtered_super();
                }
                self.touch();
                (true, None)
            }
            _ => {
                if ctrl_or_meta {
                    return (true, None);
                }
                if let Some(inserted) = text {
                    self.insert_text(inserted);
                }
                (true, None)
            }
        }
    }

    /// Insert committed IME or keyboard text into the focused field.
    fn insert_text(&mut self, text: &str) -> bool {
        let Some(field) = self.focused_field else {
            return false;
        };
        let mut changed = false;
        let max_len = match field {
            TextFieldId::Stream(streamer::Field::Count) => 2,
            TextFieldId::Stream(_) => 64,
            TextFieldId::MoneyAmount => 9,
            TextFieldId::DamageScale => 3,
            TextFieldId::SpawnCount => 4,
            TextFieldId::SuperSearch | TextFieldId::SpawnSearch => 32,
        };
        let numeric = matches!(
            field,
            TextFieldId::MoneyAmount | TextFieldId::DamageScale | TextFieldId::SpawnCount
                | TextFieldId::Stream(streamer::Field::Count)
        );
        for ch in text.chars() {
            if ch.is_control() {
                continue;
            }
            if numeric && !ch.is_ascii_digit() {
                continue;
            }
            let buf = self.field_mut(field);
            if buf.chars().count() < max_len {
                buf.push(ch);
                changed = true;
            }
        }
        if changed {
            if field == TextFieldId::SpawnSearch {
                self.rebuild_filtered_spawn();
            } else if field == TextFieldId::SuperSearch {
                self.rebuild_filtered_super();
            }
            self.touch();
        }
        true
    }

    fn field_mut(&mut self, field: TextFieldId) -> &mut String {
        match field {
            TextFieldId::Stream(field) => self.streamer.edit.field(field),
            TextFieldId::MoneyAmount => &mut self.money_input,
            TextFieldId::DamageScale => &mut self.damage_input,
            TextFieldId::SuperSearch => &mut self.super_search,
            TextFieldId::SpawnSearch => &mut self.spawn_search,
            TextFieldId::SpawnCount => &mut self.spawn_count_input,
        }
    }

    fn arm_current_map_spawn(&mut self) -> Option<CheatPanelAction> {
        let type_id = self.resolved_spawn_id()?.to_owned();
        let count = self.parsed_spawn_count();
        self.spawn_count_input = count.to_string();
        let (target_house, target_label) = self.spawn_target_house_and_label();
        Some(CheatPanelAction::ArmMapSpawn {
            type_id,
            count,
            target_house,
            target_label,
        })
    }

    fn submit_field(&mut self, field: TextFieldId) -> Option<CheatPanelAction> {
        match field {
            TextFieldId::Stream(_) => {
                self.focused_field = None;
                None
            }
            TextFieldId::MoneyAmount => {
                if self.snapshot.flags.infinite_money {
                    let amount = self.parsed_money_set();
                    self.money_input = amount.to_string();
                    Some(CheatPanelAction::SetMoneyTarget(amount))
                } else {
                    let amount = self.parsed_money_add();
                    self.money_input = amount.to_string();
                    Some(CheatPanelAction::AddCredits(amount))
                }
            }
            TextFieldId::DamageScale => {
                let scale = self.parsed_damage_scale();
                self.snapshot.flags.damage_scale = scale;
                self.damage_input = scale.to_string();
                Some(CheatPanelAction::SetDamageScale(scale))
            }
            TextFieldId::SuperSearch => {
                self.focused_field = None;
                self.fire_selected_superweapon()
            }
            TextFieldId::SpawnSearch | TextFieldId::SpawnCount => {
                self.focused_field = None;
                self.arm_current_map_spawn()
            }
        }
    }

    fn activate(&mut self, target: HitTarget) -> Option<CheatPanelAction> {
        match target {
            HitTarget::CollapsedChip | HitTarget::Tools => {
                self.toggle_open();
                None
            }
            HitTarget::ViewerGifts => {
                if self.streamer.available {
                    let close = self.open && self.tab == CheatTab::Streamer;
                    if self.tab != CheatTab::Streamer {
                        self.last_cheat_tab = self.tab;
                        self.status_message.clear();
                    }
                    self.cancel_gesture();
                    self.streamer.confirm_delete = false;
                    self.tab = CheatTab::Streamer;
                    self.set_open(!close);
                }
                None
            }
            HitTarget::QuickPause(paused) => {
                self.streamer.set_paused(!paused);
                None
            }
            HitTarget::CloseButton => {
                self.set_open(false);
                None
            }
            HitTarget::TitleBar | HitTarget::TextField(_) => None,
            HitTarget::Tab(tab) => {
                if self.tab != tab {
                    self.tab = tab;
                    self.blur_focused_field();
                }
                None
            }
            HitTarget::Toggle(toggle) => Some(CheatPanelAction::ToggleFlag {
                toggle,
                money_target: self.parsed_money_add(),
            }),
            HitTarget::Button(button) => match button {
                PanelButton::Stream(button) => self.stream_button(button),
                PanelButton::MoneyAdd => {
                    let amount = self.parsed_money_add();
                    self.money_input = amount.to_string();
                    Some(CheatPanelAction::AddCredits(amount))
                }
                PanelButton::MoneySet => {
                    let amount = self.parsed_money_set();
                    self.money_input = amount.to_string();
                    Some(CheatPanelAction::SetCredits(amount))
                }
                PanelButton::MoneyQuick50k => Some(CheatPanelAction::AddCredits(50_000)),
                PanelButton::MoneyQuick500k => Some(CheatPanelAction::AddCredits(500_000)),
                PanelButton::DamageMinus => {
                    let next = self
                        .snapshot
                        .flags
                        .damage_scale
                        .max(1)
                        .saturating_sub(1)
                        .max(1);
                    self.snapshot.flags.damage_scale = next;
                    self.damage_input = next.to_string();
                    Some(CheatPanelAction::SetDamageScale(next))
                }
                PanelButton::DamagePlus => {
                    let next = (self.snapshot.flags.damage_scale.max(1) + 1).min(MAX_DAMAGE_SCALE);
                    self.snapshot.flags.damage_scale = next;
                    self.damage_input = next.to_string();
                    Some(CheatPanelAction::SetDamageScale(next))
                }
                PanelButton::DamagePreset(scale) => {
                    let clamped = scale.clamp(1, MAX_DAMAGE_SCALE);
                    self.snapshot.flags.damage_scale = clamped;
                    self.damage_input = clamped.to_string();
                    Some(CheatPanelAction::SetDamageScale(clamped))
                }
                PanelButton::HealAll => Some(CheatPanelAction::Action(TrainerAction::HealAll)),
                PanelButton::VeteranAll => Some(CheatPanelAction::Action(TrainerAction::VeteranAll)),
                PanelButton::PromoteSelected => {
                    Some(CheatPanelAction::Action(TrainerAction::PromoteSelected))
                }
                PanelButton::SuperweaponsReady => {
                    Some(CheatPanelAction::Action(TrainerAction::SuperweaponsReady))
                }
                PanelButton::RevealOnce => {
                    Some(CheatPanelAction::Action(TrainerAction::RevealMapOnce))
                }
                PanelButton::SuperGrantAll => Some(CheatPanelAction::GrantAllSuperweapons),
                PanelButton::SuperClearGranted => Some(CheatPanelAction::ClearGrantedSuperweapons),
                PanelButton::SuperSearchClear => {
                    if !self.super_search.is_empty() {
                        self.super_search.clear();
                        self.rebuild_filtered_super();
                    }
                    None
                }
                PanelButton::SuperScrollUp => {
                    self.super_scroll = self.super_scroll.saturating_sub(2);
                    None
                }
                PanelButton::SuperScrollDown => {
                    let max_scroll = self
                        .filtered_super_indices
                        .len()
                        .saturating_sub(SUPER_VISIBLE_ROWS);
                    self.super_scroll = (self.super_scroll + 2).min(max_scroll);
                    None
                }
                PanelButton::SuperScrollTrack => None,
                PanelButton::SuperRow(slot) => {
                    let list_idx = self.super_scroll + slot;
                    let &catalog_idx = self.filtered_super_indices.get(list_idx)?;
                    let id = self.super_catalog[catalog_idx].id.clone();
                    let now = Instant::now();
                    let is_double_click = self.last_super_row_click.is_some_and(|(prev, at)| {
                        prev == catalog_idx && now.saturating_duration_since(at) <= DOUBLE_CLICK_WINDOW
                    });
                    self.selected_super_id = Some(id);
                    if is_double_click {
                        self.last_super_row_click = None;
                        self.fire_selected_superweapon()
                    } else {
                        self.last_super_row_click = Some((catalog_idx, now));
                        None
                    }
                }
                PanelButton::SuperFireSelected => self.fire_selected_superweapon(),
                PanelButton::SuperGrantSelected => {
                    let entry = self.resolved_super_entry()?;
                    Some(CheatPanelAction::GrantSuperweapon {
                        sw_id: entry.id.clone(),
                    })
                }
                PanelButton::SuperRevokeSelected => {
                    let entry = self.resolved_super_entry()?;
                    Some(CheatPanelAction::RevokeSuperweapon {
                        sw_id: entry.id.clone(),
                    })
                }
                PanelButton::SpawnSearchClear => {
                    if !self.spawn_search.is_empty() {
                        self.spawn_search.clear();
                        self.rebuild_filtered_spawn();
                    }
                    None
                }
                PanelButton::SpawnFilter(filter) => {
                    self.spawn_filter = filter;
                    self.spawn_scroll = 0;
                    self.rebuild_filtered_spawn();
                    None
                }
                PanelButton::SpawnScrollUp => {
                    self.spawn_scroll = self.spawn_scroll.saturating_sub(3);
                    None
                }
                PanelButton::SpawnScrollDown => {
                    let max_scroll = self
                        .filtered_indices
                        .len()
                        .saturating_sub(SPAWN_VISIBLE_ROWS);
                    self.spawn_scroll = (self.spawn_scroll + 3).min(max_scroll);
                    None
                }
                PanelButton::SpawnScrollTrack => None,
                PanelButton::SpawnRow(slot) => {
                    let list_idx = self.spawn_scroll + slot;
                    let &catalog_idx = self.filtered_indices.get(list_idx)?;
                    let id = self.catalog[catalog_idx].id.clone();
                    let now = Instant::now();
                    let is_double_click = self.last_row_click.is_some_and(|(prev, at)| {
                        prev == catalog_idx && now.saturating_duration_since(at) <= DOUBLE_CLICK_WINDOW
                    });
                    self.selected_spawn_id = Some(id);
                    if is_double_click {
                        self.last_row_click = None;
                        self.arm_current_map_spawn()
                    } else {
                        self.last_row_click = Some((catalog_idx, now));
                        None
                    }
                }
                PanelButton::SpawnOwnerPrev => {
                    self.step_spawn_owner(-1);
                    None
                }
                PanelButton::SpawnOwnerNext => {
                    self.step_spawn_owner(1);
                    None
                }
                PanelButton::SpawnOwnerResetMe => {
                    self.selected_spawn_owner = None;
                    None
                }
                PanelButton::SpawnCountPreset(count) => {
                    self.spawn_count_input = count.clamp(1, MAX_SPAWN_COUNT).to_string();
                    None
                }
                PanelButton::SpawnClickMap => self.arm_current_map_spawn(),
                PanelButton::SpawnAtBase => {
                    let type_id = self.resolved_spawn_id()?.to_owned();
                    let count = self.parsed_spawn_count();
                    self.spawn_count_input = count.to_string();
                    let (target_house, target_label) = self.spawn_target_house_and_label();
                    Some(CheatPanelAction::SpawnAtBase {
                        type_id,
                        count,
                        target_house,
                        target_label,
                    })
                }
                PanelButton::CancelSpawn => Some(CheatPanelAction::CancelMapSpawn),
                PanelButton::AiDifficulty(slot, difficulty) => {
                    let entry = self.snapshot.ai_computers.get(slot)?;
                    Some(CheatPanelAction::SetAiDifficulty {
                        house_key: entry.house_key.clone(),
                        display_name: entry.display_name.clone(),
                        difficulty,
                    })
                }
                PanelButton::ResetAll => {
                    self.damage_input = "1".to_owned();
                    Some(CheatPanelAction::ResetAll)
                }
                PanelButton::ToggleRpc => Some(CheatPanelAction::ToggleRpc),
                PanelButton::CopyRpcToken => Some(CheatPanelAction::CopyRpcToken),
            },
        }
    }
}

fn next_field(tab: CheatTab, current: TextFieldId) -> TextFieldId {
    match tab {
        CheatTab::General => TextFieldId::MoneyAmount,
        CheatTab::Combat => TextFieldId::DamageScale,
        CheatTab::Superweapons => TextFieldId::SuperSearch,
        CheatTab::Spawn => match current {
            TextFieldId::SpawnSearch => TextFieldId::SpawnCount,
            _ => TextFieldId::SpawnSearch,
        },
        // The AI tab has no text field, so Tab keeps the current focus.
        CheatTab::Ai => current,
        CheatTab::Streamer => TextFieldId::Stream(match current {
            TextFieldId::Stream(field) => field.next(),
            _ => streamer::Field::Gift,
        }),
    }
}

/// Build the searchable superweapon catalog from the active scenario's rules
/// and CSF strings in `[SuperWeaponTypes]` list order, excluding internal
/// second-stage `PostClick` entries (e.g. Chrono Warp) and `NoEffect` entries.
pub fn build_superweapon_catalog(
    rules: &RuleSet,
    csf: Option<&CsfFile>,
) -> Vec<SuperweaponCatalogEntry> {
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for id in &rules.super_weapon_order {
        let Some(sw) = trainer_superweapon_launchable(rules, id) else {
            continue;
        };
        let key = sw.id.to_ascii_uppercase();
        if !seen.insert(key) {
            continue;
        }
        let display_name = sw
            .ui_name
            .as_deref()
            .and_then(|label| csf.and_then(|table| table.get(label)))
            .unwrap_or(sw.id.as_str())
            .to_owned();
        let search_haystack = format!(
            "{} {}",
            sw.id.to_ascii_lowercase(),
            display_name.to_ascii_lowercase()
        );
        entries.push(SuperweaponCatalogEntry {
            id: sw.id.clone(),
            display_name,
            search_haystack,
        });
    }
    // Disambiguate entries that share an identical localized display name
    // (such as retail ParaDropSpecial and AmerParaDropSpecial both using
    // "Paradrop") by appending a concise tag derived from their rules ID.
    let mut name_counts: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for entry in &entries {
        *name_counts
            .entry(entry.display_name.to_ascii_lowercase())
            .or_insert(0) += 1;
    }
    for entry in &mut entries {
        if name_counts
            .get(&entry.display_name.to_ascii_lowercase())
            .copied()
            .unwrap_or(0)
            > 1
        {
            let short = entry
                .id
                .strip_suffix("Special")
                .or_else(|| entry.id.strip_suffix("special"))
                .filter(|s| !s.is_empty())
                .unwrap_or(entry.id.as_str());
            if !short.eq_ignore_ascii_case(&entry.display_name) {
                entry.display_name = format!("{} ({short})", entry.display_name);
                entry.search_haystack = format!(
                    "{} {}",
                    entry.id.to_ascii_lowercase(),
                    entry.display_name.to_ascii_lowercase()
                );
            }
        }
    }
    entries
}

/// Build the searchable catalog from the active scenario's rules and CSF
/// strings. Lists every infantry, vehicle, ship, aircraft and building
/// registered in the active rules (including modded types and walls/upgrades)
/// that has positive strength.
pub fn build_spawn_catalog(
    rules: &RuleSet,
    csf: Option<&CsfFile>,
) -> Vec<SpawnCatalogEntry> {
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for category in [
        ObjectCategory::Vehicle,
        ObjectCategory::Infantry,
        ObjectCategory::Aircraft,
        ObjectCategory::Building,
    ] {
        for id in rules.type_array_ids(category) {
            let Some(obj) = rules.object_in_category(category, id) else {
                continue;
            };
            if obj.strength <= 0 {
                continue;
            }
            let key = obj.id.to_ascii_uppercase();
            if !seen.insert(key) {
                continue;
            }
            let display_name = obj
                .ui_name
                .as_deref()
                .and_then(|label| csf.and_then(|table| table.get(label)))
                .or(obj.name.as_deref())
                .unwrap_or(obj.id.as_str())
                .to_owned();
            let filter_cat = match category {
                ObjectCategory::Infantry => SpawnFilter::Infantry,
                ObjectCategory::Aircraft => SpawnFilter::Aircraft,
                ObjectCategory::Vehicle => {
                    if obj.naval || matches!(obj.speed_type, SpeedType::Float) {
                        SpawnFilter::Ship
                    } else {
                        SpawnFilter::Vehicle
                    }
                }
                ObjectCategory::Building => SpawnFilter::Building,
            };
            let search_haystack = format!(
                "{} {}",
                obj.id.to_ascii_lowercase(),
                display_name.to_ascii_lowercase()
            );
            entries.push(SpawnCatalogEntry {
                id: obj.id.clone(),
                display_name,
                category: filter_cat,
                search_haystack,
            });
        }
    }
    entries.sort_by(|a, b| a.id.cmp(&b.id));
    entries
}

pub fn spawn_label(count: u16, unit: &str, owner: Option<&str>) -> String {
    match owner {
        Some(name) => tr_fill(
            "VERA:CheatPlaceFor",
            &[("count", &count), ("unit", &unit), ("name", &name)],
        ),
        None => tr_fill("VERA:CheatPlace", &[("count", &count), ("unit", &unit)]),
    }
}

#[cfg(all(test, tests_app_leaf))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn sample_rules() -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(
            "\
[InfantryTypes]
0=E1
[VehicleTypes]
0=MTNK
1=SUB
[AircraftTypes]
0=ORCA
[SuperWeaponTypes]
0=NukeSpecial
1=IronCurtainSpecial
2=LightningStormSpecial
3=ChronoSphereSpecial
4=ChronoWarpSpecial
5=ForceShieldSpecial
6=GeneticMutatorSpecial
7=PsychicDominatorSpecial
8=DummySpecial
[E1]
Name=GI
Strength=125
[MTNK]
Name=Grizzly Battle Tank
Strength=300
[SUB]
Name=Typhoon Attack Sub
Strength=600
Naval=yes
SpeedType=Float
[ORCA]
Name=Harrier
Strength=150
[NukeSpecial]
Name=Nuclear Missile
Type=MultiMissile
Action=Nuke
RechargeTime=5
[IronCurtainSpecial]
Name=Iron Curtain
Type=IronCurtain
Action=IronCurtain
RechargeTime=5
[LightningStormSpecial]
Name=Lightning Storm
Type=LightningStorm
Action=LightningStorm
RechargeTime=5
[ChronoSphereSpecial]
Name=Chronosphere
Type=ChronoSphere
Action=ChronoSphere
PreClick=yes
RechargeTime=5
[ChronoWarpSpecial]
Name=Chrono Warp
Type=ChronoWarp
Action=ChronoWarp
PostClick=yes
PreDependent=ChronoSphere
RechargeTime=1
[ForceShieldSpecial]
Name=Force Shield
Type=ForceShield
Action=ForceShield
RechargeTime=3
[GeneticMutatorSpecial]
Name=Genetic Mutator
Type=GeneticConverter
Action=GeneticConverter
RechargeTime=5
[PsychicDominatorSpecial]
Name=Psychic Dominator
Type=PsychicDominator
Action=PsychicDominator
RechargeTime=5
[DummySpecial]
Name=Dummy
Type=NoEffect
Action=None
RechargeTime=1
",
        ))
        .unwrap()
    }

    fn sample_houses() -> Vec<SpawnHouseEntry> {
        vec![
            SpawnHouseEntry {
                house_key: "Allies".to_owned(),
                display_name: "Me (America)".to_owned(),
                color_rgb: [64, 144, 255],
                is_local: true,
            },
            SpawnHouseEntry {
                house_key: "Soviet".to_owned(),
                display_name: "AI: Russia".to_owned(),
                color_rgb: [232, 48, 48],
                is_local: false,
            },
            SpawnHouseEntry {
                house_key: "Neutral".to_owned(),
                display_name: "Neutral".to_owned(),
                color_rgb: [200, 200, 200],
                is_local: false,
            },
        ]
    }

    fn open_state() -> CheatPanelState {
        let mut state = CheatPanelState::new();
        state.set_admitted(true);
        state.ensure_catalog(&sample_rules(), None);
        state.sync_snapshot(CheatPanelSnapshot {
            houses: sample_houses(),
            ..Default::default()
        });
        state.set_open(true);
        state
    }

    #[test]
    fn collapsed_chip_click_opens_panel_and_close_button_closes_it() {
        let mut state = CheatPanelState::new();
        state.set_admitted(true);
        let chip = state.layout().collapsed_chip;
        let cx = chip.x + chip.w * 0.5;
        let cy = chip.y + chip.h * 0.5;
        assert_eq!(
            state.pointer_button(cx, cy, MouseButton::Left, true),
            (true, None)
        );
        assert_eq!(
            state.pointer_button(cx, cy, MouseButton::Left, false),
            (true, None)
        );
        assert!(state.is_open());

        let close = state.layout().close_btn;
        let bx = close.x + close.w * 0.5;
        let by = close.y + close.h * 0.5;
        assert_eq!(
            state.pointer_button(bx, by, MouseButton::Left, true),
            (true, None)
        );
        assert_eq!(
            state.pointer_button(bx, by, MouseButton::Left, false),
            (true, None)
        );
        assert!(!state.is_open());
    }

    #[test]
    fn general_tab_toggles_and_money_typing_emit_actions() {
        let mut state = open_state();
        let layout = state.layout();
        // Focus money field, clear it, type 25000, hit Enter.
        let mf = layout.money_field;
        state.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, false);
        assert_eq!(state.data.focused_field, Some(TextFieldId::MoneyAmount));
        state.key_press(&Key::Named(NamedKey::Delete), None, false);
        state.insert_text("25a000");
        assert_eq!(state.data.money_input, "25000");
        let (consumed, action) = state.key_press(&Key::Named(NamedKey::Enter), None, false);
        assert!(consumed);
        assert_eq!(action, Some(CheatPanelAction::AddCredits(25_000)));

        // Toggle Instant Build card.
        let (_, ib_rect) = layout
            .general_toggles
            .iter()
            .find(|(t, _)| *t == CheatToggle::InstantBuild)
            .copied()
            .unwrap();
        state.pointer_button(ib_rect.x + 8.0, ib_rect.y + 8.0, MouseButton::Left, true);
        let (consumed, action) =
            state.pointer_button(ib_rect.x + 8.0, ib_rect.y + 8.0, MouseButton::Left, false);
        assert!(consumed);
        assert_eq!(
            action,
            Some(CheatPanelAction::ToggleFlag {
                toggle: CheatToggle::InstantBuild,
                money_target: 25_000,
            })
        );
    }

    #[test]
    fn rpc_exit_discards_queued_and_held_clicks_without_restarting() {
        if !crate::app::cheat_rpc::SUPPORTED {
            return;
        }
        let mut state = open_state();
        let mut snapshot = state.snapshot().clone();
        snapshot.rpc_endpoint = Some((std::net::Ipv4Addr::LOCALHOST, 12345).into());
        state.sync_snapshot(snapshot.clone());
        let layout = state.layout();
        let toggle = layout.rpc_toggle_btn;
        state.queue_action(CheatPanelAction::AddCredits(100));
        for rect in [toggle, layout.rpc_copy_btn] {
            let (x, y) = (rect.x + 4.0, rect.y + 4.0);
            state.pointer_button(x, y, MouseButton::Left, true);
            let (_, action) = state.pointer_button(x, y, MouseButton::Left, false);
            state.queue_action(action.unwrap());
        }

        let (x, y) = (toggle.x + 4.0, toggle.y + 4.0);
        state.pointer_button(x, y, MouseButton::Left, true);
        snapshot.rpc_endpoint = None;
        state.sync_snapshot(snapshot);
        assert_eq!(state.take_pending_actions(), [CheatPanelAction::AddCredits(100)]);
        assert_eq!(state.pointer_button(x, y, MouseButton::Left, false), (true, None));

        // A fresh click on Start still works.
        state.pointer_button(x, y, MouseButton::Left, true);
        assert_eq!(
            state.pointer_button(x, y, MouseButton::Left, false),
            (true, Some(CheatPanelAction::ToggleRpc))
        );
    }

    #[test]
    fn rpc_copy_requires_a_running_listener_and_an_explicit_click() {
        if !crate::app::cheat_rpc::SUPPORTED {
            return;
        }
        let mut state = open_state();
        let layout = state.layout();
        let copy = layout.rpc_copy_btn;
        let x = copy.x + 4.0;
        let y = copy.y + 4.0;
        assert_ne!(state.data.hit_test(x, y), Some(HitTarget::Button(PanelButton::CopyRpcToken)));
        let mut snapshot = state.snapshot().clone();
        snapshot.rpc_endpoint = Some((std::net::Ipv4Addr::LOCALHOST, 12345).into());
        state.sync_snapshot(snapshot);
        assert_eq!(state.data.hit_test(x, y), Some(HitTarget::Button(PanelButton::CopyRpcToken)));
        let (_, pressed) = state.pointer_button(x, y, MouseButton::Left, true);
        assert_eq!(pressed, None);
        let (_, released) = state.pointer_button(x, y, MouseButton::Left, false);
        assert_eq!(released, Some(CheatPanelAction::CopyRpcToken));
    }

    #[test]
    fn spawn_tab_filters_owner_selector_2000_cap_and_spawn_actions() {
        let mut state = open_state();
        assert_eq!(state.data.catalog.len(), 4);
        // Switch to Spawn tab.
        let spawn_tab = state.layout().tabs[3].1;
        state.pointer_button(spawn_tab.x + 5.0, spawn_tab.y + 5.0, MouseButton::Left, true);
        state.pointer_button(spawn_tab.x + 5.0, spawn_tab.y + 5.0, MouseButton::Left, false);
        assert_eq!(state.data.tab, CheatTab::Spawn);

        // Filter to Naval.
        let ship_btn = state
            .layout()
            .spawn_filters
            .iter()
            .find(|(f, _)| *f == SpawnFilter::Ship)
            .unwrap()
            .1;
        state.pointer_button(ship_btn.x + 4.0, ship_btn.y + 4.0, MouseButton::Left, true);
        state.pointer_button(ship_btn.x + 4.0, ship_btn.y + 4.0, MouseButton::Left, false);
        assert_eq!(state.data.filtered_indices.len(), 1);
        assert_eq!(state.data.resolved_spawn_id(), Some("SUB"));

        // Switch back to All, search "grizz", pick 2000 preset, select AI: Russia as recipient.
        let all_btn = state.layout().spawn_filters[0].1;
        state.pointer_button(all_btn.x + 4.0, all_btn.y + 4.0, MouseButton::Left, true);
        state.pointer_button(all_btn.x + 4.0, all_btn.y + 4.0, MouseButton::Left, false);
        let sf = state.layout().spawn_search_field;
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, false);
        state.insert_text("grizz");
        assert_eq!(state.data.resolved_spawn_id(), Some("MTNK"));

        // Click 2000 count preset.
        let preset_2000 = state.layout().spawn_count_presets[5].1;
        state.pointer_button(
            preset_2000.x + 4.0,
            preset_2000.y + 4.0,
            MouseButton::Left,
            true,
        );
        state.pointer_button(
            preset_2000.x + 4.0,
            preset_2000.y + 4.0,
            MouseButton::Left,
            false,
        );
        assert_eq!(state.data.parsed_spawn_count(), 2_000);

        // Click next owner -> Soviet ("AI: Russia").
        let next_owner = state.layout().spawn_owner_next_btn;
        state.pointer_button(
            next_owner.x + 4.0,
            next_owner.y + 4.0,
            MouseButton::Left,
            true,
        );
        state.pointer_button(
            next_owner.x + 4.0,
            next_owner.y + 4.0,
            MouseButton::Left,
            false,
        );

        let base_btn = state.layout().spawn_at_base_btn;
        state.pointer_button(base_btn.x + 4.0, base_btn.y + 4.0, MouseButton::Left, true);
        let (consumed, action) =
            state.pointer_button(base_btn.x + 4.0, base_btn.y + 4.0, MouseButton::Left, false);
        assert!(consumed);
        assert_eq!(
            action,
            Some(CheatPanelAction::SpawnAtBase {
                type_id: "MTNK".to_owned(),
                count: 2_000,
                target_house: Some("Soviet".to_owned()),
                target_label: Some("AI: Russia".to_owned()),
            })
        );

        // Click "Me" resets owner back to local player, and Clear wipes search.
        let me_btn = state.layout().spawn_owner_me_btn;
        state.pointer_button(me_btn.x + 4.0, me_btn.y + 4.0, MouseButton::Left, true);
        state.pointer_button(me_btn.x + 4.0, me_btn.y + 4.0, MouseButton::Left, false);
        assert!(state.data.selected_spawn_owner.is_none());

        let clear_btn = state.layout().spawn_search_clear_btn;
        state.pointer_button(clear_btn.x + 4.0, clear_btn.y + 4.0, MouseButton::Left, true);
        state.pointer_button(clear_btn.x + 4.0, clear_btn.y + 4.0, MouseButton::Left, false);
        assert!(state.data.spawn_search.is_empty());
        assert_eq!(state.data.filtered_indices.len(), 4);
    }

    #[test]
    fn ai_tab_click_emits_set_ai_difficulty_for_the_row_house() {
        let mut state = open_state();
        let mut snap = state.snapshot().clone();
        snap.ai_computers = vec![
            AiComputerEntry {
                house_key: "Soviet".to_owned(),
                display_name: "AI #1 (Russia)".to_owned(),
                color_rgb: [232, 48, 48],
                difficulty: HouseDifficulty::Normal,
            },
            AiComputerEntry {
                house_key: "Yuri".to_owned(),
                display_name: "AI #2 (Yuri)".to_owned(),
                color_rgb: [160, 32, 160],
                difficulty: HouseDifficulty::Easy,
            },
        ];
        state.sync_snapshot(snap);

        // The AI tab is the last tab, index 4.
        let ai_tab = state.layout().tabs[4].1;
        state.pointer_button(ai_tab.x + 4.0, ai_tab.y + 4.0, MouseButton::Left, true);
        state.pointer_button(ai_tab.x + 4.0, ai_tab.y + 4.0, MouseButton::Left, false);
        assert_eq!(state.active_tab(), CheatTab::Ai);

        // Row 1 is Yuri; index 2 of AI_DIFFICULTY_ORDER is Hard.
        let hard = state.layout().ai_difficulty_btns[1][2];
        state.pointer_button(hard.x + 4.0, hard.y + 4.0, MouseButton::Left, true);
        let (consumed, action) =
            state.pointer_button(hard.x + 4.0, hard.y + 4.0, MouseButton::Left, false);
        assert!(consumed);
        assert_eq!(
            action,
            Some(CheatPanelAction::SetAiDifficulty {
                house_key: "Yuri".to_owned(),
                display_name: "AI #2 (Yuri)".to_owned(),
                difficulty: HouseDifficulty::Hard,
            })
        );

        // Render the AI tab once to cover the drawing branch.
        let font = crate::render::bit_font::tests::make_vector_test_font();
        assert!(view::rebuild_for_test(&mut state, &font));

        // A row without a computer must not hit a button; that would emit an
        // action for a row that does not exist.
        let empty = state.layout().ai_difficulty_btns[2][0];
        assert!(state.data.hit_test(empty.x + 4.0, empty.y + 4.0).is_none());
    }

    #[test]
    fn escape_unfocuses_text_field_before_closing_panel() {
        let mut state = open_state();
        state.data.focused_field = Some(TextFieldId::MoneyAmount);
        assert!(state.key_escape());
        assert!(state.is_open());
        assert!(state.data.focused_field.is_none());
        assert!(state.key_escape());
        assert!(!state.is_open());
    }

    #[test]
    fn unadmitted_panel_ignores_all_input_and_stays_hidden() {
        let mut state = CheatPanelState::new();
        assert!(!state.toggle_open());
        let chip = state.layout().collapsed_chip;
        assert_eq!(
            state.pointer_button(chip.x + 4.0, chip.y + 4.0, MouseButton::Left, true),
            (false, None)
        );
        assert!(!state.key_escape());
    }

    #[test]
    fn layout_never_overlaps_across_resolutions_scales_and_letterbox() {
        let cases = [
            (
                [640.0, 480.0],
                PanelRect::new(0.0, 0.0, 640.0, 480.0),
                PanelRect::new(0.0, 0.0, 472.0, 480.0),
                1.0,
            ),
            (
                [1280.0, 720.0],
                PanelRect::new(0.0, 0.0, 1280.0, 720.0),
                PanelRect::new(0.0, 0.0, 960.0, 720.0),
                2.0,
            ),
            (
                [1920.0, 1080.0],
                PanelRect::new(0.0, 0.0, 1920.0, 1080.0),
                PanelRect::new(0.0, 0.0, 1600.0, 1080.0),
                1.5,
            ),
            (
                [1920.0, 1080.0],
                PanelRect::new(240.0, 40.0, 1440.0, 1000.0),
                PanelRect::new(240.0, 40.0, 1200.0, 1000.0),
                2.0,
            ),
        ];
        for (window_size, frame_bounds, viewport, scale) in cases {
            for prompt in [
                None,
                Some("CLICK MAP: 2000x MTNK -> AI: Russia (Right-click/Esc cancels)".to_owned()),
            ] {
                let mut state = open_state();
                state.sync_snapshot(CheatPanelSnapshot {
                    active_spawn_prompt: prompt.clone(),
                    viewport,
                    frame_bounds,
                    window_size,
                    scale,
                    houses: sample_houses(),
                    ..Default::default()
                });
                for override_pos in [
                    None,
                    Some([-200.0, -50.0]),
                    Some([window_size[0] + 200.0, window_size[1] + 200.0]),
                ] {
                    state.data.pos_override = override_pos;
                    let l = state.layout();
                    if override_pos.is_none() {
                        assert!(
                            l.panel.x >= frame_bounds.x
                                && l.panel.y >= frame_bounds.y
                                && l.panel.right() <= frame_bounds.right() + 0.01
                                && l.panel.bottom() <= frame_bounds.bottom() + 0.01,
                            "default panel {:?} escaped frame {:?}",
                            l.panel,
                            frame_bounds
                        );
                    } else {
                        // Freely dragged panel always keeps a grabbable portion of
                        // its title bar inside `frame_bounds`.
                        let visible_x0 = l.title_bar.x.max(frame_bounds.x);
                        let visible_x1 = l.title_bar.right().min(frame_bounds.right());
                        assert!(
                            visible_x1 - visible_x0 >= 80.0 * l.scale
                                && l.title_bar.y >= frame_bounds.y
                                && l.title_bar.bottom() <= frame_bounds.bottom() + 0.01,
                            "dragged title bar {:?} lost outside frame {:?}",
                            l.title_bar,
                            frame_bounds
                        );
                    }
                    assert!(
                        l.collapsed_chip.x >= frame_bounds.x
                            && l.collapsed_chip.y >= frame_bounds.y
                            && l.collapsed_chip.right() <= frame_bounds.right() + 0.01
                            && l.collapsed_chip.bottom() <= frame_bounds.bottom() + 0.01,
                        "chip {:?} escaped frame {:?}",
                        l.collapsed_chip,
                        frame_bounds
                    );
                    let bottom_limit = if prompt.is_some() {
                        assert!(
                            l.spawn_banner.bottom() <= l.footer.y + 0.01,
                            "banner {:?} overlaps footer {:?}",
                            l.spawn_banner,
                            l.footer
                        );
                        l.spawn_banner.y
                    } else {
                        l.footer.y
                    };
                    assert!(
                        l.toggles_group.bottom() <= bottom_limit + 0.01,
                        "general toggles group {:?} overlaps bottom limit {}",
                        l.toggles_group,
                        bottom_limit
                    );
                    assert!(
                        l.general_toggles[7].1.bottom() <= l.toggles_group.bottom() + 0.01,
                        "general toggles overflow group"
                    );
                    if crate::app::cheat_rpc::SUPPORTED {
                        assert!(l.rpc_group.bottom() <= bottom_limit + 0.01);
                        assert!(l.rpc_group.y >= l.toggles_group.bottom());
                        assert!(l.rpc_toggle_btn.right() <= l.rpc_copy_btn.x);
                        assert!(l.rpc_copy_btn.right() <= l.rpc_endpoint_text.x);
                        assert!(l.rpc_endpoint_text.right() <= l.rpc_group.right());
                    }
                    assert!(
                        l.actions_group.bottom() <= bottom_limit + 0.01,
                        "combat actions group overlaps bottom limit"
                    );
                    assert!(
                        l.combat_godmode_card.bottom() <= l.actions_group.bottom() + 0.01,
                        "combat action buttons overflow group"
                    );
                    assert!(
                        l.super_fire_btn.bottom() <= bottom_limit + 0.01,
                        "superweapons launch bar {:?} overlaps bottom limit {}",
                        l.super_fire_btn,
                        bottom_limit
                    );
                    assert!(l.super_clear_btn.right() <= l.super_controls_group.right() + 0.01);
                    assert!(l.super_revoke_btn.right() <= l.panel.right() + 0.01);
                    assert!(l.tabs[4].1.right() <= l.panel.right() + 0.01);
                    assert!(
                        l.spawn_click_map_btn.bottom() <= bottom_limit + 0.01,
                        "spawn buttons {:?} overlap bottom limit {}",
                        l.spawn_click_map_btn,
                        bottom_limit
                    );
                    assert!(l.money_500k_btn.right() <= l.money_group.right() + 0.01);
                    assert!(l.damage_presets[5].1.right() <= l.damage_group.right() + 0.01);
                    assert!(l.spawn_owner_me_btn.right() <= l.panel.right() + 0.01);
                    assert!(l.spawn_count_presets[5].1.right() <= l.panel.right() + 0.01);
                    assert!(l.spawn_at_base_btn.right() <= l.panel.right() + 0.01);
                    assert!(
                        l.ai_group.bottom() <= bottom_limit + 0.01,
                        "AI group {:?} overlaps bottom limit {}",
                        l.ai_group,
                        bottom_limit
                    );
                    assert!(
                        l.ai_rows[AI_VISIBLE_ROWS - 1].bottom() <= l.ai_group.bottom() + 0.01,
                        "AI rows overflow group"
                    );
                    assert!(
                        l.ai_difficulty_btns[AI_VISIBLE_ROWS - 1][2].right()
                            <= l.panel.right() + 0.01
                    );
                }
            }
        }
    }

    #[test]
    fn view_invalidates_on_atlas_generation_and_noto_change() {
        let mut state = open_state();
        let mut font_a = crate::render::bit_font::tests::make_vector_test_font();
        assert!(view::rebuild_for_test(&mut state, &font_a));
        assert!(!view::rebuild_for_test(&mut state, &font_a));

        font_a.set_noto(true);
        assert!(view::rebuild_for_test(&mut state, &font_a));
        assert!(!view::rebuild_for_test(&mut state, &font_a));

        // Switching faction theme invalidates the view too.
        let mut snap = state.snapshot().clone();
        snap.theme = CheatPanelTheme::Yuri;
        state.sync_snapshot(snap);
        assert!(view::rebuild_for_test(&mut state, &font_a));
        assert!(!view::rebuild_for_test(&mut state, &font_a));

        // A freshly constructed BitFont (as after graphics recovery / atlas reset)
        // carries a distinct atlas epoch and forces a rebuild.
        let mut font_b = crate::render::bit_font::tests::make_vector_test_font();
        font_b.set_noto(true);
        assert!(!std::sync::Weak::ptr_eq(
            &font_a.atlas_epoch(),
            &font_b.atlas_epoch()
        ));
        assert!(view::rebuild_for_test(&mut state, &font_b));
        assert!(!view::rebuild_for_test(&mut state, &font_b));
    }

    #[test]
    fn pointer_capture_preserves_external_drags_and_consumes_panel_owned_releases() {
        let mut state = open_state();
        let l = state.layout();
        let inside_x = l.panel.x + 2.0;
        let inside_y = l.panel.y + l.panel.h * 0.5;
        let outside_x = l.panel.x - 40.0;
        let outside_y = l.panel.y + 40.0;

        // Hovering over the panel does NOT hijack pointer motion (only title drag does).
        assert!(!state.pointer_moved(inside_x, inside_y));

        // Releasing an external battlefield left or right drag over the panel
        // is NOT consumed so the battlefield can finish the drag/pan.
        assert_eq!(
            state.pointer_button(inside_x, inside_y, MouseButton::Left, false),
            (false, None)
        );
        assert_eq!(
            state.pointer_button(inside_x, inside_y, MouseButton::Right, false),
            (false, None)
        );

        // Pressing empty panel interior consumes both press and outside release.
        assert_eq!(
            state.pointer_button(inside_x, inside_y, MouseButton::Left, true),
            (true, None)
        );
        assert_eq!(
            state.pointer_button(outside_x, outside_y, MouseButton::Left, false),
            (true, None)
        );

        // Pressing right button inside panel consumes outside release too.
        assert_eq!(
            state.pointer_button(inside_x, inside_y, MouseButton::Right, true),
            (true, None)
        );
        assert_eq!(
            state.pointer_button(outside_x, outside_y, MouseButton::Right, false),
            (true, None)
        );

        // Title-bar drag owns pointer_moved until release or cancel_gesture.
        let tb = l.title_bar;
        assert_eq!(
            state.pointer_button(tb.x + 12.0, tb.y + 10.0, MouseButton::Left, true),
            (true, None)
        );
        assert!(state.is_dragging());
        assert!(state.pointer_moved(tb.x + 24.0, tb.y + 20.0));
        state.cancel_gesture();
        assert!(!state.is_dragging());
        assert!(!state.pointer_moved(tb.x + 30.0, tb.y + 20.0));
        assert_eq!(
            state.pointer_button(tb.x + 30.0, tb.y + 20.0, MouseButton::Left, false),
            (false, None)
        );

        // Grabbing empty panel background/frame also moves the console freely.
        let before = state.layout().panel;
        assert_eq!(
            state.pointer_button(before.x + 3.0, before.y + before.h * 0.5, MouseButton::Left, true),
            (true, None)
        );
        assert!(state.is_dragging());
        assert!(state.pointer_moved(before.x - 47.0, before.y + before.h * 0.5 + 35.0));
        let moved = state.layout().panel;
        assert!((moved.x - (before.x - 50.0)).abs() < 0.5);
        assert!((moved.y - (before.y + 35.0)).abs() < 0.5);
        assert_eq!(
            state.pointer_button(before.x - 47.0, before.y + before.h * 0.5 + 35.0, MouseButton::Left, false),
            (true, None)
        );
        assert!(!state.is_dragging());

        // Collapsed [CHEATS] chip can also be dragged freely without opening it.
        state.set_open(false);
        let chip = state.layout().collapsed_chip;
        assert_eq!(
            state.pointer_button(chip.x + 10.0, chip.y + 10.0, MouseButton::Left, true),
            (true, None)
        );
        assert!(state.pointer_moved(chip.x - 80.0, chip.y + 60.0));
        assert!(state.is_dragging());
        assert_eq!(
            state.pointer_button(chip.x - 80.0, chip.y + 60.0, MouseButton::Left, false),
            (true, None)
        );
        assert!(!state.is_open());
        let chip_after = state.layout().collapsed_chip;
        assert!((chip_after.x - (chip.x - 90.0)).abs() < 0.5);
        assert!((chip_after.y - (chip.y + 50.0)).abs() < 0.5);
    }

    #[test]
    fn money_set_zero_damage_blur_and_reset_for_new_match() {
        let mut state = open_state();
        let l = state.layout();
        // Type "0" in MoneyAmount and click Set -> emits SetCredits(0).
        let mf = l.money_field;
        state.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, false);
        state.key_press(&Key::Named(NamedKey::Delete), None, false);
        state.insert_text("0");
        let set_btn = l.money_set_btn;
        state.pointer_button(set_btn.x + 4.0, set_btn.y + 4.0, MouseButton::Left, true);
        let (consumed, action) =
            state.pointer_button(set_btn.x + 4.0, set_btn.y + 4.0, MouseButton::Left, false);
        assert!(consumed);
        assert_eq!(action, Some(CheatPanelAction::SetCredits(0)));
        assert_eq!(state.data.money_input, "0");

        // Switch to Combat, type "99" in DamageScale, blur without Enter -> reverts to "1".
        let combat_tab = l.tabs[1].1;
        state.pointer_button(combat_tab.x + 4.0, combat_tab.y + 4.0, MouseButton::Left, true);
        state.pointer_button(combat_tab.x + 4.0, combat_tab.y + 4.0, MouseButton::Left, false);
        let df = state.layout().damage_field;
        state.pointer_button(df.x + 4.0, df.y + 4.0, MouseButton::Left, true);
        state.pointer_button(df.x + 4.0, df.y + 4.0, MouseButton::Left, false);
        state.key_press(&Key::Named(NamedKey::Delete), None, false);
        state.insert_text("99");
        assert_eq!(state.data.damage_input, "99");
        assert!(state.key_escape());
        assert_eq!(state.data.damage_input, "1");

        // Submit "5" with Enter -> emits SetDamageScale(5) and persists after blur.
        state.pointer_button(df.x + 4.0, df.y + 4.0, MouseButton::Left, true);
        state.pointer_button(df.x + 4.0, df.y + 4.0, MouseButton::Left, false);
        state.key_press(&Key::Named(NamedKey::Delete), None, false);
        state.insert_text("5");
        let (_, action) = state.key_press(&Key::Named(NamedKey::Enter), None, false);
        assert_eq!(action, Some(CheatPanelAction::SetDamageScale(5)));
        state.cancel_gesture();
        assert_eq!(state.data.damage_input, "5");

        // reset_for_new_match clears all user inputs, queued actions, owner, and filters.
        state.queue_action(CheatPanelAction::ResetAll);
        state.data.spawn_search = "ZEP".to_owned();
        state.data.spawn_count_input = "2000".to_owned();
        state.data.spawn_filter = SpawnFilter::Aircraft;
        state.data.selected_spawn_owner = Some("Soviet".to_owned());
        state.reset_for_new_match();
        assert_eq!(state.data.money_input, "50000");
        assert_eq!(state.data.damage_input, "1");
        assert_eq!(state.data.spawn_search, "");
        assert_eq!(state.data.spawn_count_input, "10");
        assert_eq!(state.data.spawn_filter, SpawnFilter::All);
        assert!(state.data.selected_spawn_owner.is_none());
        assert!(!state.has_pending_actions());
    }

    #[test]
    fn focused_field_rect_and_ime_state_track_active_tab_and_field() {
        let mut state = open_state();
        assert!(state.focused_field_rect().is_none());
        assert!(state.focused_field_ime_state().is_none());

        let mf = state.layout().money_field;
        state.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(mf.x + 4.0, mf.y + 4.0, MouseButton::Left, false);
        assert_eq!(state.focused_field_rect(), Some(mf));
        assert_eq!(state.focused_field_ime_state(), Some(("50000", 5, true)));
        state.backspace_focused();
        assert_eq!(state.focused_field_ime_state(), Some(("5000", 4, true)));

        let spawn_tab = state.layout().tabs[3].1;
        state.pointer_button(spawn_tab.x + 4.0, spawn_tab.y + 4.0, MouseButton::Left, true);
        state.pointer_button(spawn_tab.x + 4.0, spawn_tab.y + 4.0, MouseButton::Left, false);
        assert!(state.focused_field_rect().is_none());
        let sf = state.layout().spawn_search_field;
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, false);
        state.insert_text("MTNK");
        assert_eq!(state.focused_field_rect(), Some(sf));
        assert_eq!(state.focused_field_ime_state(), Some(("MTNK", 4, false)));
    }

    #[test]
    fn spawn_search_exact_id_yields_to_explicit_row_click_and_filter() {
        let mut state = open_state();
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n0=ADOG\n1=DOG\n[VehicleTypes]\n0=MTNK\n\
             [ADOG]\nName=Attack Dog\nStrength=100\n\
             [DOG]\nName=Attack Dog\nStrength=100\n\
             [MTNK]\nName=Grizzly Tank\nStrength=300\n",
        ))
        .unwrap();
        state.ensure_catalog(&rules, None);

        // Open Spawn tab, search "dog" -> both ADOG and DOG match, exact ID "DOG" is initial default.
        let spawn_tab = state.layout().tabs[3].1;
        state.pointer_button(spawn_tab.x + 4.0, spawn_tab.y + 4.0, MouseButton::Left, true);
        state.pointer_button(spawn_tab.x + 4.0, spawn_tab.y + 4.0, MouseButton::Left, false);
        let sf = state.layout().spawn_search_field;
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, false);
        state.insert_text("dog");
        assert_eq!(state.data.filtered_indices.len(), 2);
        assert_eq!(state.data.resolved_spawn_id(), Some("DOG"));

        // Clicking row 0 ("ADOG") MUST override the search text's exact match on "DOG".
        let row0 = state.layout().spawn_rows[0];
        assert_eq!(
            state.data.catalog[state.data.filtered_indices[0]].id,
            "ADOG"
        );
        state.pointer_button(row0.x + 6.0, row0.y + 6.0, MouseButton::Left, true);
        state.pointer_button(row0.x + 6.0, row0.y + 6.0, MouseButton::Left, false);
        assert_eq!(state.data.resolved_spawn_id(), Some("ADOG"));

        let spawn_btn = state.layout().spawn_click_map_btn;
        state.pointer_button(spawn_btn.x + 6.0, spawn_btn.y + 6.0, MouseButton::Left, true);
        let (_, action) =
            state.pointer_button(spawn_btn.x + 6.0, spawn_btn.y + 6.0, MouseButton::Left, false);
        assert_eq!(
            action,
            Some(CheatPanelAction::ArmMapSpawn {
                type_id: "ADOG".to_owned(),
                count: 10,
                target_house: None,
                target_label: None,
            })
        );

        // Switching filter to Vehicles with "dog" still typed yields zero vehicle matches
        // rather than silently hijacking via an unrelated row.
        let veh_btn = state
            .layout()
            .spawn_filters
            .iter()
            .find(|(f, _)| *f == SpawnFilter::Vehicle)
            .unwrap()
            .1;
        state.pointer_button(veh_btn.x + 4.0, veh_btn.y + 4.0, MouseButton::Left, true);
        state.pointer_button(veh_btn.x + 4.0, veh_btn.y + 4.0, MouseButton::Left, false);
        assert!(state.data.filtered_indices.is_empty());
    }

    #[test]
    fn title_bar_double_click_resets_but_quick_drag_regrab_does_not() {
        let mut state = open_state();
        let default_panel = state.layout().panel;
        let tb = state.layout().title_bar;

        // Drag the title bar significantly, release, then immediately re-grab within 420ms.
        state.pointer_button(tb.x + 20.0, tb.y + 10.0, MouseButton::Left, true);
        assert!(state.pointer_moved(tb.x - 100.0, tb.y + 60.0));
        let dragged_panel = state.layout().panel;
        assert!((dragged_panel.x - (default_panel.x - 120.0)).abs() < 1.0);
        state.pointer_button(tb.x - 100.0, tb.y + 60.0, MouseButton::Left, false);

        // Immediate re-grab on the moved title bar must NOT falsely reset to default.
        let tb2 = state.layout().title_bar;
        state.pointer_button(tb2.x + 20.0, tb2.y + 10.0, MouseButton::Left, true);
        assert!(state.data.pos_override.is_some());
        assert!(state.data.dragging.is_some());
        state.pointer_button(tb2.x + 20.0, tb2.y + 10.0, MouseButton::Left, false);

        // A true stationary double-click on the title bar resets back to default position.
        state.pointer_button(tb2.x + 20.0, tb2.y + 10.0, MouseButton::Left, true);
        state.pointer_button(tb2.x + 20.0, tb2.y + 10.0, MouseButton::Left, false);
        assert!(state.data.pos_override.is_none());
        assert!((state.layout().panel.x - default_panel.x).abs() < 0.5);
    }

    #[test]
    fn clamped_drag_non_left_capture_banner_flip_and_collapsed_snapshot_stability() {
        let mut state = open_state();
        let tb = state.layout().title_bar;

        // Dragging way past the right/bottom edge stores a clamped override and stops
        // bumping revision on further overshoot moves.
        state.pointer_button(tb.x + 20.0, tb.y + 10.0, MouseButton::Left, true);
        assert!(state.pointer_moved(4000.0, 4000.0));
        let clamped_panel = state.layout().panel;
        assert_eq!(
            state.data.pos_override,
            Some([clamped_panel.x, clamped_panel.y])
        );
        let rev_at_edge = state.revision();
        assert!(state.pointer_moved(4500.0, 4500.0));
        assert_eq!(state.revision(), rev_at_edge);

        // Non-left button presses outside the panel while dragging are consumed (no camera pan).
        assert_eq!(
            state.pointer_button(5.0, 5.0, MouseButton::Right, true),
            (true, None)
        );
        assert_eq!(
            state.pointer_button(5.0, 5.0, MouseButton::Right, false),
            (true, None)
        );
        state.pointer_button(4500.0, 4500.0, MouseButton::Left, false);

        // Dragging the Spawn scrollbar track scrolls the list without activating title drag.
        let mut ini = String::from("[InfantryTypes]\n");
        for i in 0..20 {
            ini.push_str(&format!("{i}=U{i:02}\n"));
        }
        for i in 0..20 {
            ini.push_str(&format!("[U{i:02}]\nName=Unit {i:02}\nStrength=100\n"));
        }
        let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(&ini)).unwrap();
        state.ensure_catalog(&rules, None);
        state.data.pos_override = None;
        let spawn_tab = state.layout().tabs[3].1;
        state.pointer_button(spawn_tab.x + 4.0, spawn_tab.y + 4.0, MouseButton::Left, true);
        state.pointer_button(spawn_tab.x + 4.0, spawn_tab.y + 4.0, MouseButton::Left, false);
        let track = state.layout().spawn_scroll_track;
        state.pointer_button(
            track.x + track.w * 0.5,
            track.y + track.h * 0.9,
            MouseButton::Left,
            true,
        );
        assert!(state.is_dragging());
        assert!(state.data.dragging.is_none());
        assert!(state.data.spawn_scroll > 0);
        state.pointer_button(
            track.x + track.w * 0.5,
            track.y + track.h * 0.9,
            MouseButton::Left,
            false,
        );

        // Collapsed chip dragged to bottom edge flips the armed spawn banner above the chip.
        state.set_open(false);
        let mut snap = state.snapshot().clone();
        snap.active_spawn_prompt = Some("CLICK MAP: 10x MTNK".to_owned());
        state.sync_snapshot(snap);
        let chip = state.layout().collapsed_chip;
        state.pointer_button(chip.x + 8.0, chip.y + 8.0, MouseButton::Left, true);
        assert!(state.pointer_moved(20.0, 2000.0));
        state.pointer_button(20.0, 2000.0, MouseButton::Left, false);
        let l = state.layout();
        assert!(
            l.collapsed_banner.bottom() <= l.collapsed_chip.y + 0.5,
            "banner {:?} should flip above chip {:?} near bottom edge",
            l.collapsed_banner,
            l.collapsed_chip
        );
        assert!(l.collapsed_banner.x >= 4.0 && l.collapsed_banner.w >= 300.0);

        // Repeated sync_collapsed_snapshot with unchanged chip fields keeps revision steady.
        let s = state.snapshot().clone();
        let rev_before = state.revision();
        state.sync_collapsed_snapshot(
            s.theme,
            s.flags,
            s.active_spawn_prompt.clone(),
            s.viewport,
            s.frame_bounds,
            s.window_size,
            s.scale,
        );
        assert_eq!(state.revision(), rev_before);
    }

    #[test]
    fn superweapons_tab_search_scroll_double_click_fire_and_grant_revoke() {
        let mut state = open_state();
        // 7 launchable superweapons (ChronoWarpSpecial PostClick and DummySpecial NoEffect excluded).
        assert_eq!(state.data.super_catalog.len(), 7);
        assert!(
            state
                .data
                .super_catalog
                .iter()
                .all(|e| e.id != "ChronoWarpSpecial" && e.id != "DummySpecial")
        );

        // Switch to Superweapons tab (tabs[2]).
        let sw_tab = state.layout().tabs[2].1;
        state.pointer_button(sw_tab.x + 4.0, sw_tab.y + 4.0, MouseButton::Left, true);
        state.pointer_button(sw_tab.x + 4.0, sw_tab.y + 4.0, MouseButton::Left, false);
        assert_eq!(state.active_tab(), CheatTab::Superweapons);

        // Toggle Instant SW Recharge card.
        let toggle = state.layout().super_instant_toggle;
        state.pointer_button(toggle.x + 8.0, toggle.y + 8.0, MouseButton::Left, true);
        let (_, action) =
            state.pointer_button(toggle.x + 8.0, toggle.y + 8.0, MouseButton::Left, false);
        assert_eq!(
            action,
            Some(CheatPanelAction::ToggleFlag {
                toggle: CheatToggle::InstantSuperweapons,
                money_target: 50_000,
            })
        );

        // Grant All & Clear buttons emit the expected actions.
        let grant_all = state.layout().super_grant_all_btn;
        state.pointer_button(grant_all.x + 4.0, grant_all.y + 4.0, MouseButton::Left, true);
        let (_, action) =
            state.pointer_button(grant_all.x + 4.0, grant_all.y + 4.0, MouseButton::Left, false);
        assert_eq!(action, Some(CheatPanelAction::GrantAllSuperweapons));

        let clear = state.layout().super_clear_btn;
        state.pointer_button(clear.x + 4.0, clear.y + 4.0, MouseButton::Left, true);
        let (_, action) =
            state.pointer_button(clear.x + 4.0, clear.y + 4.0, MouseButton::Left, false);
        assert_eq!(action, Some(CheatPanelAction::ClearGrantedSuperweapons));

        // Wheel scroll works on Superweapons list (7 items > 6 visible rows -> max_scroll = 1).
        let list = state.layout().super_list_box;
        assert!(state.mouse_wheel(list.x + 10.0, list.y + 10.0, -1.0));
        assert_eq!(state.data.super_scroll, 1);
        assert!(state.mouse_wheel(list.x + 10.0, list.y + 10.0, 1.0));
        assert_eq!(state.data.super_scroll, 0);

        // Double-clicking row 2 (LightningStormSpecial) fires immediately.
        let row2 = state.layout().super_rows[2];
        state.pointer_button(row2.x + 8.0, row2.y + 8.0, MouseButton::Left, true);
        let (_, first) =
            state.pointer_button(row2.x + 8.0, row2.y + 8.0, MouseButton::Left, false);
        assert_eq!(first, None);
        state.pointer_button(row2.x + 8.0, row2.y + 8.0, MouseButton::Left, true);
        let (_, second) =
            state.pointer_button(row2.x + 8.0, row2.y + 8.0, MouseButton::Left, false);
        assert_eq!(
            second,
            Some(CheatPanelAction::FireSuperweapon {
                sw_id: "LightningStormSpecial".to_owned(),
            })
        );

        // Search "chrono" -> filters to Chronosphere; Grant & Revoke & Enter emit actions.
        let sf = state.layout().super_search_field;
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, false);
        state.insert_text("chrono");
        assert_eq!(state.data.filtered_super_indices.len(), 1);
        let (consumed, enter_action) = state.key_press(&Key::Named(NamedKey::Enter), None, false);
        assert!(consumed);
        assert_eq!(
            enter_action,
            Some(CheatPanelAction::FireSuperweapon {
                sw_id: "ChronoSphereSpecial".to_owned(),
            })
        );

        let grant = state.layout().super_grant_btn;
        state.pointer_button(grant.x + 4.0, grant.y + 4.0, MouseButton::Left, true);
        let (_, action) =
            state.pointer_button(grant.x + 4.0, grant.y + 4.0, MouseButton::Left, false);
        assert_eq!(
            action,
            Some(CheatPanelAction::GrantSuperweapon {
                sw_id: "ChronoSphereSpecial".to_owned(),
            })
        );

        let revoke = state.layout().super_revoke_btn;
        state.pointer_button(revoke.x + 4.0, revoke.y + 4.0, MouseButton::Left, true);
        let (_, action) =
            state.pointer_button(revoke.x + 4.0, revoke.y + 4.0, MouseButton::Left, false);
        assert_eq!(
            action,
            Some(CheatPanelAction::RevokeSuperweapon {
                sw_id: "ChronoSphereSpecial".to_owned(),
            })
        );

        // Search Clear button restores full superweapon list.
        let clear_search = state.layout().super_search_clear_btn;
        state.pointer_button(
            clear_search.x + 4.0,
            clear_search.y + 4.0,
            MouseButton::Left,
            true,
        );
        state.pointer_button(
            clear_search.x + 4.0,
            clear_search.y + 4.0,
            MouseButton::Left,
            false,
        );
        assert!(state.data.super_search.is_empty());
        assert_eq!(state.data.filtered_super_indices.len(), 7);

        // Dragging the Superweapons scrollbar track scrolls without dragging the panel.
        let track = state.layout().super_scroll_track;
        state.pointer_button(
            track.x + track.w * 0.5,
            track.y + track.h * 0.9,
            MouseButton::Left,
            true,
        );
        assert!(state.is_dragging());
        assert!(state.data.dragging.is_none());
        assert_eq!(state.data.super_scroll, 1);
        state.pointer_button(
            track.x + track.w * 0.5,
            track.y + track.h * 0.9,
            MouseButton::Left,
            false,
        );
        assert!(!state.is_dragging());

        // Rendering the Superweapons tab with mixed READY/charging/HELD/inactive rows succeeds.
        let mut snap = state.snapshot().clone();
        snap.superweapons = vec![
            SuperweaponStatusEntry {
                id: "NukeSpecial".to_owned(),
                active: true,
                ready: true,
                suspended: false,
                progress_pct: 100,
                trainer_granted: true,
            },
            SuperweaponStatusEntry {
                id: "IronCurtainSpecial".to_owned(),
                active: true,
                ready: false,
                suspended: false,
                progress_pct: 42,
                trainer_granted: false,
            },
            SuperweaponStatusEntry {
                id: "LightningStormSpecial".to_owned(),
                active: true,
                ready: false,
                suspended: true,
                progress_pct: 80,
                trainer_granted: false,
            },
        ];
        state.sync_snapshot(snap);
        let font = crate::render::bit_font::tests::make_vector_test_font();
        assert!(view::rebuild_for_test(&mut state, &font));
        assert!(!view::rebuild_for_test(&mut state, &font));

        // reset_for_new_match clears all superweapon search, scroll, selection, and catalog state.
        state.data.super_search = "nuke".to_owned();
        state.reset_for_new_match();
        assert!(state.data.super_search.is_empty());
        assert_eq!(state.data.super_scroll, 0);
        assert!(state.data.selected_super_id.is_none());
        assert!(state.data.super_catalog.is_empty());

        // Duplicate display names (e.g. ParaDropSpecial and AmerParaDropSpecial both
        // resolving to "Paradrop") are disambiguated cleanly by their short rules ID.
        let dup_rules = RuleSet::from_ini(&IniFile::from_str(
            "[SuperWeaponTypes]\n0=ParaDropSpecial\n1=AmerParaDropSpecial\n\
             [ParaDropSpecial]\nUIName=Name:Para\nType=ParaDrop\nAction=ParaDrop\n\
             [AmerParaDropSpecial]\nUIName=Name:Para\nType=AmerParaDrop\nAction=AmerParaDrop\n",
        ))
        .unwrap();
        let label = "Name:Para";
        let value = "Paradrop";
        let encoded_value: Vec<u8> = value
            .encode_utf16()
            .flat_map(|unit| unit.to_le_bytes())
            .map(|byte| !byte)
            .collect();
        let mut csf_bytes = Vec::new();
        csf_bytes.extend_from_slice(b" FSC");
        csf_bytes.extend_from_slice(&3u32.to_le_bytes());
        csf_bytes.extend_from_slice(&1u32.to_le_bytes());
        csf_bytes.extend_from_slice(&1u32.to_le_bytes());
        csf_bytes.extend_from_slice(&0u32.to_le_bytes());
        csf_bytes.extend_from_slice(&0u32.to_le_bytes());
        csf_bytes.extend_from_slice(b" LBL");
        csf_bytes.extend_from_slice(&1u32.to_le_bytes());
        csf_bytes.extend_from_slice(&(label.len() as u32).to_le_bytes());
        csf_bytes.extend_from_slice(label.as_bytes());
        csf_bytes.extend_from_slice(b" RTS");
        csf_bytes.extend_from_slice(&(value.encode_utf16().count() as u32).to_le_bytes());
        csf_bytes.extend_from_slice(&encoded_value);
        let csf = CsfFile::from_bytes(&csf_bytes).expect("valid test CSF");
        let catalog = build_superweapon_catalog(&dup_rules, Some(&csf));
        assert_eq!(catalog.len(), 2);
        assert_eq!(catalog[0].display_name, "Paradrop");
        assert_eq!(catalog[1].display_name, "Paradrop (AmerParaDrop)");
    }

    #[test]
    fn building_filter_lists_walls_and_upgrades_from_the_active_rules() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "\
[BuildingTypes]
0=GAPOWR
1=GAWALL
2=GAPLUG
[GAPOWR]
Name=Power Plant
Strength=750
[GAWALL]
Name=Wall
Strength=300
Wall=yes
[GAPLUG]
Name=Power Upgrade
Strength=100
PowersUpBuilding=GAPOWR
",
        ))
        .unwrap();
        let catalog = build_spawn_catalog(&rules, None);
        assert_eq!(catalog.len(), 3);
        assert!(catalog.iter().all(|entry| entry.category == SpawnFilter::Building));
        assert_eq!(SpawnFilter::Building.short_tag(), "BLD");

        let mut state = open_state();
        state.install_catalog(catalog, Vec::new(), rules.simulation_config_hash());
        let spawn_tab = state.layout().tabs[3].1;
        state.pointer_button(spawn_tab.x + 5.0, spawn_tab.y + 5.0, MouseButton::Left, true);
        state.pointer_button(spawn_tab.x + 5.0, spawn_tab.y + 5.0, MouseButton::Left, false);
        assert_eq!(state.data.filtered_indices.len(), 3);
        let bld_btn = state
            .layout()
            .spawn_filters
            .iter()
            .find(|(filter, _)| *filter == SpawnFilter::Building)
            .map(|(_, rect)| *rect)
            .expect("BLD filter button");
        state.pointer_button(bld_btn.x + 4.0, bld_btn.y + 4.0, MouseButton::Left, true);
        state.pointer_button(bld_btn.x + 4.0, bld_btn.y + 4.0, MouseButton::Left, false);
        assert_eq!(state.data.spawn_filter, SpawnFilter::Building);
        assert_eq!(state.data.filtered_indices.len(), 3);
    }
}
