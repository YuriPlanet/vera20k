//! Presentation & projection owner for the experimental C&C 3-style Left
//! Support Powers & Superweapons Sidebar (`[VERA] LeftSupportPowerBar=yes`).
//!
//! - Always compiled (no `#[cfg(feature = "phobos")]`), controlled at runtime
//!   via `RetailOptionsProfile::effective_left_sw_bar()`.
//! - **1-building-1-slot across ALL superweapons, ZERO merging**: expands every
//!   superweapon's `building_shots` into `#1..#N` independent cameos with
//!   individual clocks and readiness labels.
//! - **Split layout (default)** separates Tactical Support (left zone) and
//!   Large Superweapons (right zone) with a vertical divider, both expanding
//!   into unlimited columns rightward; **Flow layout** fills columns
//!   continuously.
//! - **Compact 75% (default)** and **Full 100%** scales toggle live.
//! - Strictly clamps inside the safe vertical band below top-left HUD/messages
//!   and above the bottom Command Bar.
//!
//! ## Dependency rules
//! - Presentation layer (`Layer::Presentation`): depends only on presentation,
//!   render, ui, i18n, assets, rules, and sim — never `AppState`, `FrontendState`,
//!   `MatchState`, or `PlatformState`.

use std::collections::HashSet;

use crate::app::presentation::picture_hud::{PictureHud, covering};
use crate::app::presentation::sidebar_build::{
    CameoStatusLabels, READY_PAD_X, READY_PAD_Y, build_gclock_stage_instance,
    place_canvas_crop_in_slot, status_label_fit, superweapon_status_label,
};
use crate::app::presentation::text_hud::{TextHud, rgb};
use crate::assets::csf_file::CsfFile;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::sidebar_cameo_atlas::SidebarCameoAtlas;
use crate::render::sidebar_chrome::SidebarChromeEntry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::{SuperWeaponKind, SuperWeaponType};
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::superweapon::{SuperWeaponView, superweapon_views_for_owner};
use crate::sim::world::Simulation;
use crate::ui::left_sw_bar::{
    LeftSwBarHit, LeftSwBarInputs, LeftSwBarLayout, LeftSwCategory, LeftSwLayoutMode,
    LeftSwSlotInput, compute_layout,
};
use crate::ui::main_menu_dialogs::options::{LeftSupportPowerLayout, LeftSupportPowerScale};
use crate::ui::sidebar::{Rect, SidebarFrame, SidebarTheme};

/// One expanded runtime superweapon slot on the Left Support Powers bar.
#[derive(Debug, Clone)]
pub(crate) struct LeftSwRuntimeEntry {
    pub(crate) type_id: String,
    pub(crate) display_name: String,
    pub(crate) category: LeftSwCategory,
    pub(crate) building_id: Option<u64>,
    pub(crate) silo_index: Option<usize>,
    pub(crate) rect: Rect,
    pub(crate) view: SuperWeaponView,
}

/// Retained state, layout & drawing trees for the Left Support Powers bar.
///
/// Owned by `MatchPresentationState`; all fields are private so consumers
/// interact through explicit transitions and queries.
pub struct LeftSwBarState {
    expanded: bool,
    show_silo_numbers: bool,
    layout: LeftSwBarLayout,
    entries: Vec<LeftSwRuntimeEntry>,
    claimed: HashSet<String>,
    huds: LeftSwBarHuds,
}

impl Default for LeftSwBarState {
    fn default() -> Self {
        Self {
            expanded: true,
            show_silo_numbers: false,
            layout: LeftSwBarLayout::default(),
            entries: Vec::new(),
            claimed: HashSet::new(),
            huds: LeftSwBarHuds::default(),
        }
    }
}

impl LeftSwBarState {
    /// Reset state for a newly loaded match.
    pub(crate) fn reset(&mut self) {
        self.expanded = true;
        self.show_silo_numbers = false;
        self.layout = LeftSwBarLayout::default();
        self.entries.clear();
        self.claimed.clear();
    }

    /// Clear active geometry when disabled or when no local house is active.
    pub(crate) fn clear_plan(&mut self) {
        self.show_silo_numbers = false;
        self.layout = LeftSwBarLayout::default();
        self.entries.clear();
        self.claimed.clear();
    }

    /// Install the newly computed layout, slot entries, claimed superweapon
    /// section ids, and whether `#1..#N` silo index badges are shown.
    pub(crate) fn set_plan(
        &mut self,
        layout: LeftSwBarLayout,
        entries: Vec<LeftSwRuntimeEntry>,
        claimed: HashSet<String>,
        show_silo_numbers: bool,
    ) {
        self.show_silo_numbers = show_silo_numbers;
        self.layout = layout;
        self.entries = entries;
        self.claimed = claimed;
    }

    pub(crate) fn show_silo_numbers(&self) -> bool {
        self.show_silo_numbers
    }

    pub(crate) fn claims_type(&self, type_id: &str) -> bool {
        self.claimed.contains(type_id)
    }

    pub(crate) fn is_visible(&self) -> bool {
        self.layout.visible
    }

    pub(crate) fn is_expanded(&self) -> bool {
        self.expanded
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.entries.is_empty() && !self.layout.visible
    }

    pub(crate) fn toggle_expanded(&mut self) {
        self.expanded = !self.expanded;
    }

    pub fn contains_point(&self, x: f32, y: f32) -> bool {
        self.layout.contains_point(x, y)
    }

