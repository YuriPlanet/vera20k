//! The observer's statistics panel, after OpenRA's observer UI
//! (`mods/ra/chrome/ingame-observer.yaml`, `ObserverStatsLogic`,
//! `ObserverProductionIconsWidget`, `LineGraphWidget`, `PlayerStatistics`):
//! while this game watches its match (`MatchState::is_watching`) or plays a
//! replay (`MatchDiagnosticsState::is_replay_playback`) a dropdown
//! at the window's top left and the keys F1 none, F2 basic, F3 economy, F4
//! production, F5 support powers, F6 combat, F7 army, F8/F9 the earnings and
//! army graphs (unbound in OpenRA) choose a table in OpenRA's row layout
//! (OpenRA pixels, x1 up to 1080p), with 30-second graph samples and a
//! one-minute income window. Its "Experience" and "Actions/min" columns are
//! RA2's score and the House's built count.
//!
//! Presentation only: [`ObserverStats`] lives in the match state, the
//! simulation and saves are untouched. Flags come from the skirmish PCXs
//! (cameo atlas `flag()`), cameos draw at 55x44 with a radial build clock
//! and the m:ss left.

use std::collections::{HashMap, VecDeque};

use winit::keyboard::KeyCode;

use self::panel_overlay::{OverlayPanel, PanelImage, PanelQuad, PanelText};

pub(crate) mod panel_overlay;
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseColorMap;
use crate::render::bit_font::BitFont;
use crate::render::sidebar_cameo_atlas::SidebarCameoAtlas;
use crate::sim::intern::InternedId;
use crate::sim::runtime::SimRuntime;

/// RA2's game frames a second, the sampling clock.
const FRAMES_PER_SECOND: u32 = 15;
/// Graph samples every 30 seconds, as OpenRA's.
const SAMPLE_FRAMES: u32 = 30 * FRAMES_PER_SECOND;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
enum Tab {
    #[default]
    None,
    Basic,
    Economy,
    Production,
    SupportPowers,
    Combat,
    Army,
    EarningsGraph,
    ArmyGraph,
}

impl Tab {
    const ALL: [Tab; 9] = [
        Tab::None,
        Tab::Basic,
        Tab::Economy,
        Tab::Production,
        Tab::SupportPowers,
        Tab::Combat,
        Tab::Army,
        Tab::EarningsGraph,
        Tab::ArmyGraph,
    ];

    /// OpenRA's dropdown labels (`options-observer-stats`).
    fn title(self) -> &'static str {
        match self {
            Tab::None => "Information: None",
            Tab::Basic => "Basic",
            Tab::Economy => "Economy",
            Tab::Production => "Production",
            Tab::SupportPowers => "Support Powers",
            Tab::Combat => "Combat",
            Tab::Army => "Army",
            Tab::EarningsGraph => "Earnings (graph)",
            Tab::ArmyGraph => "Army (graph)",
        }
    }

    fn key(code: KeyCode) -> Option<Tab> {
        Some(match code {
            KeyCode::F1 => Tab::None,
            KeyCode::F2 => Tab::Basic,
            KeyCode::F3 => Tab::Economy,
            KeyCode::F4 => Tab::Production,
            KeyCode::F5 => Tab::SupportPowers,
            KeyCode::F6 => Tab::Combat,
            KeyCode::F7 => Tab::Army,
            KeyCode::F8 => Tab::EarningsGraph,
            KeyCode::F9 => Tab::ArmyGraph,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Dropdown {
    Stats,
}

#[derive(Clone, Copy, Debug)]
enum Hit {
    Toggle(Dropdown),
    Tab(Tab),
}

/// The observer's statistics panel: the table shown, the open list, the
/// cursor and the last drawn panel's click targets (window pixels), and
/// the match statistics tracker. The match state owns one.
#[derive(Default)]
pub(crate) struct ObserverStats {
    active: bool,
    tab: Tab,
    open: Option<Dropdown>,
    cursor: (f32, f32),
    hits: Vec<([f32; 4], Hit)>,
    captured_press: bool,
    /// Docked bottom edge of the last drawn panel in window pixels (excluding
    /// any transiently open dropdown menu), or `0.0` when hidden.
    window_bottom: f32,
    track: Tracker,
    /// The panel's GPU side.
    painter: panel_overlay::PanelPainter,
}

/// What the panel reads of the match: its simulation, the Houses' colours
/// and the cameo atlas (cameos and flags).
#[derive(Clone, Copy)]
pub(crate) struct MatchView<'a> {
    pub(crate) runtime: Option<&'a SimRuntime>,
    pub(crate) house_colors: &'a HouseColorMap,
    pub(crate) cameos: Option<&'a SidebarCameoAtlas>,
}

impl ObserverStats {
    /// Whether the panel shows (this game watches its match).
    pub(crate) fn active(&self) -> bool {
        self.active
    }

    /// Drop GPU resources held on the current device (WebGL context recovery).
    #[allow(
        dead_code,
        reason = "called by graphics_recovery during device-loss recovery"
    )]
    pub(crate) fn drop_device_art(&mut self) {
        self.painter.drop_device_art();
    }

    /// Clear cached hitboxes and close any open dropdown when the panel is
    /// hidden behind a modal or UI-hidden export.
    pub(crate) fn clear_hits(&mut self) {
        self.open = None;
        self.hits.clear();
        self.captured_press = false;
        self.window_bottom = 0.0;
    }

    /// Battlefield top rows, in frame pixels, that the drawn statistics panel
    /// occupies (0 when hidden), so `MessageList` starts cleanly underneath it.
    pub(crate) fn message_top(
        &self,
        placement: crate::app::diagnostics::performance_overlay::PanelPlacement,
    ) -> i32 {
        if !self.active || self.window_bottom <= 0.0 {
            return 0;
        }
        placement.battlefield_rows(self.window_bottom).max(0)
    }

    /// Every frame of a match: keep the statistics while watching (a
    /// watcher or a replay watches from its first frame, so the graphs cover
    /// the whole match), start or stop the panel. Only advances the entity/fog
    /// tracker when `sim_home` is true (never against a lent presentation copy).
    pub(crate) fn update(&mut self, view: MatchView<'_>, watching: bool, sim_home: bool) {
        if watching {
            if sim_home {
                let combat = self.tab == Tab::Combat;
                self.track.advance(view, combat);
            }
            if !self.active {
                self.active = true;
                self.tab = Tab::Basic;
            }
        } else {
            self.stop();
        }
    }

    /// Every frame outside a match: the panel is off.
    pub(crate) fn update_outside_match(&mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        self.active = false;
        self.open = None;
        self.hits.clear();
        self.captured_press = false;
        self.window_bottom = 0.0;
        self.track = Tracker::default();
        self.painter.drop_device_art();
    }

    /// A key while watching; `true` when it was the panel's.
    pub(crate) fn key(&mut self, code: KeyCode) -> bool {
        if !self.active {
            return false;
        }
        if let Some(tab) = Tab::key(code) {
            self.tab = tab;
            self.open = None;
            return true;
        }
        match code {
            KeyCode::Escape if self.open.is_some() => {
                self.open = None;
                true
            }
            _ => false,
        }
    }

    /// The mouse moved (window pixels).
    pub(crate) fn cursor(&mut self, x: f32, y: f32) {
        self.cursor = (x, y);
    }

    /// A left press; `true` when it hit the panel.
    pub(crate) fn click(&mut self) -> bool {
        if !self.active {
            return false;
        }
        let (x, y) = self.cursor;
        let hit = self
            .hits
            .iter()
            .rev()
            .find(|(r, _)| x >= r[0] && y >= r[1] && x < r[0] + r[2] && y < r[1] + r[3])
            .map(|&(_, hit)| hit);
        let Some(hit) = hit else {
            // A click elsewhere closes an open list.
            let closed = self.open.take().is_some();
            self.captured_press = closed;
            return closed;
        };
        match hit {
            Hit::Toggle(which) => {
                self.open = if self.open == Some(which) {
                    None
                } else {
                    Some(which)
                };
            }
            Hit::Tab(tab) => {
                self.tab = tab;
                self.open = None;
            }
        }
        self.captured_press = true;
        true
    }

    /// Consume the left release matching a press captured by the panel.
    pub(crate) fn release(&mut self) -> bool {
        std::mem::take(&mut self.captured_press)
    }
}

