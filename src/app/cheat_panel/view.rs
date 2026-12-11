//! Retained-mode window-pixel view for the offline in-game Cheat Panel.
//!
//! Renders the collapsed `[CHEATS]` HUD button or expanded floating panel into
//! two `RetainedHud` runs (solid fills below text glyphs) so the window pass
//! can draw it crisply at native window pixels before the software cursor.

use vera20k_gui::{Layer, Origin, Rect, Rgba};

use crate::render::batch::{InstanceBufferPool, SpriteInstance};
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::render::hud_paint::{HudPaint, HudSpace, Material, NodeDraw};
use crate::render::retained_hud::{Rest, RetainedHud};
use crate::render::text_engine::Fit;

use super::{
    CheatPanelData, CheatPanelState, CheatTab, CheatToggle, HitTarget, PanelButton, PanelLayout,
    PanelRect, SPAWN_VISIBLE_ROWS, TextFieldId,
};

pub(crate) const SOLID_POOL_KEY: &str = "cheat_panel_solid";
pub(crate) const TEXT_POOL_KEY: &str = "cheat_panel_text";

const MAX_NODES: usize = 1024;
const SOLIDS: usize = 0;
const TEXTS: usize = 1;

// Tactical dark slate + warm Command & Conquer gold palette.
const PANEL_BG: Rgba = Rgba(13, 17, 25, 236);
const PANEL_HEADER_BG: Rgba = Rgba(24, 31, 44, 246);
const PANEL_BORDER: Rgba = Rgba(196, 156, 72, 240);
const PANEL_SHADOW: Rgba = Rgba(0, 0, 0, 145);
const DIVIDER: Rgba = Rgba(64, 74, 92, 220);

const TAB_BG: Rgba = Rgba(22, 28, 40, 230);
const TAB_HOVER: Rgba = Rgba(38, 48, 66, 240);
const TAB_ACTIVE: Rgba = Rgba(46, 56, 74, 248);
const TAB_ACCENT: Rgba = Rgba(235, 190, 82, 255);

const BTN_BG: Rgba = Rgba(30, 39, 54, 238);
const BTN_HOVER: Rgba = Rgba(48, 64, 88, 248);
const BTN_PRESSED: Rgba = Rgba(74, 94, 124, 255);
const BTN_BORDER: Rgba = Rgba(106, 122, 148, 220);
const BTN_PRIMARY_BG: Rgba = Rgba(40, 76, 48, 245);
const BTN_PRIMARY_HOVER: Rgba = Rgba(56, 108, 66, 255);
const BTN_DANGER_BG: Rgba = Rgba(92, 34, 34, 242);
const BTN_DANGER_HOVER: Rgba = Rgba(132, 46, 46, 255);

const FIELD_BG: Rgba = Rgba(8, 11, 16, 248);
const FIELD_BORDER: Rgba = Rgba(92, 106, 130, 235);
const FIELD_FOCUS_BORDER: Rgba = Rgba(240, 196, 84, 255);

const CHECK_OFF_BG: Rgba = Rgba(12, 16, 24, 245);
const CHECK_ON_FILL: Rgba = Rgba(86, 206, 112, 255);
const ROW_HOVER_BG: Rgba = Rgba(36, 48, 68, 220);
const ROW_SELECTED_BG: Rgba = Rgba(52, 72, 104, 245);

const BANNER_BG: Rgba = Rgba(84, 58, 16, 244);
const BANNER_BORDER: Rgba = Rgba(236, 184, 68, 255);
const SCROLL_TRACK: Rgba = Rgba(20, 25, 35, 220);
const SCROLL_THUMB: Rgba = Rgba(138, 152, 178, 235);

const TEXT_MAIN: Rgba = Rgba(236, 240, 246, 255);
const TEXT_MUTED: Rgba = Rgba(162, 174, 194, 255);
const TEXT_GOLD: Rgba = Rgba(244, 204, 96, 255);
const TEXT_GREEN: Rgba = Rgba(122, 232, 144, 255);
const TEXT_AMBER: Rgba = Rgba(255, 214, 102, 255);

