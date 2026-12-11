//! Render-agnostic model and layout for the experimental per-factory bottom
//! production bar (`[General] PerFactoryQueues=yes`;
//! docs/en/multi-factory-production.md).
//!
//! The bar lives in the empty part of the command bar, in three parts from
//! left to right: the scope plate (the tab's factory kind, the scope and
//! status counts), a rail with one fixed tile per factory of the sidebar's
//! tab (in id order; the selection only lights or dims them, it never moves
//! them) and a queue dock anchored on the right whose content follows the
//! scope (ALL, one factory, a group) at a width fixed per scope. The map
//! selection is the only owner of the scope; the bar keeps none.
//!
//! ## Dependency rules
//! - Part of `ui/` — NEVER depends on `assets/`, `render/`, `audio/`, or `net/`.

use crate::sim::intern::InternedId;
use crate::sim::production_types::{PlayerFactorySlotView, ProductionCategory};
use crate::ui::sidebar::{Rect, SidebarTab};

/// Width over height of a cameo's picture with its baked name left out: the
/// top 37.5 of a 60x48 RA2/YR cameo's rows, the name sitting in rows ~38–47.
/// Tiles and queue places use it, so the picture fills them.
pub const CAMEO_PICTURE_ASPECT: f32 = 1.6;

/// The places the queue dock shows after its labels.
pub const DOCK_PLACES: usize = 4;

/// Queue categories that belong to `tab` under either 4-tab or 6-tab mode.
pub fn tab_queue_categories(tab: SidebarTab, six_tabs: bool) -> &'static [ProductionCategory] {
    match tab {
        SidebarTab::Building => &[ProductionCategory::Building],
        SidebarTab::Defense => &[ProductionCategory::Defense],
        SidebarTab::Infantry => &[ProductionCategory::Infantry],
        SidebarTab::Vehicle if six_tabs => &[ProductionCategory::Vehicle],
        SidebarTab::Vehicle => &[
            ProductionCategory::Vehicle,
            ProductionCategory::Aircraft,
            ProductionCategory::Ship,
        ],
        SidebarTab::Aircraft => &[ProductionCategory::Aircraft],
        SidebarTab::Naval => &[ProductionCategory::Ship],
    }
}

/// The tabs a factory's queue category shows on, the one to switch to first:
/// a Construction Yard serves both structure tabs.
pub fn tabs_for_category(category: ProductionCategory, six_tabs: bool) -> &'static [SidebarTab] {
    match category {
        ProductionCategory::Building | ProductionCategory::Defense => {
            &[SidebarTab::Building, SidebarTab::Defense]
        }
        ProductionCategory::Infantry => &[SidebarTab::Infantry],
        ProductionCategory::Vehicle => &[SidebarTab::Vehicle],
        ProductionCategory::Aircraft if six_tabs => &[SidebarTab::Aircraft],
        ProductionCategory::Ship if six_tabs => &[SidebarTab::Naval],
        ProductionCategory::Aircraft | ProductionCategory::Ship => &[SidebarTab::Vehicle],
    }
}

/// Filter `all_slots` down to slots belonging to `tab`.
pub fn slots_for_tab<'a>(
    all_slots: &'a [PlayerFactorySlotView],
    tab: SidebarTab,
    six_tabs: bool,
) -> Vec<&'a PlayerFactorySlotView> {
    let cats = tab_queue_categories(tab, six_tabs);
    all_slots
        .iter()
        .filter(|slot| cats.contains(&slot.queue_category))
        .collect()
}

/// The factories of `slots` the map selection holds, sorted and without
/// repeats: the scope an order or a cameo count uses. Empty means ALL.
pub fn selected_scope(slots: &[&PlayerFactorySlotView], selected: &[u64]) -> Vec<u64> {
    let mut scope: Vec<u64> = slots
        .iter()
        .map(|slot| slot.building_id)
        .filter(|id| selected.contains(id))
        .collect();
    scope.sort_unstable();
    scope.dedup();
    scope
}

/// The selected factories (`selected`, sorted) among `slots` whose queue
/// category is `category`, sorted: the scope a cameo of that category counts
/// in. Empty (count everything) when none of them is selected.
pub fn category_scope(
    slots: &[PlayerFactorySlotView],
    selected: &[u64],
    category: ProductionCategory,
) -> Vec<u64> {
    let mut scope: Vec<u64> = slots
        .iter()
        .filter(|slot| {
            slot.queue_category == category && selected.binary_search(&slot.building_id).is_ok()
        })
        .map(|slot| slot.building_id)
        .collect();
    scope.sort_unstable();
    scope.dedup();
    scope
}

