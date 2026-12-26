//! Presentation and interaction owner for the experimental per-factory bottom
//! production bar (`[General] PerFactoryQueues=yes`;
//! docs/en/multi-factory-production.md).
//!
//! The bar draws in the empty part of the command bar (a compact strip when
//! the command bar is closed or missing) and follows the sidebar's tab and
//! the map selection (`ui::per_factory`). It also publishes that selection's
//! factory scope, which orders and cameo counts use, switches the sidebar to
//! a factory's tab when only factories are selected, marks the scoped tab,
//! and while the cursor is on a tile shows a card above it and number tags
//! over the tab's factories on the map.
//!
//! ## Dependency rules
//! - Part of the app layer — may depend on everything.

use crate::app::input::per_factory;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::presentation::picture_hud::{PictureHud, covering};
use crate::app::presentation::sidebar_build::place_canvas_crop_in_slot;
use crate::app::presentation::sidebar_render::current_sidebar_view;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::presentation::text_hud::TextHud;
use crate::app::renderer_state::RendererState;
use crate::render::batch::SpriteInstance;
use crate::render::bit_font::BitFont;
use crate::render::sidebar_cameo_atlas::{SidebarCameoAtlas, SidebarCameoEntry};
use crate::render::sidebar_chrome::{SidebarChromeAtlas, SidebarChromeEntry};
use crate::sim::intern::InternedId;
use crate::sim::production::{self, PlayerFactorySlotView, ProductionCategory};
use crate::ui::per_factory::{
    BarAction, BarHit, BarInputs, BarLabels, BarLayout, BarMode, BarPlacement, CardLayout, Counter,
    DOCK_PLACES, DockKind, DockLayout, FactoryStatus, FactoryTile, PlateLayout, QueuePlace,
    category_scope, compute_layout, hover_card, queue_places, selected_scope, slots_for_tab,
    tab_queue_categories, tabs_for_category,
};
use crate::ui::sidebar::command_bar::CommandBarLayout;
use crate::ui::sidebar::{ArtKey, Rect, SidebarFrame, SidebarPart, SidebarTab, SidebarTheme};

/// Two clicks on one factory within this many milliseconds jump the camera.
const DOUBLE_CLICK_MS: u64 = 400;

/// Retained client state, geometry and drawing lanes of the bottom bar.
#[derive(Default)]
pub struct PerFactoryBarState {
    layout: BarLayout,
    huds: BarHuds,
    /// Last non-lent factory snapshot, kept for frames whose cache is empty
    /// so the bar never flickers.
    cached_slots: Vec<PlayerFactorySlotView>,
    /// Tiles scrolled past on the left, for `scroll_key`'s tab and scope.
    scroll: usize,
    scroll_key: Option<(SidebarTab, Vec<u64>)>,
    /// The selection the tab follower last looked at.
    last_selection: Vec<u64>,
    /// The last factory click (building, wall-clock ms), for double clicks.
    last_click: Option<(u64, u64)>,
    /// The idle factory the IDLE button selected last, to go on from.
    last_idle: Option<u64>,
    /// The buttons (left, other) whose press the bar took: it takes their
    /// release too, and no other.
    captured: (bool, bool),
}

impl MatchPresentationState {
    /// The production strip owns its presses separately from the tactical
    /// mouse and from the retained command buttons.
    pub fn over_factory_bar(&self, x: f32, y: f32) -> bool {
        self.sidebar()
            .per_factory_bar()
            .layout
            .hit_test(x, y)
            .is_some()
    }

    pub fn factory_button_captured(&self, right: bool) -> bool {
        let (left, other) = self.sidebar().per_factory_bar().captured;
        if right { other } else { left }
    }
}

impl PerFactoryBarState {
    pub(super) fn occupied_area(&self) -> Option<Rect> {
        self.layout.visible.then_some(self.layout.area)
    }

    /// A new world starts with no retained factories, scroll or clicks.
    pub(crate) fn reset(&mut self) {
        *self = Self::default();
    }

    /// A mouse edge (`left` or another button, `pressed` or released) at the
    /// cursor (`x`, `y`): `None` when the bar does not take it, else what the
    /// input owner should do (nothing for an edge it only swallows, so the
    /// battlefield does not see it). The bar takes a press over it and that
    /// button's release wherever it lands; a release whose press began
    /// elsewhere goes on to its owner. `tab` is the sidebar's, `now` the wall
    /// clock in ms for double clicks.
    pub fn press(
        &mut self,
        (x, y): (f32, f32),
        left: bool,
        pressed: bool,
        shift: bool,
        tab: SidebarTab,
        six_tabs: bool,
        now: u64,
    ) -> Option<Option<BarAction>> {
        let captured = if left {
            &mut self.captured.0
        } else {
            &mut self.captured.1
        };
        if !pressed {
            return std::mem::take(captured).then_some(None);
        }
        let hit = self.layout.hit_test(x, y)?;
        *captured = true;
        if !left {
            return Some(None);
        }
        let action = match hit {
            BarHit::Back => {
                let tab_scope = self
                    .scroll_key
                    .as_ref()
                    .map(|(_, scope)| scope.clone())
                    .unwrap_or_default();
                Some(BarAction::BackToAll(tab_scope))
            }
            BarHit::Background => None,
            BarHit::Idle => {
                let idle: Vec<u64> = self
                    .layout
                    .tiles
                    .iter()
                    .filter(|tile| tile.status == FactoryStatus::Idle)
                    .map(|tile| tile.building_id)
                    .collect();
                idle_button_click(&idle, &mut self.last_idle, &mut self.last_click, now)
            }
            BarHit::Factory(building) => {
                let tile = self.layout.tile(building).cloned();
                if shift {
                    Some(if tile.is_some_and(|tile| tile.selected) {
                        BarAction::Deselect(building)
                    } else {
                        BarAction::Add(building)
                    })
                } else if tile
                    .as_ref()
                    .is_some_and(|tile| tile.status == FactoryStatus::Ready)
                {
                    // A ready yard places its building.
                    tab_queue_categories(tab, six_tabs)
                        .first()
                        .map(|&category| BarAction::Place(building, category))
                } else if is_double(&mut self.last_click, building, now) {
                    Some(BarAction::Jump(building))
                } else {
                    Some(BarAction::SelectOnly(building))
                }
            }
        };
        Some(action)
    }

    /// A mouse wheel notch at the cursor (`x`, `y`) over the bar scrolls its
    /// tiles. Returns whether the bar took it.
    pub(crate) fn wheel(&mut self, (x, y): (f32, f32), down: bool) -> bool {
        if !self.layout.visible || !self.layout.area.contains(x, y) {
            return false;
        }
        self.scroll = if down {
            (self.scroll + 1).min(self.layout.max_scroll)
        } else {
            self.scroll.saturating_sub(1)
        };
        true
    }
}

/// What the bar reads of the match and of the frame around it, from its
/// caller (`render::build_instances`).
pub(crate) struct BarParts<'a> {
    pub(crate) presentation: &'a mut MatchPresentationState,
    pub(crate) sim: &'a mut SimHost,
    pub(crate) input: &'a MatchInputState,
    /// The sidebar's frame (`app::state::sidebar_frame`).
    pub(crate) frame: SidebarFrame,
    /// The command bar's layout and its slots, if the match has one.
    pub(crate) command_bar: Option<(CommandBarLayout, Vec<Option<usize>>)>,
    /// The render target's width and height.
    pub(crate) screen: (f32, f32),
    pub(crate) six_tabs: bool,
    /// Each tab's button art (`tab_art`), by `SidebarTab::tab_index`.
    pub(crate) tab_arts: [Option<SidebarChromeEntry>; 6],
    /// An extra side's own colour (`SidebarChromeAtlas::accent`), which the
    /// three sidebar themes cannot name; `None` for the stock sides.
    pub(crate) extra_side_accent: Option<[f32; 3]>,
}

#[derive(Default)]
struct BarHuds {
    base: TextHud,
    art: PictureHud,
    cameo: PictureHud,
    over: TextHud,
    tags: TextHud,
    card: TextHud,
    card_cameo: PictureHud,
}

/// The production bar and its world-space factory tags.
#[derive(Default)]
pub(crate) struct PerFactoryBarInstances {
    pub(crate) fill: Vec<SpriteInstance>,
    /// The plate's tab art, from the sidebar chrome atlas.
    pub(crate) art: Vec<SpriteInstance>,
    pub(crate) cameo: Vec<SpriteInstance>,
    pub(crate) over: Vec<SpriteInstance>,
    pub(crate) tag_fill: Vec<SpriteInstance>,
    pub(crate) tag_text: Vec<SpriteInstance>,
    pub(crate) text: Vec<SpriteInstance>,
    pub(crate) card_fill: Vec<SpriteInstance>,
    pub(crate) card_cameo: Vec<SpriteInstance>,
    pub(crate) card_text: Vec<SpriteInstance>,
}

const GOLD: [f32; 3] = [1.0, 0.81, 0.33];
const GOLD_DIM: [f32; 3] = [0.81, 0.67, 0.41];
const ORANGE: [f32; 3] = [1.0, 0.47, 0.08];
const COLD: [f32; 3] = [0.51, 0.85, 0.96];
const RED: [f32; 3] = [0.93, 0.24, 0.18];
const GREEN: [f32; 3] = [0.38, 0.89, 0.39];
const GREY: [f32; 3] = [0.50, 0.50, 0.52];
const COUNT: [f32; 3] = [1.0, 0.91, 0.25];
const TEXT: [f32; 3] = [0.94, 0.91, 0.85];
const DIM: [f32; 3] = [0.61, 0.55, 0.49];
const PANEL: [f32; 3] = [0.12, 0.09, 0.08];
const PANEL_EDGE: [f32; 3] = [0.40, 0.31, 0.25];
const FRAME: [f32; 3] = [0.41, 0.36, 0.31];
const TRAY: [f32; 3] = [0.02, 0.02, 0.02];
const SLOT: [f32; 3] = [0.05, 0.04, 0.04];
const BLACK: [f32; 3] = [0.0, 0.0, 0.0];
const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
/// A count of nothing on the plate.
const ZERO: [f32; 3] = [0.27, 0.29, 0.34];
const READY_BAND: [f32; 3] = [1.0, 0.89, 0.34];
const INK: [f32; 3] = [0.07, 0.05, 0.01];
/// Small dark chips: the tiles' percent and counts.
const CHIP: [f32; 3] = [0.04, 0.05, 0.07];
const IDLE_BAND: [f32; 3] = [0.13, 0.06, 0.02];
const EMPTY_EDGE: [f32; 3] = [0.15, 0.16, 0.20];
const CARD: [f32; 3] = [0.06, 0.07, 0.09];
const CARD_BAND: [f32; 3] = [0.09, 0.11, 0.15];
const CARD_EDGE: [f32; 3] = [0.32, 0.36, 0.43];
const GROOVE: [f32; 3] = [0.03, 0.04, 0.05];
const GROOVE_EDGE: [f32; 3] = [0.20, 0.24, 0.29];
const KEYCAP: [f32; 3] = [0.12, 0.14, 0.19];
const KEYCAP_EDGE: [f32; 3] = [0.28, 0.32, 0.39];
const SILVER: [f32; 3] = [0.86, 0.88, 0.92];

fn side_color(theme: SidebarTheme) -> [f32; 3] {
    match theme {
        SidebarTheme::Soviet => [0.78, 0.16, 0.12],
        SidebarTheme::Yuri => [0.60, 0.32, 0.80],
        SidebarTheme::Allied => [0.26, 0.52, 0.86],
    }
}