#[derive(Clone, Copy, PartialEq, Eq)]
struct ViewCacheKey {
    revision: u64,
    viewport: [i32; 4],
    frame_bounds: [i32; 4],
    scale_bits: u32,
    uses_noto: bool,
    fetched_fonts: usize,
    catalog_revision: u64,
}

impl ViewCacheKey {
    fn of(data: &CheatPanelData, font: &BitFont) -> Self {
        let round_rect = |r: PanelRect| {
            [
                r.x.round() as i32,
                r.y.round() as i32,
                r.w.round() as i32,
                r.h.round() as i32,
            ]
        };
        Self {
            revision: data.revision,
            viewport: round_rect(data.snapshot.viewport),
            frame_bounds: round_rect(data.snapshot.frame_bounds),
            scale_bits: data.snapshot.scale.to_bits(),
            uses_noto: font.uses_noto(),
            fetched_fonts: crate::render::text_engine::fetched_fonts(),
            catalog_revision: crate::i18n::catalog_revision(),
        }
    }
}

pub(crate) struct CheatPanelView {
    nodes: RetainedHud,
    scale: f32,
    built_key: Option<ViewCacheKey>,
    built_atlas: std::sync::Weak<()>,
    solid_instances: Vec<SpriteInstance>,
    text_instances: Vec<SpriteInstance>,
}

impl Default for CheatPanelView {
    fn default() -> Self {
        Self::new()
    }
}

impl CheatPanelView {
    pub(crate) fn new() -> Self {
        Self {
            nodes: RetainedHud::new(Layer::Field, Origin::Host, MAX_NODES, 2, Rest::Hide),
            scale: 1.0,
            built_key: None,
            built_atlas: std::sync::Weak::new(),
            solid_instances: Vec::new(),
            text_instances: Vec::new(),
        }
    }

    pub(crate) fn clear_cache(&mut self) {
        self.built_key = None;
        self.built_atlas = std::sync::Weak::new();
        self.solid_instances.clear();
        self.text_instances.clear();
    }

    fn begin(&mut self, scale: f32) {
        self.scale = scale;
        self.nodes.begin();
        for run in [SOLIDS, TEXTS] {
            self.nodes.select(run);
            self.nodes.part(None);
        }
    }

    fn fill(&mut self, rect: PanelRect, color: Rgba) {
        if rect.w <= 0.0 || rect.h <= 0.0 {
            return;
        }
        let draw = NodeDraw {
            position: Some([rect.x, rect.y]),
            size: Some([rect.w, rect.h]),
            ..Default::default()
        };
        self.nodes.select(SOLIDS);
        self.nodes.fill(whole(rect), color, draw);
    }

    fn frame(&mut self, rect: PanelRect, fill: Rgba, border: Rgba, thickness: f32) {
        self.fill(rect, fill);
        let t = thickness.max(1.0);
        self.fill(PanelRect::new(rect.x, rect.y, rect.w, t), border);
        self.fill(
            PanelRect::new(rect.x, rect.y + rect.h - t, rect.w, t),
            border,
        );
        self.fill(PanelRect::new(rect.x, rect.y, t, rect.h), border);
        self.fill(
            PanelRect::new(rect.x + rect.w - t, rect.y, t, rect.h),
            border,
        );
    }

    fn text_at(&mut self, font: &BitFont, rect: PanelRect, text: &str, color: Rgba, centered: bool) {
        if text.is_empty() || rect.w <= 2.0 {
            return;
        }
        let s = self.scale;
        let max_font_w = ((rect.w / s).floor() as u32).max(1);
        let fitted = if font.text_width(text) > max_font_w {
            font.truncate_with_ellipsis(text, max_font_w, "...")
        } else {
            text.to_owned()
        };
        let text_w = font.text_width(&fitted) as f32 * s;
        let text_h = font.cell_height() * s;
        let x = if centered {
            rect.x + ((rect.w - text_w) * 0.5).max(0.0)
        } else {
            rect.x
        };
        let y = rect.y + ((rect.h - text_h) * 0.5).max(0.0);
        let draw = NodeDraw {
            position: Some([x, y]),
            text_scale: Some(s),
            fit: Fit::default(),
            ..Default::default()
        };
        self.nodes.select(TEXTS);
        self.nodes.text(
            whole(PanelRect::new(x, y, text_w.max(1.0), text_h.max(1.0))),
            &fitted,
            color,
            draw,
        );
    }