/// One playing House.
struct Playing {
    id: InternedId,
    name: String,
    /// Its row's name: the player's, else its country.
    label: String,
    country: Option<String>,
    color: [f32; 3],
}

/// The playing Houses (not neutral; defeated ones keep their row, as in
/// OpenRA), in House order.
fn playing(view: MatchView<'_>) -> Vec<Playing> {
    let Some(rt) = view.runtime else {
        return Vec::new();
    };
    let sim = &rt.simulation;
    let mut houses = sim
        .houses()
        .order()
        .iter()
        .filter_map(|&id| {
            let house = sim.houses().get(&id)?;
            if house.multiplay_passive() || sim.session().is_observer_house(id) {
                return None;
            }
            let name = sim.interner().resolve(id).to_owned();
            let country = house
                .country()
                .map(|c| sim.interner().resolve(c).to_owned());
            // A player's name; a computer House is named after its country.
            let plain_name =
                name.chars().any(|c| c.is_ascii_alphanumeric()) && !name.starts_with('<');
            let label = if plain_name {
                name.clone()
            } else {
                country.clone().unwrap_or_else(|| "Computer".to_owned())
            };
            let color = view
                .house_colors
                .get(&name)
                .map_or([128; 3], |&index| {
                    crate::render::palette_light::house_color_rgb(
                        &rt.resources.rules.house_color_ramps,
                        index,
                    )
                })
                .map(|v| f32::from(v) / 255.0);
            Some(Playing {
                id,
                name,
                label,
                country,
                color,
            })
        })
        .collect::<Vec<_>>();
    // Same labels (two computers of one country): number them, as OpenRA's
    // rows carry distinct player names.
    let labels: Vec<String> = houses.iter().map(|h| h.label.clone()).collect();
    for (i, house) in houses.iter_mut().enumerate() {
        if labels.iter().filter(|l| **l == labels[i]).count() > 1 {
            let n = labels[..=i].iter().filter(|l| **l == labels[i]).count();
            house.label = format!("{} {n}", house.label);
        }
    }
    houses
}

#[derive(Default)]
struct HouseTrack {
    /// Money + spent when first seen: `Earned` counts from there (every
    /// credit gained: ore, oil, crates and refunds, not only harvesting).
    earned_base: Option<i64>,
    earned: i64,
    /// (frame, Earned) over the last game minute.
    earned_seconds: VecDeque<(u32, i64)>,
    income: i64,
    /// Value of the objects this House destroyed / lost.
    destroyed: i64,
    lost: i64,
    kills: u32,
    units_lost: u32,
    buildings_lost: u32,
    army: i64,
    assets: i64,
    harvesters: u32,
    derricks: u32,
    vision: Option<u32>,
    income_samples: Vec<i64>,
    army_samples: Vec<i64>,
    /// Army tab: (type, count), most first.
    army_units: Vec<(String, u32)>,
}

#[derive(Clone, Copy)]
struct Seen {
    owner: InternedId,
    value: i64,
    structure: bool,
}

/// A factory item's progress when first seen: the remaining time follows
/// from the rate since then.
#[derive(Clone, Copy)]
struct Started {
    frame: u32,
    progress: u16,
}

#[derive(Default)]
struct Tracker {
    seed: u64,
    last_frame: Option<u32>,
    last_second: u32,
    next_sample: u32,
    objects: HashMap<u64, Seen>,
    houses: HashMap<InternedId, HouseTrack>,
    production: HashMap<(InternedId, String), Started>,
    /// Map cells (the vision denominator), counted once per match.
    map_cells: Option<u32>,
}