fn status_color(status: FactoryStatus) -> [f32; 3] {
    match status {
        FactoryStatus::Building => FRAME,
        FactoryStatus::Idle => ORANGE,
        FactoryStatus::Hold => COLD,
        FactoryStatus::Blocked => RED,
        FactoryStatus::Ready => GOLD,
        FactoryStatus::Off => GREY,
    }
}

fn scaled(color: [f32; 3], by: f32) -> [f32; 3] {
    [color[0] * by, color[1] * by, color[2] * by]
}

/// The local player's factory slots, or while the world is lent and the
/// frame holds none the last ones seen, so the bar never flickers.
fn bar_slots(parts: &BarParts<'_>) -> Vec<PlayerFactorySlotView> {
    let slots = per_factory::factory_slots(parts.sim);
    if slots.is_empty() && parts.sim.is_lent() && per_factory::is_enabled(parts.sim) {
        return parts.presentation.sidebar().per_factory_bar().cached_slots.clone();
    }
    slots
}

fn label(key: &str, fallback: &str) -> String {
    crate::i18n::label(None, key, fallback)
}

fn labels(tab: SidebarTab, six_tabs: bool) -> BarLabels {
    let kind = match tab {
        SidebarTab::Building | SidebarTab::Defense => label("VERA:PfqYard", "Construction Yard"),
        SidebarTab::Infantry => label("VERA:PfqBarracks", "Barracks"),
        SidebarTab::Vehicle if six_tabs => label("VERA:PfqWarFactory", "War Factory"),
        SidebarTab::Vehicle => label("VERA:PfqFactories", "Factories"),
        SidebarTab::Aircraft => label("VERA:PfqAirfield", "Airfield"),
        SidebarTab::Naval => label("VERA:PfqShipyard", "Shipyard"),
    };
    BarLabels {
        kind,
        all: label("VERA:PfqAll", "ALL"),
        idle: label("VERA:PfqIdle", "Idle"),
        wait: label("VERA:PfqWait", "Wait"),
        queue: label("VERA:PfqQueue", "Queue"),
        shared: label("VERA:PfqShared", "Shared"),
        group: label("VERA:PfqGroup", "Group"),
        next: label("VERA:PfqNext", "Next"),
    }
}

/// Where the bar draws on this frame, in screen pixels, the strip above the
/// command bar it falls back to when the bar's free part is too narrow, and
/// the UI scale.
fn placement(parts: &BarParts<'_>) -> (BarPlacement, Option<BarPlacement>, f32) {
    let frame = parts.frame;
    let scale = frame.scale();
    // Tall enough for a narrow tile's number above its progress column.
    let compact_h = (30.0 * scale).round();
    let closed = parts.presentation.sidebar().gadgets().command_bar_closed;
    match &parts.command_bar {
        Some((bar, slots)) if !closed && bar.tile_count > 0 => {
            let used = slots.len().min(bar.tile_count);
            let first_free = bar.slot(used.min(bar.tile_count - 1));
            let left = if used == 0 {
                bar.left_cap.x + bar.left_cap.w
            } else {
                bar.slot(used - 1)
                    .map_or(bar.left_cap.x, |slot| slot.x + slot.w)
            };
            let tile = first_free.unwrap_or(bar.background);
            let area = frame.rect_to_frame(Rect {
                x: left,
                y: tile.y,
                w: (bar.right_cap.x - left).max(0.0),
                h: tile.h,
            });
            let bounds = frame.rect_to_frame(bar.bounds);
            let above = BarPlacement::Compact {
                left: bounds.x + (4.0 * scale).round(),
                bottom: bounds.y - (2.0 * scale).round(),
                height: compact_h,
            };
            (BarPlacement::CommandBar(area), Some(above), scale)
        }
        Some((bar, _)) => {
            let bounds = frame.rect_to_frame(bar.bounds);
            (
                BarPlacement::Compact {
                    left: bounds.x + (4.0 * scale).round(),
                    bottom: bounds.y - (2.0 * scale).round(),
                    height: compact_h,
                },
                None,
                scale,
            )
        }
        None => (
            BarPlacement::Compact {
                left: (8.0 * scale).round(),
                bottom: parts.screen.1 - (4.0 * scale).round(),
                height: compact_h,
            },
            None,
            scale,
        ),
    }
}

/// Selecting only factories switches the sidebar to the first one's tab,
/// unless the current tab already serves it (a Construction Yard serves both
/// structure tabs). Runs once per selection change.
fn follow_selection_tab(
    presentation: &mut MatchPresentationState,
    six_tabs: bool,
    slots: &[PlayerFactorySlotView],
    selected: &[u64],
) {
    let bar = presentation.sidebar_mut().per_factory_bar_mut();
    if bar.last_selection == selected {
        return;
    }
    bar.last_selection = selected.to_vec();
    let factory = |id: &u64| slots.iter().find(|slot| slot.building_id == *id);
    if selected.is_empty() || !selected.iter().all(|id| factory(id).is_some()) {
        return;
    }
    let Some(first) = selected.first().and_then(factory) else {
        return;
    };
    let tabs = tabs_for_category(first.queue_category, six_tabs);
    if tabs.contains(&presentation.sidebar().active_tab()) {
        return;
    }
    let Some(view) = current_sidebar_view(presentation) else {
        return;
    };
    if let Some(tab) = tabs.iter().copied().find(|tab| {
        view.tabs
            .get(tab.tab_index())
            .is_some_and(|button| !button.disabled)
    }) {
        presentation.sidebar_mut().set_active_tab(tab);
    }
}

/// The tab button's art for `tab` (its normal frame), standing for the
/// factory kind on the plate. None for the six-tab bay's aircraft and naval
/// buttons, which the synthesized strip leaves without an icon.
pub(crate) fn tab_art(
    atlas: Option<&SidebarChromeAtlas>,
    tab: SidebarTab,
    six_tabs: bool,
) -> Option<SidebarChromeEntry> {
    let atlas = atlas?;
    if six_tabs {
        return match tab {
            SidebarTab::Aircraft | SidebarTab::Naval => None,
            _ => atlas.six_tab_art(tab.tab_index(), 0),
        };
    }
    let part = match tab {
        SidebarTab::Building => SidebarPart::Buildings,
        SidebarTab::Defense => SidebarPart::Defenses,
        SidebarTab::Infantry => SidebarPart::Infantry,
        SidebarTab::Vehicle | SidebarTab::Aircraft | SidebarTab::Naval => SidebarPart::Vehicles,
    };
    atlas.art(part, ArtKey::Art, 0)
}

/// The type of the build cameo under the cursor, if any.
fn hovered_cameo_type(
    presentation: &MatchPresentationState,
) -> Option<(String, ProductionCategory)> {
    let index = crate::app::input::chrome_input::hovered_cameo(presentation)?;
    let item = current_sidebar_view(presentation)?.items.get(index)?;
    (!item.is_superweapon).then(|| (item.type_id.clone(), item.queue_category))
}

struct QueueMarkers {
    shared_types: Vec<production::BuildTypeId>,
    group_types: Vec<production::BuildTypeId>,
    next_taker: Option<u64>,
    next_free: Option<u64>,
}

/// Resolve the bottom bar's waiting-demand lists, hovered-cameo next-taker
/// marker, and `NEXT FREE` group badge from preserved production state and the
/// presentation frame's captured factory-availability map, without touching
/// detached entities or trigger state.
#[allow(clippy::too_many_arguments)]
fn queue_markers(
    sim: &crate::sim::world::Simulation,
    frame: Option<&crate::app::presentation::frame::PresentationFrame>,
    slots: &[PlayerFactorySlotView],
    tab_slots: &[&PlayerFactorySlotView],
    selected: &[u64],
    scope: &[u64],
    tab_categories: &[ProductionCategory],
    hovered_type: Option<(&str, ProductionCategory)>,
) -> QueueMarkers {
    let mut shared_types = Vec::new();
    let mut group_types = Vec::new();
    let mut next_taker = None;
    let mut next_free = None;
    let Some(owner_id) = sim.session().current_house() else {
        return QueueMarkers {
            shared_types,
            group_types,
            next_taker,
            next_free,
        };
    };
    let able_for = |type_id: production::BuildTypeId| -> &[u64] {
        frame
            .and_then(|frame| frame.scene.ui.sidebar())
            .and_then(|sidebar| sidebar.factories_able_to_take.get(&type_id))
            .map_or(&[], Vec::as_slice)
    };
    for demand in sim.production().demands().iter().filter(|demand| {
        demand.owner() == owner_id && tab_categories.contains(&demand.category())
    }) {
        if demand.scope().is_empty() {
            shared_types.push(demand.category().build_type(demand.type_id()));
        } else if scope.len() > 1
            && demand
                .scope()
                .iter()
                .all(|id| scope.binary_search(id).is_ok())
        {
            group_types.push(demand.category().build_type(demand.type_id()));
        }
    }
    // The hovered cameo's marker: the factory its order would start at,
    // by the pull's own rule.
    if let Some((type_id_name, category)) = hovered_type
        && tab_categories.contains(&category)
        && let Some(type_id) = sim.interner().get(type_id_name)
    {
        let order_scope = category_scope(slots, selected, category);
        next_taker = production::next_taker_from_available(
            sim.production(),
            able_for(category.build_type(type_id)),
            &order_scope,
            category,
        );
    }
    // NEXT FREE only where every factory of the group can build every
    // waiting order; else the next order may go elsewhere.
    let uniform = group_types.iter().all(|&type_id| {
        let able = able_for(type_id);
        scope.iter().all(|id| able.binary_search(id).is_ok())
    });
    if scope.len() > 1 && !group_types.is_empty() && uniform {
        next_free = tab_slots
            .iter()
            .filter(|slot| scope.binary_search(&slot.building_id).is_ok())
            .filter_map(|slot| slot.eta_frames.map(|eta| (eta, slot.building_id)))
            .min()
            .map(|(_, building)| building);
    }
    QueueMarkers {
        shared_types,
        group_types,
        next_taker,
        next_free,
    }
}