    fn finish_paint(&mut self, font: &BitFont) -> &HudPaint {
        let space = HudSpace {
            origin: [0.0; 2],
            scale: 1.0,
        };
        self.nodes.finish(space, Some(font))
    }
}

fn rebuild_if_needed(state: &mut CheatPanelState, font: &BitFont) -> bool {
    let data = &state.data;
    let view = &mut state.view;
    let key = ViewCacheKey::of(data, font);
    let atlas_epoch = font.atlas_epoch();
    let same_atlas = view.built_atlas.strong_count() > 0
        && std::sync::Weak::ptr_eq(&view.built_atlas, &atlas_epoch);
    if view.built_key == Some(key) && same_atlas {
        return false;
    }
    let layout = data.layout();
    build_view(view, data, &layout, font);
    let mut solids = std::mem::take(&mut view.solid_instances);
    let mut texts = std::mem::take(&mut view.text_instances);
    solids.clear();
    texts.clear();
    let paint = view.finish_paint(font);
    for (material, range) in paint.runs() {
        let slice = &paint.instances()[range.start as usize..range.end as usize];
        match material {
            Material::Solid => solids.extend_from_slice(slice),
            Material::Glyphs => texts.extend_from_slice(slice),
            _ => {}
        }
    }
    view.solid_instances = solids;
    view.text_instances = texts;
    view.built_key = Some(key);
    view.built_atlas = atlas_epoch;
    true
}

#[cfg(test)]
pub(crate) fn rebuild_for_test(state: &mut CheatPanelState, font: &BitFont) -> bool {
    if !state.admitted() {
        return false;
    }
    rebuild_if_needed(state, font)
}

/// Rebuild the Cheat Panel sprite instances when its state, viewport, or glyph
/// atlas changed, and upload them into `pool` for the window pass. Returns
/// `true` when there are instances ready to draw this frame.
pub(crate) fn upload_panel(
    state: &mut CheatPanelState,
    gpu: &GpuContext,
    font: &BitFont,
    pool: &mut InstanceBufferPool,
) -> bool {
    if !state.admitted() {
        return false;
    }
    rebuild_if_needed(state, font);
    pool.upload(gpu, SOLID_POOL_KEY, &state.view.solid_instances);
    pool.upload(gpu, TEXT_POOL_KEY, &state.view.text_instances);
    !state.view.solid_instances.is_empty() || !state.view.text_instances.is_empty()
}