/// What a factory is doing, for its tile.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FactoryStatus {
    Building,
    Idle,
    /// A Construction Yard holds a finished building waiting for placement.
    Ready,
    /// A factory holds a finished unit its exit cannot release.
    Blocked,
    Hold,
    /// Offline (EMP, powered off, `PoweredBy=` cut): it takes no orders.
    Off,
}

pub fn slot_status(slot: &PlayerFactorySlotView) -> FactoryStatus {
    if slot.is_ready {
        if matches!(
            slot.queue_category,
            ProductionCategory::Building | ProductionCategory::Defense
        ) {
            FactoryStatus::Ready
        } else {
            FactoryStatus::Blocked
        }
    } else if !slot.online {
        FactoryStatus::Off
    } else if slot.is_on_hold {
        FactoryStatus::Hold
    } else if slot.active_type_id.is_some() {
        FactoryStatus::Building
    } else {
        FactoryStatus::Idle
    }
}

/// The waiting orders `types` (oldest first) as queue places: runs of one
/// type with their length, at most `places` of them.
pub fn queue_places(types: &[InternedId], places: usize) -> Vec<(InternedId, usize)> {
    let mut runs: Vec<(InternedId, usize)> = Vec::new();
    for &type_id in types {
        match runs.last_mut() {
            Some((last, count)) if *last == type_id => *count += 1,
            _ => runs.push((type_id, 1)),
        }
    }
    runs.truncate(places);
    runs
}

/// The words the bar lays out and shows, localized by the caller.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarLabels {
    /// The tab's factory kind, e.g. "War Factory".
    pub kind: String,
    pub all: String,
    pub idle: String,
    pub wait: String,
    pub queue: String,
    /// The ALL orders' count beside one factory's queue.
    pub shared: String,
    pub group: String,
    pub next: String,
}

/// Where the bar may draw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarPlacement {
    /// The command bar's empty part.
    CommandBar(Rect),
    /// A small strip above the closed or missing command bar: the plate and
    /// narrow tiles.
    Compact { left: f32, bottom: f32, height: f32 },
}

pub struct BarInputs<'a> {
    pub tab_slots: &'a [&'a PlayerFactorySlotView],
    /// The selected factories of the tab, sorted; empty is ALL.
    pub scope: &'a [u64],
    /// The tab's waiting orders bound to no factory, as queue places.
    pub shared_waiting: &'a [(InternedId, usize)],
    /// How many orders `shared_waiting` stands for.
    pub shared_count: usize,
    /// The selected group's waiting orders (bound within the selection), as
    /// queue places, and how many orders they stand for.
    pub group_waiting: &'a [(InternedId, usize)],
    pub group_count: usize,
    /// The factory a hovered cameo's order would start at now (the ▼).
    pub next_taker: Option<u64>,
    /// A group's factory finishing first, when every factory of the group
    /// can build every waiting order.
    pub next_free: Option<u64>,
    pub placement: BarPlacement,
    pub scale: f32,
    /// The font's line height.
    pub line_h: f32,
    /// The font's width of a text.
    pub measure: &'a dyn Fn(&str) -> f32,
    /// Tiles scrolled past on the left.
    pub scroll: usize,
    pub labels: &'a BarLabels,
    /// Width over height of the tab button's art the plate shows in place
    /// of the kind's name; None where the tab has no art.
    pub kind_icon: Option<f32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BarMode {
    #[default]
    All,
    One(u64),
    Group(usize),
}