impl Tracker {
    /// Once per new simulation frame: deaths and captures, money, samples.
    fn advance(&mut self, view: MatchView<'_>, vision: bool) {
        let Some(rt) = view.runtime else {
            return;
        };
        let sim = &rt.simulation;
        let rules = &rt.resources.rules;
        let frame = sim.session().binary_frame();
        let seed = sim.session().seed();
        if self.last_frame == Some(frame) {
            return;
        }
        if self.seed != seed || self.last_frame.is_some_and(|last| frame < last) {
            *self = Tracker {
                seed,
                ..Tracker::default()
            };
        }
        let first = self.last_frame.is_none();
        self.last_frame = Some(frame);

        // Live objects and per-House sums (cache per-type rules lookup once per
        // unique InternedId to avoid resolving strings on every alive unit).
        let mut objects = HashMap::with_capacity(self.objects.len());
        let mut type_meta: HashMap<InternedId, (i64, bool, bool, bool)> = HashMap::new();
        let mut sums: HashMap<InternedId, (i64, i64, u32, u32, HashMap<InternedId, u32>)> =
            HashMap::new();
        for (_, e, core) in sim.entities().iter_with_core() {
            if !core.is_alive() {
                continue;
            }
            let type_id = e.type_ref();
            let (value, harvester, cash_derrick, combat_unit) =
                *type_meta.entry(type_id).or_insert_with(|| {
                    let object = rules.object(sim.interner().resolve(type_id));
                    (
                        i64::from(object.map_or(0, |t| t.cost.max(0))),
                        object.is_some_and(|t| t.harvester),
                        object.is_some_and(|t| t.produce_cash_amount > 0),
                        object.is_none_or(|t| t.deploys_into.is_none() && !t.slaved),
                    )
                });
            let structure = e.category() == EntityCategory::Structure;
            objects.insert(
                e.stable_id(),
                Seen {
                    owner: e.owner(),
                    value,
                    structure,
                },
            );
            if core.status().in_limbo() {
                continue;
            }
            let sum = sums.entry(e.owner()).or_default();
            sum.1 += value;
            if structure {
                if cash_derrick {
                    sum.3 += 1;
                }
            } else if harvester {
                sum.2 += 1;
            } else if combat_unit {
                // Slave Miners' slaves (Slaved=yes) are part of the miner.
                sum.0 += value;
                *sum.4.entry(type_id).or_default() += 1;
            }
        }

        // Losses: objects gone (or changed owner) since the last frame, as far
        // as the House's loss counters rose (a sale or a consumed engineer
        // is not a loss); destroyed value goes to the Houses whose kills rose.
        let mut budget: HashMap<InternedId, (u32, u32)> = HashMap::new();
        let mut kills_rose: Vec<(InternedId, u32)> = Vec::new();
        for (&id, house) in sim.houses().iter() {
            let stats = house.stats();
            let track = self.houses.entry(id).or_default();
            if !first {
                budget.insert(
                    id,
                    (
                        stats.units_lost().saturating_sub(track.units_lost),
                        stats.buildings_lost().saturating_sub(track.buildings_lost),
                    ),
                );
                let rose = stats.kills().saturating_sub(track.kills);
                if rose > 0 {
                    kills_rose.push((id, rose));
                }
            }
            track.units_lost = stats.units_lost();
            track.buildings_lost = stats.buildings_lost();
            track.kills = stats.kills();
        }
        let mut gone: Vec<(u64, Seen)> = self
            .objects
            .iter()
            .filter(|&(id, seen)| !objects.get(id).is_some_and(|now| now.owner == seen.owner))
            .map(|(&id, &seen)| (id, seen))
            .collect();
        gone.sort_by_key(|&(id, _)| id);
        let mut destroyed = 0i64;
        for (_, seen) in gone {
            let Some(left) = budget.get_mut(&seen.owner) else {
                continue;
            };
            let left = if seen.structure {
                &mut left.1
            } else {
                &mut left.0
            };
            if *left == 0 {
                continue;
            }
            *left -= 1;
            destroyed += seen.value;
            if let Some(track) = self.houses.get_mut(&seen.owner) {
                track.lost += seen.value;
            }
        }
        let total_kills: u32 = kills_rose.iter().map(|&(_, k)| k).sum();
        if destroyed > 0 && total_kills > 0 {
            for &(id, k) in &kills_rose {
                if let Some(track) = self.houses.get_mut(&id) {
                    track.destroyed += destroyed * i64::from(k) / i64::from(total_kills);
                }
            }
        }
        self.objects = objects;

        // Money, sums, income each second, samples every 30 s.
        let second = frame >= self.last_second.saturating_add(FRAMES_PER_SECOND) || first;
        if second {
            self.last_second = frame;
        }
        // On the first observed frame (including mid-match watcher joins),
        // take one initial sample and align the next sample boundary forward
        // rather than backfilling synthetic history from frame 0.
        let mut samples = 0usize;
        if first {
            samples = 1;
            self.next_sample = (frame / SAMPLE_FRAMES)
                .saturating_add(1)
                .saturating_mul(SAMPLE_FRAMES);
        } else {
            while frame >= self.next_sample {
                samples += 1;
                let Some(next) = self.next_sample.checked_add(SAMPLE_FRAMES) else {
                    self.next_sample = u32::MAX;
                    break;
                };
                self.next_sample = next;
            }
        }
        let sample = samples > 0;
        if vision && second && self.map_cells.is_none() {
            self.map_cells = sim.resolved_terrain().map(|grid| {
                let fog = sim.fog();
                let mut n = 0;
                for ry in 0..fog.height() {
                    for rx in 0..fog.width() {
                        n += u32::from(grid.cell(rx, ry).is_some());
                    }
                }
                n
            });
        }
        for (&id, house) in sim.houses().iter() {
            if house.multiplay_passive() || sim.session().is_observer_house(id) {
                continue;
            }
            let track = self.houses.entry(id).or_default();
            let money = i64::from(house.economy().available_money())
                + i64::from(house.economy().spent_credits());
            let base = *track.earned_base.get_or_insert(money);
            track.earned = money - base;
            let sum = sums.remove(&id).unwrap_or_default();
            track.army = sum.0;
            track.assets = sum.1;
            track.harvesters = sum.2;
            track.derricks = sum.3;
            if second || sample {
                let mut units: Vec<(String, u32)> = sum
                    .4
                    .into_iter()
                    .map(|(type_id, count)| (sim.interner().resolve(type_id).to_owned(), count))
                    .collect();
                units.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
                track.army_units = units;
            }
            if second {
                // PlayerStatistics: Income = Earned - Earned 60 s ago (0
                // before the first minute is full). Frames, not calls: a
                // skip ahead advances many frames per drawn frame.
                let minute_ago = frame.saturating_sub(60 * FRAMES_PER_SECOND);
                while track
                    .earned_seconds
                    .get(1)
                    .is_some_and(|&(f, _)| f <= minute_ago)
                {
                    track.earned_seconds.pop_front();
                }
                let last = match track.earned_seconds.front() {
                    Some(&(f, earned)) if f <= minute_ago => earned,
                    _ => 0,
                };
                track.income = track.earned - last;
                track.earned_seconds.push_back((frame, track.earned));
                if vision && let Some(cells) = self.map_cells.filter(|&n| n > 0) {
                    let fog = sim.fog();
                    let mut seen = 0u32;
                    for ry in 0..fog.height() {
                        for rx in 0..fog.width() {
                            seen += u32::from(fog.is_cell_revealed(id, rx, ry));
                        }
                    }
                    track.vision = Some((seen.min(cells) * 100) / cells);
                }
            }
            for _ in 0..samples {
                track.income_samples.push(track.income);
                track.army_samples.push(track.army);
            }
        }
        // Factory items: when each started (for the remaining time).
        let mut live = HashMap::new();
        for (&id, house) in sim.houses().iter() {
            if house.multiplay_passive() || sim.session().is_observer_house(id) {
                continue;
            }
            let owner = sim.interner().resolve(id);
            for item in crate::sim::production::queue_view_for_owner(sim, rules, owner) {
                if item.state == crate::sim::production::BuildQueueState::Queued {
                    continue;
                }
                let key = (id, sim.interner().resolve(item.type_id).to_owned());
                let started = match self.production.get(&key) {
                    Some(s) if s.progress <= item.progress => *s,
                    _ => Started {
                        frame,
                        progress: item.progress,
                    },
                };
                live.insert(key, started);
            }
        }
        self.production = live;
    }

    /// Remaining frames of a factory item at `progress`, from its rate.
    fn remaining(
        &self,
        owner: InternedId,
        type_name: &str,
        progress: u16,
        frame: u32,
    ) -> Option<u32> {
        let started = self.production.get(&(owner, type_name.to_owned()))?;
        let done = u32::from(progress.checked_sub(started.progress).filter(|&d| d > 0)?);
        let left = u32::from(crate::sim::production::PRODUCTION_STEPS.saturating_sub(progress));
        Some(left * frame.saturating_sub(started.frame) / done)
    }
}