/// Recompute the bar from the live factories, tab and selection, and publish
/// the per-category scope the sidebar's cameos draw from.
fn refresh_layout(renderer: &RendererState, parts: &mut BarParts<'_>) {
    let slots = bar_slots(parts);
    if slots.is_empty() || current_sidebar_view(parts.presentation).is_none() {
        let bar = parts.presentation.sidebar_mut().per_factory_bar_mut();
        bar.layout = BarLayout::default();
        bar.cached_slots.clear();
        parts
            .presentation
            .sidebar_mut().projection_mut()
            .model
            .set_factory_scope(Vec::new());
        return;
    }
    parts.presentation.ensure_frame(parts.sim);
    let frame = parts.presentation.frame(parts.sim);
    let selected_order = per_factory::selected_ids_with_live(parts.sim, parts.input, |id| {
        frame
            .as_deref()
            .is_none_or(|frame| frame.object(id).is_some())
    });
    let six_tabs = parts.six_tabs;
    follow_selection_tab(parts.presentation, six_tabs, &slots, &selected_order);
    let tab = parts.presentation.sidebar().active_tab();
    let refs: Vec<&PlayerFactorySlotView> = slots.iter().collect();
    let selected = selected_scope(&refs, &selected_order);
    let categories = [
        ProductionCategory::Building,
        ProductionCategory::Defense,
        ProductionCategory::Infantry,
        ProductionCategory::Vehicle,
        ProductionCategory::Aircraft,
        ProductionCategory::Ship,
    ];
    let cameo_scope: Vec<(ProductionCategory, Vec<u64>)> = categories
        .into_iter()
        .map(|category| (category, category_scope(&slots, &selected, category)))
        .filter(|(_, scope)| !scope.is_empty())
        .collect();
    parts
        .presentation
        .sidebar_mut().projection_mut()
        .model
        .set_factory_scope(cameo_scope);

    let tab_slots = slots_for_tab(&slots, tab, six_tabs);
    let scope = selected_scope(&tab_slots, &selected);
    let tab_categories = tab_queue_categories(tab, six_tabs);
    let hovered_type = hovered_cameo_type(parts.presentation);
    let QueueMarkers {
        shared_types,
        group_types,
        next_taker,
        next_free,
    } = parts.sim.presentation().map_or_else(
        || QueueMarkers {
            shared_types: Vec::new(),
            group_types: Vec::new(),
            next_taker: None,
            next_free: None,
        },
        |rt| {
            queue_markers(
                &rt.simulation,
                frame.as_deref(),
                &slots,
                &tab_slots,
                &selected,
                &scope,
                tab_categories,
                hovered_type
                    .as_ref()
                    .map(|(name, category)| (name.as_str(), *category)),
            )
        },
    );
    // Group by factory type before looking up the icon by its art name.
    let places = |types: &[production::BuildTypeId]| {
        queue_places(types, DOCK_PLACES)
            .into_iter()
            .map(|(kind, count)| (kind.id, count))
            .collect::<Vec<_>>()
    };
    let shared_places = places(&shared_types);
    let group_places = places(&group_types);
    let (placement, above, scale) = placement(parts);
    let labels = labels(tab, six_tabs);
    let font = &renderer.bit_font;
    let measure = |text: &str| font.text_width(text) as f32;
    let kind_icon =
        parts.tab_arts[tab.tab_index()].map(|art| art.pixel_size[0] / art.pixel_size[1].max(1.0));
    let bar = parts.presentation.sidebar_mut().per_factory_bar_mut();
    let key = (tab, scope.clone());
    if bar.scroll_key.as_ref() != Some(&key) {
        bar.scroll = 0;
        bar.scroll_key = Some(key);
    }
    let layout_at = |placement: BarPlacement, scroll: usize| {
        compute_layout(&BarInputs {
            tab_slots: &tab_slots,
            scope: &scope,
            shared_waiting: &shared_places,
            shared_count: shared_types.len(),
            group_waiting: &group_places,
            group_count: group_types.len(),
            next_taker,
            next_free,
            placement,
            scale,
            line_h: font.cell_height(),
            measure: &measure,
            scroll,
            labels: &labels,
            kind_icon,
        })
    };
    let mut layout = layout_at(placement, bar.scroll);
    // Too narrow a free part (a small screen, many command buttons): the
    // strip above the command bar instead.
    if layout.cramped
        && let Some(above) = above
    {
        layout = layout_at(above, bar.scroll);
    }
    bar.scroll = bar.scroll.min(layout.max_scroll);
    bar.layout = layout;
    bar.cached_slots = slots;
}

const DEPTH_FILL: f32 = 0.00038;
const DEPTH_CAMEO: f32 = 0.00035;
const DEPTH_TEXT: f32 = 0.00031;

/// What the drawing needs besides the huds.
struct Paint<'a> {
    font: &'a BitFont,
    camera: [f32; 2],
    thin: f32,
    line: f32,
    side: [f32; 3],
    atlas: Option<&'a SidebarCameoAtlas>,
    /// The tab button's art the plate shows.
    tab_art: Option<SidebarChromeEntry>,
    interner: Option<&'a crate::sim::intern::StringInterner>,
    ready: &'a str,
    hold: &'a str,
}

impl Paint<'_> {
    fn cameo_entry(&self, type_id: InternedId) -> Option<&SidebarCameoEntry> {
        let name = self.interner?.resolve(type_id);
        self.atlas?.get(name)
    }
}

/// `entry`'s picture across `slot`'s width from its top, the part below the
/// slot cut away (RA2/YR cameo art bakes the type's name into its
/// bottom rows, which the bar's shorter slots leave out).
fn cameo_picture(
    entry: &SidebarCameoEntry,
    slot: Rect,
    camera: [f32; 2],
    tint: [f32; 3],
    depth: f32,
) -> Option<SpriteInstance> {
    let [canvas_w, canvas_h] = entry.canvas_size;
    if canvas_w <= 0.0 {
        return None;
    }
    let canvas = Rect {
        h: slot.w * canvas_h / canvas_w,
        ..slot
    };
    let placed = place_canvas_crop_in_slot(
        canvas,
        entry.canvas_size,
        entry.crop_origin,
        entry.pixel_size,
        camera,
    )?;
    let mut instance = SpriteInstance {
        position: [placed.x, placed.y],
        size: [placed.w, placed.h],
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        depth,
        tint,
        alpha: 1.0,
        ..Default::default()
    };
    clip_bottom(&mut instance, slot.y + slot.h + camera[1]).then_some(instance)
}

/// Cut `instance` at `bottom`, its size and UV together. False when nothing
/// is left.
fn clip_bottom(instance: &mut SpriteInstance, bottom: f32) -> bool {
    let [_, y] = instance.position;
    let h = instance.size[1];
    if h <= 0.0 || y >= bottom {
        return false;
    }
    if y + h > bottom {
        let keep = (bottom - y) / h;
        instance.size[1] = bottom - y;
        instance.uv_size[1] *= keep;
    }
    true
}

fn picture(hud: &mut PictureHud, instance: SpriteInstance) {
    let ([x, y], [w, h]) = (instance.position, instance.size);
    hud.picture(covering(x, y, w, h), instance);
}

fn draw_box(hud: &mut TextHud, rect: Rect, camera: [f32; 2], color: [f32; 3], alpha: f32) {
    if rect.w <= 0.0 || rect.h <= 0.0 {
        return;
    }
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
        DEPTH_FILL,
        Some(color),
    );
}

fn draw_border(hud: &mut TextHud, rect: Rect, camera: [f32; 2], color: [f32; 3], thickness: f32) {
    let t = thickness;
    for edge in [
        Rect { h: t, ..rect },
        Rect {
            y: rect.y + rect.h - t,
            h: t,
            ..rect
        },
        Rect { w: t, ..rect },
        Rect {
            x: rect.x + rect.w - t,
            w: t,
            ..rect
        },
    ] {
        draw_box(hud, edge, camera, color, 1.0);
    }
}