    pub(crate) fn hit_test(&self, x: f32, y: f32) -> Option<LeftSwBarHit> {
        self.layout.hit_test(x, y)
    }

    pub(crate) fn entries(&self) -> &[LeftSwRuntimeEntry] {
        &self.entries
    }

    pub(crate) fn entry(&self, index: usize) -> Option<&LeftSwRuntimeEntry> {
        self.entries.get(index)
    }

    pub(crate) fn panel_rect(&self) -> Option<Rect> {
        (self.layout.visible && self.layout.expanded).then_some(self.layout.panel_rect)
    }

    pub(crate) fn toggle_rect(&self) -> Option<Rect> {
        self.layout.visible.then_some(self.layout.toggle_rect)
    }
}

#[derive(Default)]
struct LeftSwBarHuds {
    cameo: PictureHud,
    gclock: PictureHud,
    chrome: TextHud,
    labels: TextHud,
    badges: TextHud,
}

#[derive(Default)]
pub(crate) struct LeftSwBarInstances {
    pub(crate) chrome_fill: Vec<SpriteInstance>,
    pub(crate) chrome_text: Vec<SpriteInstance>,
    pub(crate) cameo: Vec<SpriteInstance>,
    pub(crate) gclock: Vec<SpriteInstance>,
    pub(crate) overlay: Vec<SpriteInstance>,
    pub(crate) text: Vec<SpriteInstance>,
    pub(crate) badge_fill: Vec<SpriteInstance>,
    pub(crate) badge_text: Vec<SpriteInstance>,
}

/// Classify a superweapon as a Large Superweapon (right zone in Split mode) vs
/// Tactical Support Power (left zone in Split mode).
pub(crate) fn classify_superweapon(sw: &SuperWeaponType) -> LeftSwCategory {
    if sw.shows_timer()
        || matches!(
            sw.kind,
            SuperWeaponKind::MultiMissile
                | SuperWeaponKind::LightningStorm
                | SuperWeaponKind::IronCurtain
                | SuperWeaponKind::ChronoSphere
                | SuperWeaponKind::PsychicDominator
                | SuperWeaponKind::GeneticConverter
                | SuperWeaponKind::IonCannon
        )
    {
        LeftSwCategory::LargeSuperweapon
    } else {
        LeftSwCategory::TacticalSupport
    }
}

/// Expand active superweapon views into 1-building-1-slot entries with ZERO
/// merging. Each silo / provider building in `building_shots` gets its own
/// dedicated slot (`#1..#N`) with its own progress clock and Ready status.
pub(crate) fn expand_views_one_building_per_slot(
    rules: &RuleSet,
    interner: &StringInterner,
    csf: Option<&CsfFile>,
    views: &[SuperWeaponView],
) -> (Vec<LeftSwSlotInput>, Vec<SuperWeaponView>) {
    let mut visible: Vec<(&SuperWeaponView, &str, &SuperWeaponType, LeftSwCategory)> = views
        .iter()
        .filter(|view| view.ares_show_cameo)
        .filter_map(|view| {
            let section = interner.resolve(view.type_id);
            let sw = rules.super_weapon(section)?;
            Some((view, section, sw, classify_superweapon(sw)))
        })
        .collect();

    visible.sort_by_key(|(_, section, _, category)| {
        (
            usize::from(*category == LeftSwCategory::LargeSuperweapon),
            rules.super_weapon_index(section).unwrap_or(usize::MAX),
        )
    });

    let mut inputs = Vec::new();
    let mut expanded_views = Vec::new();
    for (view, section, sw, category) in visible {
        let ui_name = crate::assets::csf_file::type_ui_name(sw.ui_name.as_deref(), csf);
        let display_name = if ui_name.is_empty() {
            section.to_owned()
        } else {
            ui_name
        };

        if view.building_shots.len() >= 2 {
            for (idx, shot) in view.building_shots.iter().enumerate() {
                let mut slot_view = view.clone();
                slot_view.progress = shot.progress;
                slot_view.display = shot.display;
                slot_view.is_ready = shot.is_ready;
                slot_view.can_fire = shot.is_ready && view.can_fire;
                inputs.push(LeftSwSlotInput {
                    type_id: section.to_owned(),
                    display_name: display_name.clone(),
                    category,
                    building_id: Some(shot.building_id),
                    silo_index: Some(idx + 1),
                    is_ready: slot_view.can_fire,
                });
                expanded_views.push(slot_view);
            }
        } else {
            let building_id = view.building_shots.first().map(|s| s.building_id);
            inputs.push(LeftSwSlotInput {
                type_id: section.to_owned(),
                display_name,
                category,
                building_id,
                silo_index: None,
                is_ready: view.can_fire,
            });
            expanded_views.push(view.clone());
        }
    }
    (inputs, expanded_views)
}

/// Inputs required to plan the Left Support Powers bar for one sidebar refresh.
pub(crate) struct LeftSwPlanParams<'a> {
    pub(crate) active: bool,
    pub(crate) expanded: bool,
    pub(crate) rules: &'a RuleSet,
    pub(crate) interner: &'a StringInterner,
    pub(crate) csf: Option<&'a CsfFile>,
    pub(crate) font: &'a BitFont,
    pub(crate) views: &'a [SuperWeaponView],
    pub(crate) frame: SidebarFrame,
    pub(crate) screen_size: (f32, f32),
    pub(crate) message_rows: usize,
    pub(crate) layout_pref: LeftSupportPowerLayout,
    pub(crate) scale_pref: LeftSupportPowerScale,
}