/// "m:ss" for game frames (OpenRA's `WidgetUtils.FormatTime`).
fn format_time(frames: u32) -> String {
    let seconds = frames.div_ceil(FRAMES_PER_SECOND);
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// Thousands separators, as OpenRA's `NumberFormatInfo.CurrentInfo` (en).
fn grouped(value: i64) -> String {
    let digits = value.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    if value < 0 { format!("-{out}") } else { out }
}

fn money(value: i64) -> String {
    format!("${}", grouped(value))
}

// ---- Panel ----------------------------------------------------------------

const WHITE: [f32; 3] = [1.0, 1.0, 1.0];
/// OpenRA's `00000090` backgrounds.
const SHADE: [f32; 4] = [0.0, 0.0, 0.0, 144.0 / 255.0];
const ROW: f32 = 24.0;
/// Cameos at 11/12 of the sidebar's 60x48, in rows of their height (bigger
/// than OpenRA's 32x24, so RA2's cameos stay readable).
const ICON_W: f32 = 55.0;
const ICON_H: f32 = 44.0;
const ICON_ROW: f32 = 46.0;
const ICON_SPACING: f32 = 1.0;
const ICONS_MIN_WIDTH: f32 = 240.0;

#[derive(Clone, Copy)]
enum Align {
    Left,
    Center,
    Right,
}

/// Lays OpenRA's widgets out in its pixels times `s`, from the top left.
struct Painter<'a> {
    font: &'a BitFont,
    s: f32,
    ox: f32,
    oy: f32,
    panel: OverlayPanel,
    hits: Vec<([f32; 4], Hit)>,
    cursor: (f32, f32),
    /// The player rows' height: [`ROW`], or [`ICON_ROW`] in the icon tabs.
    row: f32,
}

impl Painter<'_> {
    fn quad(&mut self, x: f32, y: f32, w: f32, h: f32, rgba: [f32; 4]) {
        let s = self.s;
        self.panel.quads.push(PanelQuad {
            x: (self.ox + x * s).floor(),
            y: (self.oy + y * s).floor(),
            w: (w * s).ceil(),
            h: (h * s).ceil(),
            rgba,
        });
    }

    /// A quad in window pixels over the images.
    fn over(&mut self, x: f32, y: f32, w: f32, h: f32, rgba: [f32; 4]) {
        self.panel.over_quads.push(PanelQuad { x, y, w, h, rgba });
    }

    fn width_of(&self, text: &str) -> f32 {
        self.font.text_width(text) as f32
    }

    /// Text in a box `w` wide and `h` high, vertically centred.
    fn label(&mut self, x: f32, y: f32, w: f32, h: f32, text: &str, align: Align, rgb: [f32; 3]) {
        let tw = self.width_of(text);
        let tx = match align {
            Align::Left => x,
            Align::Center => x + (w - tw) / 2.0,
            Align::Right => x + w - tw,
        };
        let ty = y + (h - self.font.cell_height()) / 2.0;
        self.panel.texts.push(PanelText {
            x: (self.ox + tx * self.s).floor(),
            y: (self.oy + ty * self.s).floor(),
            text: text.to_owned(),
            rgb,
        });
    }

    /// Text clipped to `w` (with an ellipsis).
    fn fit(&self, text: &str, w: f32) -> String {
        if self.width_of(text) <= w {
            return text.to_owned();
        }
        let mut out: String = text.to_owned();
        while !out.is_empty() && self.width_of(&format!("{out}...")) > w {
            out.pop();
        }
        format!("{out}...")
    }

    fn image(
        &mut self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        entry: &crate::render::sidebar_cameo_atlas::SidebarCameoEntry,
        alpha: f32,
    ) {
        let s = self.s;
        // The full canvas fits the box; its visible crop lands inside.
        let scale = (w / entry.canvas_size[0]).min(h / entry.canvas_size[1]);
        let cx = x + (w - entry.canvas_size[0] * scale) / 2.0 + entry.crop_origin[0] * scale;
        let cy = y + (h - entry.canvas_size[1] * scale) / 2.0 + entry.crop_origin[1] * scale;
        self.panel.images.push(PanelImage {
            x: (self.ox + cx * s).round(),
            y: (self.oy + cy * s).round(),
            w: (entry.pixel_size[0] * scale * s).round(),
            h: (entry.pixel_size[1] * scale * s).round(),
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            alpha,
        });
    }

    fn hit(&mut self, x: f32, y: f32, w: f32, h: f32, hit: Hit) {
        let s = self.s;
        self.hits
            .push(([self.ox + x * s, self.oy + y * s, w * s, h * s], hit));
    }

    fn hovered(&self, x: f32, y: f32, w: f32, h: f32) -> bool {
        let s = self.s;
        let (cx, cy) = self.cursor;
        let (x, y) = (self.ox + x * s, self.oy + y * s);
        cx >= x && cy >= y && cx < x + w * s && cy < y + h * s
    }

    /// A ColorBlock of `width - 200` and a GradientColorBlock fading over the
    /// last 200 (OpenRA's player/header row background).
    fn row_background(&mut self, y: f32, width: f32, rgb: [f32; 3], alpha: f32) {
        let solid = (width - 200.0).max(0.0);
        let row = self.row;
        self.quad(0.0, y, solid, row, [rgb[0], rgb[1], rgb[2], alpha]);
        const STEPS: usize = 20;
        let step = (width - solid) / STEPS as f32;
        for i in 0..STEPS {
            let a = alpha * (1.0 - (i as f32 + 0.5) / STEPS as f32);
            self.quad(
                solid + i as f32 * step,
                y,
                step,
                row,
                [rgb[0], rgb[1], rgb[2], a],
            );
        }
    }

    /// The darkened, not yet done part of a build clock over an icon:
    /// clockwise from the top up to `progress` is clear (OpenRA's clock
    /// sequence; RA2's GCLOCK2 alike).
    fn clock(&mut self, x: f32, y: f32, progress: f32) {
        if progress >= 1.0 {
            return;
        }
        let s = self.s;
        let (x0, y0) = (self.ox + x * s, self.oy + y * s);
        let (w, h) = ((ICON_W * s) as i32, (ICON_H * s) as i32);
        let (cx, cy) = (w as f32 / 2.0, h as f32 / 2.0);
        let done = progress.clamp(0.0, 1.0) * std::f32::consts::TAU;
        let dark = [0.0, 0.0, 0.0, 0.6];
        // Row runs of covered pixels.
        let row_h = s.max(1.0) as i32;
        let mut py = 0;
        while py < h {
            let mut run: Option<i32> = None;
            for px in 0..=w {
                let covered = px < w && {
                    let dx = px as f32 + 0.5 - cx;
                    let dy = py as f32 + row_h as f32 / 2.0 - cy;
                    let mut a = dx.atan2(-dy);
                    if a < 0.0 {
                        a += std::f32::consts::TAU;
                    }
                    a >= done
                };
                match (covered, run) {
                    (true, None) => run = Some(px),
                    (false, Some(start)) => {
                        self.over(
                            x0 + start as f32,
                            y0 + py as f32,
                            (px - start) as f32,
                            row_h as f32,
                            dark,
                        );
                        run = None;
                    }
                    _ => {}
                }
            }
            py += row_h;
        }
    }

    /// Text with a contrast outline, in window pixels relative to an icon.
    fn icon_text(&mut self, x: f32, y: f32, text: &str, center: bool) {
        let s = self.s;
        let tw = self.width_of(text);
        let tx = if center { x - tw / 2.0 } else { x - tw };
        self.panel.texts.push(PanelText {
            x: (self.ox + tx * s).floor(),
            y: (self.oy + y * s).floor(),
            text: text.to_owned(),
            rgb: WHITE,
        });
    }

    fn finish(self) -> (OverlayPanel, Vec<([f32; 4], Hit)>) {
        (self.panel, self.hits)
    }
}

