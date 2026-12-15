//! The commander's watch against enemy spies (`SpyWatch=`,
//! docs/en/vera-ai.md).
//!
//! A disguised spy is hidden from the house and from every unit and defense
//! of it that does not see through disguises (`DetectDisguise=`:
//! `combat::greatest_threat`'s disguise arm, `0x006F84B1`), so the house's
//! army and defenses let it walk in. The original AI's teams answer an
//! enemy that owns a spy with attack dogs guarding its buildings. The
//! commander has no teams: once an enemy that may build a spy could have
//! one (a spy needs a battle lab), it keeps a few units that see through
//! disguises at home, apart from its army, where they cover its key
//! buildings (battle lab, war factories, barracks, refineries): the fewest
//! posts that bring every cell a spy enters one by within a watcher's reach,
//! as fast as a watcher closes on a spy its guard scan finds. Cheap watchers
//! (attack dogs) also stand on the ways into the base the enemy comes by.
//! Its own disguise-detecting buildings (a Psychic Sensor's
//! `DetectDisguiseRange=`) cover what they see, and its army and defenses
//! fire at a spy they unmask. The watch is a small share of its army
//! (`SpyWatchPercent=`). The commander itself still sees no disguised spy.

use std::collections::BTreeSet;

use super::{
    ArmyState, GUARD_AREA, Orders, WATCH_MOVE, out_with_attack, reach_cell, reach_of,
};
use crate::rules::mission_data::MissionType;
use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::ai_buildable::{CountryBuildMasks, candidate_allowed};
use crate::sim::combat::threat_range_leptons;
use crate::sim::command::Command;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::vera_commander::model::{Force, Kind, Profiles, distance_sq};
use crate::sim::vera_commander::view::{Memory, View};
use crate::sim::world::{Simulation, TypeTechLevels};

/// Frames after which a watcher at its post that no longer Area Guards
/// gets the order again.
const STALE_GUARD: u32 = 150;
/// A watcher farther than this from its post is sent back to it; nearer,
/// it is left to its guard scan.
const POST_CELLS: i32 = 6;
/// A watcher out after a spy (Area Guard or Attack with a target) is left
/// to its chase within this many cells of its post: Area Guard's own leash
/// (1.1 times the 10-cell scan, past where it began to guard, within
/// `POST_CELLS` of the post) ends the chase there.
const CHASE_CELLS: i32 = 18;
/// A watcher keeps a post that moved this many cells from where it was
/// sent as the base grew.
const HOLD_CELLS: i32 = 3;
/// The most a unit that sees through disguises may cost to watch all of
/// the key buildings and the ways in: an attack dog does; a Yuri Clone
/// keeps to the refineries and war factories.
pub(crate) const SPARE_COST: i32 = 300;
/// Key buildings this close to each other are one base.
const BASE_CELLS: i32 = 20;
/// The most posts of dear watchers a base gets.
const DEAR_PER_BASE: usize = 2;
/// The fewest watchers its army's share allows.
const MIN_WATCHERS: i32 = 2;
/// Cells past the farthest key building's entry that the post towards the
/// enemy stands.
const OUTER_MARGIN: i32 = 4;
/// The cells from a key building a spy lands that a transport drops by it.
const DROP_CELLS: i32 = 3;
/// Enemies that fight worth this much among its buildings are a raid: the
/// watch asks for no new watcher while it sees them.
const RAID_WORTH: i64 = 1000;

/// Ephemeral per-house cache for [`plan_with_cache`]'s greedy post layout.
/// Never saved or hashed: a loaded game starts empty and recomputes identically.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct SpyWatchCache {
    rules_serial: u64,
    detector: Option<InternedId>,
    most: usize,
    dear: bool,
    base_center: (u16, u16),
    map_size: (u16, u16),
    zone_revision: (u64, u64),
    home_reach: Option<super::Reach>,
    foundations: Vec<Foundation>,
    keys: Vec<KeyBuilding>,
    held: Vec<(u16, u16)>,
    gates: Vec<(u16, u16)>,
    pickets_gates: Vec<(u16, u16)>,
    rally: (u16, u16),
    base_radius: i32,
    posts: Vec<((u16, u16), bool)>,
}

/// This think's watch: where its watchers stand and who stands there.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Watch {
    /// The posts: those with a watcher, then those still wanting one, most
    /// wanted first.
    pub posts: Vec<(u16, u16)>,
    /// The watcher at each of the first posts.
    pub watchers: Vec<u64>,
}

impl Watch {
    /// Whether it has fewer watchers than posts.
    pub(crate) fn short(&self) -> bool {
        self.watchers.len() < self.posts.len()
    }
}

/// Whether an enemy's country may build a spy (`Agent=`, `Infiltrate=`,
/// `CanDisguise=` infantry) by its `Owner=`, `RequiredHouses=`,
/// `ForbiddenHouses=` and tech level. Every player sees the others'
/// countries in the lobby. The guard on per-client reads keeps the
/// session's observer list out of this decision
/// (`engine_per_client_reads_have_pinned_callers`). An observer's House
/// holds nothing, so the defeat check takes it on the first House update
/// past tick zero (`HouseClass::Update 0x004F8E86`) and the View leaves it
/// out of the enemies from then on. Only the tick-zero think counts it,
/// when the base has no `Spyable=` building to post a watcher by yet; and
/// a Wasm module that vetoes the observer's defeat keeps it counted.
#[cfg(test)]
pub(crate) fn enemy_fields_spies(
    interner: &StringInterner,
    houses: &Houses,
    levels: &TypeTechLevels,
    rules: &RuleSet,
    view: &View,
) -> bool {
    view.enemies
        .iter()
        .any(|enemy| fields_spies(interner, houses, levels, rules, *enemy))
}

/// Whether the country of `house` may build a spy ([`enemy_fields_spies`]),
/// using pre-indexed spy infantry indices when available.
fn fields_spies_indexed(
    interner: &StringInterner,
    houses: &Houses,
    levels: &TypeTechLevels,
    rules: &RuleSet,
    spy_indices: &[usize],
    house: InternedId,
) -> bool {
    if spy_indices.is_empty() {
        return false;
    }
    let Some(state) = houses.get(&house) else {
        return false;
    };
    let country = CountryBuildMasks::for_country(rules, interner.resolve(state.house_type_id()));
    let ids = rules.type_array_ids(ObjectCategory::Infantry);
    spy_indices.iter().any(|&idx| {
        let Some(id) = ids.get(idx) else {
            return false;
        };
        let Some(spy) = rules.object_in_category(ObjectCategory::Infantry, id) else {
            return false;
        };
        let level = levels.get(spy);
        level != -1
            && level <= state.tech_level()
            && candidate_allowed(spy, country, state.side_index(), true, rules)
    })
}