fn zone_header_title(category: LeftSwCategory, count: usize) -> String {
    match category {
        LeftSwCategory::TacticalSupport => {
            format!("{} ({count})", crate::i18n::tr("VERA:LeftSwSupportZone"))
        }
        LeftSwCategory::LargeSuperweapon => {
            format!("{} ({count})", crate::i18n::tr("VERA:LeftSwSuperZone"))
        }
    }
}

fn collapsed_pill_title(total_count: usize, ready_count: usize) -> String {
    if ready_count > 0 {
        format!(
            "{} {} · {} {} >>",
            crate::i18n::tr("VERA:LeftSwPill"),
            total_count,
            crate::i18n::tr("VERA:LeftSwReadyShort"),
            ready_count
        )
    } else {
        format!("{} {} >>", crate::i18n::tr("VERA:LeftSwPill"), total_count)
    }
}

/// Plan the Left Support Powers bar for the current sidebar refresh, returning
/// `(layout, entries, claimed_type_sections)` so `sidebar_render` removes every
/// claimed superweapon from the right sidebar's Tab 1 (Defense) — and restores
/// them immediately when toggled off.
pub(crate) fn plan(
    params: LeftSwPlanParams<'_>,
) -> (LeftSwBarLayout, Vec<LeftSwRuntimeEntry>, HashSet<String>) {
    if !params.active {
        return (LeftSwBarLayout::default(), Vec::new(), HashSet::new());
    }

    let (slot_inputs, expanded_views) =
        expand_views_one_building_per_slot(params.rules, params.interner, params.csf, params.views);
    if slot_inputs.is_empty() {
        return (LeftSwBarLayout::default(), Vec::new(), HashSet::new());
    }

    let claimed: HashSet<String> = slot_inputs.iter().map(|s| s.type_id.clone()).collect();
    let ui_scale = params.frame.scale();

    // Dynamic safe vertical band: stay cleanly below top-left messages/HUD
    // and strictly above the bottom Command Bar, anchored inside `tac_x`.
    let msg_bottom = (28.0 + (params.message_rows.min(4) as f32) * 19.0) * ui_scale;
    let (tac_x, tac_y, _, tac_h) = params.frame.tactical_rect();
    let safe_left_x = tac_x as f32;
    let safe_top_y = ((tac_y as f32) + 70.0 * ui_scale).max((tac_y as f32) + msg_bottom);
    let safe_bottom_y = ((tac_y + tac_h) as f32 - 8.0 * ui_scale).max(safe_top_y + 64.0);

    let layout_mode = match params.layout_pref {
        LeftSupportPowerLayout::Split => LeftSwLayoutMode::Split,
        LeftSupportPowerLayout::Flow => LeftSwLayoutMode::Flow,
    };
    let scale_factor = match params.scale_pref {
        LeftSupportPowerScale::Compact75 => 0.75,
        LeftSupportPowerScale::Full100 => 1.0,
    };

    let support_count = slot_inputs
        .iter()
        .filter(|s| s.category == LeftSwCategory::TacticalSupport)
        .count();
    let super_count = slot_inputs.len().saturating_sub(support_count);
    let header_pad = (8.0 * ui_scale).round();
    let min_support_w = if support_count > 0 {
        params.font.text_width(&zone_header_title(
            LeftSwCategory::TacticalSupport,
            support_count,
        )) as f32
            + header_pad
    } else {
        0.0
    };
    let min_super_w = if super_count > 0 {
        params.font.text_width(&zone_header_title(
            LeftSwCategory::LargeSuperweapon,
            super_count,
        )) as f32
            + header_pad
    } else {
        0.0
    };
    let ready_count = slot_inputs.iter().filter(|s| s.is_ready).count();
    let min_pill_w = params
        .font
        .text_width(&collapsed_pill_title(slot_inputs.len(), ready_count.max(1)))
        as f32
        + (16.0 * ui_scale).round();

    let layout = compute_layout(&LeftSwBarInputs {
        enabled: true,
        expanded: params.expanded,
        layout_mode,
        scale_factor,
        ui_scale,
        safe_left_x,
        safe_top_y,
        safe_bottom_y,
        screen_size: params.screen_size,
        min_zone_widths: [min_support_w, min_super_w],
        min_pill_width: min_pill_w,
        slots: &slot_inputs,
    });

    let entries: Vec<LeftSwRuntimeEntry> = layout
        .placed_slots
        .iter()
        .filter_map(|placed| {
            let input = slot_inputs.get(placed.input_index)?;
            let view = expanded_views.get(placed.input_index)?;
            Some(LeftSwRuntimeEntry {
                type_id: input.type_id.clone(),
                display_name: input.display_name.clone(),
                category: input.category,
                building_id: input.building_id,
                silo_index: input.silo_index,
                rect: placed.rect,
                view: view.clone(),
            })
        })
        .collect();

    (layout, entries, claimed)
}