/// One row's cell: (x, width, header, alignment).
type Column = (f32, f32, &'static str, Align);

const BASIC: [Column; 8] = [
    (160.0, 80.0, "Cash", Align::Right),
    (240.0, 80.0, "Power", Align::Center),
    (320.0, 40.0, "Kills", Align::Right),
    (360.0, 60.0, "Deaths", Align::Right),
    (420.0, 80.0, "Destroyed", Align::Right),
    (500.0, 80.0, "Lost", Align::Right),
    (580.0, 60.0, "Score", Align::Right),
    (640.0, 60.0, "Built", Align::Right),
];
const ECONOMY: [Column; 7] = [
    (160.0, 80.0, "Cash", Align::Right),
    (240.0, 80.0, "Income", Align::Right),
    (320.0, 80.0, "Assets", Align::Right),
    (400.0, 80.0, "Earned", Align::Right),
    (480.0, 80.0, "Spent", Align::Right),
    (560.0, 80.0, "Harvesters", Align::Right),
    (650.0, 80.0, "Derricks", Align::Right),
];
const COMBAT: [Column; 8] = [
    (160.0, 75.0, "Destroyed", Align::Right),
    (235.0, 75.0, "Lost", Align::Right),
    (310.0, 75.0, "U. Killed", Align::Right),
    (385.0, 75.0, "U. Lost", Align::Right),
    (460.0, 75.0, "B. Killed", Align::Right),
    (535.0, 75.0, "B. Lost", Align::Right),
    (610.0, 90.0, "Army Value", Align::Right),
    (700.0, 60.0, "Vision", Align::Right),
];

impl ObserverStats {
    /// Draw the panel over `destination` while watching, anchored inside
    /// `placement` and below `perf_bottom` when the performance overlay is
    /// visible. Returns `true` when a panel was encoded.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw(
        &mut self,
        view: MatchView<'_>,
        font: &BitFont,
        placement: crate::app::diagnostics::performance_overlay::PanelPlacement,
        perf_bottom: f32,
        gpu: &crate::render::gpu::GpuContext,
        batch: &crate::render::batch::BatchRenderer,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
    ) -> bool {
        let Some(panel) = self.panel(view, font, placement, perf_bottom, destination.height() as f32)
        else {
            self.window_bottom = 0.0;
            return false;
        };
        panel_overlay::encode(
            &mut self.painter,
            gpu,
            batch,
            encoder,
            destination,
            font,
            &[panel],
            view.cameos.map(|atlas| &atlas.texture),
        );
        true
    }

    /// The statistics panel at the battlefield's top left; `None` while not
    /// watching.
    fn panel(
        &mut self,
        view: MatchView<'_>,
        font: &BitFont,
        placement: crate::app::diagnostics::performance_overlay::PanelPlacement,
        perf_bottom: f32,
        height: f32,
    ) -> Option<OverlayPanel> {
        let sp = self;
        if !sp.active {
            return None;
        }
        let rt = view.runtime?;
        let sim = &rt.simulation;
        let rules = &rt.resources.rules;
        let atlas = view.cameos;
        let houses = playing(view);
        let s = (height / 1080.0).floor().max(1.0);
        let oy = if perf_bottom > 0.0 {
            perf_bottom + 5.0 * s
        } else {
            placement.top
        };
        let mut p = Painter {
            font,
            s,
            ox: placement.left,
            oy,
            panel: OverlayPanel {
                scale: s,
                ..Default::default()
            },
            hits: Vec::new(),
            cursor: sp.cursor,
            row: ROW,
        };

        // DropDownButton@STATS_DROPDOWN (185x25).
        {
            let (x, title, which) = (0.0, sp.tab.title().to_owned(), Dropdown::Stats);
            let hover = p.hovered(x, 0.0, 185.0, 25.0) || sp.open == Some(which);
            let bg = if hover { 0.22 } else { 0.12 };
            p.quad(x, 0.0, 185.0, 25.0, [bg, bg, bg, 0.92]);
            p.quad(x, 0.0, 185.0, 1.0, [0.45, 0.45, 0.45, 1.0]);
            p.quad(x, 24.0, 185.0, 1.0, [0.02, 0.02, 0.02, 1.0]);
            let title = p.fit(&title, 150.0);
            p.label(x + 8.0, 0.0, 150.0, 25.0, &title, Align::Left, WHITE);
            // The separator and arrow.
            p.quad(x + 160.0, 4.0, 1.0, 17.0, [0.45, 0.45, 0.45, 1.0]);
            p.label(x + 160.0, 0.0, 25.0, 25.0, "v", Align::Center, WHITE);
            p.hit(x, 0.0, 185.0, 25.0, Hit::Toggle(which));
        }

        let top = 30.0;
        let docked_height = match sp.tab {
            Tab::None => 25.0,
            Tab::Basic | Tab::Economy | Tab::Combat => top + ROW * (1 + houses.len()) as f32,
            Tab::Production | Tab::SupportPowers | Tab::Army => {
                top + ROW + ICON_ROW * houses.len() as f32
            }
            Tab::EarningsGraph | Tab::ArmyGraph => top + 240.0,
        };
        sp.window_bottom = oy + docked_height * s;
        let frame = sim.session().binary_frame();
        match sp.tab {
            Tab::None => {}
            Tab::Basic | Tab::Economy | Tab::Combat => {
                let (columns, width): (&[Column], f32) = match sp.tab {
                    Tab::Basic => (&BASIC, 705.0),
                    Tab::Economy => (&ECONOMY, 735.0),
                    _ => (&COMBAT, 760.0),
                };
                p.row_background(top, width, [0.0; 3], SHADE[3]);
                p.label(40.0, top, 120.0, ROW, "Player", Align::Left, WHITE);
                for &(x, w, header, align) in columns {
                    p.label(x, top, w, ROW, header, align, WHITE);
                }
                for (i, house) in houses.iter().enumerate() {
                    let y = top + ROW * (i + 1) as f32;
                    player_cells(&mut p, house, y, width, atlas);
                    let Some(h) = sim.houses().get(&house.id) else {
                        continue;
                    };
                    let t = sp.track.houses.get(&house.id);
                    let get = |f: fn(&HouseTrack) -> i64| t.map_or(0, f);
                    let stats = h.stats();
                    let cash = i64::from(h.economy().available_money());
                    let values: Vec<(String, [f32; 3])> = match sp.tab {
                        Tab::Basic => {
                            let (output, drain) = crate::sim::production::power_balance_for_owner(
                                sim,
                                rules,
                                &house.name,
                            );
                            let power_rgb = if drain > output {
                                [1.0, 0.25, 0.25]
                            } else if drain * 10 > output * 9 {
                                [1.0, 0.85, 0.2]
                            } else {
                                [0.35, 1.0, 0.35]
                            };
                            vec![
                                (money(cash), WHITE),
                                (format!("{drain}/{output}"), power_rgb),
                                (grouped(stats.kills().into()), WHITE),
                                (grouped(stats.losses().into()), WHITE),
                                (money(get(|t| t.destroyed)), WHITE),
                                (money(get(|t| t.lost)), WHITE),
                                (grouped(h.economy().score().into()), WHITE),
                                (grouped(stats.built().into()), WHITE),
                            ]
                        }
                        Tab::Economy => vec![
                            (money(cash), WHITE),
                            (money(get(|t| t.income)), WHITE),
                            (money(get(|t| t.assets)), WHITE),
                            (money(get(|t| t.earned)), WHITE),
                            (money(h.economy().spent_credits().into()), WHITE),
                            (grouped(get(|t| t.harvesters.into())), WHITE),
                            (grouped(get(|t| t.derricks.into())), WHITE),
                        ],
                        _ => {
                            let units_killed = stats.units_killed();
                            let buildings_killed = stats.buildings_killed();
                            vec![
                                (money(get(|t| t.destroyed)), WHITE),
                                (money(get(|t| t.lost)), WHITE),
                                (grouped(units_killed.into()), WHITE),
                                (grouped(stats.units_lost().into()), WHITE),
                                (grouped(buildings_killed.into()), WHITE),
                                (grouped(stats.buildings_lost().into()), WHITE),
                                (money(get(|t| t.army)), WHITE),
                                (
                                    t.and_then(|t| t.vision)
                                        .map_or("-".to_owned(), |v| format!("{v}%")),
                                    WHITE,
                                ),
                            ]
                        }
                    };
                    for (&(x, w, _, align), (value, rgb)) in columns.iter().zip(values) {
                        p.label(x, y, w, ROW, &value, align, rgb);
                    }
                }
            }
            Tab::Production | Tab::SupportPowers | Tab::Army => {
                // Icons first, then the rows sized to the widest one.
                let mut rows: Vec<Vec<IconCell>> = Vec::new();
                for house in &houses {
                    rows.push(match sp.tab {
                        Tab::Production => production_icons(sim, rules, &sp.track, house.id, frame),
                        Tab::SupportPowers => power_icons(sim, rules, house.id, frame),
                        _ => sp
                            .track
                            .houses
                            .get(&house.id)
                            .map(|t| {
                                t.army_units
                                    .iter()
                                    .map(|(name, n)| IconCell {
                                        image: Icon::Object(name.clone()),
                                        progress: None,
                                        text: None,
                                        count: Some(*n),
                                    })
                                    .collect()
                            })
                            .unwrap_or_default(),
                    });
                }
                let widest = rows
                    .iter()
                    .map(|r| r.len() as f32 * (ICON_W + ICON_SPACING))
                    .fold(ICONS_MIN_WIDTH, f32::max);
                let width = (160.0 + widest).max(400.0);
                p.row_background(top, width, [0.0; 3], SHADE[3]);
                p.row = ICON_ROW;
                p.label(40.0, top, 120.0, ROW, "Player", Align::Left, WHITE);
                let header = match sp.tab {
                    Tab::Production => "Production",
                    Tab::SupportPowers => "Support Powers",
                    _ => "Army",
                };
                p.label(160.0, top, 200.0, ROW, header, Align::Left, WHITE);
                for (i, (house, icons)) in houses.iter().zip(rows).enumerate() {
                    let y = top + ROW + ICON_ROW * i as f32;
                    player_cells(&mut p, house, y, width, atlas);
                    for (n, icon) in icons.iter().enumerate() {
                        let x = 160.0 + n as f32 * (ICON_W + ICON_SPACING);
                        draw_icon(&mut p, atlas, icon, x, y + (ICON_ROW - ICON_H) / 2.0);
                    }
                }
                p.row = ROW;
            }
            Tab::EarningsGraph | Tab::ArmyGraph => {
                let army = sp.tab == Tab::ArmyGraph;
                let series: Vec<(&str, [f32; 3], &[i64])> = houses
                    .iter()
                    .map(|h| {
                        let points: &[i64] = sp
                            .track
                            .houses
                            .get(&h.id)
                            .map(|t| {
                                if army {
                                    t.army_samples.as_slice()
                                } else {
                                    t.income_samples.as_slice()
                                }
                            })
                            .unwrap_or(&[]);
                        (h.label.as_str(), h.color, points)
                    })
                    .collect();
                line_graph(
                    &mut p,
                    top,
                    760.0,
                    240.0,
                    &series,
                    if army { "Army Value" } else { "Earnings" },
                );
            }
        }

        // The open dropdown's list, over everything.
        if sp.open == Some(Dropdown::Stats) {
            let items: Vec<(String, Hit, bool)> = Tab::ALL
                .iter()
                .map(|&t| (t.title().to_owned(), Hit::Tab(t), t == sp.tab))
                .collect();
            dropdown_list(&mut p, 0.0, &items);
        }

        let (panel, hits) = p.finish();
        sp.hits = hits;
        Some(panel)
    }
}