/// Whether the country of `house` may build a spy ([`enemy_fields_spies`]).
#[cfg(test)]
fn fields_spies(
    interner: &StringInterner,
    houses: &Houses,
    levels: &TypeTechLevels,
    rules: &RuleSet,
    house: InternedId,
) -> bool {
    let Some(state) = houses.get(&house) else {
        return false;
    };
    let country = CountryBuildMasks::for_country(rules, interner.resolve(state.house_type_id()));
    rules
        .type_array_ids(ObjectCategory::Infantry)
        .iter()
        .filter_map(|id| rules.object_in_category(ObjectCategory::Infantry, id))
        .filter(|object| object.agent && object.infiltrate && object.can_disguise)
        .any(|spy| {
            let level = levels.get(spy);
            level != -1
                && level <= state.tech_level()
                && candidate_allowed(spy, country, state.side_index(), true, rules)
        })
}

/// How much a spy gains in a building, as the commander's own spies rank
/// them ([`super::tactics::manage_spies`]): a battle lab, a war factory, a
/// refinery, another factory, a power plant, the rest.
#[inline]
fn worth_of(profile: &crate::sim::vera_commander::model::Profile) -> i32 {
    if profile.is_tech_building {
        440
    } else if profile.is_weapons_factory {
        400
    } else if profile.refinery {
        360
    } else if profile.factory.is_some() {
        320
    } else if profile.power > 0 {
        280
    } else {
        180
    }
}

/// Whether a spy in a building of `profile` costs the house most: a battle
/// lab (the enemy's special unit), a war factory or barracks (veteran
/// units) or a refinery (its credits). Every side of these is watched; the
/// rest (power plants, radars, superweapons, other factories) get no post.
#[inline]
fn is_key_profile(profile: &crate::sim::vera_commander::model::Profile) -> bool {
    profile.is_tech_building
        || profile.refinery
        || profile.factory == Some(FactoryType::InfantryType)
        || (profile.factory == Some(FactoryType::UnitType) && !profile.naval_factory)
}

/// The cells just outside a foundation that starts at `origin` and is
/// `size` cells, where a spy stands as it goes in: the four corners and the
/// middle of each side. The farthest from `center` (the base's middle) is
/// first.
fn entries(
    origin: (u16, u16),
    size: (u16, u16),
    center: (u16, u16),
    map_size: (u16, u16),
) -> Vec<(u16, u16)> {
    let (x, y) = (i32::from(origin.0), i32::from(origin.1));
    let (width, height) = (i32::from(size.0.max(1)), i32::from(size.1.max(1)));
    let (map_w, map_h) = (i32::from(map_size.0), i32::from(map_size.1));
    let mut cells = Vec::with_capacity(8);
    for cx in [x - 1, x + width / 2, x + width] {
        for cy in [y - 1, y + height / 2, y + height] {
            if (cx != x + width / 2 || cy != y + height / 2)
                && cx >= 0
                && cy >= 0
                && (map_w == 0 || cx < map_w)
                && (map_h == 0 || cy < map_h)
            {
                cells.push((cx as u16, cy as u16));
            }
        }
    }
    cells.sort_by_key(|&entry| (std::cmp::Reverse(distance_sq(entry, center)), entry));
    cells
}

/// How far, in cells, a watcher of `watcher` stands at most from the cell a
/// spy enters by and still stops it there. Its Area Guard scan reaches twice
/// its `GuardRange=`, or without one twice its longest weapon's range, the
/// scanner's too, at most the type's cap of 16 cells (doubled and capped by
/// [`threat_range_leptons`]: an attack dog's 10 cells), and looks every
/// `GuardAreaTargetingDelay=` frames. A spy
/// walking in comes into the scan at worst `scan - d` cells from that cell,
/// `d` being the watcher's distance to it; the watcher has to come within
/// its own reach of it first:
/// `(d - reach) * watcher_frames + delay <= (scan - d) * spy_frames`.
/// Frames per cell are 128 / `Speed=` (an attack dog's 8: 16 frames, a
/// spy's 4: 32, as measured on the retail maps).
fn cover_cells(rules: &RuleSet, watcher: &ObjectType, reach: i32, spy_speed: i32) -> i32 {
    let weapon_range = watcher
        .weapon_list
        .iter()
        .flatten()
        .filter_map(|weapon| rules.weapon(weapon))
        .map(|weapon| weapon.range_leptons.max(0))
        .max()
        .unwrap_or(0);
    let scan = i64::from(
        threat_range_leptons(watcher, 1, weapon_range, Some(MissionType::AreaGuard)).max(0) / 256,
    );
    let watcher_frames = i64::from((128 / watcher.speed.max(1)).max(1));
    let spy_frames = i64::from((128 / spy_speed.max(1)).max(1));
    let delay = i64::from(rules.general.guard_area_targeting_delay.max(0));
    let reach = i64::from(reach.max(1));
    let cells = scan
        .saturating_mul(spy_frames)
        .saturating_add(reach.saturating_mul(watcher_frames))
        .saturating_sub(delay)
        / (spy_frames + watcher_frames).max(1);
    cells.clamp(1, scan.max(1).min(i64::from(i32::MAX))) as i32
}

/// How far, in cells, a watcher of `watcher` stands at most from the cell a
/// spy enters by and still stops a spy that lands `DROP_CELLS` from it out
/// of a transport, inside its guard scan: the watcher has to come within
/// its reach of the cell before the spy walks there,
/// `(d - reach) * watcher_frames + delay <= DROP_CELLS * spy_frames`; no
/// farther than [`cover_cells`].
fn drop_cells(
    rules: &RuleSet,
    watcher: &ObjectType,
    reach: i32,
    spy_speed: i32,
    cover: i32,
) -> i32 {
    let watcher_frames = (128 / watcher.speed.max(1)).max(1);
    let spy_frames = 128 / spy_speed.max(1);
    let delay = rules.general.guard_area_targeting_delay.max(0);
    let cells = reach.max(1) + (DROP_CELLS * spy_frames - delay).max(0) / watcher_frames;
    cells.clamp(1, cover.max(1))
}