/// Per-frame live draw-state refresh (`progress`, `display`, `is_ready`,
/// `can_fire`, `can_afford`, `constraints_blocked`, and collapsed-pill ready
/// counts) without rebuilding geometry on ticks where membership did not change.
pub(crate) fn refresh_draw_state(
    bar: &mut LeftSwBarState,
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) {
    if !bar.layout.visible {
        return;
    }
    let views = superweapon_views_for_owner(sim, rules, &owner);
    let mut ready_total = 0usize;
    let mut ready_support = 0usize;
    let mut ready_super = 0usize;
    if bar.entries.is_empty() {
        // Collapsed pill: recompute live ready count directly from active views.
        for view in &views {
            if !view.ares_show_cameo {
                continue;
            }
            let section = sim.interner().resolve(view.type_id);
            if rules.super_weapon(section).is_none() {
                continue;
            }
            if view.building_shots.len() >= 2 {
                if view.can_fire {
                    ready_total += view.building_shots.iter().filter(|s| s.is_ready).count();
                }
            } else if view.can_fire {
                ready_total += 1;
            }
        }
        bar.layout.ready_count = ready_total;
        return;
    }
    for entry in &mut bar.entries {
        let Some(live) = views.iter().find(|view| {
            sim.interner()
                .resolve(view.type_id)
                .eq_ignore_ascii_case(&entry.type_id)
        }) else {
            continue;
        };
        if let Some(bid) = entry.building_id
            && live.building_shots.len() >= 2
            && let Some(shot) = live.building_shots.iter().find(|s| s.building_id == bid)
        {
            let mut slot_view = live.clone();
            slot_view.progress = shot.progress;
            slot_view.display = shot.display;
            slot_view.is_ready = shot.is_ready;
            slot_view.can_fire = shot.is_ready && live.can_fire;
            entry.view = slot_view;
        } else {
            entry.view = live.clone();
        }
        if entry.view.can_fire {
            ready_total += 1;
            match entry.category {
                LeftSwCategory::TacticalSupport => ready_support += 1,
                LeftSwCategory::LargeSuperweapon => ready_super += 1,
            }
        }
    }
    bar.layout.ready_count = ready_total;
    for header in &mut bar.layout.zone_headers {
        header.ready_count = match header.category {
            LeftSwCategory::TacticalSupport => ready_support,
            LeftSwCategory::LargeSuperweapon => ready_super,
        };
    }
}

/// Faction-styled vector chrome palette (Allied / Soviet / Yuri).
struct SwPalette {
    panel_bg: [f32; 3],
    border: [f32; 3],
    accent: [f32; 3],
    divider: [f32; 3],
    header_bg: [f32; 3],
    pill_bg: [f32; 3],
    ready_glow: [f32; 3],
    badge_bg: [f32; 3],
    text_main: [f32; 3],
    text_header: [f32; 3],
}

fn palette_for_theme(theme: SidebarTheme, custom_side_tint: Option<[f32; 3]>) -> SwPalette {
    if let Some([r, g, b]) = custom_side_tint {
        let mix_white = |c: f32, t: f32| c + (1.0 - c) * t;
        return SwPalette {
            panel_bg: [0.04 + r * 0.08, 0.05 + g * 0.08, 0.06 + b * 0.08],
            border: [r * 0.78, g * 0.78, b * 0.78],
            accent: [mix_white(r, 0.30), mix_white(g, 0.30), mix_white(b, 0.30)],
            divider: [r * 0.65, g * 0.65, b * 0.65],
            header_bg: [0.06 + r * 0.16, 0.07 + g * 0.16, 0.08 + b * 0.16],
            pill_bg: [0.05 + r * 0.12, 0.06 + g * 0.12, 0.07 + b * 0.12],
            ready_glow: [mix_white(r, 0.35), mix_white(g, 0.35), mix_white(b, 0.35)],
            badge_bg: [0.03 + r * 0.04, 0.03 + g * 0.04, 0.04 + b * 0.04],
            text_main: [0.95, 0.97, 0.99],
            text_header: [mix_white(r, 0.45), mix_white(g, 0.45), mix_white(b, 0.45)],
        };
    }
    match theme {
        SidebarTheme::Soviet => SwPalette {
            panel_bg: [0.11, 0.05, 0.05],
            border: [0.76, 0.24, 0.18],
            accent: [0.98, 0.78, 0.22],
            divider: [0.68, 0.28, 0.20],
            header_bg: [0.24, 0.09, 0.09],
            pill_bg: [0.18, 0.07, 0.07],
            ready_glow: [0.98, 0.84, 0.24],
            badge_bg: [0.06, 0.03, 0.03],
            text_main: [0.98, 0.94, 0.88],
            text_header: [0.98, 0.80, 0.34],
        },
        SidebarTheme::Yuri => SwPalette {
            panel_bg: [0.09, 0.06, 0.14],
            border: [0.58, 0.32, 0.78],
            accent: [0.90, 0.72, 0.98],
            divider: [0.52, 0.30, 0.70],
            header_bg: [0.19, 0.10, 0.28],
            pill_bg: [0.15, 0.08, 0.23],
            ready_glow: [0.36, 0.94, 0.56],
            badge_bg: [0.05, 0.03, 0.08],
            text_main: [0.95, 0.92, 0.99],
            text_header: [0.92, 0.74, 0.98],
        },
        SidebarTheme::Allied => SwPalette {
            panel_bg: [0.05, 0.09, 0.15],
            border: [0.26, 0.56, 0.86],
            accent: [0.96, 0.84, 0.32],
            divider: [0.24, 0.50, 0.78],
            header_bg: [0.09, 0.18, 0.30],
            pill_bg: [0.07, 0.14, 0.24],
            ready_glow: [0.98, 0.86, 0.28],
            badge_bg: [0.03, 0.05, 0.09],
            text_main: [0.94, 0.97, 1.00],
            text_header: [0.76, 0.90, 1.00],
        },
    }
}