fn build_view(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
) {
    let s = layout.scale;
    view.begin(s);

    if !state.open {
        let chip = layout.collapsed_chip;
        let active_count = state.active_toggle_count();
        let hovered = state.hovered == Some(HitTarget::CollapsedChip);
        let pressed = state.pressed == Some(HitTarget::CollapsedChip);
        let bg = if pressed {
            BTN_PRESSED
        } else if hovered {
            BTN_HOVER
        } else {
            PANEL_BG
        };
        let border = if active_count > 0 || hovered {
            TAB_ACCENT
        } else {
            PANEL_BORDER
        };
        view.fill(
            PanelRect::new(chip.x + 2.0 * s, chip.y + 2.0 * s, chip.w, chip.h),
            PANEL_SHADOW,
        );
        view.frame(chip, bg, border, s);
        let label = if active_count > 0 {
            format!("CHEATS ({active_count})")
        } else {
            "CHEATS".to_owned()
        };
        let color = if active_count > 0 { TEXT_GREEN } else { TEXT_GOLD };
        view.text_at(font, chip, &label, color, true);

        if let Some(prompt) = state.snapshot.active_spawn_prompt.as_deref() {
            let banner = layout.collapsed_banner;
            view.frame(banner, BANNER_BG, BANNER_BORDER, s);
            let inner = banner.inset(6.0 * s, 2.0 * s);
            view.text_at(font, inner, prompt, TEXT_AMBER, false);
        }
        return;
    }

    let panel = layout.panel;
    // Drop shadow + main frame.
    view.fill(
        PanelRect::new(panel.x + 3.0 * s, panel.y + 3.0 * s, panel.w, panel.h),
        PANEL_SHADOW,
    );
    view.frame(panel, PANEL_BG, PANEL_BORDER, s);

    // Title bar.
    view.fill(layout.title_bar, PANEL_HEADER_BG);
    view.fill(
        PanelRect::new(
            panel.x + s,
            layout.title_bar.bottom() - s,
            panel.w - 2.0 * s,
            s,
        ),
        DIVIDER,
    );
    let title_text = format!(
        "CHEAT PANEL   ${}",
        format_credits(state.snapshot.credits)
    );
    view.text_at(
        font,
        PanelRect::new(
            layout.title_bar.x + 8.0 * s,
            layout.title_bar.y,
            layout.title_bar.w - layout.close_btn.w - 14.0 * s,
            layout.title_bar.h,
        ),
        &title_text,
        TEXT_GOLD,
        false,
    );
    draw_button(
        view,
        font,
        layout.close_btn,
        "X",
        HitTarget::CloseButton,
        state,
        ButtonTone::Danger,
    );

    // Tabs.
    for &(tab, rect) in &layout.tabs {
        let active = state.tab == tab;
        let hovered = state.hovered == Some(HitTarget::Tab(tab));
        let bg = if active {
            TAB_ACTIVE
        } else if hovered {
            TAB_HOVER
        } else {
            TAB_BG
        };
        view.frame(rect, bg, DIVIDER, s);
        if active {
            view.fill(
                PanelRect::new(rect.x + s, rect.bottom() - 2.0 * s, rect.w - 2.0 * s, 2.0 * s),
                TAB_ACCENT,
            );
        }
        view.text_at(
            font,
            rect,
            tab.label(),
            if active { TEXT_GOLD } else { TEXT_MAIN },
            true,
        );
    }

    // Active tab body.
    match state.tab {
        CheatTab::General => draw_general_tab(view, state, layout, font),
        CheatTab::Combat => draw_combat_tab(view, state, layout, font),
        CheatTab::Spawn => draw_spawn_tab(view, state, layout, font),
    }

    // Active map-spawn banner (visible across tabs when armed).
    if let Some(prompt) = state.snapshot.active_spawn_prompt.as_deref() {
        view.frame(layout.spawn_banner, BANNER_BG, BANNER_BORDER, s);
        let text_rect = PanelRect::new(
            layout.spawn_banner.x + 6.0 * s,
            layout.spawn_banner.y,
            (layout.spawn_banner.w - layout.cancel_spawn_btn.w - 14.0 * s).max(1.0),
            layout.spawn_banner.h,
        );
        view.text_at(font, text_rect, prompt, TEXT_AMBER, false);
        draw_button(
            view,
            font,
            layout.cancel_spawn_btn,
            "Cancel",
            HitTarget::Button(PanelButton::CancelSpawn),
            state,
            ButtonTone::Danger,
        );
    }

    // Footer status strip + Reset All.
    view.fill(
        PanelRect::new(panel.x + s, layout.footer.y - s, panel.w - 2.0 * s, s),
        DIVIDER,
    );
    let status_rect = PanelRect::new(
        layout.footer.x + 6.0 * s,
        layout.footer.y,
        (layout.footer.w - layout.reset_btn.w - 14.0 * s).max(1.0),
        layout.footer.h,
    );
    view.text_at(font, status_rect, &state.status_message, TEXT_MUTED, false);
    draw_button(
        view,
        font,
        layout.reset_btn,
        "Reset All",
        HitTarget::Button(PanelButton::ResetAll),
        state,
        ButtonTone::Danger,
    );
}