#[allow(
    clippy::too_many_arguments,
    reason = "the owners an object pass reads, kept explicit"
)]
pub(crate) fn due(
    interner: &StringInterner,
    houses: &Houses,
    levels: &TypeTechLevels,
    tick: u64,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
) -> bool {
    if tuning.spy_watch <= 0 {
        return false;
    }
    let spy_indices = profiles.spy_infantry_rules_indices();
    let spy_enemies: Vec<InternedId> = view
        .enemies
        .iter()
        .copied()
        .filter(|&enemy| fields_spies_indexed(interner, houses, levels, rules, spy_indices, enemy))
        .collect();
    if spy_enemies.is_empty() {
        return false;
    }
    if tick >= u64::try_from(tuning.spy_watch_frames).unwrap_or(0) {
        return true;
    }
    memory.objects.values().any(|object| {
        spy_enemies.contains(&object.owner)
            && profiles
                .get(object.type_id)
                .is_some_and(|p| p.spy || (object.building && p.is_tech_building))
    })
}

/// Whether the base is raided this think: the enemies that fight it sees
/// within `BaseRadius=` of one of its buildings are worth `RAID_WORTH`
/// together (by cost and health, as the army weighs a raid; no aircraft
/// that strikes and flies home, as there). What the house builds then
/// defends the base, so a post that lost its watcher wants one again only
/// once they are gone.
fn raided(view: &View, profiles: &Profiles, tuning: &BrainTuning) -> bool {
    let radius = tuning.base_radius;
    let buildings: Vec<(u16, u16)> = view
        .own
        .iter()
        .filter(|object| object.kind.building())
        .map(|object| object.cell)
        .collect();
    let mut raid = Force::default();
    for enemy in view.seen.iter().filter(|enemy| enemy.kind.fights()) {
        let Some(profile) = profiles.get(enemy.type_id) else {
            continue;
        };
        if !profile.airport_bound
            && buildings
                .iter()
                .any(|&cell| distance_sq(cell, enemy.cell) <= radius * radius)
        {
            raid.add(enemy.type_id, profile, enemy.hp);
        }
    }
    raid.value >= RAID_WORTH
}

/// The cell of a last order's target key ([`super::cell_key`]).
fn key_cell(target: u64) -> (u16, u16) {
    (((target >> 16) & 0xFFFF) as u16, (target & 0xFFFF) as u16)
}

/// Whether the last order `unit` got was the watch's, to a post whose cell
/// is `cell`: a Move there or Area Guard there, within `HOLD_CELLS`, so a
/// post that shifts a little as the base grows keeps its watcher.
fn holds(state: &ArmyState, unit: u64, cell: (u16, u16)) -> bool {
    state.orders.get(&unit).is_some_and(|last| {
        matches!(last.kind, GUARD_AREA | WATCH_MOVE)
            && last.target >> 40 == 1
            && distance_sq(key_cell(last.target), cell) <= HOLD_CELLS * HOLD_CELLS
    })
}

/// Whether the line between the middles of cells `a` and `b` passes over
/// the foundation at `origin` of `size` cells (looked at every quarter
/// cell).
fn crosses(a: (i32, i32), b: (i32, i32), origin: (u16, u16), size: (u16, u16)) -> bool {
    let (x0, y0) = (i32::from(origin.0), i32::from(origin.1));
    let (x1, y1) = (x0 + i32::from(size.0.max(1)), y0 + i32::from(size.1.max(1)));
    if a.0.max(b.0) < x0 || a.0.min(b.0) >= x1 || a.1.max(b.1) < y0 || a.1.min(b.1) >= y1 {
        return false;
    }
    let steps = 4 * (a.0 - b.0).abs().max((a.1 - b.1).abs()).max(1);
    (0..=steps).any(|k| {
        let x = ((2 * a.0 + 1) * (steps - k) + (2 * b.0 + 1) * k).div_euclid(2 * steps);
        let y = ((2 * a.1 + 1) * (steps - k) + (2 * b.1 + 1) * k).div_euclid(2 * steps);
        x >= x0 && y >= y0 && x < x1 && y < y1
    })
}

/// Whether a watcher at `post` stops a spy at `entry`: within `cover`
/// cells, walking round a foundation of `foundations` that stands between
/// them by one corner or two just outside it, past no other foundation.
#[cfg_attr(not(test), allow(dead_code))]
fn reaches(post: (u16, u16), entry: (u16, u16), cover: i32, foundations: &[Foundation]) -> bool {
    reaches_in(post, entry, cover, foundations, (u16::MAX, u16::MAX))
}

fn reaches_in(
    post: (u16, u16),
    entry: (u16, u16),
    cover: i32,
    foundations: &[Foundation],
    map_size: (u16, u16),
) -> bool {
    let cover64 = i64::from(cover.max(0));
    if i64::from(distance_sq(post, entry)) > cover64 * cover64 {
        return false;
    }
    let (post, entry) = (
        (i32::from(post.0), i32::from(post.1)),
        (i32::from(entry.0), i32::from(entry.1)),
    );
    let Some(&(origin, size)) = foundations
        .iter()
        .find(|&&(origin, size)| crosses(post, entry, origin, size))
    else {
        return true;
    };
    let (map_w, map_h) = (i32::from(map_size.0), i32::from(map_size.1));
    let on_map = |c: (i32, i32)| {
        c.0 >= 0 && c.1 >= 0 && (map_w == 0 || c.0 < map_w) && (map_h == 0 || c.1 < map_h)
    };
    // Round it by its corners just outside, in quarter cells.
    let (x0, y0) = (i32::from(origin.0) - 1, i32::from(origin.1) - 1);
    let (x1, y1) = (
        i32::from(origin.0) + i32::from(size.0.max(1)),
        i32::from(origin.1) + i32::from(size.1.max(1)),
    );
    let corners = [(x0, y0), (x1, y0), (x1, y1), (x0, y1)];
    let leg = |a: (i32, i32), b: (i32, i32)| {
        let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
        (16 * (dx * dx + dy * dy)).isqrt()
    };
    // Every leg stays in the box round the post, the entry and the corners,
    // so only the foundations in it can stand in the way. Use a stack buffer
    // for the common case (<= 16 nearby foundations) to avoid heap churn.
    let (low, high) = (
        (post.0.min(entry.0).min(x0), post.1.min(entry.1).min(y0)),
        (post.0.max(entry.0).max(x1), post.1.max(entry.1).max(y1)),
    );
    let mut near_stack = [((0u16, 0u16), (0u16, 0u16)); 16];
    let mut near_len = 0usize;
    let mut near_spill: Vec<Foundation> = Vec::new();
    for &(origin, size) in foundations {
        let (fx, fy) = (i32::from(origin.0), i32::from(origin.1));
        if fx <= high.0
            && fy <= high.1
            && fx + i32::from(size.0.max(1)) > low.0
            && fy + i32::from(size.1.max(1)) > low.1
        {
            if near_spill.is_empty() && near_len < near_stack.len() {
                near_stack[near_len] = (origin, size);
                near_len += 1;
            } else {
                if near_spill.is_empty() {
                    near_spill.extend_from_slice(&near_stack[..near_len]);
                }
                near_spill.push((origin, size));
            }
        }
    }
    let near: &[Foundation] = if near_spill.is_empty() {
        &near_stack[..near_len]
    } else {
        &near_spill
    };
    let clear = |a: (i32, i32), b: (i32, i32)| {
        !near
            .iter()
            .any(|&(origin, size)| crosses(a, b, origin, size))
    };
    let one = corners
        .iter()
        .filter(|&&corner| on_map(corner) && clear(post, corner) && clear(corner, entry))
        .map(|&corner| leg(post, corner) + leg(corner, entry));
    // Two corners along one side of it.
    let two = (0..4).flat_map(|index| {
        let (a, b) = (corners[index], corners[(index + 1) % 4]);
        [(a, b), (b, a)]
            .into_iter()
            .filter(move |&(first, second)| {
                on_map(first)
                    && on_map(second)
                    && clear(post, first)
                    && clear(first, second)
                    && clear(second, entry)
            })
            .map(move |(first, second)| leg(post, first) + leg(first, second) + leg(second, entry))
    });
    one.chain(two)
        .min()
        .is_some_and(|length| length <= 4 * cover64)
}