const DEPTH_PANEL: f32 = 0.00048;
const DEPTH_CAMEO: f32 = 0.00045;
const DEPTH_STRIP: f32 = 0.00042;
const DEPTH_TEXT: f32 = 0.00041;
const DEPTH_CLOCK: f32 = 0.00040;
const DEPTH_BADGE: f32 = 0.00038;
const DEPTH_BADGE_TEXT: f32 = 0.00037;

fn draw_box(
    hud: &mut TextHud,
    rect: Rect,
    camera: [f32; 2],
    color: [f32; 3],
    alpha: f32,
    depth: f32,
) {
    let rgba = vera20k_gui::Rgba(
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (alpha.clamp(0.0, 1.0) * 255.0).round() as u8,
    );
    hud.fill_tinted(
        covering(rect.x, rect.y, rect.w, rect.h),
        [rect.x + camera[0], rect.y + camera[1]],
        [rect.w, rect.h],
        rgba,
        depth,
        Some(color),
    );
}

fn draw_border(
    hud: &mut TextHud,
    rect: Rect,
    camera: [f32; 2],
    color: [f32; 3],
    thickness: f32,
    depth: f32,
) {
    let edges = [
        Rect {
            x: rect.x,
            y: rect.y,
            w: rect.w,
            h: thickness,
        },
        Rect {
            x: rect.x,
            y: rect.y + rect.h - thickness,
            w: rect.w,
            h: thickness,
        },
        Rect {
            x: rect.x,
            y: rect.y,
            w: thickness,
            h: rect.h,
        },
        Rect {
            x: rect.x + rect.w - thickness,
            y: rect.y,
            w: thickness,
            h: rect.h,
        },
    ];
    for edge in edges {
        draw_box(hud, edge, camera, color, 1.0, depth);
    }
}

fn draw_centered_text(
    hud: &mut TextHud,
    font: &BitFont,
    rect: Rect,
    camera: [f32; 2],
    text: &str,
    color: [f32; 3],
    depth: f32,
) {
    let max_w = (rect.w - 4.0).max(6.0) as u32;
    let fit = font.fit_line(text, max_w);
    let tw = font.fitted(fit, |f| f.text_width(text)) as f32;
    let th = font.cell_height();
    let tx = (rect.x + ((rect.w - tw) * 0.5).max(0.0)).floor();
    let ty = (rect.y + ((rect.h - th) * 0.5).max(0.0)).floor();
    hud.fitted_text(
        covering(rect.x, rect.y, rect.w, rect.h),
        text,
        [tx + camera[0], ty + camera[1]],
        color,
        depth,
        fit,
    );
}

fn picture(hud: &mut PictureHud, instance: SpriteInstance) {
    let ([x, y], [w, h]) = (instance.position, instance.size);
    hud.picture(covering(x, y, w, h), instance);
}

/// Inputs for building one frame of Left Support Powers draw instances.
pub(crate) struct LeftSwBuildParams<'a> {
    pub(crate) active: bool,
    pub(crate) theme: SidebarTheme,
    /// Optional Ares `[Side] ToolTipColor=` RGB tint for 4th+ custom mod sides
    /// (`side_index >= 3`, Ares extension-platform factions), keeping hand-tuned
    /// palettes for Allied / Soviet / Yuri (`0..=2`).
    pub(crate) custom_side_tint: Option<[f32; 3]>,
    pub(crate) cursor: (f32, f32),
    pub(crate) camera: [f32; 2],
    pub(crate) font: &'a BitFont,
    pub(crate) cameo_atlas: Option<&'a SidebarCameoAtlas>,
    pub(crate) gclock_frames: &'a [SidebarChromeEntry],
    pub(crate) labels: CameoStatusLabels<'a>,
    pub(crate) ready_tint: [f32; 3],
    pub(crate) has_darken: bool,
}