fn draw_general_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
) {
    let s = layout.scale;
    // Money section label.
    view.text_at(
        font,
        layout.general_money_label,
        "Credits amount:",
        TEXT_MUTED,
        false,
    );
    draw_text_field(
        view,
        font,
        layout.money_field,
        &state.money_input,
        "10000",
        TextFieldId::MoneyAmount,
        state,
    );
    draw_button(
        view,
        font,
        layout.money_add_btn,
        "+Add",
        HitTarget::Button(PanelButton::MoneyAdd),
        state,
        ButtonTone::Primary,
    );
    draw_button(
        view,
        font,
        layout.money_set_btn,
        "Set",
        HitTarget::Button(PanelButton::MoneySet),
        state,
        ButtonTone::Normal,
    );
    draw_button(
        view,
        font,
        layout.money_50k_btn,
        "+50k",
        HitTarget::Button(PanelButton::MoneyQuick50k),
        state,
        ButtonTone::Normal,
    );

    // Checkboxes.
    for &(toggle, rect) in &layout.general_toggles {
        draw_toggle(view, font, rect, toggle, state, s);
    }
}

fn draw_combat_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
) {
    let s = layout.scale;
    draw_toggle(
        view,
        font,
        layout.combat_invincible,
        CheatToggle::Invincible,
        state,
        s,
    );

    view.text_at(
        font,
        layout.damage_label,
        "Damage multiplier (1-100x):",
        TEXT_MUTED,
        false,
    );
    draw_button(
        view,
        font,
        layout.damage_minus_btn,
        "-",
        HitTarget::Button(PanelButton::DamageMinus),
        state,
        ButtonTone::Normal,
    );
    draw_text_field(
        view,
        font,
        layout.damage_field,
        &state.damage_input,
        "1",
        TextFieldId::DamageScale,
        state,
    );
    draw_button(
        view,
        font,
        layout.damage_plus_btn,
        "+",
        HitTarget::Button(PanelButton::DamagePlus),
        state,
        ButtonTone::Normal,
    );
    for &(preset, rect) in &layout.damage_presets {
        let active = state.snapshot.flags.damage_scale.max(1) == preset;
        draw_button(
            view,
            font,
            rect,
            &format!("{preset}x"),
            HitTarget::Button(PanelButton::DamagePreset(preset)),
            state,
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Normal
            },
        );
    }

    view.text_at(
        font,
        layout.actions_label,
        "Instant actions:",
        TEXT_MUTED,
        false,
    );
    let selected_label = if state.snapshot.selected_units > 0 {
        format!("Promote Selected ({}) to Elite", state.snapshot.selected_units)
    } else {
        "Promote Selected to Elite".to_owned()
    };
    let buttons = [
        (
            layout.heal_all_btn,
            "Heal All Units & Buildings",
            PanelButton::HealAll,
        ),
        (
            layout.veteran_all_btn,
            "Promote All Units to Elite",
            PanelButton::VeteranAll,
        ),
        (
            layout.promote_selected_btn,
            selected_label.as_str(),
            PanelButton::PromoteSelected,
        ),
        (
            layout.superweapons_btn,
            "All Superweapons Ready",
            PanelButton::SuperweaponsReady,
        ),
        (
            layout.reveal_once_btn,
            "Reveal Map Once",
            PanelButton::RevealOnce,
        ),
    ];
    for (rect, label, btn) in buttons {
        draw_button(
            view,
            font,
            rect,
            label,
            HitTarget::Button(btn),
            state,
            ButtonTone::Normal,
        );
    }
}