/// Flag and name over the player's colour (OpenRA's player row).
fn player_cells(
    p: &mut Painter<'_>,
    house: &Playing,
    y: f32,
    width: f32,
    atlas: Option<&crate::render::sidebar_cameo_atlas::SidebarCameoAtlas>,
) {
    let row = p.row;
    let hover = p.hovered(0.0, y, width, row);
    p.row_background(y, width, house.color, if hover { 0.75 } else { 0.5 });
    if let Some(flag) = house
        .country
        .as_deref()
        .and_then(|c| atlas.and_then(|a| a.flag(c)))
    {
        p.image(5.0, y + (row - 20.0) / 2.0, 35.0, 20.0, flag, 1.0);
    }
    let name = p.fit(&house.label, 118.0);
    p.label(42.0, y, 118.0, row, &name, Align::Left, WHITE);
}

enum Icon {
    Object(String),
    Super(String),
}

struct IconCell {
    image: Icon,
    /// Build clock progress (0..1), `None`: no clock.
    progress: Option<f32>,
    /// The timer or state in the icon's middle.
    text: Option<String>,
    /// A count at its top (queued copies, army units).
    count: Option<u32>,
}

/// One icon per item in production, grouped by type, as
/// `ObserverProductionIconsWidget`: ready first, then building by remaining
/// time, then on hold; the count of queued copies on top.
fn production_icons(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    track: &Tracker,
    owner: InternedId,
    frame: u32,
) -> Vec<IconCell> {
    use crate::sim::production::BuildQueueState as Q;
    let items =
        crate::sim::production::queue_view_for_owner(sim, rules, sim.interner().resolve(owner));
    let mut groups: Vec<(String, Vec<&crate::sim::production::QueueItemView>)> = Vec::new();
    for item in &items {
        let name = sim.interner().resolve(item.type_id).to_owned();
        match groups.iter_mut().find(|(n, _)| *n == name) {
            Some((_, list)) => list.push(item),
            None => groups.push((name, vec![item])),
        }
    }
    let steps = f32::from(crate::sim::production::PRODUCTION_STEPS);
    let mut cells: Vec<(u32, IconCell)> = Vec::new();
    for (name, list) in groups {
        let Some(current) = list.iter().find(|i| i.state != Q::Queued) else {
            continue;
        };
        let remaining = track.remaining(owner, &name, current.progress, frame);
        let (order, text) = match current.state {
            Q::Done => (0, "READY".to_owned()),
            Q::Paused => (u32::MAX, "ON HOLD".to_owned()),
            _ => (
                1 + remaining.unwrap_or(u32::MAX - 2),
                remaining.map_or_else(|| "...".to_owned(), format_time),
            ),
        };
        cells.push((
            order,
            IconCell {
                image: Icon::Object(name),
                progress: Some(f32::from(current.progress) / steps),
                text: Some(text),
                count: (list.len() > 1).then_some(list.len() as u32),
            },
        ));
    }
    cells.sort_by_key(|(order, _)| *order);
    cells.into_iter().map(|(_, c)| c).collect()
}