/// Build all screen-fixed draw layers for the Left Support Powers bar.
pub(crate) fn build_instances(
    bar: &mut LeftSwBarState,
    params: LeftSwBuildParams<'_>,
) -> LeftSwBarInstances {
    let layout = &bar.layout;
    let entries = &bar.entries;
    let huds = &mut bar.huds;
    let camera = params.camera;
    let font = params.font;
    let cursor = params.cursor;

    huds.cameo.begin();
    huds.gclock.begin();
    huds.chrome.begin();
    huds.labels.begin();
    huds.badges.begin();

    if params.active && layout.visible {
        let pal = palette_for_theme(params.theme, params.custom_side_tint);
        let toggle_hovered = layout.toggle_rect.contains(cursor.0, cursor.1);

        if !layout.expanded {
            draw_box(
                &mut huds.chrome,
                layout.toggle_rect,
                camera,
                pal.pill_bg,
                0.92,
                DEPTH_PANEL,
            );
            let pill_border = if layout.ready_count > 0 {
                pal.ready_glow
            } else if toggle_hovered {
                pal.accent
            } else {
                pal.border
            };
            draw_border(
                &mut huds.chrome,
                layout.toggle_rect,
                camera,
                pill_border,
                1.0,
                DEPTH_BADGE,
            );
            let label = collapsed_pill_title(layout.total_count, layout.ready_count);
            draw_centered_text(
                &mut huds.chrome,
                font,
                layout.toggle_rect,
                camera,
                &label,
                if layout.ready_count > 0 {
                    pal.ready_glow
                } else {
                    pal.text_main
                },
                DEPTH_BADGE_TEXT,
            );
        } else {
            // Expanded faction chrome panel + zone headers + divider + collapse tab.
            draw_box(
                &mut huds.chrome,
                layout.panel_rect,
                camera,
                pal.panel_bg,
                0.90,
                DEPTH_PANEL,
            );
            draw_border(
                &mut huds.chrome,
                layout.panel_rect,
                camera,
                pal.border,
                1.0,
                DEPTH_BADGE,
            );

            for header in &layout.zone_headers {
                draw_box(
                    &mut huds.chrome,
                    header.rect,
                    camera,
                    pal.header_bg,
                    0.94,
                    DEPTH_PANEL,
                );
                let title = zone_header_title(header.category, header.count);
                draw_centered_text(
                    &mut huds.chrome,
                    font,
                    header.rect,
                    camera,
                    &title,
                    pal.text_header,
                    DEPTH_BADGE_TEXT,
                );
            }

            if let Some(div) = layout.divider_rect {
                draw_box(
                    &mut huds.chrome,
                    div,
                    camera,
                    pal.divider,
                    0.85,
                    DEPTH_BADGE,
                );
            }

            // Collapse tab (`<<`) attached flush to the right side of the panel.
            draw_box(
                &mut huds.chrome,
                layout.toggle_rect,
                camera,
                pal.pill_bg,
                0.92,
                DEPTH_PANEL,
            );
            draw_border(
                &mut huds.chrome,
                layout.toggle_rect,
                camera,
                if toggle_hovered {
                    pal.accent
                } else {
                    pal.border
                },
                1.0,
                DEPTH_BADGE,
            );
            draw_centered_text(
                &mut huds.chrome,
                font,
                layout.toggle_rect,
                camera,
                "<<",
                if toggle_hovered {
                    pal.accent
                } else {
                    pal.text_main
                },
                DEPTH_BADGE_TEXT,
            );

            for entry in entries {
                let slot = entry.rect;
                let hovered = slot.contains(cursor.0, cursor.1);

                // Slot frame backdrop (visible even if a cameo lacks custom art).
                draw_box(
                    &mut huds.chrome,
                    slot,
                    camera,
                    pal.badge_bg,
                    0.85,
                    DEPTH_PANEL,
                );

                if let Some(cameo) = params
                    .cameo_atlas
                    .and_then(|a| a.superweapon(&entry.type_id))
                    && let Some(placed) = place_canvas_crop_in_slot(
                        slot,
                        cameo.canvas_size,
                        cameo.crop_origin,
                        cameo.pixel_size,
                        camera,
                    )
                {
                    let mut instance = SpriteInstance {
                        position: [placed.x, placed.y],
                        size: [placed.w, placed.h],
                        uv_origin: cameo.uv_origin,
                        uv_size: cameo.uv_size,
                        depth: DEPTH_CAMEO,
                        tint: [1.0, 1.0, 1.0],
                        alpha: 1.0,
                        ..Default::default()
                    };
                    if !entry.view.sidebar_enabled() {
                        instance.tint = [0.5, 0.5, 0.5];
                    }
                    picture(&mut huds.cameo, instance);
                }

                if entry.view.display.draw_progress
                    && let Some(mut clock) = build_gclock_stage_instance(
                        params.gclock_frames,
                        entry.view.display.stage,
                        slot,
                        camera,
                    )
                {
                    clock.depth = DEPTH_CLOCK;
                    picture(&mut huds.gclock, clock);
                }

                // Ready / Hold / Charging / Active strip across top of cameo.
                let readiness = superweapon_status_label(
                    Some(&entry.view.display_name),
                    entry.view.display,
                    params.labels,
                )
                .or(entry.view.is_ready.then_some(params.labels.ready));
                if let Some(text) = readiness
                    && params.has_darken
                {
                    let fit = status_label_fit(font, text, slot.w, None);
                    let text_w = font.fitted(fit, |f| f.text_width(text)) as f32;
                    let strip_w = (text_w + READY_PAD_X * 2.0).min(slot.w);
                    let strip_h = (font.cell_height() + READY_PAD_Y * 2.0).min(slot.h);
                    let strip_x = slot.x + (slot.w - strip_w) * 0.5;
                    let strip_y = slot.y;
                    huds.labels.fill(
                        covering(strip_x, strip_y, strip_w, strip_h),
                        [strip_x + camera[0], strip_y + camera[1]],
                        [strip_w, strip_h],
                        rgb([255; 3]),
                        DEPTH_STRIP,
                    );
                    let text_x = slot.x + (slot.w - text_w) * 0.5;
                    let text_y = slot.y + READY_PAD_Y;
                    huds.labels.fitted_text(
                        covering(text_x, text_y, text_w, font.cell_height()),
                        text,
                        [text_x + camera[0], text_y + camera[1]],
                        params.ready_tint,
                        DEPTH_TEXT,
                        fit,
                    );
                }

                // Multi-silo `#1..#N` badge in bottom-right corner (opt-in, default off).
                if bar.show_silo_numbers
                    && let Some(silo_idx) = entry.silo_index
                {
                    let tag = format!("#{silo_idx}");
                    let badge_h = (font.cell_height() + 2.0).min(slot.h * 0.45);
                    let badge_w = ((font.text_width(&tag) as f32) + 6.0).clamp(18.0, slot.w * 0.65);
                    let badge_rect = Rect {
                        x: slot.x + slot.w - badge_w - 1.0,
                        y: slot.y + slot.h - badge_h - 1.0,
                        w: badge_w,
                        h: badge_h,
                    };
                    draw_box(
                        &mut huds.badges,
                        badge_rect,
                        camera,
                        pal.badge_bg,
                        0.88,
                        DEPTH_BADGE,
                    );
                    draw_centered_text(
                        &mut huds.badges,
                        font,
                        badge_rect,
                        camera,
                        &tag,
                        if entry.view.can_fire {
                            pal.ready_glow
                        } else {
                            pal.text_main
                        },
                        DEPTH_BADGE_TEXT,
                    );
                }

                // Highlight border: Hover accent or Ready glow (only when fireable, not on Hold).
                if hovered {
                    draw_border(&mut huds.badges, slot, camera, pal.accent, 1.5, DEPTH_BADGE);
                } else if entry.view.can_fire {
                    draw_border(
                        &mut huds.badges,
                        slot,
                        camera,
                        pal.ready_glow,
                        1.0,
                        DEPTH_BADGE,
                    );
                }
            }
        }
    }

    huds.chrome.finish(font);
    huds.labels.finish(font);
    huds.badges.finish(font);
    LeftSwBarInstances {
        chrome_fill: huds.chrome.boxes().copied().collect(),
        chrome_text: huds.chrome.glyphs().copied().collect(),
        cameo: huds.cameo.finish().to_vec(),
        gclock: huds.gclock.finish().to_vec(),
        overlay: huds.labels.boxes().copied().collect(),
        text: huds.labels.glyphs().copied().collect(),
        badge_fill: huds.badges.boxes().copied().collect(),
        badge_text: huds.badges.glyphs().copied().collect(),
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::superweapon::{SuperWeaponBuildingShot, SuperWeaponDisplay, SuperWeaponStatus};

    #[test]
    fn expands_multiple_silos_one_building_per_slot_with_zero_merging() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n\
             [SuperWeaponTypes]\n0=SpyPlaneSpecial\n1=NukeSpecial\n\
             [SpyPlaneSpecial]\nType=SpyPlane\nRechargeTime=3\nShowTimer=no\n\
             [NukeSpecial]\nType=MultiMissile\nRechargeTime=10\nShowTimer=yes\n",
        ))
        .expect("rules");
        let mut interner = StringInterner::new();
        let spy_id = interner.intern("SpyPlaneSpecial");
        let nuke_id = interner.intern("NukeSpecial");

        let views = vec![
            SuperWeaponView {
                type_id: spy_id,
                use_ai_targeting: false,
                display_name: "SpyPlaneSpecial".to_owned(),
                progress: 1.0,
                display: SuperWeaponDisplay {
                    stage: 54,
                    draw_progress: false,
                    status: Some(SuperWeaponStatus::Ready),
                },
                is_ready: true,
                is_online: true,
                should_flash_tab: true,
                can_fire: true,
                can_afford: true,
                constraints_blocked: false,
                ares_refusal: None,
                ready_shots: 1,
                building_shots: Vec::new(),
                ares_show_cameo: true,
                phobos_tab_index: 1,
            },
            SuperWeaponView {
                type_id: nuke_id,
                use_ai_targeting: false,
                display_name: "NukeSpecial".to_owned(),
                progress: 1.0,
                display: SuperWeaponDisplay {
                    stage: 54,
                    draw_progress: false,
                    status: Some(SuperWeaponStatus::Ready),
                },
                is_ready: true,
                is_online: true,
                should_flash_tab: true,
                can_fire: true,
                can_afford: true,
                constraints_blocked: false,
                ares_refusal: None,
                ready_shots: 2,
                building_shots: vec![
                    SuperWeaponBuildingShot {
                        building_id: 101,
                        progress: 1.0,
                        display: SuperWeaponDisplay {
                            stage: 54,
                            draw_progress: false,
                            status: Some(SuperWeaponStatus::Ready),
                        },
                        is_ready: true,
                        frames_left: 0,
                    },
                    SuperWeaponBuildingShot {
                        building_id: 102,
                        progress: 1.0,
                        display: SuperWeaponDisplay {
                            stage: 54,
                            draw_progress: false,
                            status: Some(SuperWeaponStatus::Ready),
                        },
                        is_ready: true,
                        frames_left: 0,
                    },
                    SuperWeaponBuildingShot {
                        building_id: 103,
                        progress: 0.5,
                        display: SuperWeaponDisplay {
                            stage: 27,
                            draw_progress: true,
                            status: None,
                        },
                        is_ready: false,
                        frames_left: 4500,
                    },
                    SuperWeaponBuildingShot {
                        building_id: 104,
                        progress: 0.25,
                        display: SuperWeaponDisplay {
                            stage: 13,
                            draw_progress: true,
                            status: None,
                        },
                        is_ready: false,
                        frames_left: 6750,
                    },
                ],
                ares_show_cameo: true,
                phobos_tab_index: 1,
            },
        ];

        let (slots, expanded_views) =
            expand_views_one_building_per_slot(&rules, &interner, None, &views);
        assert_eq!(
            slots.len(),
            5,
            "1 spy plane + 4 independent nuclear silos = 5 slots"
        );
        assert_eq!(expanded_views.len(), 5);
        assert_eq!(slots[0].category, LeftSwCategory::TacticalSupport);
        assert_eq!(slots[0].silo_index, None);

        for idx in 0..4 {
            assert_eq!(slots[1 + idx].category, LeftSwCategory::LargeSuperweapon);
            assert_eq!(slots[1 + idx].silo_index, Some(idx + 1));
            assert_eq!(slots[1 + idx].building_id, Some(101 + idx as u64));
        }
        assert!(expanded_views[1].is_ready);
        assert!(expanded_views[2].is_ready);
        assert!(!expanded_views[3].is_ready);
        assert!(!expanded_views[4].is_ready);
    }

    #[test]
    fn screen_fixed_boxes_compensate_for_scrolled_ui_camera() {
        let font = crate::render::bit_font::tests::make_test_font(&[(u16::from(b'S'), 6)], 4);
        let mut hud = TextHud::default();
        let rect = Rect {
            x: 4.0,
            y: 360.0,
            w: 120.0,
            h: 180.0,
        };
        let camera = [1420.0, 985.0];
        hud.begin();
        draw_box(&mut hud, rect, camera, [0.1, 0.2, 0.3], 0.9, DEPTH_PANEL);
        draw_centered_text(
            &mut hud,
            &font,
            rect,
            camera,
            "S",
            [1.0, 1.0, 1.0],
            DEPTH_TEXT,
        );
        hud.finish(&font);
        let first = hud.boxes().next().expect("panel quad");
        assert_eq!(first.position, [rect.x + camera[0], rect.y + camera[1]]);
        assert_eq!(first.size, [rect.w, rect.h]);
        let glyph = hud.glyphs().next().expect("centered text glyph");
        assert!(glyph.position[0] >= rect.x + camera[0]);
        assert!(glyph.position[1] >= rect.y + camera[1]);
    }

    #[test]
    fn low_power_hold_suppresses_ready_flag_on_expanded_slots() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n\
             [SuperWeaponTypes]\n0=NukeSpecial\n\
             [NukeSpecial]\nType=MultiMissile\nRechargeTime=10\nShowTimer=yes\n",
        ))
        .expect("rules");
        let mut interner = StringInterner::new();
        let nuke_id = interner.intern("NukeSpecial");
        let hold_display = SuperWeaponDisplay {
            stage: 54,
            draw_progress: false,
            status: Some(SuperWeaponStatus::Hold),
        };
        let views = vec![SuperWeaponView {
            type_id: nuke_id,
            use_ai_targeting: false,
            display_name: "NukeSpecial".to_owned(),
            progress: 1.0,
            display: hold_display,
            is_ready: true,
            is_online: false,
            should_flash_tab: false,
            can_fire: false,
            can_afford: true,
            constraints_blocked: false,
            ares_refusal: None,
            ready_shots: 2,
            building_shots: vec![
                SuperWeaponBuildingShot {
                    building_id: 201,
                    progress: 1.0,
                    display: hold_display,
                    is_ready: true,
                    frames_left: 0,
                },
                SuperWeaponBuildingShot {
                    building_id: 202,
                    progress: 1.0,
                    display: hold_display,
                    is_ready: true,
                    frames_left: 0,
                },
            ],
            ares_show_cameo: true,
            phobos_tab_index: 1,
        }];
        let (slots, expanded_views) =
            expand_views_one_building_per_slot(&rules, &interner, None, &views);
        assert_eq!(slots.len(), 2);
        assert!(
            slots.iter().all(|s| !s.is_ready),
            "Low Power Hold must not count as Ready in slot inputs or collapsed pill"
        );
        assert!(expanded_views.iter().all(|v| !v.can_fire));
    }

    #[test]
    fn cameo_visibility_matches_ares_show_cameo_so_nothing_leaks_to_right_tab() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[Countries]\n0=Americans\n\
             [SuperWeaponTypes]\n0=VisibleShowCameoNo\n1=HiddenAutoFire\n\
             [VisibleShowCameoNo]\nType=SpyPlane\nSW.ShowCameo=no\n\
             [HiddenAutoFire]\nType=SpyPlane\nSW.AutoFire=yes\nSW.ShowCameo=no\n",
        ))
        .expect("rules");
        let mut interner = StringInterner::new();
        let visible_id = interner.intern("VisibleShowCameoNo");
        let hidden_id = interner.intern("HiddenAutoFire");
        let make_view = |type_id, name: &str, ares_show_cameo| SuperWeaponView {
            type_id,
            use_ai_targeting: false,
            display_name: name.to_owned(),
            progress: 1.0,
            display: SuperWeaponDisplay {
                stage: 54,
                draw_progress: false,
                status: Some(SuperWeaponStatus::Ready),
            },
            is_ready: true,
            is_online: true,
            should_flash_tab: true,
            can_fire: true,
            can_afford: true,
            constraints_blocked: false,
            ares_refusal: None,
            ready_shots: 1,
            building_shots: Vec::new(),
            ares_show_cameo,
            phobos_tab_index: 1,
        };
        let views = vec![
            make_view(visible_id, "VisibleShowCameoNo", true),
            make_view(hidden_id, "HiddenAutoFire", false),
        ];
        let (slots, _) = expand_views_one_building_per_slot(&rules, &interner, None, &views);
        assert_eq!(slots.len(), 1);
        assert_eq!(slots[0].type_id, "VisibleShowCameoNo");
    }
}