/// A building's foundation: its top-left cell and its size in cells.
type Foundation = ((u16, u16), (u16, u16));

/// A key building's worth, its cell, and the cells a spy enters it by that
/// nothing detects.
type KeyBuilding = (i32, (u16, u16), Vec<(u16, u16)>);

/// A post the watch wants, most wanted first.
struct Post {
    cell: (u16, u16),
    /// It guards a key building's far side (from the base's middle), or a
    /// key building nothing else guards: wanted even short of money.
    first: bool,
}

/// Compact bitset cover matrix: `row_words` words of `u64` per candidate.
struct BitMatrix {
    row_words: usize,
    bits: Vec<u64>,
}

impl BitMatrix {
    fn build(
        candidates: &[(u16, u16)],
        targets: impl ExactSizeIterator<Item = (u16, u16)> + Clone,
        radius: i32,
        foundations: &[Foundation],
        map_size: (u16, u16),
    ) -> Self {
        let cols = targets.len();
        let row_words = cols.div_ceil(64);
        let mut bits = vec![0u64; candidates.len() * row_words];
        if cols > 0 {
            for (cand_idx, &cell) in candidates.iter().enumerate() {
                let row = &mut bits[cand_idx * row_words..(cand_idx + 1) * row_words];
                for (col, entry) in targets.clone().enumerate() {
                    if reaches_in(cell, entry, radius, foundations, map_size) {
                        row[col / 64] |= 1u64 << (col % 64);
                    }
                }
            }
        }
        Self { row_words, bits }
    }

    #[inline]
    fn row(&self, cand_idx: usize) -> &[u64] {
        let start = cand_idx * self.row_words;
        &self.bits[start..start + self.row_words]
    }
}

/// Greedy set cover operating over precomputed [`BitMatrix`] hit tables.
#[allow(clippy::too_many_arguments, reason = "greedy set-cover parameters")]
fn cover_with_hits(
    entries: &[((u16, u16), i32)],
    entry_hits: &BitMatrix,
    also_len: usize,
    also_hits: Option<&BitMatrix>,
    candidates: &[(u16, u16)],
    held_flags: &[bool],
    center: (u16, u16),
    limit: usize,
) -> Vec<(u16, u16)> {
    if limit == 0 || entries.is_empty() || candidates.is_empty() {
        return Vec::new();
    }
    let open_words = entries.len().div_ceil(64);
    let mut open = vec![u64::MAX; open_words];
    if let Some(last) = open.last_mut() {
        let rem = entries.len() % 64;
        if rem != 0 {
            *last = (1u64 << rem) - 1;
        }
    }
    let later_words = also_len.div_ceil(64);
    let mut later = vec![u64::MAX; later_words];
    if let Some(last) = later.last_mut() {
        let rem = also_len % 64;
        if rem != 0 {
            *last = (1u64 << rem) - 1;
        }
    }
    let mut posts = Vec::new();
    while posts.len() < limit {
        let mut best: Option<((usize, i64, usize, bool, i32, std::cmp::Reverse<(u16, u16)>), usize, (u16, u16))> =
            None;
        for (idx, &cell) in candidates.iter().enumerate() {
            let hit = entry_hits.row(idx);
            let mut covers = 0usize;
            let mut value = 0i64;
            for (w_idx, (&h, &o)) in hit.iter().zip(&open).enumerate() {
                let mut m = h & o;
                if m == 0 {
                    continue;
                }
                covers += m.count_ones() as usize;
                let base = w_idx * 64;
                while m != 0 {
                    let bit = m.trailing_zeros() as usize;
                    m &= m - 1;
                    value += i64::from(entries[base + bit].1);
                }
            }
            if covers == 0 {
                continue;
            }
            let later_covers = match also_hits {
                Some(later_mat) if later_words > 0 => later_mat
                    .row(idx)
                    .iter()
                    .zip(&later)
                    .map(|(&h, &l)| (h & l).count_ones() as usize)
                    .sum(),
                _ => 0,
            };
            let key = (
                covers,
                value,
                later_covers,
                held_flags[idx],
                distance_sq(cell, center),
                std::cmp::Reverse(cell),
            );
            if best.is_none_or(|(top, _, _)| key > top) {
                best = Some((key, idx, cell));
            }
        }
        let Some((_, best_idx, cell)) = best else {
            break;
        };
        for (o, &h) in open.iter_mut().zip(entry_hits.row(best_idx)) {
            *o &= !h;
        }
        if let Some(later_mat) = also_hits {
            for (l, &h) in later.iter_mut().zip(later_mat.row(best_idx)) {
                *l &= !h;
            }
        }
        posts.push(cell);
    }
    posts
}