fn draw_spawn_tab(
    view: &mut CheatPanelView,
    state: &CheatPanelData,
    layout: &PanelLayout,
    font: &BitFont,
) {
    let s = layout.scale;
    draw_text_field(
        view,
        font,
        layout.spawn_search_field,
        &state.spawn_search,
        "Type unit ID or name (e.g. ZEP, MTNK, Rhino)...",
        TextFieldId::SpawnSearch,
        state,
    );

    for &(filter, rect) in &layout.spawn_filters {
        let active = state.spawn_filter == filter;
        draw_button(
            view,
            font,
            rect,
            filter.label(),
            HitTarget::Button(PanelButton::SpawnFilter(filter)),
            state,
            if active {
                ButtonTone::Primary
            } else {
                ButtonTone::Normal
            },
        );
    }

    // Scrollable unit list box.
    view.frame(layout.spawn_list_box, FIELD_BG, FIELD_BORDER, s);
    let total = state.filtered_indices.len();
    if total == 0 {
        view.text_at(
            font,
            layout.spawn_list_box.inset(8.0 * s, 6.0 * s),
            "No matching units (you can still spawn an exact ID)",
            TEXT_MUTED,
            false,
        );
    } else {
        for (slot, &row_rect) in layout.spawn_rows.iter().enumerate() {
            let idx = state.spawn_scroll + slot;
            let Some(&catalog_idx) = state.filtered_indices.get(idx) else {
                break;
            };
            let entry = &state.catalog[catalog_idx];
            let selected = state
                .selected_spawn_id
                .as_deref()
                .is_some_and(|id| id.eq_ignore_ascii_case(&entry.id));
            let hovered = state.hovered == Some(HitTarget::Button(PanelButton::SpawnRow(slot)));
            if selected {
                view.fill(row_rect, ROW_SELECTED_BG);
            } else if hovered {
                view.fill(row_rect, ROW_HOVER_BG);
            }
            let text = if entry.display_name.eq_ignore_ascii_case(&entry.id) {
                format!("{}  [{}]", entry.id, entry.category.short_tag())
            } else {
                format!(
                    "{} - {}  [{}]",
                    entry.id,
                    entry.display_name,
                    entry.category.short_tag()
                )
            };
            view.text_at(
                font,
                row_rect.inset(6.0 * s, 1.0 * s),
                &text,
                if selected { TEXT_GOLD } else { TEXT_MAIN },
                false,
            );
        }
        // Scrollbar indicator when list exceeds visible rows.
        if total > SPAWN_VISIBLE_ROWS {
            let track = layout.spawn_scrollbar;
            view.fill(track, SCROLL_TRACK);
            let frac = (SPAWN_VISIBLE_ROWS as f32 / total as f32).clamp(0.12, 1.0);
            let thumb_h = (track.h * frac).max(14.0 * s);
            let max_scroll = total.saturating_sub(SPAWN_VISIBLE_ROWS).max(1);
            let scroll_frac = (state.spawn_scroll as f32 / max_scroll as f32).clamp(0.0, 1.0);
            let thumb_y = track.y + (track.h - thumb_h) * scroll_frac;
            view.fill(
                PanelRect::new(track.x + s, thumb_y, (track.w - 2.0 * s).max(1.0), thumb_h),
                SCROLL_THUMB,
            );
        }
    }

    // Count input + quick presets.
    view.text_at(font, layout.spawn_count_label, "Count:", TEXT_MUTED, false);
    draw_text_field(
        view,
        font,
        layout.spawn_count_field,
        &state.spawn_count_input,
        "10",
        TextFieldId::SpawnCount,
        state,
    );
    let current_count = state.parsed_spawn_count();
    for &(preset, rect) in &layout.spawn_count_presets {
        draw_button(
            view,
            font,
            rect,
            &preset.to_string(),
            HitTarget::Button(PanelButton::SpawnCountPreset(preset)),
            state,
            if current_count == preset {
                ButtonTone::Primary
            } else {
                ButtonTone::Normal
            },
        );
    }

    let resolved_id = state.resolved_spawn_id().unwrap_or("...");
    let click_label = format!("Click Map: {}x {}", current_count, resolved_id);
    draw_button(
        view,
        font,
        layout.spawn_click_map_btn,
        &click_label,
        HitTarget::Button(PanelButton::SpawnClickMap),
        state,
        ButtonTone::Primary,
    );
    draw_button(
        view,
        font,
        layout.spawn_at_base_btn,
        "At Base",
        HitTarget::Button(PanelButton::SpawnAtBase),
        state,
        ButtonTone::Normal,
    );
}

#[derive(Clone, Copy)]
enum ButtonTone {
    Normal,
    Primary,
    Danger,
}