/// The plate's status counts, in drawing order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Counter {
    Building,
    Hold,
    Blocked,
    Idle,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct PlateLayout {
    pub rect: Rect,
    /// The tab button's art, standing for the kind.
    pub icon: Option<Rect>,
    /// The kind's line where there is no art (none in the compact strip).
    pub kind: Option<Rect>,
    /// The scope's line: "ALL 15" or "1/15".
    pub scope: Rect,
    pub scope_head: String,
    pub scope_tail: String,
    /// Each count's icon; its number follows it.
    pub counters: Vec<(Rect, Counter, usize)>,
    /// The back-to-ALL button, while factories are selected.
    pub back: Option<Rect>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct FactoryTile {
    pub rect: Rect,
    pub building_id: u64,
    pub building_type: InternedId,
    /// The factory's place among the tab's factories, from 1.
    pub number: usize,
    pub status: FactoryStatus,
    pub product: Option<InternedId>,
    pub progress: f32,
    /// Waiting orders bound to it alone.
    pub waiting: usize,
    pub selected: bool,
    pub dimmed: bool,
    /// Where the hovered cameo's order would start.
    pub next: bool,
    pub eta_frames: Option<u32>,
}

/// One queue place: a type and how many of it, or empty.
pub type QueuePlace = Option<(InternedId, usize)>;

#[derive(Debug, Clone, PartialEq)]
pub struct NowPlace {
    pub type_id: InternedId,
    pub progress: f32,
    pub eta_frames: Option<u32>,
    pub status: FactoryStatus,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DockKind {
    All {
        idle_button: Rect,
        idle: usize,
        wait: Rect,
        waiting: usize,
        /// The NEXT column, and the number of the factory a hovered cameo's
        /// order would start at.
        next: (Rect, Option<usize>),
    },
    One {
        title: Rect,
        number: usize,
        now_slot: Rect,
        now: Option<NowPlace>,
        now_text: Rect,
        shared: Rect,
        shared_count: usize,
    },
    Group {
        title: Rect,
        count: usize,
        wait: Rect,
        waiting: usize,
        /// The NEXT column; the first factory to finish and its frames left.
        next: (Rect, Option<(usize, Option<u32>)>),
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct DockLayout {
    pub rect: Rect,
    /// The places after the labels, filled or empty.
    pub places: Vec<(Rect, QueuePlace)>,
    pub kind: DockKind,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct BarLayout {
    pub visible: bool,
    pub area: Rect,
    pub mode: BarMode,
    pub plate: PlateLayout,
    /// The tray behind the tiles.
    pub rail: Rect,
    pub tiles: Vec<FactoryTile>,
    /// Tiles are narrow bars: the full ones do not fit.
    pub narrow: bool,
    pub dock: Option<DockLayout>,
    pub max_scroll: usize,
    /// The command bar's free part cannot hold the plate, the dock and a few
    /// narrow tiles: the caller places the bar elsewhere.
    pub cramped: bool,
}

/// What a click on the bar asks the input owner to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum BarAction {
    /// Back to ALL: deselect these factories (the tab's selected ones).
    BackToAll(Vec<u64>),
    SelectOnly(u64),
    Add(u64),
    Deselect(u64),
    /// Select only it and centre the camera on it.
    Jump(u64),
    /// Place the finished building a ready Construction Yard holds in the
    /// slot of `category`.
    Place(u64, ProductionCategory),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BarHit {
    /// The plate while factories are selected: back to ALL.
    Back,
    /// The dock's IDLE button.
    Idle,
    Factory(u64),
    Background,
}

impl BarLayout {
    pub fn hit_test(&self, x: f32, y: f32) -> Option<BarHit> {
        if !self.visible || !self.area.contains(x, y) {
            return None;
        }
        if self.mode != BarMode::All && self.plate.rect.contains(x, y) {
            return Some(BarHit::Back);
        }
        if let Some(DockLayout {
            kind: DockKind::All { idle_button, .. },
            ..
        }) = &self.dock
            && idle_button.contains(x, y)
        {
            return Some(BarHit::Idle);
        }
        Some(
            self.tiles
                .iter()
                .find(|tile| tile.rect.contains(x, y))
                .map_or(BarHit::Background, |tile| BarHit::Factory(tile.building_id)),
        )
    }

    pub fn tile(&self, building: u64) -> Option<&FactoryTile> {
        self.tiles.iter().find(|tile| tile.building_id == building)
    }
}

fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// Lay the bar out for the tab's factories and the selection's scope.
pub fn compute_layout(inputs: &BarInputs<'_>) -> BarLayout {
    // One entry per factory, in id order: the fixed rail.
    let mut factories: Vec<&PlayerFactorySlotView> = Vec::new();
    for slot in inputs.tab_slots {
        if !factories
            .iter()
            .any(|seen| seen.building_id == slot.building_id)
        {
            factories.push(slot);
        }
    }
    factories.sort_by_key(|slot| slot.building_id);
    if factories.is_empty() {
        return BarLayout::default();
    }
    let s = inputs.scale.max(0.5);
    let (area, compact) = match inputs.placement {
        BarPlacement::CommandBar(rect) => (rect, false),
        BarPlacement::Compact {
            left,
            bottom,
            height,
        } => (rect(left, bottom - height, 0.0, height), true),
    };
    let m = inputs.measure;
    let line = inputs.line_h.max(1.0);
    let pad = (2.0 * s).round().max(1.0);
    let gap = (2.0 * s).round().max(1.0);
    let text_pad = (4.0 * s).round();
    let inner_h = (area.h - pad * 2.0).max(8.0);
    let top = area.y + pad;
    let in_scope = |slot: &&PlayerFactorySlotView| inputs.scope.contains(&slot.building_id);
    let selected: Vec<&PlayerFactorySlotView> =
        factories.iter().copied().filter(in_scope).collect();
    let mode = match selected.as_slice() {
        [] => BarMode::All,
        [one] => BarMode::One(one.building_id),
        several => BarMode::Group(several.len()),
    };
    let counted: Vec<&PlayerFactorySlotView> = if mode == BarMode::All {
        factories.clone()
    } else {
        selected.clone()
    };
    let count = |status: FactoryStatus| {
        counted
            .iter()
            .filter(|slot| slot_status(slot) == status)
            .count()
    };

    // The plate: the tab's art beside the scope above the counts; without
    // art the kind's name above the scope and the counts; one
    // line in the compact strip.
    let total = factories.len();
    let (scope_head, scope_tail) = match mode {
        BarMode::All => (inputs.labels.all.clone(), format!(" {total}")),
        _ => (selected.len().to_string(), format!("/{total}")),
    };
    let icon = (line * 0.75).round().max(4.0);
    let counter_w = icon + gap + m("88") + gap * 3.0;
    let counters_w = counter_w * 4.0;
    // Room for every scope's words and the back button, so the plate, and
    // the rail after it, keep their size whatever is selected.
    let button_w = m(&inputs.labels.all) + icon + text_pad * 2.0;
    let back_w = (mode != BarMode::All).then_some(button_w);
    let two_lines = !compact && inner_h >= line * 2.0 + pad * 2.0;
    let scope_w = m(&scope_head) + m(&scope_tail);
    let scope_room =
        (m(&inputs.labels.all) + m(&format!(" {total}"))).max(m(&format!("{total}/{total}")));
    let kind_w = m(&inputs.labels.kind);
    let accent = (3.0 * s).round();
    let art_h = (inner_h - pad * 2.0).max(4.0);
    let art_w = inputs
        .kind_icon
        .filter(|_| two_lines)
        .map(|aspect| (art_h * aspect).round());
    let text_w = match art_w {
        Some(_) => (scope_room + gap * 2.0 + button_w).max(counters_w),
        None if two_lines => {
            (scope_room + gap * 3.0 + counters_w).max(kind_w + button_w + gap * 2.0)
        }
        None => scope_room + gap * 3.0 + counters_w + button_w,
    };
    let art_room = art_w.map_or(0.0, |w| w + gap * 3.0);
    let plate_w = (accent + text_pad + art_room + text_w + text_pad).ceil();
    let plate_rect = rect(area.x + pad, top, plate_w, inner_h);
    let art_x = plate_rect.x + accent + text_pad;
    let text_x = art_x + art_room;
    let half = inner_h * 0.5;
    let upper = top + ((half - line) * 0.5).max(0.0).floor();
    let lower = top + half + ((half - line) * 0.5).max(0.0).floor();
    let (kind_line, scope_y, counter_x, counter_y) = match art_w {
        Some(_) => (None, upper, text_x, lower),
        None if two_lines => (
            Some(rect(text_x, upper, kind_w, line)),
            lower,
            text_x + scope_room + gap * 3.0,
            lower,
        ),
        None => {
            let y = top + ((inner_h - line) * 0.5).max(0.0).floor();
            (None, y, text_x + scope_room + gap * 3.0, y)
        }
    };
    let scope = rect(text_x, scope_y, scope_w, line);
    let mut cx = counter_x;
    let mut counters = Vec::new();
    for (counter, status) in [
        (Counter::Building, FactoryStatus::Building),
        (Counter::Hold, FactoryStatus::Hold),
        (Counter::Blocked, FactoryStatus::Blocked),
        (Counter::Idle, FactoryStatus::Idle),
    ] {
        counters.push((
            rect(cx, counter_y + ((line - icon) * 0.5).round(), icon, icon),
            counter,
            count(status),
        ));
        cx += counter_w;
    }
    let back = back_w.map(|w| {
        let h = (line + gap * 2.0).min(inner_h);
        if two_lines {
            rect(
                plate_rect.x + plate_rect.w - text_pad - w,
                upper - gap,
                w,
                h,
            )
        } else {
            rect(cx, scope_y - gap, w, h)
        }
    });
    let plate = PlateLayout {
        rect: plate_rect,
        icon: art_w.map(|w| rect(art_x, top + pad, w, art_h)),
        kind: kind_line,
        scope,
        scope_head,
        scope_tail,
        counters,
        back,
    };

    // The dock: its width follows only the labels and the scope's kind, so
    // contents coming and going never move its buttons.
    let place_h = (inner_h - pad * 2.0).max(4.0);
    let place_w = (place_h * CAMEO_PICTURE_ASPECT).round();
    let places_w = DOCK_PLACES as f32 * (place_w + gap);
    let column =
        |labels: &[&str]| labels.iter().map(|text| m(text)).fold(0.0, f32::max) + text_pad * 2.0;
    let labels = inputs.labels;
    let number_of = |building: u64| {
        factories
            .iter()
            .position(|slot| slot.building_id == building)
            .map(|index| index + 1)
    };
    let dock_width = |mode: BarMode| {
        match mode {
            BarMode::All => {
                (column(&[labels.idle.as_str(), "88"]) + line)
                    + gap * 2.0
                    + column(&[labels.wait.as_str(), "88"])
                    + places_w
                    + column(&[labels.next.as_str(), "> #88"])
            }
            BarMode::One(_) => {
                column(&[labels.queue.as_str(), "#88"])
                    + place_w
                    + gap
                    + column(&["100%", "88:88"])
                    + places_w
                    + column(&[labels.shared.as_str(), "88"])
            }
            BarMode::Group(_) => {
                column(&[labels.group.as_str(), "88"])
                    + column(&[labels.wait.as_str(), "88"])
                    + places_w
                    + column(&[format!("{} ~88:88", labels.next).as_str(), "> #88"])
            }
        }
        .ceil()
    };
    // The rail ends where the widest of the three docks would begin, so it
    // never moves or changes its tiles' kind when the scope does.
    let widest_dock = [BarMode::All, BarMode::One(0), BarMode::Group(2)]
        .into_iter()
        .map(dock_width)
        .fold(0.0, f32::max);
    let dock = (!compact).then(|| {
        let dock_w = dock_width(mode);
        let dock_rect = rect(area.x + area.w - pad - dock_w, top, dock_w, inner_h);
        let place_y = top + pad;
        let places_at = |x: f32, items: &[(InternedId, usize)]| -> Vec<(Rect, QueuePlace)> {
            (0..DOCK_PLACES)
                .map(|i| {
                    (
                        rect(x + i as f32 * (place_w + gap), place_y, place_w, place_h),
                        items.get(i).copied(),
                    )
                })
                .collect()
        };
        let mut x = dock_rect.x;
        let take = |x: &mut f32, w: f32| {
            let r = rect(*x, top, w, inner_h);
            *x += w;
            r
        };
        match mode {
            BarMode::All => {
                let idle_w = column(&[labels.idle.as_str(), "88"]) + line;
                let idle_button = take(&mut x, idle_w);
                let idle_button = rect(
                    idle_button.x + gap,
                    idle_button.y + pad,
                    idle_button.w,
                    idle_button.h - pad * 2.0,
                );
                take(&mut x, gap * 2.0);
                let wait = take(&mut x, column(&[labels.wait.as_str(), "88"]));
                let places = places_at(x, inputs.shared_waiting);
                take(&mut x, places_w);
                let next = take(&mut x, column(&[labels.next.as_str(), "> #88"]));
                DockLayout {
                    rect: dock_rect,
                    places,
                    kind: DockKind::All {
                        idle_button,
                        idle: factories
                            .iter()
                            .filter(|slot| slot_status(slot) == FactoryStatus::Idle)
                            .count(),
                        wait,
                        waiting: inputs.shared_count,
                        next: (next, inputs.next_taker.and_then(number_of)),
                    },
                }
            }
            BarMode::One(building) => {
                let slot = selected[0];
                let title = take(&mut x, column(&[labels.queue.as_str(), "#88"]));
                let now_slot = rect(x, place_y, place_w, place_h);
                take(&mut x, place_w + gap);
                let now_text = take(&mut x, column(&["100%", "88:88"]));
                let bound = queue_places(&slot.bound_types, DOCK_PLACES);
                let places = places_at(x, &bound);
                take(&mut x, places_w);
                let shared = take(&mut x, column(&[labels.shared.as_str(), "88"]));
                DockLayout {
                    rect: dock_rect,
                    places,
                    kind: DockKind::One {
                        title,
                        number: number_of(building).unwrap_or(0),
                        now_slot,
                        now: slot.active_type_id.map(|type_id| NowPlace {
                            type_id,
                            progress: slot.progress,
                            eta_frames: slot.eta_frames,
                            status: slot_status(slot),
                        }),
                        now_text,
                        shared,
                        shared_count: inputs.shared_count,
                    },
                }
            }
            BarMode::Group(count) => {
                let title = take(&mut x, column(&[labels.group.as_str(), "88"]));
                let wait = take(&mut x, column(&[labels.wait.as_str(), "88"]));
                let places = places_at(x, inputs.group_waiting);
                take(&mut x, places_w);
                let next = take(
                    &mut x,
                    column(&[format!("{} ~88:88", labels.next).as_str(), "> #88"]),
                );
                let next_free = inputs.next_free.and_then(|building| {
                    let eta = factories
                        .iter()
                        .find(|slot| slot.building_id == building)
                        .and_then(|slot| slot.eta_frames);
                    number_of(building).map(|number| (number, eta))
                });
                DockLayout {
                    rect: dock_rect,
                    places,
                    kind: DockKind::Group {
                        title,
                        count,
                        wait,
                        waiting: inputs.group_count,
                        next: (next, next_free),
                    },
                }
            }
        }
    });

    // The rail between them: full tiles, else narrow bars, else scrolling.
    let rail_x = plate_rect.x + plate_rect.w + gap * 3.0;
    let rail_right = if compact {
        f32::INFINITY
    } else {
        area.x + area.w - pad - widest_dock - gap * 3.0
    };
    let rail_w = rail_right - rail_x;
    // Tiles sit inside the tray, as tall as the dock's places.
    let tile_h = place_h;
    let full_w = (tile_h * CAMEO_PICTURE_ASPECT).round();
    let narrow_w = (tile_h * 0.42).max(m("88") + gap * 2.0).round();
    let n = factories.len();
    let fits = |w: f32| n as f32 * (w + gap) - gap <= rail_w;
    let narrow = compact || !fits(full_w);
    let tile_w = if narrow { narrow_w } else { full_w };
    let pitch = tile_w + gap;
    let shown = if rail_w.is_finite() {
        (((rail_w + gap) / pitch).floor().max(0.0) as usize).min(n)
    } else {
        n
    };
    let max_scroll = n - shown;
    let cramped = !compact && rail_w < n.min(6) as f32 * (narrow_w + gap);
    let scroll = inputs.scroll.min(max_scroll);
    let tiles: Vec<FactoryTile> = factories
        .iter()
        .enumerate()
        .skip(scroll)
        .take(shown)
        .map(|(index, slot)| {
            let selected = inputs.scope.contains(&slot.building_id);
            FactoryTile {
                rect: rect(
                    rail_x + (index - scroll) as f32 * pitch,
                    top + pad,
                    tile_w,
                    tile_h,
                ),
                building_id: slot.building_id,
                building_type: slot.type_id,
                number: index + 1,
                status: slot_status(slot),
                product: slot.active_type_id,
                progress: slot.progress,
                waiting: slot.own_waiting,
                selected,
                dimmed: mode != BarMode::All && !selected,
                next: inputs.next_taker == Some(slot.building_id),
                eta_frames: slot.eta_frames,
            }
        })
        .collect();
    let rail_used = shown as f32 * pitch - gap;
    let rail = rect(rail_x - gap, top, rail_used.max(0.0) + gap * 2.0, inner_h);
    let mut layout = BarLayout {
        visible: true,
        area,
        mode,
        plate,
        rail,
        tiles,
        narrow,
        dock,
        max_scroll,
        cramped,
    };
    if compact {
        layout.area.w = rail.x + rail.w + pad - area.x;
    }
    layout
}

/// The hover card above a tile, in screen pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct CardLayout {
    pub rect: Rect,
    /// The header's band, and its line inside.
    pub band: Rect,
    pub header: Rect,
    pub status: Rect,
    pub picture: Rect,
    pub name: Rect,
    /// The progress groove, and the percent (left) and time (right) below.
    pub bar: Rect,
    pub numbers: Rect,
    /// The orders queued at the factory: a label and small pictures.
    pub queued: Rect,
    pub hints: Rect,
    /// The pointer under the card: its tip's x, its top and its height.
    pub pointer: (f32, f32, f32),
}

/// Where the card for `tile` goes: above the bar, centred on the tile and
/// kept on screen, `width` wide (its longest line, from the caller).
pub fn hover_card(
    layout: &BarLayout,
    tile: &FactoryTile,
    width: f32,
    line_h: f32,
    scale: f32,
    screen_w: f32,
) -> CardLayout {
    let s = scale.max(0.5);
    let pad = (4.0 * s).round();
    let line = line_h.max(1.0);
    let row = line + pad;
    let picture_h = (line * 3.0).round();
    let picture_w = (picture_h * CAMEO_PICTURE_ASPECT).round();
    let queue_h = (line * 1.6).round();
    let pointer_h = (6.0 * s).round();
    let band_h = row + pad;
    let h = band_h + pad + picture_h + pad + queue_h + pad + row + pad;
    let w = (width + pad * 2.0).max(picture_w * 3.5).round();
    let centre = tile.rect.x + tile.rect.w * 0.5;
    let x = (centre - w * 0.5)
        .clamp(0.0, (screen_w - w).max(0.0))
        .round();
    let y = (layout.area.y - h - pointer_h - pad).round();
    let band = rect(x, y, w, band_h);
    let header = rect(x + pad, y + (band_h - line) * 0.5, w - pad * 2.0, line);
    let status_w = (w * 0.3).round();
    let body_y = y + band_h + pad;
    let text_x = x + pad + picture_w + pad * 2.0;
    let text_w = x + w - pad - text_x;
    let groove_h = (line * 0.6).round().max(3.0);
    let queued_y = body_y + picture_h + pad;
    CardLayout {
        rect: rect(x, y, w, h),
        band,
        header,
        status: rect(x + w - pad - status_w, header.y - 1.0, status_w, line + 2.0),
        picture: rect(x + pad, body_y, picture_w, picture_h),
        name: rect(text_x, body_y, text_w, line),
        bar: rect(text_x, body_y + line + pad, text_w, groove_h),
        numbers: rect(
            text_x,
            body_y + line + pad + groove_h + pad * 0.5,
            text_w,
            line,
        ),
        queued: rect(x + pad, queued_y, w - pad * 2.0, queue_h),
        hints: rect(x + pad, queued_y + queue_h + pad, w - pad * 2.0, row),
        pointer: (
            centre.clamp(x + pointer_h * 2.0, x + w - pointer_h * 2.0),
            y + h,
            pointer_h,
        ),
    }
}

#[cfg(all(test, tests_ui))]
mod tests {
    use super::*;

    fn slot(building_id: u64, active: Option<u32>, bound: &[u32]) -> PlayerFactorySlotView {
        PlayerFactorySlotView {
            building_id,
            type_id: InternedId::from_index(1),
            display_name: "War Factory".to_owned(),
            factory_category: ProductionCategory::Vehicle,
            queue_category: ProductionCategory::Vehicle,
            is_primary: false,
            active_type_id: active.map(InternedId::from_index),
            active_display_name: None,
            progress: if active.is_some() { 0.5 } else { 0.0 },
            is_ready: false,
            is_on_hold: false,
            queued_count: usize::from(active.is_some()) + bound.len(),
            bound_types: bound.iter().copied().map(InternedId::from_index).collect(),
            own_waiting: bound.len(),
            world_cell: (10 + building_id as u16, 20),
            online: true,
            eta_frames: active.map(|_| 300),
        }
    }

    fn labels() -> BarLabels {
        BarLabels {
            kind: "War Factory".to_owned(),
            all: "ALL".to_owned(),
            idle: "IDLE".to_owned(),
            wait: "WAIT".to_owned(),
            queue: "QUEUE".to_owned(),
            shared: "SHARED".to_owned(),
            group: "GROUP".to_owned(),
            next: "NEXT".to_owned(),
        }
    }

    fn layout_for(
        slots: &[PlayerFactorySlotView],
        scope: &[u64],
        shared: &[(InternedId, usize)],
        width: f32,
    ) -> BarLayout {
        layout_with_icon(slots, scope, shared, width, None)
    }

    fn layout_with_icon(
        slots: &[PlayerFactorySlotView],
        scope: &[u64],
        shared: &[(InternedId, usize)],
        width: f32,
        icon: Option<f32>,
    ) -> BarLayout {
        let refs: Vec<&PlayerFactorySlotView> = slots.iter().collect();
        let measure = |text: &str| text.chars().count() as f32 * 6.0;
        let labels = labels();
        compute_layout(&BarInputs {
            tab_slots: &refs,
            scope,
            shared_waiting: shared,
            shared_count: shared.iter().map(|(_, n)| n).sum(),
            group_waiting: &[],
            group_count: 0,
            next_taker: None,
            next_free: None,
            placement: BarPlacement::CommandBar(Rect {
                x: 500.0,
                y: 1000.0,
                w: width,
                h: 32.0,
            }),
            scale: 1.0,
            line_h: 10.0,
            measure: &measure,
            scroll: 0,
            labels: &labels,
            kind_icon: icon,
        })
    }

    #[test]
    fn selecting_lights_tiles_without_moving_them_and_crowds_go_narrow() {
        let slots: Vec<PlayerFactorySlotView> = (2..8)
            .map(|id| slot(id, (id % 2 == 0).then_some(9), &[]))
            .collect();
        let all = layout_for(&slots, &[], &[], 1400.0);
        let one = layout_for(&slots, &[4], &[], 1400.0);
        let group = layout_for(&slots, &[3, 4, 6], &[], 1400.0);
        assert_eq!(all.mode, BarMode::All);
        assert_eq!(one.mode, BarMode::One(4));
        assert_eq!(group.mode, BarMode::Group(3));
        let places = |layout: &BarLayout| -> Vec<(u64, f32)> {
            layout
                .tiles
                .iter()
                .map(|tile| (tile.building_id, tile.rect.x))
                .collect()
        };
        assert_eq!(places(&all), places(&one), "one factory selected");
        assert_eq!(places(&all), places(&group), "a group selected");
        assert!(one.tile(4).unwrap().selected);
        assert!(one.tile(5).unwrap().dimmed);
        assert!(!all.narrow);
        assert!(!all.cramped);
        assert!(
            layout_for(&slots, &[], &[], 500.0).cramped,
            "no room beside the plate and the dock"
        );

        let crowd: Vec<PlayerFactorySlotView> = (2..40).map(|id| slot(id, None, &[])).collect();
        let crowded = layout_for(&crowd, &[], &[], 1400.0);
        assert!(crowded.narrow, "38 full tiles do not fit");
        assert_eq!(crowded.tiles.len(), 38, "but 38 narrow ones do");
    }

    #[test]
    fn the_dock_keeps_its_width_and_buttons_as_orders_come_and_go() {
        let slots = [slot(2, Some(9), &[]), slot(3, None, &[])];
        let empty = layout_for(&slots, &[], &[], 1400.0);
        let waiting = layout_for(&slots, &[], &[(InternedId::from_index(9), 2)], 1400.0);
        let (Some(a), Some(b)) = (&empty.dock, &waiting.dock) else {
            panic!("the dock shows in the command bar");
        };
        assert_eq!(a.rect, b.rect);
        let idle_button = |dock: &DockLayout| match dock.kind {
            DockKind::All { idle_button, .. } => idle_button,
            _ => panic!("ALL's dock"),
        };
        assert_eq!(idle_button(a), idle_button(b));
        assert!(a.places.iter().all(|(_, place)| place.is_none()));
        assert_eq!(b.places[0].1, Some((InternedId::from_index(9), 2)));
    }

    #[test]
    fn the_plate_goes_back_to_all_and_the_idle_button_and_tiles_answer() {
        let slots = [slot(2, Some(9), &[9, 9, 5]), slot(3, None, &[])];
        let all = layout_for(&slots, &[], &[], 1400.0);
        let plate = all.plate.rect;
        assert_eq!(
            all.hit_test(plate.x + 1.0, plate.y + 1.0),
            Some(BarHit::Background),
            "nothing to go back from"
        );
        let Some(DockLayout {
            kind: DockKind::All {
                idle_button, idle, ..
            },
            ..
        }) = &all.dock
        else {
            panic!("ALL's dock");
        };
        assert_eq!(*idle, 1);
        assert_eq!(
            all.hit_test(idle_button.x + 1.0, idle_button.y + 1.0),
            Some(BarHit::Idle)
        );
        let tile = all.tiles[1].rect;
        assert_eq!(
            all.hit_test(tile.x + 1.0, tile.y + 1.0),
            Some(BarHit::Factory(3))
        );

        // The tab's art stands for the kind's name where it has some.
        assert!(all.plate.kind.is_some() && all.plate.icon.is_none());
        let with_art = layout_with_icon(&slots, &[], &[], 1400.0, Some(1.1));
        assert!(with_art.plate.icon.is_some() && with_art.plate.kind.is_none());

        let one = layout_for(&slots, &[2], &[], 1400.0);
        let plate = one.plate.rect;
        assert_eq!(
            one.hit_test(plate.x + 1.0, plate.y + 1.0),
            Some(BarHit::Back)
        );
        let Some(dock) = &one.dock else {
            panic!("one factory's dock");
        };
        assert_eq!(
            dock.places[0].1,
            Some((InternedId::from_index(9), 2)),
            "runs of one type share a place"
        );
        assert_eq!(dock.places[1].1, Some((InternedId::from_index(5), 1)));
    }
}