/// This think's watch for the house of `view`: none until it is due
/// ([`due`]). It watches the key buildings a spy enters (battle
/// lab, war factories, barracks, refineries) that its own disguise-detecting
/// buildings (a Psychic Sensor's `DetectDisguiseRange=`) do not cover: the
/// fewest posts that bring every cell a spy enters one by within reach of a
/// watcher ([`cover_cells`], [`cover_with_hits`]), the posts by key buildings' far
/// sides first, the most worth first. A dear watcher (a Yuri Clone, more
/// than `SPARE_COST`) watches only the refineries and war factories, at
/// most two posts a base. Cheap ones (attack dogs) also watch the ways into
/// the base the enemy comes by that no post sees (the army's gates) and the
/// side of the base towards the enemy's air. Its units that see through
/// disguises (out of teams, on the ground, not its scout, a raider, a
/// picket or a carrier's passenger, nor a mind controller holding all it
/// may) keep the posts they were sent to; the rest stay in the army. It
/// keeps at most `SpyWatch=` watchers, worth at most `SpyWatchPercent=` of
/// its army (at least two watchers), and builds a detector for a post no
/// unit holds only with `SpyWatchCredits=` to spare or for a first post,
/// and not while it sees a raid among its buildings.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn plan(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
) -> Watch {
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner);
    let mut cache = SpyWatchCache::default();
    plan_with_cache(
        sim,
        rules,
        view,
        memory,
        profiles,
        tuning,
        state,
        Some(&roster),
        &mut cache,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "watch planning inputs and ephemeral post cache kept explicit"
)]
pub(crate) fn plan_with_cache(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    state: &ArmyState,
    roster: Option<&crate::sim::commander_bridge::PlayerBuildRoster<'_>>,
    cache: &mut SpyWatchCache,
) -> Watch {
    let mut watch = Watch::default();
    if !due(
        sim.interner(),
        sim.houses(),
        sim.type_tech_levels(),
        sim.session().tick(),
        rules,
        view,
        memory,
        profiles,
        tuning,
    ) {
        return watch;
    }
    let money = crate::sim::credit_income::available_money(sim.houses(), view.owner);
    let cheapest = cheapest_detector(sim, rules, profiles, view.owner, roster);
    let mut free: Vec<_> = view
        .own
        .iter()
        .filter(|unit| {
            matches!(unit.kind, Kind::Infantry | Kind::Vehicle)
                && !unit.in_team
                && !unit.docked
                && Some(unit.id) != state.scout
                && !out_with_attack(state, unit.id)
                && !state
                    .hunt
                    .as_ref()
                    .is_some_and(|hunt| hunt.units.contains(&unit.id))
                && !state.raiders.contains_key(&unit.id)
                && !state.boarding.contains_key(&unit.id)
                && !state.pickets.iter().any(|&(picket, _)| picket == unit.id)
                && !state
                    .trips
                    .iter()
                    .any(|trip| trip.passengers.contains(&unit.id))
                && !state
                    .drops
                    .iter()
                    .any(|drop| drop.passengers.contains(&unit.id))
                && profiles
                    .get(unit.type_id)
                    .is_some_and(|p| p.detect_disguise && !p.flies)
                // A mind controller holding all the victims it may does not
                // look for targets (`0x007091D6`'s capture gate): a Yuri Clone
                // that took a spy over catches no other.
                && !sim
                    .entities()
                    .get(unit.id)
                    .and_then(|entity| entity.capture_manager())
                    .is_some_and(|manager| manager.is_full(manager.count()))
        })
        .collect();
    // The detector the posts are laid out for: the cheapest it can build,
    // or else the cheapest it has.
    let detector = cheapest.map(|(_, type_id)| type_id).or_else(|| {
        free.iter()
            .min_by_key(|unit| {
                (
                    profiles.get(unit.type_id).map_or(i32::MAX, |p| p.cost),
                    unit.id,
                )
            })
            .map(|unit| unit.type_id)
    });
    let Some(detector) = detector else {
        return watch;
    };
    let (Some(kind), Some(profile)) = (
        sim.interner().object_type(detector, rules),
        profiles.get(detector),
    ) else {
        return watch;
    };
    let unit_cost = profile.cost.max(1);
    // As many as `SpyWatch=` and `SpyWatchPercent=` of its army allow, at
    // least two.
    let army: i64 = view
        .own
        .iter()
        .filter(|unit| unit.kind.fights())
        .map(|unit| i64::from(profiles.get(unit.type_id).map_or(0, |p| p.cost.max(0))))
        .sum();
    let budget = (army.saturating_mul(i64::from(tuning.spy_watch_percent)) / 100)
        .max(i64::from(MIN_WATCHERS) * i64::from(unit_cost));
    let most = (tuning.spy_watch.max(0) as usize)
        .min(usize::try_from(budget / i64::from(unit_cost)).unwrap_or(usize::MAX));
    if most == 0 {
        return watch;
    }
    let dear = unit_cost > SPARE_COST;
    let map_size = view.map_size;
    // The key buildings no detecting building of its own covers, the most
    // worth first: their foundations, the cells a spy enters them by that
    // nothing detects, their worth.
    let mut foundations: Vec<Foundation> = Vec::new();
    let mut keys: Vec<KeyBuilding> = Vec::new();
    let fog = sim.fog();
    for object in view.own.iter().filter(|object| object.kind.building()) {
        let Some(building_profile) = profiles.get(object.type_id) else {
            continue;
        };
        let size = building_profile.foundation;
        foundations.push((object.cell, size));
        if !building_profile.spyable || !is_key_profile(building_profile) {
            continue;
        }
        // A dear watcher keeps to the refineries and war factories.
        if dear
            && !(building_profile.refinery
                || (building_profile.factory == Some(FactoryType::UnitType)
                    && !building_profile.naval_factory))
        {
            continue;
        }
        let open: Vec<(u16, u16)> = entries(object.cell, size, view.base_center, map_size)
            .into_iter()
            .filter(|cell| !fog.detects_disguise_for_house(view.owner, cell.0, cell.1))
            .collect();
        if !open.is_empty() {
            keys.push((worth_of(building_profile), object.cell, open));
        }
    }
    // A cell inside a neighbour's foundation is no way in: no spy stands
    // there, and no detour reaches it.
    for (_, _, open) in &mut keys {
        open.retain(|&cell| {
            !foundations.iter().any(|&(origin, size)| {
                cell.0 >= origin.0
                    && cell.1 >= origin.1
                    && cell.0 < origin.0.saturating_add(size.0.max(1))
                    && cell.1 < origin.1.saturating_add(size.1.max(1))
            })
        });
    }
    keys.retain(|(_, _, open)| !open.is_empty());
    keys.sort_by_key(|(worth, cell, _)| (std::cmp::Reverse(*worth), *cell));
    // Where it would build a watcher from: the posts it reaches.
    let home = profile.zone;
    let home = (0..=4).find_map(|radius: i32| {
        (-radius..=radius)
            .flat_map(|dy| (-radius..=radius).map(move |dx| (dx, dy)))
            .find_map(|(dx, dy)| {
                let x = u16::try_from(i32::from(view.base_center.0) + dx).ok()?;
                let y = u16::try_from(i32::from(view.base_center.1) + dy).ok()?;
                super::reach_at(sim, home, (x, y))
            })
    });
    // The posts its watchers hold: where the watch last sent them.
    let held: Vec<(u16, u16)> = free
        .iter()
        .filter_map(|unit| state.orders.get(&unit.id))
        .filter(|last| matches!(last.kind, GUARD_AREA | WATCH_MOVE) && last.target >> 40 == 1)
        .map(|last| key_cell(last.target))
        .collect();
    let pickets_gates: Vec<(u16, u16)> = state.pickets.iter().map(|&(_, gate)| gate).collect();
    let rules_serial = rules.serial();
    let zone_revision = sim
        .zone_grid()
        .map_or((0, 0), |grid| grid.map_revision());
    let cache_hit = cache.rules_serial == rules_serial
        && cache.detector == Some(detector)
        && cache.most == most
        && cache.dear == dear
        && cache.base_center == view.base_center
        && cache.map_size == map_size
        && cache.zone_revision == zone_revision
        && cache.home_reach == home
        && cache.rally == state.rally
        && cache.base_radius == tuning.base_radius
        && cache.foundations == foundations
        && cache.keys == keys
        && cache.held == held
        && cache.gates == state.gates
        && cache.pickets_gates == pickets_gates;
    let posts: Vec<Post> = if cache_hit {
        cache
            .posts
            .iter()
            .map(|&(cell, first)| Post { cell, first })
            .collect()
    } else {
        let fastest_spy = profiles.spy_max_speed();
        let reach = cover_cells(rules, kind, profile.range, fastest_spy);
        let close = drop_cells(rules, kind, profile.range, fastest_spy, reach);
        let (map_w, map_h) = (i32::from(map_size.0), i32::from(map_size.1));
        let stands_on = |cell: (u16, u16)| {
            (map_w == 0 || i32::from(cell.0) < map_w)
                && (map_h == 0 || i32::from(cell.1) < map_h)
                && !foundations.iter().any(|&(origin, size)| {
                    cell.0 >= origin.0
                        && cell.1 >= origin.1
                        && cell.0 < origin.0.saturating_add(size.0.max(1))
                        && cell.1 < origin.1.saturating_add(size.1.max(1))
                })
                && home.is_none_or(|reach| reach_cell(sim, reach, cell, 0).is_some())
        };
        // Candidate posts: free cells one and two past each key building's
        // foundation, and valid cells its watchers already hold.
        let mut candidate_set: BTreeSet<(u16, u16)> = BTreeSet::new();
        let mut candidates: Vec<(u16, u16)> = Vec::new();
        for &cell in &held {
            if stands_on(cell) && candidate_set.insert(cell) {
                candidates.push(cell);
            }
        }
        for &(_, origin, _) in &keys {
            let size = foundations
                .iter()
                .find(|&&(cell, _)| cell == origin)
                .map_or((1, 1), |&(_, size)| size);
            let (x, y) = (i32::from(origin.0), i32::from(origin.1));
            let (width, height) = (i32::from(size.0.max(1)), i32::from(size.1.max(1)));
            for margin in 1..=2 {
                for cx in x - margin..x + width + margin {
                    for cy in y - margin..y + height + margin {
                        let edge = cx == x - margin
                            || cy == y - margin
                            || cx == x + width + margin - 1
                            || cy == y + height + margin - 1;
                        if edge
                            && cx >= 0
                            && cy >= 0
                            && (map_w == 0 || cx < map_w)
                            && (map_h == 0 || cy < map_h)
                        {
                            let cell = (cx as u16, cy as u16);
                            if candidate_set.insert(cell) && stands_on(cell) {
                                candidates.push(cell);
                            }
                        }
                    }
                }
            }
        }
        let held_flags: Vec<bool> = candidates
            .iter()
            .map(|&cell| {
                held.iter()
                    .any(|&post| distance_sq(post, cell) <= HOLD_CELLS * HOLD_CELLS)
            })
            .collect();
        let mut posts: Vec<Post> = Vec::new();
        if dear {
            // At most two posts a base: its key buildings within
            // `BASE_CELLS` of each other.
            let mut groups: Vec<Vec<usize>> = Vec::new();
            for index in 0..keys.len() {
                let joined = groups.iter_mut().find(|group| {
                    group.iter().any(|&other| {
                        distance_sq(keys[other].1, keys[index].1) <= BASE_CELLS * BASE_CELLS
                    })
                });
                match joined {
                    Some(group) => group.push(index),
                    None => groups.push(vec![index]),
                }
            }
            for group in groups {
                let rem = most.saturating_sub(posts.len());
                if rem == 0 {
                    break;
                }
                let open: Vec<((u16, u16), i32)> = group
                    .iter()
                    .flat_map(|&index| {
                        let w = keys[index].0;
                        keys[index].2.iter().copied().map(move |cell| (cell, w))
                    })
                    .collect();
                let open_hits = BitMatrix::build(
                    &candidates,
                    open.iter().map(|&(c, _)| c),
                    reach,
                    &foundations,
                    map_size,
                );
                for cell in cover_with_hits(
                    &open,
                    &open_hits,
                    0,
                    None,
                    &candidates,
                    &held_flags,
                    view.base_center,
                    DEAR_PER_BASE.min(rem),
                ) {
                    posts.push(Post { cell, first: true });
                }
            }
        } else {
            // The far sides first: the fewest posts covering the far side of
            // each key building, the most worth first; then the rest.
            let far: Vec<((u16, u16), i32)> = keys
                .iter()
                .map(|(w, _, open)| (open[0], *w))
                .collect();
            let all_weighted: Vec<((u16, u16), i32)> = keys
                .iter()
                .flat_map(|(w, _, open)| open.iter().copied().map(move |cell| (cell, *w)))
                .collect();
            let far_hits = BitMatrix::build(
                &candidates,
                far.iter().map(|&(c, _)| c),
                reach,
                &foundations,
                map_size,
            );
            let close_all_hits = BitMatrix::build(
                &candidates,
                all_weighted.iter().map(|&(c, _)| c),
                close,
                &foundations,
                map_size,
            );
            for cell in cover_with_hits(
                &far,
                &far_hits,
                all_weighted.len(),
                Some(&close_all_hits),
                &candidates,
                &held_flags,
                view.base_center,
                most.saturating_sub(posts.len()),
            ) {
                posts.push(Post { cell, first: true });
            }
            // Next close enough to every cell a spy enters by to stop one
            // dropped beside the building ([`drop_cells`]), before the ways in:
            // a transport flies past those. Planned whatever its money, so the
            // posts stay put as its money comes and goes; short of money it
            // builds no watcher for them.
            if posts.len() < most {
                let open_indices: Vec<usize> = all_weighted
                    .iter()
                    .enumerate()
                    .filter(|&(_, &(entry, _))| {
                        !posts.iter().any(|post| {
                            reaches_in(post.cell, entry, close, &foundations, map_size)
                        })
                    })
                    .map(|(i, _)| i)
                    .collect();
                if !open_indices.is_empty() {
                    let open: Vec<((u16, u16), i32)> =
                        open_indices.iter().map(|&i| all_weighted[i]).collect();
                    // Project precomputed `close_all_hits` columns for open entries
                    // instead of recomputing `reaches_in`.
                    let row_words = open.len().div_ceil(64);
                    let mut bits = vec![0u64; candidates.len() * row_words];
                    for cand_idx in 0..candidates.len() {
                        let src = close_all_hits.row(cand_idx);
                        let dst = &mut bits[cand_idx * row_words..(cand_idx + 1) * row_words];
                        for (new_col, &old_col) in open_indices.iter().enumerate() {
                            if (src[old_col / 64] & (1u64 << (old_col % 64))) != 0 {
                                dst[new_col / 64] |= 1u64 << (new_col % 64);
                            }
                        }
                    }
                    let open_hits = BitMatrix { row_words, bits };
                    for cell in cover_with_hits(
                        &open,
                        &open_hits,
                        0,
                        None,
                        &candidates,
                        &held_flags,
                        view.base_center,
                        most.saturating_sub(posts.len()),
                    ) {
                        posts.push(Post { cell, first: false });
                    }
                }
            }
            if posts.len() < most {
                let rest: Vec<((u16, u16), i32)> = all_weighted
                    .into_iter()
                    .filter(|&(entry, _)| {
                        !posts.iter().any(|post| {
                            reaches_in(post.cell, entry, reach, &foundations, map_size)
                        })
                    })
                    .collect();
                if !rest.is_empty() {
                    let rest_hits = BitMatrix::build(
                        &candidates,
                        rest.iter().map(|&(c, _)| c),
                        reach,
                        &foundations,
                        map_size,
                    );
                    for cell in cover_with_hits(
                        &rest,
                        &rest_hits,
                        0,
                        None,
                        &candidates,
                        &held_flags,
                        view.base_center,
                        most.saturating_sub(posts.len()),
                    ) {
                        posts.push(Post { cell, first: false });
                    }
                }
            }
            // The ways in the enemy comes by and the side of the base towards
            // it (where its air comes from), which no post sees.
            if posts.len() < most {
                let scan = 2 * reach.max(1);
                let base_cap = tuning.base_radius.max(12) + 8;
                let extent = keys
                    .iter()
                    .flat_map(|(_, _, open)| open.iter())
                    .map(|&entry| distance_sq(entry, view.base_center).max(0).isqrt())
                    .filter(|&dist| dist <= base_cap)
                    .max()
                    .unwrap_or(0);
                let max_x = if map_w > 0 {
                    map_w - 1
                } else {
                    i32::from(u16::MAX)
                };
                let max_y = if map_h > 0 {
                    map_h - 1
                } else {
                    i32::from(u16::MAX)
                };
                let towards = {
                    let (cx, cy) = (i32::from(view.base_center.0), i32::from(view.base_center.1));
                    let (dx, dy) = (i32::from(state.rally.0) - cx, i32::from(state.rally.1) - cy);
                    let length = (dx * dx + dy * dy).max(0).isqrt();
                    (length > 0 && state.rally != (0, 0)).then(|| {
                        let far = extent + OUTER_MARGIN;
                        (
                            (cx + dx * far / length).clamp(0, max_x) as u16,
                            (cy + dy * far / length).clamp(0, max_y) as u16,
                        )
                    })
                };
                for way in state.gates.iter().copied().chain(towards) {
                    if posts.len() >= most {
                        break;
                    }
                    let seen = posts
                        .iter()
                        .any(|post| distance_sq(post.cell, way) <= scan * scan / 4)
                        || state
                            .pickets
                            .iter()
                            .any(|&(_, gate)| distance_sq(gate, way) <= scan * scan / 4);
                    if !seen
                        && let Some(cell) =
                            home.map_or(Some(way), |reach| reach_cell(sim, reach, way, 3))
                    {
                        posts.push(Post { cell, first: false });
                    }
                }
            }
        }
        posts.truncate(most);
        *cache = SpyWatchCache {
            rules_serial,
            detector: Some(detector),
            most,
            dear,
            base_center: view.base_center,
            map_size,
            zone_revision,
            home_reach: home,
            foundations,
            keys,
            held,
            gates: state.gates.clone(),
            pickets_gates,
            rally: state.rally,
            base_radius: tuning.base_radius,
            posts: posts.iter().map(|p| (p.cell, p.first)).collect(),
        };
        posts
    };
    // Where `unit` stands by `post`, as far as it gets there.
    let stand = |unit: &super::Own, post: (u16, u16)| match reach_of(sim, profiles, unit) {
        Some(reach) => reach_cell(sim, reach, post, 3),
        None => Some(post),
    };
    // A watcher sent to a post, on its way or guarding there, keeps it, so
    // the posts do not change hands and a chase is not cut short.
    let mut open_posts: Vec<&Post> = Vec::new();
    for post in &posts {
        let holder = (0..free.len())
            .filter(|&index| {
                state.orders.get(&free[index].id).is_some_and(|last| {
                    last.target >> 40 == 1
                        && distance_sq(key_cell(last.target), post.cell)
                            <= (HOLD_CELLS + 3) * (HOLD_CELLS + 3)
                }) && stand(free[index], post.cell)
                    .is_some_and(|cell| holds(state, free[index].id, cell))
            })
            .min_by_key(|&index| (distance_sq(free[index].cell, post.cell), free[index].id));
        match holder {
            Some(index) => {
                watch.posts.push(post.cell);
                watch.watchers.push(free.swap_remove(index).id);
            }
            None => open_posts.push(post),
        }
    }
    // The rest get the nearest free unit that reaches them; those beyond
    // the free units stay wanted if a detector built at home would reach
    // them, short of money only the first posts, and none during a raid.
    let mut raid: Option<bool> = None;
    let mut short = Vec::new();
    for post in open_posts {
        let nearest = {
            let mut order: Vec<usize> = (0..free.len()).collect();
            order.sort_by_key(|&index| (distance_sq(free[index].cell, post.cell), free[index].id));
            order
                .into_iter()
                .find(|&index| stand(free[index], post.cell).is_some())
        };
        match nearest {
            Some(index) => {
                watch.posts.push(post.cell);
                watch.watchers.push(free.swap_remove(index).id);
            }
            None if cheapest.is_some()
                && (post.first || money >= tuning.spy_watch_credits)
                && home.is_none_or(|reach| reach_cell(sim, reach, post.cell, 3).is_some())
                && !*raid.get_or_insert_with(|| raided(view, profiles, tuning)) =>
            {
                short.push(post.cell);
            }
            None => {}
        }
    }
    watch.posts.extend(short);
    watch
}