/// The House's superweapons with their charge, as
/// `ObserverSupportPowerIconsWidget`.
fn power_icons(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: InternedId,
    frame: u32,
) -> Vec<IconCell> {
    use crate::sim::superweapon::SuperWeaponStatus;
    let instances = sim.super_weapons().get(&owner);
    crate::sim::superweapon::superweapon_views_for_owner(sim, rules, &owner)
        .into_iter()
        .map(|view| {
            let remaining = instances
                .and_then(|m| m.get(&view.type_id))
                .map_or(0, |i| i.charge_remaining(frame as i32).max(0) as u32);
            let text = if view.is_ready {
                "READY".to_owned()
            } else if view.display.status == Some(SuperWeaponStatus::Hold) || !view.is_online {
                "ON HOLD".to_owned()
            } else {
                format_time(remaining)
            };
            IconCell {
                image: Icon::Super(sim.interner().resolve(view.type_id).to_owned()),
                progress: Some(if view.is_ready { 1.0 } else { view.progress }),
                text: Some(text),
                count: None,
            }
        })
        .collect()
}

fn draw_icon(
    p: &mut Painter<'_>,
    atlas: Option<&crate::render::sidebar_cameo_atlas::SidebarCameoAtlas>,
    icon: &IconCell,
    x: f32,
    y: f32,
) {
    let entry = atlas.and_then(|a| match &icon.image {
        Icon::Object(name) => a.cameo(name, false),
        Icon::Super(name) => a.superweapon(name),
    });
    match entry {
        Some(entry) => p.image(x, y, ICON_W, ICON_H, entry, 1.0),
        None => p.quad(x, y, ICON_W, ICON_H, [0.2, 0.2, 0.2, 1.0]),
    }
    if let Some(progress) = icon.progress {
        p.clock(x, y, progress);
    }
    let line = p.font.cell_height();
    if let Some(text) = &icon.text {
        // Centred at the bottom, as the widget's Tiny text.
        p.icon_text(x + ICON_W / 2.0, y + ICON_H - line, text, true);
    }
    if let Some(count) = icon.count {
        p.icon_text(x + ICON_W - 1.0, y, &count.to_string(), false);
    }
}

fn dropdown_list(p: &mut Painter<'_>, x: f32, items: &[(String, Hit, bool)]) {
    let y0 = 25.0;
    let h = ROW * items.len() as f32 + 4.0;
    // Over the table: what it drew under the list goes, the list's own
    // backgrounds go above its images.
    let s = p.s;
    let (left, top, right, bottom) = (
        p.ox + x * s,
        p.oy + y0 * s,
        p.ox + (x + 185.0) * s,
        p.oy + (y0 + h) * s,
    );
    let line = p.font.cell_height() * s;
    p.panel.texts.retain(|t| {
        let w = p.font.text_width(&t.text) as f32 * s;
        t.x + w <= left || t.x >= right || t.y + line <= top || t.y >= bottom
    });
    p.panel
        .images
        .retain(|i| i.x + i.w <= left || i.x >= right || i.y + i.h <= top || i.y >= bottom);
    p.panel
        .over_quads
        .retain(|q| q.x + q.w <= left || q.x >= right || q.y + q.h <= top || q.y >= bottom);
    let back = |p: &mut Painter<'_>, bx: f32, by: f32, bw: f32, bh: f32, rgba: [f32; 4]| {
        p.over(
            (p.ox + bx * s).floor(),
            (p.oy + by * s).floor(),
            (bw * s).ceil(),
            (bh * s).ceil(),
            rgba,
        );
    };
    back(p, x, y0, 185.0, h, [0.08, 0.08, 0.08, 1.0]);
    back(p, x, y0, 185.0, 1.0, [0.45, 0.45, 0.45, 1.0]);
    for (i, (label, hit, picked)) in items.iter().enumerate() {
        let y = y0 + 2.0 + ROW * i as f32;
        if p.hovered(x, y, 185.0, ROW) {
            back(p, x + 2.0, y, 181.0, ROW, [0.3, 0.3, 0.3, 1.0]);
        } else if *picked {
            back(p, x + 2.0, y, 181.0, ROW, [0.18, 0.18, 0.18, 1.0]);
        }
        let label = p.fit(label, 170.0);
        p.label(x + 8.0, y, 170.0, ROW, &label, Align::Left, WHITE);
        p.hit(x, y, 185.0, ROW, *hit);
    }
}

