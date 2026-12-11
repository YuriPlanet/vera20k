//! Pure state, layout, hit-testing, and widget logic for the floating in-game
//! Cheat Panel (offline Skirmish & Campaign only, gated on Allow cheat codes).
//!
//! This module lives at `Layer::Leaf`: it owns no `AppState` or `SimRuntime`
//! references and returns typed [`CheatPanelAction`] values for
//! `app::cheat_panel_runtime` to validate and apply against the simulation.

pub(crate) mod view;

use winit::event::MouseButton;
use winit::keyboard::{Key, NamedKey};

use crate::assets::csf_file::CsfFile;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cheats::{CheatFlags, MAX_DAMAGE_SCALE, MAX_MONEY_TARGET, TrainerAction};
use crate::sim::skirmish_cheats::MAX_SPAWN_COUNT;

pub(crate) const SPAWN_VISIBLE_ROWS: usize = 7;

const PANEL_LOGICAL_W: f32 = 348.0;
const PANEL_LOGICAL_H: f32 = 358.0;
const BANNER_EXTRA_H: f32 = 28.0;
const CHIP_LOGICAL_W: f32 = 90.0;
const CHIP_LOGICAL_H: f32 = 22.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct PanelRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl PanelRect {
    pub(crate) const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub(crate) fn right(self) -> f32 {
        self.x + self.w
    }

    pub(crate) fn bottom(self) -> f32 {
        self.y + self.h
    }

    pub(crate) fn contains(self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }

    pub(crate) fn inset(self, dx: f32, dy: f32) -> Self {
        Self::new(
            self.x + dx,
            self.y + dy,
            (self.w - 2.0 * dx).max(0.0),
            (self.h - 2.0 * dy).max(0.0),
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum CheatTab {
    #[default]
    General,
    Combat,
    Spawn,
}

impl CheatTab {
    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Combat => "Combat",
            Self::Spawn => "Spawn",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum SpawnFilter {
    #[default]
    All,
    Infantry,
    Vehicle,
    Ship,
    Aircraft,
}

impl SpawnFilter {
    pub(crate) const ALL: [Self; 5] = [
        Self::All,
        Self::Infantry,
        Self::Vehicle,
        Self::Ship,
        Self::Aircraft,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::All => "All",
            Self::Infantry => "Inf",
            Self::Vehicle => "Veh",
            Self::Ship => "Ship",
            Self::Aircraft => "Air",
        }
    }

    pub(crate) const fn short_tag(self) -> &'static str {
        match self {
            Self::All => "ALL",
            Self::Infantry => "INF",
            Self::Vehicle => "VEH",
            Self::Ship => "NAV",
            Self::Aircraft => "AIR",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TextFieldId {
    MoneyAmount,
    DamageScale,
    SpawnSearch,
    SpawnCount,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CheatToggle {
    InfiniteMoney,
    InfinitePower,
    InstantBuild,
    BuildAnywhere,
    TechAll,
    TechBoost,
    RevealMap,
    Invincible,
}

impl CheatToggle {
    pub(crate) const GENERAL: [Self; 7] = [
        Self::InfiniteMoney,
        Self::InfinitePower,
        Self::InstantBuild,
        Self::BuildAnywhere,
        Self::TechAll,
        Self::TechBoost,
        Self::RevealMap,
    ];

    pub(crate) const fn label(self) -> &'static str {
        match self {
            Self::InfiniteMoney => "Infinite Money (keeps target balance)",
            Self::InfinitePower => "Infinite Power (no low power)",
            Self::InstantBuild => "Instant Build (units & buildings)",
            Self::BuildAnywhere => "Build Anywhere (ignore proximity/terrain)",
            Self::TechAll => "Unlock All Tech (all factions & units)",
            Self::TechBoost => "Max Tech Level (lift level cap)",
            Self::RevealMap => "Reveal Whole Map (continuous)",
            Self::Invincible => "Godmode / Invincible (no damage taken)",
        }
    }

    pub(crate) const fn is_set(self, flags: &CheatFlags) -> bool {
        match self {
            Self::InfiniteMoney => flags.infinite_money,
            Self::InfinitePower => flags.infinite_power,
            Self::InstantBuild => flags.instant_build,
            Self::BuildAnywhere => flags.build_anywhere,
            Self::TechAll => flags.tech_all,
            Self::TechBoost => flags.tech_boost,
            Self::RevealMap => flags.reveal_map,
            Self::Invincible => flags.invincible,
        }
    }

    pub(crate) fn flip(self, flags: &mut CheatFlags, money_target: i32) {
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
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PanelButton {
    MoneyAdd,
    MoneySet,
    MoneyQuick50k,
    DamageMinus,
    DamagePlus,
    DamagePreset(u16),
    HealAll,
    VeteranAll,
    PromoteSelected,
    SuperweaponsReady,
    RevealOnce,
    SpawnFilter(SpawnFilter),
    SpawnRow(usize),
    SpawnCountPreset(u16),
    SpawnClickMap,
    SpawnAtBase,
    CancelSpawn,
    ResetAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HitTarget {
    CollapsedChip,
    TitleBar,
    CloseButton,
    Tab(CheatTab),
    TextField(TextFieldId),
    Toggle(CheatToggle),
    Button(PanelButton),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SpawnCatalogEntry {
    pub id: String,
    pub display_name: String,
    pub category: SpawnFilter,
    search_haystack: String,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct CheatPanelSnapshot {
    pub flags: CheatFlags,
    pub credits: i32,
    pub selected_units: usize,
    pub active_spawn_prompt: Option<String>,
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
            flags: CheatFlags::default(),
            credits: 0,
            selected_units: 0,
            active_spawn_prompt: None,
            viewport: PanelRect::new(0.0, 0.0, 800.0, 600.0),
            frame_bounds: PanelRect::new(0.0, 0.0, 800.0, 600.0),
            window_size: [800.0, 600.0],
            scale: 1.0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum CheatPanelAction {
    ToggleFlag { toggle: CheatToggle, money_target: i32 },
    SetDamageScale(u16),
    SetMoneyTarget(i32),
    Action(TrainerAction),
    AddCredits(i32),
    SetCredits(i32),
    ArmMapSpawn { type_id: String, count: u16 },
    SpawnAtBase { type_id: String, count: u16 },
    CancelMapSpawn,
    ResetAll,
}

/// Complete geometry of every interactive control for one frame. Both rendering
/// (`view.rs`) and pointer hit-testing read this exact layout so visual bounds
/// and click rects never diverge.
pub(crate) struct PanelLayout {
    pub scale: f32,
    pub collapsed_chip: PanelRect,
    pub collapsed_banner: PanelRect,
    pub panel: PanelRect,
    pub title_bar: PanelRect,
    pub close_btn: PanelRect,
    pub tabs: [(CheatTab, PanelRect); 3],
    // General tab
    pub general_money_label: PanelRect,
    pub money_field: PanelRect,
    pub money_add_btn: PanelRect,
    pub money_set_btn: PanelRect,
    pub money_50k_btn: PanelRect,
    pub general_toggles: [(CheatToggle, PanelRect); 7],
    // Combat tab
    pub combat_invincible: PanelRect,
    pub damage_label: PanelRect,
    pub damage_minus_btn: PanelRect,
    pub damage_field: PanelRect,
    pub damage_plus_btn: PanelRect,
    pub damage_presets: [(u16, PanelRect); 4],
    pub actions_label: PanelRect,
    pub heal_all_btn: PanelRect,
    pub veteran_all_btn: PanelRect,
    pub promote_selected_btn: PanelRect,
    pub superweapons_btn: PanelRect,
    pub reveal_once_btn: PanelRect,
    // Spawn tab
    pub spawn_search_field: PanelRect,
    pub spawn_filters: [(SpawnFilter, PanelRect); 5],
    pub spawn_list_box: PanelRect,
    pub spawn_rows: [PanelRect; SPAWN_VISIBLE_ROWS],
    pub spawn_scrollbar: PanelRect,
    pub spawn_count_label: PanelRect,
    pub spawn_count_field: PanelRect,
    pub spawn_count_presets: [(u16, PanelRect); 5],
    pub spawn_click_map_btn: PanelRect,
    pub spawn_at_base_btn: PanelRect,
    // Shared overlays/footer
    pub spawn_banner: PanelRect,
    pub cancel_spawn_btn: PanelRect,
    pub footer: PanelRect,
    pub reset_btn: PanelRect,
}

pub(crate) struct CheatPanelState {
    data: CheatPanelData,
    view: view::CheatPanelView,
}

pub(super) struct CheatPanelData {
    pub(super) admitted: bool,
    pub(super) open: bool,
    pub(super) tab: CheatTab,
    pos_override: Option<[f32; 2]>,
    dragging: Option<[f32; 2]>,
    pub(super) focused_field: Option<TextFieldId>,
    pub(super) hovered: Option<HitTarget>,
    pub(super) pressed: Option<HitTarget>,
    consumed_buttons: u8,
    pub(super) money_input: String,
    pub(super) damage_input: String,
    pub(super) spawn_search: String,
    pub(super) spawn_count_input: String,
    pub(super) spawn_filter: SpawnFilter,
    pub(super) spawn_scroll: usize,
    pub(super) selected_spawn_id: Option<String>,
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
    pub(crate) fn new() -> Self {
        Self {
            data: CheatPanelData::new(),
            view: view::CheatPanelView::new(),
        }
    }

    pub(crate) fn admitted(&self) -> bool {
        self.data.admitted
    }

    pub(crate) fn is_open(&self) -> bool {
        self.data.is_open()
    }

    pub(crate) fn is_typing(&self) -> bool {
        self.data.is_typing()
    }

    pub(crate) fn revision(&self) -> u64 {
        self.data.revision()
    }

    pub(crate) fn queue_action(&mut self, action: CheatPanelAction) {
        self.data.pending_actions.push(action);
        self.data.touch();
    }

    pub(crate) fn has_pending_actions(&self) -> bool {
        !self.data.pending_actions.is_empty()
    }

    pub(crate) fn take_pending_actions(&mut self) -> Vec<CheatPanelAction> {
        std::mem::take(&mut self.data.pending_actions)
    }

    pub(crate) fn reset_for_new_match(&mut self) {
        self.data.reset_for_new_match();
        self.view.clear_cache();
    }

    pub(crate) fn set_admitted(&mut self, admitted: bool) {
        if self.data.set_admitted(admitted) {
            self.view.clear_cache();
        }
    }

    pub(crate) fn set_open(&mut self, open: bool) {
        self.data.set_open(open);
    }

    pub(crate) fn toggle_open(&mut self) -> bool {
        self.data.toggle_open()
    }

    pub(crate) fn cancel_gesture(&mut self) {
        self.data.cancel_gesture();
    }

    pub(crate) fn set_status(&mut self, message: impl Into<String>) {
        self.data.set_status(message);
    }

    pub(crate) fn snapshot(&self) -> &CheatPanelSnapshot {
        &self.data.snapshot
    }

    pub(crate) fn sync_snapshot(&mut self, snapshot: CheatPanelSnapshot) {
        self.data.sync_snapshot(snapshot);
    }

    pub(crate) fn needs_catalog(&self, rules_hash: u64) -> bool {
        self.data.needs_catalog(rules_hash)
    }

    pub(crate) fn install_catalog(&mut self, catalog: Vec<SpawnCatalogEntry>, rules_hash: u64) {
        self.data.install_catalog(catalog, rules_hash);
    }

    #[cfg(test)]
    pub(crate) fn ensure_catalog(&mut self, rules: &RuleSet, csf: Option<&CsfFile>) {
        self.data.ensure_catalog(rules, csf);
    }

    pub(crate) fn layout(&self) -> PanelLayout {
        self.data.layout()
    }

    pub(crate) fn contains_point(&self, px: f32, py: f32) -> bool {
        self.data.contains_point(px, py)
    }

    pub(crate) fn focused_field_rect(&self) -> Option<PanelRect> {
        self.data.focused_field_rect()
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn focused_field_ime_state(&self) -> Option<(&str, usize, bool)> {
        self.data.focused_field_ime_state()
    }

    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    pub(crate) fn backspace_focused(&mut self) {
        self.data.backspace_focused();
    }

    pub(crate) fn pointer_moved(&mut self, px: f32, py: f32) -> bool {
        self.data.pointer_moved(px, py)
    }

    pub(crate) fn pointer_button(
        &mut self,
        px: f32,
        py: f32,
        button: MouseButton,
        pressed: bool,
    ) -> (bool, Option<CheatPanelAction>) {
        self.data.pointer_button(px, py, button, pressed)
    }

    pub(crate) fn mouse_wheel(&mut self, px: f32, py: f32, lines: f32) -> bool {
        self.data.mouse_wheel(px, py, lines)
    }

    pub(crate) fn key_escape(&mut self) -> bool {
        self.data.key_escape()
    }

    pub(crate) fn key_press(
        &mut self,
        logical: &Key,
        text: Option<&str>,
        ctrl_or_meta: bool,
    ) -> (bool, Option<CheatPanelAction>) {
        self.data.key_press(logical, text, ctrl_or_meta)
    }

    pub(crate) fn insert_text(&mut self, text: &str) -> bool {
        self.data.insert_text(text)
    }
}

impl CheatPanelData {
    fn new() -> Self {
        Self {
            admitted: false,
            open: false,
            tab: CheatTab::General,
            pos_override: None,
            dragging: None,
            focused_field: None,
            hovered: None,
            pressed: None,
            consumed_buttons: 0,
            money_input: "10000".to_owned(),
            damage_input: "1".to_owned(),
            spawn_search: String::new(),
            spawn_count_input: "10".to_owned(),
            spawn_filter: SpawnFilter::All,
            spawn_scroll: 0,
            selected_spawn_id: None,
            catalog: Vec::new(),
            catalog_rules_hash: None,
            filtered_indices: Vec::new(),
            snapshot: CheatPanelSnapshot::default(),
            status_message: "Ctrl+Alt+C to toggle".to_owned(),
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
            | self.pressed.take().is_some()
            | (self.consumed_buttons != 0)
            | self.blur_focused_field();
        self.consumed_buttons = 0;
        if changed {
            self.touch();
        }
    }

    fn reset_for_new_match(&mut self) {
        self.admitted = false;
        self.open = false;
        self.tab = CheatTab::General;
        self.dragging = None;
        self.focused_field = None;
        self.hovered = None;
        self.pressed = None;
        self.consumed_buttons = 0;
        self.money_input = "10000".to_owned();
        self.damage_input = "1".to_owned();
        self.spawn_search.clear();
        self.spawn_count_input = "10".to_owned();
        self.spawn_filter = SpawnFilter::All;
        self.spawn_scroll = 0;
        self.catalog.clear();
        self.catalog_rules_hash = None;
        self.filtered_indices.clear();
        self.selected_spawn_id = None;
        self.pending_actions.clear();
        self.snapshot = CheatPanelSnapshot::default();
        self.status_message = "Ctrl+Alt+C to toggle".to_owned();
        self.touch();
    }

    fn set_admitted(&mut self, admitted: bool) -> bool {
        if self.admitted == admitted {
            return false;
        }
        self.admitted = admitted;
        let cleared = !admitted;
        if cleared {
            self.open = false;
            self.dragging = None;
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
                self.pressed = None;
                self.hovered = None;
                self.consumed_buttons = 0;
            }
            self.touch();
        }
    }

    fn toggle_open(&mut self) -> bool {
        if !self.admitted {
            return false;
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
            self.snapshot = snapshot;
            if damage_changed && self.focused_field != Some(TextFieldId::DamageScale) {
                self.damage_input = self.snapshot.flags.damage_scale.max(1).to_string();
            }
            self.touch();
        }
    }

    fn needs_catalog(&self, rules_hash: u64) -> bool {
        self.catalog_rules_hash != Some(rules_hash) || self.catalog.is_empty()
    }

    fn install_catalog(&mut self, catalog: Vec<SpawnCatalogEntry>, rules_hash: u64) {
        self.catalog = catalog;
        self.catalog_rules_hash = Some(rules_hash);
        self.rebuild_filtered_spawn();
        self.touch();
    }

    #[cfg(test)]
    fn ensure_catalog(&mut self, rules: &RuleSet, csf: Option<&CsfFile>) {
        let hash = rules.simulation_config_hash();
        if !self.needs_catalog(hash) {
            return;
        }
        self.install_catalog(build_spawn_catalog(rules, csf), hash);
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
    }

    fn parsed_money_add(&self) -> i32 {
        self.money_input
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|&v| v > 0)
            .unwrap_or(10_000)
            .clamp(1, MAX_MONEY_TARGET)
    }

    fn parsed_money_set(&self) -> i32 {
        self.money_input
            .trim()
            .parse::<i32>()
            .ok()
            .filter(|&v| v >= 0)
            .unwrap_or(10_000)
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
        let typed = self.spawn_search.trim();
        if !typed.is_empty()
            && let Some(exact) = self
                .catalog
                .iter()
                .find(|entry| entry.id.eq_ignore_ascii_case(typed))
        {
            return Some(exact.id.as_str());
        }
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
        (!typed.is_empty()).then_some(typed)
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
        let max_scroll = self.filtered_indices.len().saturating_sub(SPAWN_VISIBLE_ROWS);
        self.spawn_scroll = self.spawn_scroll.min(max_scroll);
        if self
            .selected_spawn_id
            .as_deref()
            .is_none_or(|sel| {
                !self
                    .filtered_indices
                    .iter()
                    .any(|&i| self.catalog[i].id.eq_ignore_ascii_case(sel))
            })
        {
            self.selected_spawn_id = self
                .filtered_indices
                .first()
                .map(|&i| self.catalog[i].id.clone());
        }
    }

    pub(super) fn layout(&self) -> PanelLayout {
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
        let avail_w = (bounds.w - 2.0 * margin).max(180.0);
        let avail_h = (bounds.h - 2.0 * margin).max(180.0);
        let requested_s = self.snapshot.scale.clamp(0.75, 2.25);
        let max_fit_s = (avail_w / PANEL_LOGICAL_W).min(avail_h / logical_h);
        let s = requested_s.min(max_fit_s).max(0.5);

        let chip_w = CHIP_LOGICAL_W * s;
        let chip_h = CHIP_LOGICAL_H * s;
        let chip_min_x = bounds.x + 4.0;
        let chip_max_x = (bounds.right() - chip_w - 4.0).max(chip_min_x);
        let chip_min_y = bounds.y + 4.0;
        let chip_max_y = (bounds.bottom() - chip_h - 4.0).max(chip_min_y);
        let chip_x = (vp.right() - chip_w - 8.0 * s).clamp(chip_min_x, chip_max_x);
        let chip_y = (vp.y + 6.0 * s).clamp(chip_min_y, chip_max_y);
        let collapsed_chip = PanelRect::new(chip_x, chip_y, chip_w, chip_h);
        let banner_h = 22.0 * s;
        let banner_right = (chip_x + chip_w).min(bounds.right() - 4.0);
        let banner_left = (chip_x - 240.0 * s).max(bounds.x + 4.0);
        let collapsed_banner = PanelRect::new(
            banner_left,
            (chip_y + chip_h + 4.0 * s).min((bounds.bottom() - banner_h - 4.0).max(bounds.y + 4.0)),
            (banner_right - banner_left).max(120.0 * s).min((bounds.w - 8.0).max(40.0)),
            banner_h,
        );

        let panel_w = PANEL_LOGICAL_W * s;
        let panel_h = logical_h * s;
        let min_x = bounds.x + 4.0;
        let max_x = (bounds.right() - panel_w - 4.0).max(min_x);
        let min_y = bounds.y + 4.0;
        let max_y = (bounds.bottom() - panel_h - 4.0).max(min_y);
        let default_x = (vp.right() - panel_w - 10.0 * s).clamp(min_x, max_x);
        let default_y = (vp.y + 10.0 * s).clamp(min_y, max_y);
        let [raw_x, raw_y] = self.pos_override.unwrap_or([default_x, default_y]);
        let panel_x = raw_x.clamp(min_x, max_x);
        let panel_y = raw_y.clamp(min_y, max_y);
        let panel = PanelRect::new(panel_x, panel_y, panel_w, panel_h);

        let pad = 10.0 * s;
        let inner_x = panel.x + pad;
        let inner_w = (panel.w - 2.0 * pad).max(40.0);

        let title_h = 26.0 * s;
        let title_bar = PanelRect::new(panel.x + s, panel.y + s, panel.w - 2.0 * s, title_h);
        let close_w = 22.0 * s;
        let close_btn = PanelRect::new(
            title_bar.right() - close_w - 4.0 * s,
            title_bar.y + 3.0 * s,
            close_w,
            title_h - 6.0 * s,
        );

        // Tabs row.
        let tabs_y = title_bar.bottom() + 4.0 * s;
        let tab_h = 23.0 * s;
        let tab_gap = 4.0 * s;
        let tab_w = (inner_w - 2.0 * tab_gap) / 3.0;
        let tabs = [
            (
                CheatTab::General,
                PanelRect::new(inner_x, tabs_y, tab_w, tab_h),
            ),
            (
                CheatTab::Combat,
                PanelRect::new(inner_x + tab_w + tab_gap, tabs_y, tab_w, tab_h),
            ),
            (
                CheatTab::Spawn,
                PanelRect::new(inner_x + 2.0 * (tab_w + tab_gap), tabs_y, tab_w, tab_h),
            ),
        ];

        let body_y = tabs_y + tab_h + 8.0 * s;
        let footer_h = 26.0 * s;
        let footer = PanelRect::new(
            panel.x + s,
            panel.bottom() - footer_h - s,
            panel.w - 2.0 * s,
            footer_h,
        );
        let reset_w = 76.0 * s;
        let reset_btn = PanelRect::new(
            footer.right() - reset_w - 6.0 * s,
            footer.y + 3.0 * s,
            reset_w,
            footer_h - 6.0 * s,
        );
        let spawn_banner = PanelRect::new(
            inner_x,
            footer.y - 26.0 * s,
            inner_w,
            22.0 * s,
        );
        let cancel_w = 54.0 * s;
        let cancel_spawn_btn = PanelRect::new(
            spawn_banner.right() - cancel_w - 3.0 * s,
            spawn_banner.y + 2.0 * s,
            cancel_w,
            spawn_banner.h - 4.0 * s,
        );

        // --- General Tab ---
        let general_money_label = PanelRect::new(inner_x, body_y, inner_w, 16.0 * s);
        let money_row_y = general_money_label.bottom() + 3.0 * s;
        let money_h = 22.0 * s;
        let btn_gap = 4.0 * s;
        let add_w = 48.0 * s;
        let set_w = 42.0 * s;
        let quick_w = 48.0 * s;
        let money_field_w = (inner_w - add_w - set_w - quick_w - 3.0 * btn_gap).max(64.0 * s);
        let money_field = PanelRect::new(inner_x, money_row_y, money_field_w, money_h);
        let money_add_btn = PanelRect::new(money_field.right() + btn_gap, money_row_y, add_w, money_h);
        let money_set_btn = PanelRect::new(money_add_btn.right() + btn_gap, money_row_y, set_w, money_h);
        let money_50k_btn = PanelRect::new(money_set_btn.right() + btn_gap, money_row_y, quick_w, money_h);

        let toggles_y = money_field.bottom() + 10.0 * s;
        let toggle_h = 24.0 * s;
        let general_toggles = std::array::from_fn(|i| {
            (
                CheatToggle::GENERAL[i],
                PanelRect::new(inner_x, toggles_y + i as f32 * (toggle_h + 2.0 * s), inner_w, toggle_h),
            )
        });

        // --- Combat Tab ---
        let combat_invincible = PanelRect::new(inner_x, body_y, inner_w, 24.0 * s);
        let damage_label = PanelRect::new(inner_x, combat_invincible.bottom() + 8.0 * s, inner_w, 16.0 * s);
        let dmg_y = damage_label.bottom() + 3.0 * s;
        let dmg_h = 22.0 * s;
        let step_w = 24.0 * s;
        let dmg_field_w = 50.0 * s;
        let damage_minus_btn = PanelRect::new(inner_x, dmg_y, step_w, dmg_h);
        let damage_field = PanelRect::new(damage_minus_btn.right() + btn_gap, dmg_y, dmg_field_w, dmg_h);
        let damage_plus_btn = PanelRect::new(damage_field.right() + btn_gap, dmg_y, step_w, dmg_h);
        let presets_x = damage_plus_btn.right() + 8.0 * s;
        let preset_w = ((inner_x + inner_w - presets_x) - 3.0 * btn_gap).max(80.0 * s) / 4.0;
        let damage_presets = [1_u16, 5, 10, 100].map(|p| (p, PanelRect::default()));
        let mut damage_presets = damage_presets;
        for (i, (_, rect)) in damage_presets.iter_mut().enumerate() {
            *rect = PanelRect::new(presets_x + i as f32 * (preset_w + btn_gap), dmg_y, preset_w, dmg_h);
        }

        let actions_label = PanelRect::new(inner_x, damage_field.bottom() + 12.0 * s, inner_w, 16.0 * s);
        let act_y = actions_label.bottom() + 4.0 * s;
        let act_h = 24.0 * s;
        let act_step = act_h + 5.0 * s;
        let heal_all_btn = PanelRect::new(inner_x, act_y, inner_w, act_h);
        let veteran_all_btn = PanelRect::new(inner_x, act_y + act_step, inner_w, act_h);
        let promote_selected_btn = PanelRect::new(inner_x, act_y + 2.0 * act_step, inner_w, act_h);
        let superweapons_btn = PanelRect::new(inner_x, act_y + 3.0 * act_step, inner_w, act_h);
        let reveal_once_btn = PanelRect::new(inner_x, act_y + 4.0 * act_step, inner_w, act_h);

        // --- Spawn Tab ---
        let spawn_search_field = PanelRect::new(inner_x, body_y, inner_w, 22.0 * s);
        let filter_y = spawn_search_field.bottom() + 5.0 * s;
        let filter_h = 20.0 * s;
        let filter_w = (inner_w - 4.0 * btn_gap) / 5.0;
        let spawn_filters = std::array::from_fn(|i| {
            (
                SpawnFilter::ALL[i],
                PanelRect::new(inner_x + i as f32 * (filter_w + btn_gap), filter_y, filter_w, filter_h),
            )
        });

        let list_y = filter_y + filter_h + 5.0 * s;
        let row_h = 20.0 * s;
        let list_h = row_h * SPAWN_VISIBLE_ROWS as f32 + 4.0 * s;
        let spawn_list_box = PanelRect::new(inner_x, list_y, inner_w, list_h);
        let sb_w = 10.0 * s;
        let spawn_scrollbar = PanelRect::new(
            spawn_list_box.right() - sb_w - 2.0 * s,
            spawn_list_box.y + 2.0 * s,
            sb_w,
            list_h - 4.0 * s,
        );
        let row_w = (inner_w - sb_w - 6.0 * s).max(40.0);
        let spawn_rows = std::array::from_fn(|i| {
            PanelRect::new(
                spawn_list_box.x + 2.0 * s,
                spawn_list_box.y + 2.0 * s + i as f32 * row_h,
                row_w,
                row_h,
            )
        });

        let count_y = spawn_list_box.bottom() + 7.0 * s;
        let count_h = 22.0 * s;
        let spawn_count_label = PanelRect::new(inner_x, count_y, 46.0 * s, count_h);
        let spawn_count_field = PanelRect::new(spawn_count_label.right() + 2.0 * s, count_y, 52.0 * s, count_h);
        let cp_x = spawn_count_field.right() + 6.0 * s;
        let cp_w = ((inner_x + inner_w - cp_x) - 4.0 * btn_gap).max(100.0 * s) / 5.0;
        let mut spawn_count_presets = [1_u16, 5, 10, 50, 100].map(|c| (c, PanelRect::default()));
        for (i, (_, rect)) in spawn_count_presets.iter_mut().enumerate() {
            *rect = PanelRect::new(cp_x + i as f32 * (cp_w + btn_gap), count_y, cp_w, count_h);
        }

        let spawn_btn_y = spawn_count_field.bottom() + 7.0 * s;
        let spawn_btn_h = 24.0 * s;
        let at_base_w = 78.0 * s;
        let spawn_click_map_btn = PanelRect::new(inner_x, spawn_btn_y, (inner_w - at_base_w - btn_gap).max(80.0 * s), spawn_btn_h);
        let spawn_at_base_btn = PanelRect::new(spawn_click_map_btn.right() + btn_gap, spawn_btn_y, at_base_w, spawn_btn_h);

        PanelLayout {
            scale: s,
            collapsed_chip,
            collapsed_banner,
            panel,
            title_bar,
            close_btn,
            tabs,
            general_money_label,
            money_field,
            money_add_btn,
            money_set_btn,
            money_50k_btn,
            general_toggles,
            combat_invincible,
            damage_label,
            damage_minus_btn,
            damage_field,
            damage_plus_btn,
            damage_presets,
            actions_label,
            heal_all_btn,
            veteran_all_btn,
            promote_selected_btn,
            superweapons_btn,
            reveal_once_btn,
            spawn_search_field,
            spawn_filters,
            spawn_list_box,
            spawn_rows,
            spawn_scrollbar,
            spawn_count_label,
            spawn_count_field,
            spawn_count_presets,
            spawn_click_map_btn,
            spawn_at_base_btn,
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
        if self.open {
            layout.panel.contains(px, py)
        } else {
            layout.collapsed_chip.contains(px, py)
        }
    }

    fn focused_field_rect(&self) -> Option<PanelRect> {
        if !self.is_typing() {
            return None;
        }
        let layout = self.layout();
        match self.focused_field? {
            TextFieldId::MoneyAmount => (self.tab == CheatTab::General).then_some(layout.money_field),
            TextFieldId::DamageScale => (self.tab == CheatTab::Combat).then_some(layout.damage_field),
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
            TextFieldId::MoneyAmount => self.money_input.as_str(),
            TextFieldId::DamageScale => self.damage_input.as_str(),
            TextFieldId::SpawnSearch => self.spawn_search.as_str(),
            TextFieldId::SpawnCount => self.spawn_count_input.as_str(),
        };
        let numeric = matches!(
            field,
            TextFieldId::MoneyAmount | TextFieldId::DamageScale | TextFieldId::SpawnCount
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
            }
            self.touch();
        }
    }

    fn hit_test(&self, px: f32, py: f32) -> Option<HitTarget> {
        if !self.admitted {
            return None;
        }
        let layout = self.layout();
        if !self.open {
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
        for &(tab, rect) in &layout.tabs {
            if rect.contains(px, py) {
                return Some(HitTarget::Tab(tab));
            }
        }
        if self.snapshot.active_spawn_prompt.is_some() && layout.cancel_spawn_btn.contains(px, py) {
            return Some(HitTarget::Button(PanelButton::CancelSpawn));
        }
        if layout.reset_btn.contains(px, py) {
            return Some(HitTarget::Button(PanelButton::ResetAll));
        }
        match self.tab {
            CheatTab::General => {
                if layout.money_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::MoneyAmount));
                }
                if layout.money_add_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::MoneyAdd));
                }
                if layout.money_set_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::MoneySet));
                }
                if layout.money_50k_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::MoneyQuick50k));
                }
                for &(toggle, rect) in &layout.general_toggles {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Toggle(toggle));
                    }
                }
            }
            CheatTab::Combat => {
                if layout.combat_invincible.contains(px, py) {
                    return Some(HitTarget::Toggle(CheatToggle::Invincible));
                }
                if layout.damage_minus_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::DamageMinus));
                }
                if layout.damage_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::DamageScale));
                }
                if layout.damage_plus_btn.contains(px, py) {
                    return Some(HitTarget::Button(PanelButton::DamagePlus));
                }
                for &(preset, rect) in &layout.damage_presets {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(PanelButton::DamagePreset(preset)));
                    }
                }
                for (rect, btn) in [
                    (layout.heal_all_btn, PanelButton::HealAll),
                    (layout.veteran_all_btn, PanelButton::VeteranAll),
                    (layout.promote_selected_btn, PanelButton::PromoteSelected),
                    (layout.superweapons_btn, PanelButton::SuperweaponsReady),
                    (layout.reveal_once_btn, PanelButton::RevealOnce),
                ] {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(btn));
                    }
                }
            }
            CheatTab::Spawn => {
                if layout.spawn_search_field.contains(px, py) {
                    return Some(HitTarget::TextField(TextFieldId::SpawnSearch));
                }
                for &(filter, rect) in &layout.spawn_filters {
                    if rect.contains(px, py) {
                        return Some(HitTarget::Button(PanelButton::SpawnFilter(filter)));
                    }
                }
                for (slot, &rect) in layout.spawn_rows.iter().enumerate() {
                    if rect.contains(px, py)
                        && self.spawn_scroll + slot < self.filtered_indices.len()
                    {
                        return Some(HitTarget::Button(PanelButton::SpawnRow(slot)));
                    }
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
        }
        None
    }

    /// Update hover state and title-bar dragging. Returns `true` only while
    /// actively dragging the panel so hovering never freezes an ongoing
    /// battlefield selection drag or right-drag camera pan.
    fn pointer_moved(&mut self, px: f32, py: f32) -> bool {
        if !self.admitted {
            return false;
        }
        if let Some([dx, dy]) = self.dragging {
            let next = [px - dx, py - dy];
            if self.pos_override != Some(next) {
                self.pos_override = Some(next);
                self.touch();
            }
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
            let inside = self.contains_point(px, py);
            if !inside {
                self.consumed_buttons &= !bit;
                if self.blur_focused_field() {
                    self.touch();
                }
                if button == MouseButton::Left {
                    self.pressed = None;
                }
                return (false, None);
            }
            self.consumed_buttons |= bit;
            if button != MouseButton::Left {
                if self.blur_focused_field() {
                    self.touch();
                }
                return (true, None);
            }
            let hit = self.hit_test(px, py);
            self.hovered = hit;
            self.pressed = hit;
            match hit {
                Some(HitTarget::TitleBar) => {
                    let panel = self.layout().panel;
                    self.dragging = Some([px - panel.x, py - panel.y]);
                    self.blur_focused_field();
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
        let was_dragging = self.dragging.take().is_some();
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
        if self.tab == CheatTab::Spawn && !self.filtered_indices.is_empty() {
            let max_scroll = self.filtered_indices.len().saturating_sub(SPAWN_VISIBLE_ROWS);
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
                }
                self.touch();
                (true, None)
            }
            Key::Named(NamedKey::Delete) => {
                self.field_mut(field).clear();
                if field == TextFieldId::SpawnSearch {
                    self.rebuild_filtered_spawn();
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
            TextFieldId::MoneyAmount => 9,
            TextFieldId::DamageScale => 3,
            TextFieldId::SpawnCount => 4,
            TextFieldId::SpawnSearch => 32,
        };
        let numeric = matches!(
            field,
            TextFieldId::MoneyAmount | TextFieldId::DamageScale | TextFieldId::SpawnCount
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
            }
            self.touch();
        }
        true
    }

    fn field_mut(&mut self, field: TextFieldId) -> &mut String {
        match field {
            TextFieldId::MoneyAmount => &mut self.money_input,
            TextFieldId::DamageScale => &mut self.damage_input,
            TextFieldId::SpawnSearch => &mut self.spawn_search,
            TextFieldId::SpawnCount => &mut self.spawn_count_input,
        }
    }

    fn submit_field(&mut self, field: TextFieldId) -> Option<CheatPanelAction> {
        match field {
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
            TextFieldId::SpawnSearch | TextFieldId::SpawnCount => {
                let count = self.parsed_spawn_count();
                self.spawn_count_input = count.to_string();
                let type_id = self.resolved_spawn_id()?.to_owned();
                self.focused_field = None;
                Some(CheatPanelAction::ArmMapSpawn { type_id, count })
            }
        }
    }

    fn activate(&mut self, target: HitTarget) -> Option<CheatPanelAction> {
        match target {
            HitTarget::CollapsedChip => {
                self.open = true;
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
                PanelButton::DamageMinus => {
                    let next = self.snapshot.flags.damage_scale.max(1).saturating_sub(1).max(1);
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
                PanelButton::SpawnFilter(filter) => {
                    self.spawn_filter = filter;
                    self.spawn_scroll = 0;
                    self.rebuild_filtered_spawn();
                    None
                }
                PanelButton::SpawnRow(slot) => {
                    if let Some(&catalog_idx) = self.filtered_indices.get(self.spawn_scroll + slot) {
                        let id = self.catalog[catalog_idx].id.clone();
                        self.selected_spawn_id = Some(id);
                    }
                    None
                }
                PanelButton::SpawnCountPreset(count) => {
                    self.spawn_count_input = count.clamp(1, MAX_SPAWN_COUNT).to_string();
                    None
                }
                PanelButton::SpawnClickMap => {
                    let type_id = self.resolved_spawn_id()?.to_owned();
                    let count = self.parsed_spawn_count();
                    self.spawn_count_input = count.to_string();
                    Some(CheatPanelAction::ArmMapSpawn { type_id, count })
                }
                PanelButton::SpawnAtBase => {
                    let type_id = self.resolved_spawn_id()?.to_owned();
                    let count = self.parsed_spawn_count();
                    self.spawn_count_input = count.to_string();
                    Some(CheatPanelAction::SpawnAtBase { type_id, count })
                }
                PanelButton::CancelSpawn => Some(CheatPanelAction::CancelMapSpawn),
                PanelButton::ResetAll => {
                    self.damage_input = "1".to_owned();
                    Some(CheatPanelAction::ResetAll)
                }
            },
        }
    }
}

fn next_field(tab: CheatTab, current: TextFieldId) -> TextFieldId {
    match tab {
        CheatTab::General => TextFieldId::MoneyAmount,
        CheatTab::Combat => TextFieldId::DamageScale,
        CheatTab::Spawn => match current {
            TextFieldId::SpawnSearch => TextFieldId::SpawnCount,
            _ => TextFieldId::SpawnSearch,
        },
    }
}

/// Build the searchable unit catalog from the active scenario's rules and CSF
/// strings. Lists every infantry, vehicle, ship and aircraft registered in the
/// active rules (including modded units) that has positive strength.
pub(crate) fn build_spawn_catalog(
    rules: &RuleSet,
    csf: Option<&CsfFile>,
) -> Vec<SpawnCatalogEntry> {
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for category in [
        ObjectCategory::Vehicle,
        ObjectCategory::Infantry,
        ObjectCategory::Aircraft,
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
                ObjectCategory::Building => continue,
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

#[cfg(all(test, tests_app))]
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
",
        ))
        .unwrap()
    }

    fn open_state() -> CheatPanelState {
        let mut state = CheatPanelState::new();
        state.set_admitted(true);
        state.ensure_catalog(&sample_rules(), None);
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
        assert_eq!(state.pointer_button(cx, cy, MouseButton::Left, true), (true, None));
        assert_eq!(state.pointer_button(cx, cy, MouseButton::Left, false), (true, None));
        assert!(state.is_open());

        let close = state.layout().close_btn;
        let bx = close.x + close.w * 0.5;
        let by = close.y + close.h * 0.5;
        assert_eq!(state.pointer_button(bx, by, MouseButton::Left, true), (true, None));
        assert_eq!(state.pointer_button(bx, by, MouseButton::Left, false), (true, None));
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

        // Toggle Instant Build checkbox.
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
    fn spawn_tab_filters_by_category_and_search_and_arms_map_spawn() {
        let mut state = open_state();
        assert_eq!(state.data.catalog.len(), 4);
        // Switch to Spawn tab.
        let spawn_tab = state.layout().tabs[2].1;
        state.pointer_button(spawn_tab.x + 5.0, spawn_tab.y + 5.0, MouseButton::Left, true);
        state.pointer_button(spawn_tab.x + 5.0, spawn_tab.y + 5.0, MouseButton::Left, false);
        assert_eq!(state.data.tab, CheatTab::Spawn);

        // Filter to Ship.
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

        // Switch back to All, search "grizz", click Spawn At Base.
        let all_btn = state.layout().spawn_filters[0].1;
        state.pointer_button(all_btn.x + 4.0, all_btn.y + 4.0, MouseButton::Left, true);
        state.pointer_button(all_btn.x + 4.0, all_btn.y + 4.0, MouseButton::Left, false);
        let sf = state.layout().spawn_search_field;
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, true);
        state.pointer_button(sf.x + 4.0, sf.y + 4.0, MouseButton::Left, false);
        state.insert_text("grizz");
        assert_eq!(state.data.resolved_spawn_id(), Some("MTNK"));

        let base_btn = state.layout().spawn_at_base_btn;
        state.pointer_button(base_btn.x + 4.0, base_btn.y + 4.0, MouseButton::Left, true);
        let (consumed, action) =
            state.pointer_button(base_btn.x + 4.0, base_btn.y + 4.0, MouseButton::Left, false);
        assert!(consumed);
        assert_eq!(
            action,
            Some(CheatPanelAction::SpawnAtBase {
                type_id: "MTNK".to_owned(),
                count: 10
            })
        );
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
            // (window, frame_bounds, viewport, scale)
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
            for prompt in [None, Some("Click battlefield to place 10x MTNK".to_owned())] {
                let mut state = open_state();
                state.sync_snapshot(CheatPanelSnapshot {
                    active_spawn_prompt: prompt.clone(),
                    viewport,
                    frame_bounds,
                    window_size,
                    scale,
                    ..Default::default()
                });
                // Dragged out of bounds must still clamp inside `frame_bounds`.
                for override_pos in [None, Some([0.0, 0.0]), Some([window_size[0], window_size[1]])]
                {
                    state.data.pos_override = override_pos;
                    let l = state.layout();
                    assert!(
                        l.panel.x >= frame_bounds.x
                            && l.panel.y >= frame_bounds.y
                            && l.panel.right() <= frame_bounds.right() + 0.01
                            && l.panel.bottom() <= frame_bounds.bottom() + 0.01,
                        "panel {:?} escaped frame {:?}",
                        l.panel,
                        frame_bounds
                    );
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
                        l.general_toggles[6].1.bottom() <= bottom_limit + 0.01,
                        "general toggles overlap bottom bar"
                    );
                    assert!(
                        l.reveal_once_btn.bottom() <= bottom_limit + 0.01,
                        "combat actions overlap bottom bar"
                    );
                    assert!(
                        l.spawn_click_map_btn.bottom() <= bottom_limit + 0.01,
                        "spawn buttons {:?} overlap bottom limit {}",
                        l.spawn_click_map_btn,
                        bottom_limit
                    );
                    assert!(l.money_50k_btn.right() <= l.panel.right() + 0.01);
                    assert!(l.damage_presets[3].1.right() <= l.panel.right() + 0.01);
                    assert!(l.spawn_count_presets[4].1.right() <= l.panel.right() + 0.01);
                    assert!(l.spawn_at_base_btn.right() <= l.panel.right() + 0.01);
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
        assert!(state.pointer_moved(tb.x + 24.0, tb.y + 20.0));
        state.cancel_gesture();
        assert!(!state.pointer_moved(tb.x + 30.0, tb.y + 20.0));
        assert_eq!(
            state.pointer_button(tb.x + 30.0, tb.y + 20.0, MouseButton::Left, false),
            (false, None)
        );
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

        // reset_for_new_match clears all user inputs, queued actions, and filters.
        state.queue_action(CheatPanelAction::ResetAll);
        state.data.spawn_search = "ZEP".to_owned();
        state.data.spawn_count_input = "50".to_owned();
        state.data.spawn_filter = SpawnFilter::Aircraft;
        state.reset_for_new_match();
        assert_eq!(state.data.money_input, "10000");
        assert_eq!(state.data.damage_input, "1");
        assert_eq!(state.data.spawn_search, "");
        assert_eq!(state.data.spawn_count_input, "10");
        assert_eq!(state.data.spawn_filter, SpawnFilter::All);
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
        assert_eq!(state.focused_field_ime_state(), Some(("10000", 5, true)));
        state.backspace_focused();
        assert_eq!(state.focused_field_ime_state(), Some(("1000", 4, true)));

        let spawn_tab = state.layout().tabs[2].1;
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
}