/// The cheapest ground unit that sees through disguises its factories can
/// build now, unless one is already being built: what it builds for a
/// short watch.
pub(crate) fn detector_with_roster(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    owner: InternedId,
    roster: Option<&crate::sim::commander_bridge::PlayerBuildRoster<'_>>,
) -> Option<InternedId> {
    let building = sim
        .production()
        .factories()
        .iter_insertion_ordered()
        .into_iter()
        .filter(|factory| factory.owner() == owner)
        .any(|factory| {
            factory
                .object()
                .and_then(|object| profiles.get(object.type_id))
                .is_some_and(|profile| {
                    profile.detect_disguise
                        && matches!(profile.kind, Kind::Infantry | Kind::Vehicle)
                        && !profile.flies
                        && !profile.naval
                })
        });
    if building {
        return None;
    }
    cheapest_detector(sim, rules, profiles, owner, roster).map(|(_, type_id)| type_id)
}

/// The cheapest ground unit that sees through disguises its factories can
/// build now, and its cost.
fn cheapest_detector(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    owner: InternedId,
    roster: Option<&crate::sim::commander_bridge::PlayerBuildRoster<'_>>,
) -> Option<(i32, InternedId)> {
    let mut best: Option<(i32, InternedId)> = None;
    for &(category, idx, type_id) in profiles.detector_types() {
        let Some(id) = rules.type_array_ids(category).get(idx) else {
            continue;
        };
        let Some(object) = rules.object_in_category(category, id) else {
            continue;
        };
        let can_build = match roster {
            Some(r) => r.can_build(sim, rules, object),
            None => super::super::production::buildable(sim, rules, owner, object),
        };
        if !can_build {
            continue;
        }
        let cost =
            crate::sim::world::cost_of(sim.interner(), sim.houses(), owner, object, rules);
        if best.is_none_or(|(least, _)| cost < least) {
            best = Some((cost, type_id));
        }
    }
    best
}