/// `LineGraphWidget` (XAxisSize 40, two ticks per minute label, the
/// largest value of at least $5,000 at the plot's top, the legend top right
/// sorted by the last value).
fn line_graph(
    p: &mut Painter<'_>,
    top: f32,
    width: f32,
    height: f32,
    series: &[(&str, [f32; 3], &[i64])],
    y_label: &str,
) {
    const PADDING: f32 = 5.0;
    const X_AXIS_SIZE: usize = 40;
    const Y_AXIS_SIZE: usize = 10;
    const TICKS_PER_LABEL: usize = 2;
    const MAX_LEGEND_WIDTH: f32 = 140.0;
    p.quad(0.0, top, width, height, SHADE);
    let width = width - 5.0;
    let line = p.font.cell_height();
    let x_label = "Game Minute";
    let graph_bottom = PADDING * 2.0 + line * 2.0;
    // One line more than OpenRA at the top: the Y label stands there.
    let gh = height - (graph_bottom + PADDING * 2.0 + line);
    let max_value = series
        .iter()
        .flat_map(|(_, _, v)| v[v.len().saturating_sub(X_AXIS_SIZE)..].iter().copied())
        .max()
        .unwrap_or(0)
        .max(0) as f32;
    // The largest value, rounded up to $1,000 and at least $5,000, at the
    // top of the plot.
    let scale = gh / ((max_value / 1000.0).ceil() * 1000.0).max(5000.0);
    let y_value_w = p.width_of(&money((gh / scale) as i64));
    let longest = series
        .iter()
        .map(|(n, _, _)| p.width_of(n))
        .fold(0.0, f32::max)
        .min(MAX_LEGEND_WIDTH);
    let y_label_w = line;
    let gw = (width - (PADDING * 4.0 + y_value_w + longest + y_label_w)).max(40.0);
    let x_step = gw / X_AXIS_SIZE as f32;
    let y_step = gh / Y_AXIS_SIZE as f32;
    let origin_x = PADDING * 2.0 + y_value_w + y_label_w;
    let origin_y = top + height - graph_bottom;
    let point_count = series.iter().map(|(_, _, v)| v.len()).max().unwrap_or(0);
    let point_start = point_count.saturating_sub(X_AXIS_SIZE);
    let point_end = point_count.max(X_AXIS_SIZE);

    let mut sorted: Vec<&(&str, [f32; 3], &[i64])> = series.iter().collect();
    sorted.sort_by_key(|(_, _, v)| std::cmp::Reverse(v.last().copied().unwrap_or(0)));
    for (key, (name, rgb, values)) in sorted.iter().enumerate() {
        let shown = &values[values.len().saturating_sub(X_AXIS_SIZE)..];
        let color = [rgb[0], rgb[1], rgb[2], 1.0];
        // Clamped to >= 0 so negative income (e.g. Spy credit theft) never
        // draws below the X-axis over the Game Minute labels.
        for (i, pair) in shown.windows(2).enumerate() {
            let (x1, y1) = (
                origin_x + i as f32 * x_step,
                origin_y - pair[0].max(0) as f32 * scale,
            );
            let (x2, y2) = (x1 + x_step, origin_y - pair[1].max(0) as f32 * scale);
            let n = ((x2 - x1).abs().max((y2 - y1).abs()) * p.s)
                .ceil()
                .clamp(1.0, 64.0) as usize;
            for k in 0..=n {
                let t = k as f32 / n as f32;
                p.quad(x1 + (x2 - x1) * t, y1 + (y2 - y1) * t, 1.0, 1.0, color);
            }
        }
        if let Some(&last) = shown.last()
            && last != 0
        {
            let text = money(last);
            let tw = p.width_of(&text);
            let lx = (origin_x + (shown.len() - 1) as f32 * x_step)
                .min(origin_x + gw - tw)
                .max(origin_x);
            let ly = (origin_y - last.max(0) as f32 * scale - 2.0 - line).max(top + PADDING);
            p.label(lx, ly, tw, line, &text, Align::Left, *rgb);
        }
        let fitted = p.fit(name, longest);
        p.label(
            width - (longest + PADDING),
            top + line * key as f32 + 3.0,
            longest,
            line,
            &fitted,
            Align::Left,
            *rgb,
        );
    }
    // X axis.
    let label_w = p.width_of(x_label);
    p.label(
        origin_x + gw / 2.0 - label_w / 2.0,
        top + height - (line + PADDING),
        label_w,
        line,
        x_label,
        Align::Left,
        WHITE,
    );
    for (x, n) in (point_start..=point_end).enumerate() {
        let tx = origin_x + x as f32 * x_step;
        p.quad(tx, origin_y - 5.0, 1.0, 5.0, [1.0; 4]);
        if n % TICKS_PER_LABEL != 0 {
            continue;
        }
        let text = (n / TICKS_PER_LABEL).to_string();
        let w = p.width_of(&text);
        p.label(
            tx - w / 2.0,
            origin_y + 2.0,
            w,
            line,
            &text,
            Align::Left,
            WHITE,
        );
    }
    // Y axis (OpenRA turns its label upright; here it stands at the top).
    p.label(
        PADDING,
        top + PADDING,
        y_value_w + y_label_w,
        line,
        y_label,
        Align::Left,
        WHITE,
    );
    let mut y = y_step;
    while y <= gh + 0.01 {
        p.quad(origin_x, origin_y - y, 5.0, 1.0, [1.0; 4]);
        let text = money((y / scale) as i64);
        let w = p.width_of(&text);
        p.label(
            origin_x - (w + 3.0),
            origin_y - y - line / 2.0,
            w,
            line,
            &text,
            Align::Left,
            WHITE,
        );
        y += y_step;
    }
    p.quad(origin_x, origin_y, gw, 1.0, [1.0; 4]);
    p.quad(origin_x, origin_y - gh, 1.0, gh, [1.0; 4]);
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn times_and_numbers_read_like_openra() {
        assert_eq!(format_time(0), "0:00");
        assert_eq!(format_time(15 * 61), "1:01");
        assert_eq!(format_time(15 * 3661), "1:01:01");
        assert_eq!(money(1_234_567), "$1,234,567");
        assert_eq!(money(-950), "$-950");
        assert_eq!(grouped(1000), "1,000");
    }

    #[test]
    fn f_keys_pick_openra_tabs() {
        assert_eq!(Tab::key(KeyCode::F1), Some(Tab::None));
        assert_eq!(Tab::key(KeyCode::F4), Some(Tab::Production));
        assert_eq!(Tab::key(KeyCode::F9), Some(Tab::ArmyGraph));
        assert_eq!(Tab::key(KeyCode::KeyB), None);
    }

    #[test]
    fn non_watcher_stays_inactive_and_stop_resets_tracker_state() {
        let mut stats = ObserverStats::default();
        let colors = HouseColorMap::default();
        let empty_view = MatchView {
            runtime: None,
            house_colors: &colors,
            cameos: None,
        };
        // Non-watching player cannot activate panel or trigger F-keys.
        stats.update(empty_view, false, true);
        assert!(!stats.active());
        assert!(!stats.key(KeyCode::F2));

        // Watching activates panel; lent frame (`sim_home = false`) preserves state.
        stats.update(empty_view, true, false);
        assert!(stats.active());
        assert_eq!(stats.tab, Tab::Basic);
        assert!(stats.key(KeyCode::F6));
        assert_eq!(stats.tab, Tab::Combat);
        stats.track.last_frame = Some(900);
        stats.track.next_sample = 1350;

        // Leaving match resets tracker so a later match with the same seed starts clean.
        stats.update_outside_match();
        assert!(!stats.active());
        assert_eq!(stats.track.last_frame, None);
        assert_eq!(stats.track.next_sample, 0);
        assert!(stats.track.houses.is_empty());
        assert!(stats.track.objects.is_empty());
    }

    #[test]
    fn click_capture_also_consumes_matching_release() {
        let mut stats = ObserverStats {
            active: true,
            hits: vec![([0.0, 0.0, 100.0, 25.0], Hit::Toggle(Dropdown::Stats))],
            cursor: (10.0, 10.0),
            ..ObserverStats::default()
        };
        assert!(stats.click());
        assert_eq!(stats.open, Some(Dropdown::Stats));
        assert!(stats.release());
        assert!(!stats.release());
    }

    #[test]
    fn message_top_clears_docked_panel_and_resets_when_hidden() {
        use crate::app::diagnostics::performance_overlay::PanelPlacement;

        let placement = PanelPlacement::top_left(0.0, 0.0, 1280.0, 1.0);
        let mut stats = ObserverStats {
            active: true,
            window_bottom: placement.top + 105.0,
            ..ObserverStats::default()
        };
        let rows = stats.message_top(placement);
        assert!(
            rows as f32 > stats.window_bottom,
            "message lane ({rows}) must start strictly below the stats panel ({})",
            stats.window_bottom
        );

        stats.clear_hits();
        assert_eq!(stats.message_top(placement), 0);
    }
}