fn draw_button(
    view: &mut CheatPanelView,
    font: &BitFont,
    rect: PanelRect,
    label: &str,
    target: HitTarget,
    state: &CheatPanelData,
    tone: ButtonTone,
) {
    let hovered = state.hovered == Some(target);
    let pressed = state.pressed == Some(target);
    let (bg, border) = match tone {
        ButtonTone::Normal => (
            if pressed {
                BTN_PRESSED
            } else if hovered {
                BTN_HOVER
            } else {
                BTN_BG
            },
            if hovered { TAB_ACCENT } else { BTN_BORDER },
        ),
        ButtonTone::Primary => (
            if pressed {
                BTN_PRESSED
            } else if hovered {
                BTN_PRIMARY_HOVER
            } else {
                BTN_PRIMARY_BG
            },
            if hovered { TAB_ACCENT } else { CHECK_ON_FILL },
        ),
        ButtonTone::Danger => (
            if pressed {
                BTN_PRESSED
            } else if hovered {
                BTN_DANGER_HOVER
            } else {
                BTN_DANGER_BG
            },
            if hovered { TAB_ACCENT } else { BTN_BORDER },
        ),
    };
    view.frame(rect, bg, border, view.scale);
    view.text_at(font, rect.inset(4.0 * view.scale, 1.0 * view.scale), label, TEXT_MAIN, true);
}

fn draw_toggle(
    view: &mut CheatPanelView,
    font: &BitFont,
    rect: PanelRect,
    toggle: CheatToggle,
    state: &CheatPanelData,
    s: f32,
) {
    let target = HitTarget::Toggle(toggle);
    let hovered = state.hovered == Some(target);
    let checked = toggle.is_set(&state.snapshot.flags);
    if hovered {
        view.fill(rect, ROW_HOVER_BG);
    }
    let box_size = 13.0 * s;
    let box_rect = PanelRect::new(
        rect.x + 4.0 * s,
        rect.y + (rect.h - box_size) * 0.5,
        box_size,
        box_size,
    );
    view.frame(
        box_rect,
        CHECK_OFF_BG,
        if checked || hovered {
            TAB_ACCENT
        } else {
            BTN_BORDER
        },
        s,
    );
    if checked {
        view.fill(box_rect.inset(2.5 * s, 2.5 * s), CHECK_ON_FILL);
    }
    let label_rect = PanelRect::new(
        box_rect.right() + 7.0 * s,
        rect.y,
        (rect.w - box_size - 14.0 * s).max(1.0),
        rect.h,
    );
    view.text_at(
        font,
        label_rect,
        toggle.label(),
        if checked { TEXT_GREEN } else { TEXT_MAIN },
        false,
    );
}

fn draw_text_field(
    view: &mut CheatPanelView,
    font: &BitFont,
    rect: PanelRect,
    value: &str,
    placeholder: &str,
    id: TextFieldId,
    state: &CheatPanelData,
) {
    let s = view.scale;
    let focused = state.focused_field == Some(id);
    let hovered = state.hovered == Some(HitTarget::TextField(id));
    let border = if focused {
        FIELD_FOCUS_BORDER
    } else if hovered {
        PANEL_BORDER
    } else {
        FIELD_BORDER
    };
    view.frame(rect, FIELD_BG, border, if focused { 1.5 * s } else { s });
    let inner = rect.inset(5.0 * s, 1.0 * s);
    if value.is_empty() && !focused {
        view.text_at(font, inner, placeholder, TEXT_MUTED, false);
    } else if focused {
        let shown = format!("{value}|");
        view.text_at(font, inner, &shown, TEXT_GOLD, false);
    } else {
        view.text_at(font, inner, value, TEXT_MAIN, false);
    }
}

fn whole(rect: PanelRect) -> Rect {
    let left = rect.x.floor() as i32;
    let top = rect.y.floor() as i32;
    Rect::new(
        left,
        top,
        ((rect.x + rect.w).ceil() as i32)
            .saturating_sub(left)
            .max(1),
        ((rect.y + rect.h).ceil() as i32)
            .saturating_sub(top)
            .max(1),
    )
}

fn format_credits(amount: i32) -> String {
    let negative = amount < 0;
    let digits = amount.unsigned_abs().to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3 + 1);
    if negative {
        out.push('-');
    }
    let len = digits.len();
    for (i, ch) in digits.chars().enumerate() {
        if i > 0 && (len - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    out
}