/// Takes the watchers out of the army: the army's orders, its fights and
/// its count pass them by.
pub(crate) fn mark(view: &mut View, watch: &Watch) {
    for unit in &mut view.own {
        if watch.watchers.contains(&unit.id) {
            unit.kind = Kind::Other;
        }
    }
}

/// Sends each watcher to its post; at its post one that stands idle guards
/// the area there (an attack dog does by itself, `DefaultToGuardArea=`),
/// and its guard scan finds the spies that come near. One out after a spy
/// (holding a target) within `CHASE_CELLS` of its post is left to the
/// chase, and sent back once it ends; one that reaches no cell by its post
/// is left alone.
pub(crate) fn post(
    sim: &Simulation,
    view: &View,
    profiles: &Profiles,
    state: &mut ArmyState,
    orders: &mut Orders<'_>,
    watch: &Watch,
    log: &mut Vec<String>,
) {
    for (&id, &post) in watch.watchers.iter().zip(&watch.posts) {
        let Some(unit) = view.own.iter().find(|unit| unit.id == id) else {
            continue;
        };
        // Where it can stand by the post; none it reaches: left alone.
        let cell = match reach_of(sim, profiles, unit) {
            Some(reach) => match reach_cell(sim, reach, post, 3) {
                Some(cell) => cell,
                None => continue,
            },
            None => post,
        };
        let far = distance_sq(unit.cell, cell);
        // Out after a spy it saw (guarding or on its way to the post);
        // once the chase ends it comes back, as Area Guard brings it back
        // only from past its leash.
        let chasing = far <= CHASE_CELLS * CHASE_CELLS
            && matches!(
                unit.mission,
                Some(MissionType::AreaGuard | MissionType::Attack)
            )
            && sim.entities().attack_target_of(id).is_some();
        let held_here = holds(state, id, cell);
        if !chasing && (far > POST_CELLS * POST_CELLS || (!held_here && far > 4)) {
            orders.watch_move(state, unit, cell);
            if !held_here && super::super::logging_enabled() {
                log.push(format!(
                    "{} {} watches for spies at {:?}",
                    sim.interner().resolve(unit.type_id),
                    id,
                    cell
                ));
            }
        } else if far <= POST_CELLS * POST_CELLS
            && matches!(
                unit.mission,
                None | Some(
                    MissionType::Guard | MissionType::Sleep | MissionType::Stop | MissionType::None
                )
            )
        {
            orders.guard_area(state, unit, cell);
        }
    }
}

impl Orders<'_> {
    /// Area Guard where it stands (a Guard order without a post: the
    /// unit's handler takes its own cell). One back in plain Guard (a Yuri
    /// Clone after its mind control, which does not default to Area Guard)
    /// gets it again once its last Area Guard is `STALE_GUARD` frames old.
    fn guard_area(&mut self, state: &mut ArmyState, unit: &super::Own, cell: (u16, u16)) {
        if state.orders.get(&unit.id).is_some_and(|last| {
            last.kind == GUARD_AREA && self.frame.saturating_sub(last.frame) > STALE_GUARD
        }) {
            state.orders.remove(&unit.id);
        }
        let ids = self.needing(
            state,
            &[unit],
            GUARD_AREA,
            super::cell_key(cell),
            Some(cell),
        );
        self.push(
            ids.into_iter()
                .map(|entity_id| Command::Guard {
                    entity_id,
                    target: None,
                })
                .collect(),
        );
    }
}

#[cfg(all(test, tests_sim_commander))]
#[path = "spy_watch_tests.rs"]
mod tests;