fn grow(rect: Rect, by: f32) -> Rect {
    Rect {
        x: rect.x - by,
        y: rect.y - by,
        w: rect.w + by * 2.0,
        h: rect.h + by * 2.0,
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Align {
    Left,
    Centre,
    Right,
}

/// `text` on one line in `rect`, vertically centred, narrowed to fit.
fn draw_text(
    hud: &mut TextHud,
    paint: &Paint<'_>,
    rect: Rect,
    text: &str,
    color: [f32; 3],
    align: Align,
) -> f32 {
    if text.is_empty() || rect.w <= 0.0 {
        return 0.0;
    }
    let font = paint.font;
    let fit = font.fit_line(text, rect.w.max(1.0) as u32);
    let tw = font.fitted(fit, |f| f.text_width(text)) as f32;
    let th = font.cell_height();
    let tx = match align {
        Align::Left => rect.x,
        Align::Centre => rect.x + ((rect.w - tw) * 0.5).max(0.0),
        Align::Right => rect.x + (rect.w - tw).max(0.0),
    }
    .floor();
    let ty = (rect.y + ((rect.h - th) * 0.5).max(0.0)).floor();
    hud.fitted_text(
        covering(rect.x, rect.y, rect.w, rect.h),
        text,
        [tx + paint.camera[0], ty + paint.camera[1]],
        color,
        DEPTH_TEXT,
        fit,
    );
    tw
}

/// The upper and lower half of `rect`, indented by `pad`.
fn halves(rect: Rect, pad: f32) -> (Rect, Rect) {
    let top = Rect {
        x: rect.x + pad,
        w: (rect.w - pad * 2.0).max(0.0),
        h: rect.h * 0.5,
        ..rect
    };
    let bottom = Rect {
        y: rect.y + rect.h * 0.5,
        ..top
    };
    (top, bottom)
}

/// Diagonal stripes over `rect`, built from small squares: the idle tiles'
/// pattern, which no texture of the bar has.
fn hatch(hud: &mut TextHud, rect: Rect, camera: [f32; 2], color: [f32; 3], alpha: f32, unit: f32) {
    let step = unit.max(1.0);
    let spacing = step * 5.0;
    let rows = (rect.h / step).ceil() as i32;
    let mut start = rect.x - rect.h;
    while start < rect.x + rect.w {
        for i in 0..rows {
            let x = start + i as f32 * step;
            let y = rect.y + rect.h - (i + 1) as f32 * step;
            let (x0, x1) = (x.max(rect.x), (x + step).min(rect.x + rect.w));
            let (y0, y1) = (y.max(rect.y), (y + step).min(rect.y + rect.h));
            if x1 > x0 && y1 > y0 {
                draw_box(
                    hud,
                    Rect {
                        x: x0,
                        y: y0,
                        w: x1 - x0,
                        h: y1 - y0,
                    },
                    camera,
                    color,
                    alpha,
                );
            }
        }
        start += spacing;
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Point {
    Up,
    Down,
    Left,
    Right,
}

/// A triangle filling `r`, its tip toward `point`, in one-pixel rows.
fn triangle(hud: &mut TextHud, r: Rect, point: Point, camera: [f32; 2], color: [f32; 3]) {
    let vertical = matches!(point, Point::Up | Point::Down);
    let steps = if vertical { r.h } else { r.w }.round().max(1.0) as i32;
    for i in 0..steps {
        let t = (i as f32 + 0.5) / steps as f32;
        let frac = if matches!(point, Point::Down | Point::Right) {
            1.0 - t
        } else {
            t
        };
        let rect = if vertical {
            let w = (r.w * frac).max(1.0);
            Rect {
                x: r.x + (r.w - w) * 0.5,
                y: r.y + i as f32,
                w,
                h: 1.0,
            }
        } else {
            let h = (r.h * frac).max(1.0);
            Rect {
                x: r.x + i as f32,
                y: r.y + (r.h - h) * 0.5,
                w: 1.0,
                h,
            }
        };
        draw_box(hud, rect, camera, color, 1.0);
    }
}

/// [`triangle`] with a dark edge `edge` wide around it.
fn outlined_triangle(
    hud: &mut TextHud,
    r: Rect,
    point: Point,
    camera: [f32; 2],
    color: [f32; 3],
    edge: f32,
) {
    triangle(hud, grow(r, edge), point, camera, BLACK);
    triangle(hud, r, point, camera, color);
}

/// A ring inside `r`, `width` thick, in one-pixel rows.
fn ring(hud: &mut TextHud, r: Rect, width: f32, camera: [f32; 2], color: [f32; 3]) {
    let radius = r.w.min(r.h) * 0.5;
    let inner = (radius - width).max(0.0);
    let (cx, cy) = (r.x + r.w * 0.5, r.y + r.h * 0.5);
    let rows = (radius * 2.0).round().max(1.0) as i32;
    for i in 0..rows {
        let dy = (i as f32 + 0.5) - radius;
        let outer_half = (radius * radius - dy * dy).max(0.0).sqrt();
        let inner_half = if dy.abs() < inner {
            (inner * inner - dy * dy).sqrt()
        } else {
            0.0
        };
        let y = cy - radius + i as f32;
        let spans: &[(f32, f32)] = if inner_half > 0.0 {
            &[(-outer_half, -inner_half), (inner_half, outer_half)]
        } else {
            &[(-outer_half, outer_half)]
        };
        for &(a, b) in spans {
            if b - a > 0.0 {
                draw_box(
                    hud,
                    Rect {
                        x: cx + a,
                        y,
                        w: b - a,
                        h: 1.0,
                    },
                    camera,
                    color,
                    1.0,
                );
            }
        }
    }
}

/// Two upright bars across `r`: hold.
fn pause_bars(hud: &mut TextHud, r: Rect, camera: [f32; 2], color: [f32; 3]) {
    let w = (r.w * 0.34).round().max(1.0);
    draw_box(hud, Rect { w, ..r }, camera, color, 1.0);
    draw_box(
        hud,
        Rect {
            x: r.x + r.w - w,
            w,
            ..r
        },
        camera,
        color,
        1.0,
    );
}

/// The ▼ over a tile: a gold triangle whose tip touches the tile's
/// top edge from above.
fn next_marker(hud: &mut TextHud, tile: Rect, camera: [f32; 2], unit: f32) {
    let w = (unit * 5.0).round();
    let h = (unit * 3.0).round();
    let r = Rect {
        x: (tile.x + tile.w * 0.5 - w * 0.5).round(),
        y: tile.y - h,
        w,
        h,
    };
    outlined_triangle(hud, r, Point::Down, camera, GOLD, (unit * 0.5).max(1.0));
}

/// A small dark chip with `text` at the bottom right of `area`, its bottom
/// at `bottom`; with `pause`, a hold mark in that colour before the text.
fn corner_chip(
    hud: &mut TextHud,
    paint: &Paint<'_>,
    area: Rect,
    bottom: f32,
    text: &str,
    color: [f32; 3],
    pause: Option<[f32; 3]>,
) {
    let thin = paint.thin;
    // One line high, so it and the number above never meet on a short tile.
    let h = paint.line;
    let mark_h = (paint.line * 0.7).round();
    let mark_w = pause.map_or(0.0, |_| (mark_h * 0.75).round() + thin * 2.0);
    let w = paint.font.text_width(text) as f32 + thin * 3.0 + mark_w;
    let chip = Rect {
        x: area.x + area.w - w,
        y: bottom - h,
        w,
        h,
    };
    draw_box(hud, chip, paint.camera, CHIP, 0.82);
    if let Some(mark) = pause {
        pause_bars(
            hud,
            Rect {
                x: chip.x + thin * 2.0,
                y: chip.y + (h - mark_h) * 0.5,
                w: (mark_h * 0.75).round(),
                h: mark_h,
            },
            paint.camera,
            mark,
        );
    }
    draw_text(
        hud,
        paint,
        Rect {
            x: chip.x + mark_w,
            w: chip.w - mark_w,
            ..chip
        },
        text,
        color,
        Align::Centre,
    );
}

fn percent(progress: f32) -> String {
    format!("{}%", (progress.clamp(0.0, 1.0) * 100.0).round() as u32)
}

fn eta_text(frames: u32) -> String {
    let seconds = i32::try_from(frames).unwrap_or(i32::MAX)
        / crate::app::presentation::super_timers::FRAMES_PER_SECOND;
    crate::app::presentation::super_timers::time_text(seconds)
}

/// Build the screen controls and the tags over their factories.
pub(crate) fn build_instances(
    renderer: &RendererState,
    mut parts: BarParts<'_>,
    csf: Option<&crate::assets::csf_file::CsfFile>,
) -> PerFactoryBarInstances {
    refresh_layout(renderer, &mut parts);

    let mut huds = std::mem::take(&mut parts.presentation.sidebar_mut().per_factory_bar_mut().huds);
    huds.base.begin();
    huds.art.begin();
    huds.cameo.begin();
    huds.over.begin();
    huds.tags.begin();
    huds.card.begin();
    huds.card_cameo.begin();
    let layout = &parts.presentation.sidebar().per_factory_bar().layout;
    if layout.visible {
        // Screen-fixed UI drawn with `ui_camera_bind_group()` adds back the
        // rounded world camera position that `batch_shader.wgsl` subtracts.
        let camera = [parts.input.camera_x().round(), parts.input.camera_y().round()];
        let font = &renderer.bit_font;
        let six_tabs = parts.six_tabs;
        let tab = parts.presentation.sidebar().active_tab();
        let presentation = parts.sim.presentation();
        let status_texts = parts.presentation.sidebar().status_texts();
        let paint = Paint {
            font,
            camera,
            thin: 1.0_f32.max((layout.area.h / 32.0).round()),
            line: font.cell_height(),
            side: parts
                .extra_side_accent
                .unwrap_or_else(|| side_color(parts.presentation.sidebar_layout_spec().theme)),
            atlas: parts.presentation.atlases().sidebar_cameo_atlas(),
            tab_art: parts.tab_arts[tab.tab_index()],
            interner: presentation.map(|rt| rt.simulation.interner()),
            ready: &status_texts.ready,
            hold: &status_texts.hold,
        };
        let labels = labels(tab, six_tabs);
        let cursor = (parts.input.cursor_x(), parts.input.cursor_y());
        let hovered = match layout.hit_test(cursor.0, cursor.1) {
            Some(BarHit::Factory(building)) => layout.tile(building),
            _ => None,
        };
        draw_plate(&mut huds, &paint, &layout.plate, layout.mode, &labels);
        draw_box(&mut huds.base, layout.rail, camera, TRAY, 0.9);
        for tile in &layout.tiles {
            if layout.narrow {
                draw_narrow_tile(&mut huds, &paint, tile);
            } else {
                draw_tile(&mut huds, &paint, tile);
            }
            if hovered.is_some_and(|h| h.building_id == tile.building_id) {
                draw_border(
                    &mut huds.over,
                    grow(tile.rect, paint.thin),
                    camera,
                    WHITE,
                    paint.thin * 2.0,
                );
            }
        }
        if let Some(dock) = &layout.dock {
            draw_dock(&mut huds, &paint, dock, &labels);
        }
        if layout.mode != BarMode::All {
            draw_tab_badge(
                &mut huds,
                &paint,
                parts.presentation,
                parts.frame,
                layout.tiles.iter().filter(|tile| tile.selected).count(),
            );
        }
        // Number tags: every factory of the tab while the cursor is on the
        // bar, else the selected ones.
        let on_bar = layout.area.contains(cursor.0, cursor.1);
        let rules = presentation.map(|rt| &rt.resources.rules);
        if let (Some(frame), Some(rules)) = (parts.presentation.frame(parts.sim), rules) {
            for tile in layout.tiles.iter().filter(|tile| on_bar || tile.selected) {
                draw_map_tag(
                    &mut huds,
                    &paint,
                    &frame,
                    rules,
                    parts.input,
                    tile,
                    hovered.is_some_and(|h| h.building_id == tile.building_id),
                );
            }
        }
        if let Some(tile) = hovered {
            let categories = tab_queue_categories(tab, six_tabs);
            let queued = parts
                .presentation
                .sidebar()
                .per_factory_bar()
                .cached_slots
                .iter()
                .find(|slot| {
                    slot.building_id == tile.building_id
                        && categories.contains(&slot.queue_category)
                })
                .map(|slot| queue_places(&slot.bound_types, DOCK_PLACES))
                .unwrap_or_default();
            draw_card(
                &mut huds,
                &paint,
                layout,
                tile,
                &queued,
                rules,
                csf,
                parts.screen.0,
            );
        }
    }
    huds.base.finish(&renderer.bit_font);
    huds.over.finish(&renderer.bit_font);
    huds.tags.finish(&renderer.bit_font);
    huds.card.finish(&renderer.bit_font);
    let instances = PerFactoryBarInstances {
        fill: huds.base.boxes().copied().collect(),
        art: huds.art.finish().to_vec(),
        cameo: huds.cameo.finish().to_vec(),
        over: huds.over.boxes().copied().collect(),
        tag_fill: huds.tags.boxes().copied().collect(),
        text: huds.over.glyphs().copied().collect(),
        tag_text: huds.tags.glyphs().copied().collect(),
        card_fill: huds.card.boxes().copied().collect(),
        card_cameo: huds.card_cameo.finish().to_vec(),
        card_text: huds.card.glyphs().copied().collect(),
    };
    parts.presentation.sidebar_mut().per_factory_bar_mut().huds = huds;
    instances
}

fn draw_plate(
    huds: &mut BarHuds,
    paint: &Paint<'_>,
    plate: &PlateLayout,
    mode: BarMode,
    labels: &BarLabels,
) {
    let camera = paint.camera;
    let thin = paint.thin;
    let scoped = mode != BarMode::All;
    let r = plate.rect;
    draw_box(&mut huds.base, r, camera, PANEL, 0.95);
    if scoped {
        draw_border(&mut huds.over, r, camera, GOLD, thin * 2.0);
        draw_box(
            &mut huds.over,
            Rect { h: thin * 2.0, ..r },
            camera,
            GOLD,
            1.0,
        );
    } else {
        draw_border(&mut huds.over, r, camera, PANEL_EDGE, thin);
        draw_box(
            &mut huds.over,
            Rect {
                w: (3.0 * thin).max(2.0),
                ..r
            },
            camera,
            paint.side,
            1.0,
        );
    }
    // The tab's art stands for the kind; without it, its name.
    if let (Some(icon), Some(art)) = (plate.icon, paint.tab_art) {
        picture(
            &mut huds.art,
            SpriteInstance {
                position: [icon.x + camera[0], icon.y + camera[1]],
                size: [icon.w, icon.h],
                uv_origin: art.uv_origin,
                uv_size: art.uv_size,
                depth: DEPTH_CAMEO,
                tint: [1.0, 1.0, 1.0],
                alpha: 1.0,
                ..Default::default()
            },
        );
    }
    if let Some(kind) = plate.kind {
        draw_text(
            &mut huds.over,
            paint,
            kind,
            &labels.kind,
            if scoped { GOLD_DIM } else { DIM },
            Align::Left,
        );
    }
    let head = draw_text(
        &mut huds.over,
        paint,
        plate.scope,
        &plate.scope_head,
        if scoped { GOLD } else { TEXT },
        Align::Left,
    );
    draw_text(
        &mut huds.over,
        paint,
        Rect {
            x: plate.scope.x + head,
            w: (plate.scope.w - head).max(1.0),
            ..plate.scope
        },
        &plate.scope_tail,
        DIM,
        Align::Left,
    );
    // Four shapes, so the counts read without colour: building, hold,
    // blocked, idle; a count of nothing in grey.
    for &(icon, counter, count) in &plate.counters {
        let lit = count > 0;
        let tone = |c: [f32; 3]| if lit { c } else { ZERO };
        match counter {
            Counter::Building => triangle(
                &mut huds.over,
                Rect {
                    w: (icon.w * 0.85).round(),
                    ..icon
                },
                Point::Right,
                camera,
                tone(GREEN),
            ),
            Counter::Hold => pause_bars(
                &mut huds.over,
                Rect {
                    x: icon.x + (icon.w * 0.1).round(),
                    w: (icon.w * 0.8).round(),
                    ..icon
                },
                camera,
                tone(COLD),
            ),
            Counter::Blocked => triangle(&mut huds.over, icon, Point::Up, camera, tone(RED)),
            Counter::Idle => ring(&mut huds.over, icon, thin.max(2.0), camera, tone(ORANGE)),
        }
        draw_text(
            &mut huds.over,
            paint,
            Rect {
                x: icon.x + icon.w + thin * 2.0,
                y: icon.y + (icon.h - paint.line) * 0.5,
                w: paint.font.text_width("888") as f32,
                h: paint.line,
            },
            &count.to_string(),
            if lit { TEXT } else { DIM },
            Align::Left,
        );
    }
    if let Some(back) = plate.back {
        draw_box(&mut huds.over, back, camera, [0.27, 0.19, 0.13], 1.0);
        draw_border(&mut huds.over, back, camera, GOLD_DIM, thin);
        draw_box(
            &mut huds.over,
            Rect {
                x: back.x + thin,
                y: back.y + thin,
                w: back.w - thin * 2.0,
                h: thin,
            },
            camera,
            [1.0, 0.88, 0.58],
            0.8,
        );
        let size = (back.h * 0.45).round().max(3.0);
        triangle(
            &mut huds.over,
            Rect {
                x: back.x + thin * 3.0,
                y: back.y + (back.h - size) * 0.5,
                w: (size * 0.7).round(),
                h: size,
            },
            Point::Left,
            camera,
            GOLD,
        );
        draw_text(
            &mut huds.over,
            paint,
            Rect {
                x: back.x + thin * 3.0 + size,
                w: back.w - thin * 3.0 - size,
                ..back
            },
            &labels.all,
            TEXT,
            Align::Centre,
        );
    }
}

/// A full tile: the picture, a band or a chip for its state, its number and
/// its waiting orders.
fn draw_tile(huds: &mut BarHuds, paint: &Paint<'_>, tile: &FactoryTile) {
    let camera = paint.camera;
    let thin = paint.thin;
    let r = tile.rect;
    let status = tile.status;
    // Dimmed tiles darken their picture; idle and blocked keep most of
    // their colour so a locked group still shows the others' trouble.
    let dim = if tile.dimmed { 0.45 } else { 1.0 };
    let keep = if tile.dimmed { 0.7 } else { 1.0 };
    let inner = grow(r, -thin);
    draw_box(&mut huds.base, r, camera, SLOT, 1.0);
    let product = match status {
        FactoryStatus::Building
        | FactoryStatus::Hold
        | FactoryStatus::Blocked
        | FactoryStatus::Ready => tile.product,
        FactoryStatus::Idle | FactoryStatus::Off => None,
    };
    let (type_id, tint) = match (product, status) {
        (Some(product), FactoryStatus::Hold) => (product, scaled([0.55, 0.62, 0.70], dim)),
        (Some(product), _) => (product, [dim; 3]),
        (None, FactoryStatus::Off) => (tile.building_type, scaled([0.35, 0.35, 0.37], dim)),
        (None, _) => (tile.building_type, [0.5 * dim; 3]),
    };
    if let Some(entry) = paint.cameo_entry(type_id)
        && let Some(instance) = cameo_picture(entry, inner, camera, tint, DEPTH_CAMEO)
    {
        picture(&mut huds.cameo, instance);
    }
    let band_h = (paint.line + thin * 2.0).min(r.h * 0.45).round();
    let band = Rect {
        y: inner.y + inner.h - band_h,
        h: band_h,
        ..inner
    };
    match status {
        FactoryStatus::Building | FactoryStatus::Hold => {
            let color = scaled(
                if status == FactoryStatus::Hold {
                    COLD
                } else {
                    GREEN
                },
                dim,
            );
            let bar_h = (thin * 3.0).round();
            let bar = Rect {
                y: inner.y + inner.h - bar_h,
                h: bar_h,
                ..inner
            };
            draw_box(&mut huds.over, bar, camera, BLACK, 0.8);
            draw_box(
                &mut huds.over,
                Rect {
                    w: (bar.w * tile.progress.clamp(0.0, 1.0)).round(),
                    ..bar
                },
                camera,
                color,
                1.0,
            );
            corner_chip(
                &mut huds.over,
                paint,
                inner,
                bar.y,
                &percent(tile.progress),
                scaled(TEXT, dim.max(0.7)),
                // Hold marks its chip: the tile has no room for a mark of
                // its own beside the number and the chip.
                (status == FactoryStatus::Hold).then_some(color),
            );
        }
        FactoryStatus::Idle => {
            let above = Rect {
                h: inner.h - band_h,
                ..inner
            };
            hatch(
                &mut huds.over,
                above,
                camera,
                scaled(ORANGE, keep),
                0.35,
                thin.max(1.0),
            );
            draw_box(&mut huds.over, band, camera, IDLE_BAND, 0.92);
            draw_text(
                &mut huds.over,
                paint,
                band,
                &label("VERA:PfqIdle", "Idle").to_uppercase(),
                scaled(ORANGE, keep),
                Align::Centre,
            );
        }
        FactoryStatus::Blocked => {
            draw_box(&mut huds.over, band, camera, scaled(RED, keep * 0.75), 0.92);
            draw_text(
                &mut huds.over,
                paint,
                band,
                &label("VERA:PfqBlocked", "Blocked").to_uppercase(),
                TEXT,
                Align::Centre,
            );
            let size = band_h;
            let mark = Rect {
                x: r.x + r.w - size - thin,
                y: r.y + thin,
                w: size,
                h: size,
            };
            outlined_triangle(
                &mut huds.over,
                mark,
                Point::Up,
                camera,
                scaled(RED, keep),
                thin,
            );
            draw_text(
                &mut huds.over,
                paint,
                Rect {
                    y: mark.y + thin,
                    ..mark
                },
                "!",
                TEXT,
                Align::Centre,
            );
        }
        FactoryStatus::Ready => {
            draw_box(&mut huds.over, band, camera, READY_BAND, 1.0);
            draw_text(
                &mut huds.over,
                paint,
                band,
                &paint.ready.to_uppercase(),
                INK,
                Align::Centre,
            );
        }
        FactoryStatus::Off => {
            draw_box(&mut huds.over, band, camera, BLACK, 0.85);
            draw_text(
                &mut huds.over,
                paint,
                band,
                &label("VERA:PfqOff", "Off").to_uppercase(),
                GREY,
                Align::Centre,
            );
            let u = thin.max(1.0) * 1.5;
            for i in 0..3 {
                let bolt = Rect {
                    x: r.x + r.w - u * (4.0 - i as f32) - thin,
                    y: r.y + thin * 2.0 + u * i as f32,
                    w: u * 1.5,
                    h: u,
                };
                draw_box(&mut huds.over, bolt, camera, RED, 1.0);
            }
        }
    }
    let (frame, width) = match status {
        FactoryStatus::Building => (scaled(FRAME, dim), thin),
        FactoryStatus::Hold => (scaled(COLD, dim), thin),
        FactoryStatus::Off => (scaled(GREY, dim), thin),
        FactoryStatus::Idle | FactoryStatus::Blocked => {
            (scaled(status_color(status), keep), thin * 2.0)
        }
        FactoryStatus::Ready => (GOLD, thin * 2.0),
    };
    draw_border(&mut huds.over, r, camera, frame, width);
    // The number, top left, and right after it the waiting orders bound
    // here alone: the bottom right holds the percent chip.
    let number = tile.number.to_string();
    let tag = Rect {
        x: r.x + thin,
        y: r.y + thin,
        w: paint.font.text_width(&number) as f32 + thin * 3.0,
        h: paint.line,
    };
    draw_box(
        &mut huds.over,
        tag,
        camera,
        if tile.selected { GOLD } else { CHIP },
        if tile.selected { 1.0 } else { 0.8 },
    );
    draw_text(
        &mut huds.over,
        paint,
        tag,
        &number,
        if tile.selected {
            INK
        } else {
            scaled(TEXT, dim.max(0.7))
        },
        Align::Centre,
    );
    if tile.waiting > 0 && status != FactoryStatus::Blocked {
        let text = format!("+{}", tile.waiting);
        let w = paint.font.text_width(&text) as f32 + thin * 3.0;
        let chip = Rect {
            x: tag.x + tag.w,
            y: tag.y,
            w,
            h: tag.h,
        };
        draw_box(&mut huds.over, chip, camera, CHIP, 0.82);
        draw_text(
            &mut huds.over,
            paint,
            chip,
            &text,
            scaled(COUNT, dim.max(0.7)),
            Align::Centre,
        );
    }
    if tile.selected {
        draw_border(&mut huds.over, r, camera, GOLD, thin * 2.0);
    }
    if tile.next {
        next_marker(&mut huds.over, r, camera, thin.max(1.0) * 2.0);
    }
}

/// A narrow tile: the number above a progress column.
fn draw_narrow_tile(huds: &mut BarHuds, paint: &Paint<'_>, tile: &FactoryTile) {
    let camera = paint.camera;
    let thin = paint.thin;
    let r = tile.rect;
    let dim = if tile.dimmed { 0.45 } else { 1.0 };
    let keep = if tile.dimmed { 0.7 } else { 1.0 };
    draw_box(&mut huds.base, r, camera, SLOT, 1.0);
    let tag = Rect {
        x: r.x + thin,
        y: r.y + thin,
        w: r.w - thin * 2.0,
        h: paint.line + thin,
    };
    let body = Rect {
        x: r.x + thin * 2.0,
        y: tag.y + tag.h + thin,
        w: r.w - thin * 4.0,
        h: (r.y + r.h - thin * 2.0 - (tag.y + tag.h + thin)).max(1.0),
    };
    match tile.status {
        FactoryStatus::Building | FactoryStatus::Hold => {
            let h = (body.h * tile.progress.clamp(0.0, 1.0)).round();
            draw_box(
                &mut huds.over,
                Rect {
                    y: body.y + body.h - h,
                    h,
                    ..body
                },
                camera,
                scaled(
                    if tile.status == FactoryStatus::Hold {
                        COLD
                    } else {
                        GREEN
                    },
                    dim,
                ),
                1.0,
            );
        }
        FactoryStatus::Idle => hatch(
            &mut huds.over,
            body,
            camera,
            scaled(ORANGE, keep),
            0.6,
            thin * 1.5,
        ),
        FactoryStatus::Blocked => {
            draw_box(&mut huds.over, body, camera, scaled(RED, keep), 0.85);
            draw_text(&mut huds.over, paint, body, "!", TEXT, Align::Centre);
        }
        FactoryStatus::Ready => draw_box(&mut huds.over, body, camera, GOLD, 0.8),
        FactoryStatus::Off => draw_box(&mut huds.over, body, camera, scaled(GREY, dim), 0.5),
    }
    let frame = match tile.status {
        FactoryStatus::Building => scaled(FRAME, dim),
        FactoryStatus::Idle | FactoryStatus::Blocked => scaled(status_color(tile.status), keep),
        status => scaled(status_color(status), dim),
    };
    draw_border(&mut huds.over, r, camera, frame, thin);
    draw_box(
        &mut huds.over,
        tag,
        camera,
        if tile.selected { GOLD } else { BLACK },
        if tile.selected { 1.0 } else { 0.8 },
    );
    draw_text(
        &mut huds.over,
        paint,
        tag,
        &tile.number.to_string(),
        if tile.selected {
            [0.1, 0.06, 0.02]
        } else {
            scaled(TEXT, dim.max(0.7))
        },
        Align::Centre,
    );
    if tile.selected {
        draw_border(&mut huds.over, r, camera, GOLD, thin * 2.0);
    }
    if tile.next {
        next_marker(&mut huds.over, r, camera, thin.max(1.0) * 1.5);
    }
}

/// One queue place of the dock: its picture and, for a run, its count; an
/// empty place only where `show_empty`.
fn draw_place(
    huds: &mut BarHuds,
    paint: &Paint<'_>,
    rect: Rect,
    place: QueuePlace,
    show_empty: bool,
) {
    let camera = paint.camera;
    let thin = paint.thin;
    let Some((type_id, count)) = place else {
        if show_empty {
            draw_box(&mut huds.base, rect, camera, SLOT, 1.0);
            draw_border(&mut huds.over, rect, camera, EMPTY_EDGE, thin);
        }
        return;
    };
    draw_box(&mut huds.base, rect, camera, SLOT, 1.0);
    if let Some(entry) = paint.cameo_entry(type_id)
        && let Some(instance) =
            cameo_picture(entry, grow(rect, -thin), camera, [1.0; 3], DEPTH_CAMEO)
    {
        picture(&mut huds.cameo, instance);
    }
    draw_border(&mut huds.over, rect, camera, FRAME, thin);
    if count > 1 {
        count_chip(&mut huds.over, paint, rect, count);
    }
}

/// "x5" in gold on a dark chip with a gold edge, top right of `rect`.
fn count_chip(hud: &mut TextHud, paint: &Paint<'_>, rect: Rect, count: usize) {
    let thin = paint.thin;
    let text = format!("x{count}");
    let w = paint.font.text_width(&text) as f32 + thin * 4.0;
    let chip = Rect {
        x: rect.x + rect.w - w - thin,
        y: rect.y + thin,
        w,
        h: paint.line + thin * 2.0,
    };
    draw_box(hud, chip, paint.camera, CHIP, 0.9);
    draw_border(hud, chip, paint.camera, GOLD_DIM, thin);
    draw_text(hud, paint, chip, &text, COUNT, Align::Centre);
}

fn draw_dock(huds: &mut BarHuds, paint: &Paint<'_>, dock: &DockLayout, labels: &BarLabels) {
    let camera = paint.camera;
    let thin = paint.thin;
    let pad = thin * 4.0;
    draw_box(&mut huds.base, dock.rect, camera, PANEL, 0.95);
    draw_border(&mut huds.over, dock.rect, camera, PANEL_EDGE, thin);
    let show_empty = !matches!(dock.kind, DockKind::All { .. });
    for &(rect, place) in &dock.places {
        draw_place(huds, paint, rect, place, show_empty);
    }
    match &dock.kind {
        DockKind::All {
            idle_button,
            idle,
            wait,
            waiting,
            next,
        } => {
            let lit = *idle > 0;
            draw_box(
                &mut huds.over,
                *idle_button,
                camera,
                if lit {
                    [0.25, 0.14, 0.04]
                } else {
                    [0.12, 0.10, 0.09]
                },
                1.0,
            );
            draw_border(
                &mut huds.over,
                *idle_button,
                camera,
                if lit { ORANGE } else { GREY },
                thin,
            );
            // Raised: a light top edge, and a cycle mark at its right.
            draw_box(
                &mut huds.over,
                Rect {
                    x: idle_button.x + thin,
                    y: idle_button.y + thin,
                    w: idle_button.w - thin * 2.0,
                    h: thin,
                },
                camera,
                if lit { [1.0, 0.66, 0.32] } else { [0.30; 3] },
                0.9,
            );
            let mark = (paint.line * 0.9).round();
            let mark_rect = Rect {
                x: idle_button.x + idle_button.w - mark - pad * 0.5,
                y: idle_button.y + idle_button.h - mark - pad * 0.5,
                w: mark,
                h: mark,
            };
            ring(
                &mut huds.over,
                mark_rect,
                thin.max(1.5),
                camera,
                if lit { ORANGE } else { GREY },
            );
            triangle(
                &mut huds.over,
                Rect {
                    x: mark_rect.x + mark * 0.5,
                    y: mark_rect.y - thin,
                    w: (mark * 0.45).round(),
                    h: (mark * 0.5).round(),
                },
                Point::Right,
                camera,
                if lit { ORANGE } else { GREY },
            );
            let (top, bottom) = halves(*idle_button, pad);
            draw_text(
                &mut huds.over,
                paint,
                top,
                &labels.idle,
                if lit { ORANGE } else { GREY },
                Align::Left,
            );
            draw_text(
                &mut huds.over,
                paint,
                bottom,
                &idle.to_string(),
                if lit { TEXT } else { DIM },
                Align::Left,
            );
            let (top, bottom) = halves(*wait, pad);
            draw_text(&mut huds.over, paint, top, &labels.wait, DIM, Align::Left);
            draw_text(
                &mut huds.over,
                paint,
                bottom,
                &waiting.to_string(),
                TEXT,
                Align::Left,
            );
            if let (rect, Some(number)) = next {
                next_column(huds, paint, *rect, &labels.next, number, None);
            }
        }
        DockKind::One {
            title,
            number,
            now_slot,
            now,
            now_text,
            shared,
            shared_count,
        } => {
            let (top, bottom) = halves(*title, pad);
            draw_text(&mut huds.over, paint, top, &labels.queue, DIM, Align::Left);
            draw_text(
                &mut huds.over,
                paint,
                bottom,
                &format!("#{number}"),
                GOLD,
                Align::Left,
            );
            draw_box(&mut huds.base, *now_slot, camera, SLOT, 1.0);
            let (top, bottom) = halves(*now_text, pad);
            if let Some(now) = now {
                let inner = grow(*now_slot, -thin);
                if let Some(entry) = paint.cameo_entry(now.type_id)
                    && let Some(instance) =
                        cameo_picture(entry, inner, camera, [1.0; 3], DEPTH_CAMEO)
                {
                    picture(&mut huds.cameo, instance);
                }
                if matches!(now.status, FactoryStatus::Building | FactoryStatus::Hold) {
                    let bar_h = (thin * 3.0).round();
                    let bar = Rect {
                        y: inner.y + inner.h - bar_h,
                        h: bar_h,
                        ..inner
                    };
                    draw_box(&mut huds.over, bar, camera, BLACK, 0.8);
                    draw_box(
                        &mut huds.over,
                        Rect {
                            w: (bar.w * now.progress.clamp(0.0, 1.0)).round(),
                            ..bar
                        },
                        camera,
                        if now.status == FactoryStatus::Hold {
                            COLD
                        } else {
                            GREEN
                        },
                        1.0,
                    );
                }
                let color = match now.status {
                    FactoryStatus::Building => GREEN,
                    status => status_color(status),
                };
                draw_border(&mut huds.over, *now_slot, camera, color, thin.max(1.5));
                let state = match now.status {
                    FactoryStatus::Building => percent(now.progress),
                    FactoryStatus::Hold => paint.hold.to_owned(),
                    FactoryStatus::Ready => paint.ready.to_owned(),
                    FactoryStatus::Blocked => label("VERA:PfqBlocked", "Blocked"),
                    FactoryStatus::Off => label("VERA:PfqOff", "Off"),
                    FactoryStatus::Idle => String::new(),
                };
                draw_text(&mut huds.over, paint, top, &state, TEXT, Align::Left);
                if let Some(eta) = now.eta_frames {
                    draw_text(
                        &mut huds.over,
                        paint,
                        bottom,
                        &eta_text(eta),
                        DIM,
                        Align::Left,
                    );
                }
            } else {
                draw_border(&mut huds.over, *now_slot, camera, [0.22, 0.18, 0.15], thin);
                draw_text(
                    &mut huds.over,
                    paint,
                    top,
                    &labels.idle,
                    ORANGE,
                    Align::Left,
                );
            }
            let (top, bottom) = halves(*shared, pad);
            draw_text(&mut huds.over, paint, top, &labels.shared, DIM, Align::Left);
            draw_text(
                &mut huds.over,
                paint,
                bottom,
                &shared_count.to_string(),
                TEXT,
                Align::Left,
            );
        }
        DockKind::Group {
            title,
            count,
            wait,
            waiting,
            next,
        } => {
            let (top, bottom) = halves(*title, pad);
            draw_text(&mut huds.over, paint, top, &labels.group, DIM, Align::Left);
            draw_text(
                &mut huds.over,
                paint,
                bottom,
                &count.to_string(),
                GOLD,
                Align::Left,
            );
            let (top, bottom) = halves(*wait, pad);
            draw_text(&mut huds.over, paint, top, &labels.wait, DIM, Align::Left);
            draw_text(
                &mut huds.over,
                paint,
                bottom,
                &waiting.to_string(),
                TEXT,
                Align::Left,
            );
            if let (rect, Some((number, eta))) = next {
                next_column(huds, paint, *rect, &labels.next, number, *eta);
            }
        }
    }
}

/// A NEXT column: the label above, the factory's number (and its time left)
/// below behind a pointer.
fn next_column(
    huds: &mut BarHuds,
    paint: &Paint<'_>,
    rect: Rect,
    label: &str,
    number: &usize,
    eta: Option<u32>,
) {
    let thin = paint.thin;
    let (top, bottom) = halves(rect, thin * 4.0);
    let mut head = label.to_owned();
    if let Some(eta) = eta {
        head.push_str(&format!(" ~{}", eta_text(eta)));
    }
    draw_text(&mut huds.over, paint, top, &head, DIM, Align::Left);
    let size = (paint.line * 0.8).round().max(3.0);
    triangle(
        &mut huds.over,
        Rect {
            x: bottom.x,
            y: bottom.y + (bottom.h - size) * 0.5,
            w: (size * 0.7).round(),
            h: size,
        },
        Point::Right,
        paint.camera,
        GOLD,
    );
    let text = format!("#{number}");
    draw_text(
        &mut huds.over,
        paint,
        Rect {
            x: bottom.x + size + thin * 2.0,
            w: (bottom.w - size - thin * 2.0).max(1.0),
            ..bottom
        },
        &text,
        GOLD,
        Align::Left,
    );
}

/// The short tab badge: the scoped tab's frame in gold and the
/// selected count in its corner.
#[allow(clippy::too_many_arguments)]
fn draw_tab_badge(
    huds: &mut BarHuds,
    paint: &Paint<'_>,
    presentation: &MatchPresentationState,
    frame: SidebarFrame,
    selected: usize,
) {
    let Some(view) = current_sidebar_view(presentation) else {
        return;
    };
    let tab = presentation.sidebar().active_tab();
    let Some(button) = view.tabs.iter().find(|button| button.tab == tab) else {
        return;
    };
    let rect = frame.rect_to_frame(button.rect);
    let thin = paint.thin;
    draw_border(&mut huds.over, rect, paint.camera, GOLD, thin * 2.0);
    let text = selected.to_string();
    let w = paint.font.text_width(&text) as f32 + thin * 4.0;
    let h = paint.line + thin * 2.0;
    let badge = Rect {
        x: rect.x + rect.w - w - thin,
        y: rect.y + rect.h - h - thin,
        w,
        h,
    };
    draw_box(&mut huds.over, badge, paint.camera, GOLD, 1.0);
    draw_border(
        &mut huds.over,
        badge,
        paint.camera,
        [0.16, 0.11, 0.04],
        thin,
    );
    draw_text(
        &mut huds.over,
        paint,
        badge,
        &text,
        [0.1, 0.06, 0.02],
        Align::Centre,
    );
}

/// The number tag over `tile`'s building on the map: its number and a small
/// status, larger and gold for the hovered one.
fn draw_map_tag(
    huds: &mut BarHuds,
    paint: &Paint<'_>,
    frame: &crate::app::presentation::frame::PresentationFrame,
    rules: &crate::rules::ruleset::RuleSet,
    input: &MatchInputState,
    tile: &FactoryTile,
    hovered: bool,
) {
    let Some(record) = frame.object(tile.building_id) else {
        return;
    };
    let (render, _) = crate::sim::movement::ground_pose::building_render_order_parts(
        record.hud.location,
        false,
        false,
    );
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(render.x, render.y, render.z);
    let cx = (x - input.camera_x()).round();
    let cy = (y - input.camera_y()).round();
    // Above the foundation's top corner: a w×h foundation's diamond rises
    // (w+h)·15/2 pixels above its centre.
    let (fw, fh) = paint
        .interner
        .map(|interner| interner.resolve(tile.building_type))
        .and_then(|name| rules.object(name))
        .map_or((2, 2), |object| object.foundation.dimensions());
    let lift = (f32::from(fw) + f32::from(fh)) * 7.5;
    let thin = paint.thin;
    let camera = paint.camera;
    let number = tile.number.to_string();
    let grow_by = if hovered { 1.5 } else { 1.0 };
    let num_w = (paint.font.text_width(&number) as f32 + thin * 6.0) * grow_by;
    let stat_w = (paint.line * 2.4).round() * grow_by;
    let h = (paint.line + thin * 3.0) * grow_by;
    let x0 = (cx - (num_w + stat_w) * 0.5).round();
    let y0 = (cy - lift - h - paint.line).round();
    let edge = if hovered {
        GOLD
    } else {
        match tile.status {
            FactoryStatus::Idle | FactoryStatus::Blocked | FactoryStatus::Hold => {
                status_color(tile.status)
            }
            _ => PANEL_EDGE,
        }
    };
    let plate = Rect {
        x: x0,
        y: y0,
        w: num_w + stat_w,
        h,
    };
    draw_box(&mut huds.tags, plate, camera, BLACK, 0.78);
    let num = Rect { w: num_w, ..plate };
    draw_box(
        &mut huds.tags,
        num,
        camera,
        if hovered || tile.selected {
            GOLD
        } else {
            [0.17, 0.13, 0.11]
        },
        1.0,
    );
    draw_text(
        &mut huds.tags,
        paint,
        num,
        &number,
        if hovered || tile.selected {
            [0.1, 0.06, 0.02]
        } else {
            TEXT
        },
        Align::Centre,
    );
    let stat = Rect {
        x: x0 + num_w + thin * 2.0,
        w: stat_w - thin * 4.0,
        ..plate
    };
    match tile.status {
        FactoryStatus::Building | FactoryStatus::Hold => {
            let bar = Rect {
                y: stat.y + stat.h * 0.5 - thin * 1.5,
                h: thin * 3.0,
                ..stat
            };
            draw_box(&mut huds.tags, bar, camera, [0.15; 3], 1.0);
            draw_box(
                &mut huds.tags,
                Rect {
                    w: (bar.w * tile.progress.clamp(0.0, 1.0)).round(),
                    ..bar
                },
                camera,
                if tile.status == FactoryStatus::Hold {
                    COLD
                } else {
                    GREEN
                },
                1.0,
            );
        }
        FactoryStatus::Idle => {
            draw_text(
                &mut huds.tags,
                paint,
                stat,
                &label("VERA:PfqIdle", "Idle"),
                ORANGE,
                Align::Centre,
            );
        }
        FactoryStatus::Blocked => {
            draw_text(&mut huds.tags, paint, stat, "!", RED, Align::Centre);
        }
        FactoryStatus::Ready => {
            draw_text(
                &mut huds.tags,
                paint,
                stat,
                paint.ready,
                GOLD,
                Align::Centre,
            );
        }
        FactoryStatus::Off => {
            draw_text(
                &mut huds.tags,
                paint,
                stat,
                &label("VERA:PfqOff", "Off"),
                GREY,
                Align::Centre,
            );
        }
    }
    draw_border(
        &mut huds.tags,
        plate,
        camera,
        edge,
        if hovered { thin * 2.0 } else { thin },
    );
    // A stem down to the building, and for the hovered one a mark on it.
    let stem = Rect {
        x: cx - thin,
        y: y0 + h,
        w: thin * 2.0,
        h: if hovered {
            (cy - y0 - h).max(0.0)
        } else {
            paint.line * 0.6
        },
    };
    draw_box(&mut huds.tags, stem, camera, edge, 0.9);
    if hovered {
        let mark = Rect {
            x: cx - thin * 4.0,
            y: cy - thin * 4.0,
            w: thin * 8.0,
            h: thin * 8.0,
        };
        draw_box(&mut huds.tags, grow(mark, thin), camera, BLACK, 0.6);
        draw_box(&mut huds.tags, mark, camera, GOLD, 1.0);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_card(
    huds: &mut BarHuds,
    paint: &Paint<'_>,
    layout: &BarLayout,
    tile: &FactoryTile,
    queued: &[(InternedId, usize)],
    rules: Option<&crate::rules::ruleset::RuleSet>,
    csf: Option<&crate::assets::csf_file::CsfFile>,
    screen_w: f32,
) {
    let camera = paint.camera;
    let thin = paint.thin;
    let font = paint.font;
    let ui_name = |type_id: InternedId| -> String {
        let Some(name) = paint.interner.map(|interner| interner.resolve(type_id)) else {
            return String::new();
        };
        let object = rules.and_then(|rules| rules.object(name));
        let shown = crate::assets::csf_file::type_ui_name(
            object.and_then(|object| object.ui_name.as_deref()),
            csf,
        );
        if shown.is_empty() {
            object
                .and_then(|object| object.name.clone())
                .unwrap_or_else(|| name.to_owned())
        } else {
            shown
        }
    };
    let status = tile.status;
    let accent = match status {
        FactoryStatus::Building => GREEN,
        status => status_color(status),
    };
    let state = match status {
        FactoryStatus::Building => label("VERA:PfqBuilding", "Building"),
        FactoryStatus::Idle => label("VERA:PfqIdle", "Idle"),
        FactoryStatus::Hold => paint.hold.to_owned(),
        FactoryStatus::Ready => paint.ready.to_owned(),
        FactoryStatus::Blocked => label("VERA:PfqBlocked", "Blocked"),
        FactoryStatus::Off => label("VERA:PfqOff", "Off"),
    }
    .to_uppercase();
    // Keycaps: each hint is "key|action".
    let hints: Vec<(String, String)> = [
        ("VERA:PfqHintSelect", "Click|Select"),
        ("VERA:PfqHintJump", "Double-click|Jump"),
        ("VERA:PfqHintToggle", "Shift+click|Add/remove"),
    ]
    .into_iter()
    .map(|(key, fallback)| {
        let text = label(key, fallback);
        match text.split_once('|') {
            Some((key, action)) => (key.to_owned(), action.to_owned()),
            None => (String::new(), text),
        }
    })
    .collect();
    let gap = thin * 3.0;
    let keycap_pad = thin * 3.0;
    let hint_widths: Vec<(f32, f32)> = hints
        .iter()
        .map(|(key, action)| {
            (
                font.text_width(key) as f32 + keycap_pad * 2.0,
                font.text_width(action) as f32,
            )
        })
        .collect();
    let hints_w: f32 = hint_widths
        .iter()
        .map(|(key, action)| key + gap + action + gap * 3.0)
        .sum();
    let number = format!("#{}", tile.number);
    let factory_name = ui_name(tile.building_type);
    let capsule_w = font.text_width(&state) as f32 + paint.line + keycap_pad * 2.0;
    let header_w = font.text_width(&number) as f32
        + font.text_width(&factory_name) as f32
        + capsule_w
        + gap * 6.0;
    let scale = (layout.area.h / 30.0).max(1.0);
    let card: CardLayout = hover_card(
        layout,
        tile,
        hints_w.max(header_w),
        paint.line,
        scale,
        screen_w,
    );
    // Opaque, with a soft shadow, so no ground shows through.
    draw_box(
        &mut huds.card,
        Rect {
            x: card.rect.x + thin * 3.0,
            y: card.rect.y + thin * 3.0,
            ..card.rect
        },
        camera,
        BLACK,
        0.45,
    );
    draw_box(&mut huds.card, card.rect, camera, CARD, 1.0);
    draw_box(&mut huds.card, card.band, camera, CARD_BAND, 1.0);
    draw_box(
        &mut huds.card,
        Rect {
            y: card.band.y + card.band.h,
            h: thin,
            ..card.band
        },
        camera,
        CARD_EDGE,
        0.6,
    );
    draw_border(&mut huds.card, card.rect, camera, CARD_EDGE, thin);
    draw_box(
        &mut huds.card,
        Rect {
            h: thin * 2.0,
            ..card.rect
        },
        camera,
        accent,
        1.0,
    );
    // The pointer at the hovered tile.
    let (tip_x, pointer_top, pointer_h) = card.pointer;
    let pointer = Rect {
        x: tip_x - pointer_h,
        y: pointer_top - thin,
        w: pointer_h * 2.0,
        h: pointer_h,
    };
    triangle(
        &mut huds.card,
        grow(pointer, thin),
        Point::Down,
        camera,
        CARD_EDGE,
    );
    triangle(&mut huds.card, pointer, Point::Down, camera, CARD);
    // Header: number, factory, status capsule.
    let tag = Rect {
        w: font.text_width(&number) as f32 + thin * 6.0,
        h: paint.line + thin * 2.0,
        y: card.header.y - thin,
        ..card.header
    };
    draw_box(&mut huds.card, tag, camera, GOLD, 1.0);
    draw_text(&mut huds.card, paint, tag, &number, INK, Align::Centre);
    let capsule = Rect {
        x: card.status.x + card.status.w - capsule_w,
        w: capsule_w,
        ..card.status
    };
    draw_text(
        &mut huds.card,
        paint,
        Rect {
            x: tag.x + tag.w + gap * 2.0,
            w: (capsule.x - tag.x - tag.w - gap * 4.0).max(1.0),
            ..card.header
        },
        &factory_name,
        SILVER,
        Align::Left,
    );
    draw_box(&mut huds.card, capsule, camera, scaled(accent, 0.22), 1.0);
    draw_border(&mut huds.card, capsule, camera, accent, thin);
    let dot = (paint.line * 0.4).round().max(2.0);
    draw_box(
        &mut huds.card,
        Rect {
            x: capsule.x + keycap_pad,
            y: capsule.y + (capsule.h - dot) * 0.5,
            w: dot,
            h: dot,
        },
        camera,
        accent,
        1.0,
    );
    draw_text(
        &mut huds.card,
        paint,
        Rect {
            x: capsule.x + keycap_pad + dot + thin * 2.0,
            w: capsule.w - keycap_pad * 2.0 - dot - thin * 2.0,
            ..capsule
        },
        &state,
        TEXT,
        Align::Centre,
    );
    // Body: the picture at full brightness, the product, its groove, the
    // percent and the time left.
    let shown = tile.product.unwrap_or(tile.building_type);
    if let Some(entry) = paint.cameo_entry(shown)
        && let Some(instance) = cameo_picture(
            entry,
            card.picture,
            camera,
            if tile.product.is_some() {
                [1.0; 3]
            } else {
                [0.55; 3]
            },
            DEPTH_CAMEO,
        )
    {
        picture(&mut huds.card_cameo, instance);
    }
    draw_border(
        &mut huds.card,
        grow(card.picture, thin),
        camera,
        CARD_EDGE,
        thin,
    );
    if let Some(product) = tile.product {
        draw_text(
            &mut huds.card,
            paint,
            card.name,
            &ui_name(product),
            TEXT,
            Align::Left,
        );
        draw_box(&mut huds.card, card.bar, camera, GROOVE, 1.0);
        draw_border(&mut huds.card, card.bar, camera, GROOVE_EDGE, thin);
        let fill = grow(card.bar, -thin);
        let filled = Rect {
            w: (fill.w * tile.progress.clamp(0.0, 1.0)).round(),
            ..fill
        };
        draw_box(&mut huds.card, filled, camera, accent, 1.0);
        draw_box(
            &mut huds.card,
            Rect { h: thin, ..filled },
            camera,
            scaled(accent, 1.25),
            0.9,
        );
        draw_text(
            &mut huds.card,
            paint,
            card.numbers,
            &percent(tile.progress),
            TEXT,
            Align::Left,
        );
        if let Some(eta) = tile.eta_frames {
            draw_text(
                &mut huds.card,
                paint,
                card.numbers,
                &eta_text(eta),
                DIM,
                Align::Right,
            );
        }
    } else {
        draw_text(
            &mut huds.card,
            paint,
            card.name,
            &state,
            accent,
            Align::Left,
        );
    }
    // Queued here: small pictures with their counts, or none.
    let queued_label = label("VERA:PfqQueuedHere", "Queued here: {list}");
    let lead = queued_label
        .split("{list}")
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_owned();
    if queued.is_empty() {
        draw_text(
            &mut huds.card,
            paint,
            card.queued,
            &queued_label.replace("{list}", &label("VERA:PfqNone", "none")),
            [0.62, 0.66, 0.72],
            Align::Left,
        );
    } else {
        let lead_w = draw_text(
            &mut huds.card,
            paint,
            card.queued,
            &lead,
            [0.62, 0.66, 0.72],
            Align::Left,
        );
        let h = card.queued.h - thin * 2.0;
        let w = (h * crate::ui::per_factory::CAMEO_PICTURE_ASPECT).round();
        let mut x = card.queued.x + lead_w + gap * 2.0;
        for &(type_id, count) in queued {
            let slot = Rect {
                x,
                y: card.queued.y + thin,
                w,
                h,
            };
            draw_box(&mut huds.card, slot, camera, SLOT, 1.0);
            if let Some(entry) = paint.cameo_entry(type_id)
                && let Some(instance) =
                    cameo_picture(entry, grow(slot, -thin), camera, [1.0; 3], DEPTH_CAMEO)
            {
                picture(&mut huds.card_cameo, instance);
            }
            draw_border(&mut huds.card, slot, camera, FRAME, thin);
            count_chip(&mut huds.card, paint, slot, count);
            x += w + gap;
        }
    }
    // Keycaps.
    let mut x = card.hints.x;
    for ((key, action), (key_w, action_w)) in hints.iter().zip(&hint_widths) {
        if !key.is_empty() {
            let cap = Rect {
                x,
                y: card.hints.y + thin,
                w: *key_w,
                h: card.hints.h - thin * 2.0,
            };
            draw_box(&mut huds.card, cap, camera, KEYCAP, 1.0);
            draw_border(&mut huds.card, cap, camera, KEYCAP_EDGE, thin);
            draw_text(&mut huds.card, paint, cap, key, SILVER, Align::Centre);
            x += key_w + gap;
        }
        draw_text(
            &mut huds.card,
            paint,
            Rect {
                x,
                w: *action_w + thin,
                ..card.hints
            },
            action,
            DIM,
            Align::Left,
        );
        x += action_w + gap * 3.0;
    }
}

/// A click at `now` on the IDLE button: the idle factory after
/// the one it picked last, by number, or for the second click of a double
/// click the camera to the factory the first one picked (the next one would
/// be a different factory, so a double click could never jump).
fn idle_button_click(
    idle: &[u64],
    last_idle: &mut Option<u64>,
    last_click: &mut Option<(u64, u64)>,
    now: u64,
) -> Option<BarAction> {
    if let Some(last) = *last_idle
        && last_click
            .is_some_and(|(id, at)| id == last && now.saturating_sub(at) <= DOUBLE_CLICK_MS)
    {
        *last_click = None;
        return Some(BarAction::Jump(last));
    }
    let next = last_idle
        .and_then(|last| idle.iter().position(|&id| id == last))
        .map_or(0, |at| (at + 1) % idle.len().max(1));
    let pick = idle.get(next).copied()?;
    *last_idle = Some(pick);
    *last_click = Some((pick, now));
    Some(BarAction::SelectOnly(pick))
}

/// Whether a click on `building` at `now` (wall-clock ms) is the second of
/// a double click; it becomes the last click either way.
fn is_double(last_click: &mut Option<(u64, u64)>, building: u64, now: u64) -> bool {
    let double = last_click
        .is_some_and(|(last, at)| last == building && now.saturating_sub(at) <= DOUBLE_CLICK_MS);
    *last_click = Some((building, now));
    double
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    /// The bar takes a press over it and that button's release wherever it
    /// lands; a release whose press began elsewhere goes on to its owner.
    #[test]
    fn the_bar_takes_only_its_own_presses_and_their_releases() {
        let mut bar = PerFactoryBarState {
            layout: BarLayout {
                visible: true,
                area: Rect {
                    x: 0.0,
                    y: 100.0,
                    w: 200.0,
                    h: 30.0,
                },
                ..Default::default()
            },
            ..Default::default()
        };
        let mut edge =
            |at, left, pressed| bar.press(at, left, pressed, false, SidebarTab::Vehicle, false, 0);
        assert_eq!(edge((50.0, 10.0), true, true), None, "a press on the map");
        assert_eq!(
            edge((50.0, 110.0), true, false),
            None,
            "its release goes on"
        );
        assert_eq!(
            edge((50.0, 110.0), false, true),
            Some(None),
            "a right press on the bar"
        );
        assert_eq!(
            edge((50.0, 10.0), false, false),
            Some(None),
            "its release, anywhere"
        );
        assert_eq!(edge((50.0, 10.0), false, false), None);
    }

    #[test]
    fn the_idle_button_goes_on_to_the_next_and_a_double_click_jumps() {
        let idle = [4, 7, 9];
        let (mut last_idle, mut last_click) = (None, None);
        let mut click = |now| idle_button_click(&idle, &mut last_idle, &mut last_click, now);
        assert_eq!(click(1_000), Some(BarAction::SelectOnly(4)));
        assert_eq!(click(1_200), Some(BarAction::Jump(4)), "a double click");
        assert_eq!(click(5_000), Some(BarAction::SelectOnly(7)));
        assert_eq!(click(9_000), Some(BarAction::SelectOnly(9)));
        assert_eq!(click(13_000), Some(BarAction::SelectOnly(4)), "round again");
    }

    /// Under `PerFactoryQueues=yes`, resolving the hover `next_taker` marker
    /// and the multi-factory `NEXT FREE` badge against a `presentation_copy`
    /// reads the frame's captured factory-availability map without touching
    /// detached entities or trigger state.
    #[test]
    fn queue_markers_read_presentation_frame_on_presentation_copy() {
        use crate::app::presentation::frame_cache::PresentationFrameCache;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::{SimResources, SimRuntime};
        use crate::sim::world::{FrameEffects, Simulation};
        use std::sync::Arc;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPerFactoryQueues=yes\nBuildSpeed=0.5\nMultipleFactory=0.5\n\
             MaximumQueuedObjects=10\n\
             [Countries]\n0=Americans\n\
             [Americans]\nName=Americans\nSide=GDI\n\
             [Sides]\nGDI=Americans\n\
             [BuildingTypes]\n0=GACNST\n1=GAWEAP\n\
             [VehicleTypes]\n0=MTNK\n\
             [GACNST]\nName=ConYard\nOwner=Americans\nFactory=BuildingType\nBaseNormal=yes\n\
             Cost=3000\nStrength=1000\nTechLevel=1\nAdjacent=8\n\
             [GAWEAP]\nName=WarFactory\nOwner=Americans\nFactory=UnitType\nWeaponsFactory=yes\n\
             Cost=2000\nStrength=1000\nTechLevel=1\nPrerequisite=GACNST\n\
             [MTNK]\nName=Grizzly\nOwner=Americans\nCost=700\nStrength=300\nTechLevel=1\n\
             Prerequisite=GAWEAP\nSpeed=6\n\
             [Clear]\nBuildable=yes\n",
        ))
        .unwrap();
        assert!(rules.general.per_factory_queues);

        let mut sim = Simulation::with_seed(7);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let owner = sim.intern("Americans");
        sim.session_mut_for_test().set_current_house_for_test(Some(owner));
        let mut house = HouseState::new(owner, 0, None, true, 50_000, 10);
        house.set_country_for_test(Some(owner));
        sim.houses_mut_for_test().register(house);
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);

        let _yard = sim
            .spawn_object("GACNST", "Americans", 6, 6, 0, &rules)
            .expect("spawn conyard");
        let wf1 = sim
            .spawn_object("GAWEAP", "Americans", 10, 10, 0, &rules)
            .expect("spawn wf1");
        let wf2 = sim
            .spawn_object("GAWEAP", "Americans", 16, 10, 0, &rules)
            .expect("spawn wf2");

        let mut host = SimHost::without_drivers_for_test();
        let mut cache = PresentationFrameCache::default();
        let asked = crate::app::sidebar_projection::SidebarTypes::every_rules_type(&sim, &rules);
        host.install(Some(SimRuntime {
            simulation: sim,
            resources: Arc::new(SimResources::new(rules.clone())),
        }));
        cache.ask_sidebar_types(&host, &asked);

        let eval = |host: &mut SimHost,
                    cache: &mut PresentationFrameCache,
                    selected: &[u64],
                    hovered: Option<&str>| {
            let slots = per_factory::factory_slots(host);
            cache.ensure_frame(host);
            host.ensure_presentation_copy();
            let frame = cache.frame(host).expect("captured frame");
            let presentation = host.presentation().expect("presentation copy");
            let tab_slots = slots_for_tab(&slots, SidebarTab::Vehicle, true);
            let scope = selected_scope(&tab_slots, selected);
            queue_markers(
                &presentation.simulation,
                Some(&frame),
                &slots,
                &tab_slots,
                selected,
                &scope,
                tab_queue_categories(SidebarTab::Vehicle, true),
                hovered.map(|name| (name, ProductionCategory::Vehicle)),
            )
        };

        // Both war factories idle: hover marker picks lowest-id idle taker in scope,
        // even when available IDs are unsorted.
        let m = eval(&mut host, &mut cache, &[], Some("MTNK"));
        assert_eq!(m.next_taker, Some(wf1));
        assert_eq!(m.next_free, None);
        assert_eq!(
            production::next_taker_from_available(
                host.presentation().unwrap().simulation.production(),
                &[wf2, wf1],
                &[],
                ProductionCategory::Vehicle,
            ),
            Some(wf1)
        );
        let m = eval(&mut host, &mut cache, &[wf2], Some("MTNK"));
        assert_eq!(m.next_taker, Some(wf2));

        // Fill both war factories and queue one scoped waiting demand for [wf1, wf2].
        {
            let rt = host
                .write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
                .expect("home runtime");
            for _ in 0..3 {
                production::queue_demand(
                    &mut rt.simulation,
                    &rules,
                    owner,
                    "MTNK",
                    &[wf1, wf2],
                    false,
                    &mut FrameEffects::default(),
                )
                .expect("queue tank");
            }
        }
        // Even with empty SidebarTypes, waiting demands are captured so NEXT FREE resolves.
        let mut demand_only_cache = PresentationFrameCache::default();
        let m = eval(&mut host, &mut demand_only_cache, &[wf1, wf2], Some("MTNK"));
        assert_eq!(m.next_taker, None, "both factories are busy");
        assert_eq!(m.group_types.len(), 1, "third order waits in group demand queue");
        assert!(
            m.next_free == Some(wf1) || m.next_free == Some(wf2),
            "uniform group shows NEXT FREE on a presentation copy even without SidebarTypes"
        );

        // Taking wf2 offline removes it from factories_able_to_take, so NEXT FREE clears.
        {
            let rt = host
                .write_sim(crate::app::match_runtime::sim_host::SimWrite::Command)
                .expect("home runtime");
            rt.simulation
                .entities_mut_for_test()
                .get_mut_for_test(wf2)
                .unwrap()
                .set_building_online_for_test(false);
        }
        let m = eval(&mut host, &mut cache, &[wf1, wf2], Some("MTNK"));
        assert_eq!(
            m.next_free, None,
            "offline factory breaks group uniformity on a presentation copy"
        );
    }
}
