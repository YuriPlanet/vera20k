//! What the original's frame checksum depends on and the match does not: the
//! order of its display layers and the turret facing of vehicles without a
//! turret. Only a match checked against a CnCNet recording keeps it.

use std::collections::BTreeMap;

use super::{DrawView, entity_sort_key};
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::is_local_anim_id;
use crate::sim::movement::FacingClass;
use crate::sim::world::display_layers::{DisplayLayer, DisplayLayers};
use crate::sim::world::{ObjectSubstrate, Simulation};

/// Ares sorts one of this many parts of the Ground layer per frame.
const SORT_PARTS: usize = 15;
/// `std::sort` leaves a range this short to an insertion sort.
const INSERTION_SORT_MAX: usize = 32;
/// Partitions before `std::sort` gives up on a skewed range. No layer gets
/// near it.
const SORT_DEPTH: u32 = 32;

/// Never saved: a match played from a recording cannot be. A viewer's jumps
/// keep it in memory ([`KeptOriginalOrder`]).
#[derive(Debug, Clone, Default)]
pub(crate) struct OriginalOrder {
    /// `None` until the first frame, which lists what the start of the match
    /// placed.
    ground: Option<Vec<GroundMember>>,
    /// Secondary facings of units whose type has no turret, by stable ID.
    hidden_turrets: BTreeMap<u64, FacingClass>,
}

/// A match's [`OriginalOrder`], if it has one, and the display it refers to,
/// for the replay points of an open viewer.
#[derive(Debug, Clone, Default)]
pub struct KeptOriginalOrder(Option<Box<(OriginalOrder, DisplayLayers)>>);

impl KeptOriginalOrder {
    /// Its size in memory, about.
    pub fn storage(&self) -> usize {
        self.0.as_ref().map_or(0, |kept| {
            let (order, display) = &**kept;
            let ground = order.ground.as_ref().map_or(0, Vec::len);
            ground * size_of::<GroundMember>()
                + order.hidden_turrets.len() * size_of::<(u64, FacingClass)>()
                // Each member with its place, and where it is listed.
                + display.ordered_ids().count() * size_of::<[u64; 4]>()
        })
    }
}

/// One Ground registration. It is stale once the display's own registration
/// is another one, so removals need no notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct GroundMember {
    id: u64,
    submission: u64,
    /// The part of the sort key that does not move: a building type's
    /// adjustment, or a terrain object's whole key.
    fixed_key: i32,
}

impl GroundMember {
    fn registered(&self, display: &DisplayLayers) -> bool {
        display.submission_order(self.id) == Some(self.submission)
    }

    fn key(&self, substrate: &ObjectSubstrate) -> i32 {
        moving_key(substrate, self.id).wrapping_add(self.fixed_key)
    }
}

/// GetYSort without the terms of the object's type.
fn moving_key(substrate: &ObjectSubstrate, id: u64) -> i32 {
    if let Some(entity) = substrate.entities.get(id) {
        entity_sort_key(entity, None)
    } else if let Some(anim) = substrate.anims.get(id) {
        crate::sim::anim_class::anim_display_sort_key(anim, &substrate.entities)
    } else if let Some(system) = substrate.particle_systems.get(id) {
        system.coords().x.wrapping_add(system.coords().y)
    } else {
        0
    }
}

impl OriginalOrder {
    /// `UnitClass::Unlimbo` (`0x00737BBE`) sets the secondary facing of every
    /// unit, with or without a turret.
    pub(crate) fn place_unit(&mut self, id: u64, facing: u16, frame: u32) {
        self.hidden_turrets
            .entry(id)
            .or_insert_with(|| FacingClass::new(0, 0))
            .snap(facing, frame);
    }

    /// A shot refused for its facing turns the secondary facing as well.
    pub(crate) fn unit_turret(&mut self, id: u64, turn_rate: i32) -> Option<&mut FacingClass> {
        let hidden = self.hidden_turrets.get_mut(&id)?;
        hidden.set_rot(turn_rate);
        Some(hidden)
    }

    pub(crate) fn hidden_turret(&self, id: u64, frame: u32) -> u16 {
        self.hidden_turrets
            .get(&id)
            .map_or(0, |hidden| hidden.current(frame))
    }

    /// Every shared display member in the original's order. Its layers close
    /// the gap a removal leaves, where VERA's move their last member into it.
    pub(crate) fn display_ids(&self, display: &DisplayLayers) -> Vec<u64> {
        let mut ids = Vec::new();
        for layer in (0..5).filter_map(DisplayLayer::from_index) {
            if layer == DisplayLayer::GROUND
                && let Some(ground) = &self.ground
            {
                ids.extend(
                    ground
                        .iter()
                        .filter(|member| member.registered(display))
                        .map(|member| member.id),
                );
                continue;
            }
            ids.extend(submitted(display, layer).into_iter().map(|(_, id)| id));
        }
        ids
    }
}

/// `layer`'s shared members in submission order.
fn submitted(display: &DisplayLayers, layer: DisplayLayer) -> Vec<(u64, u64)> {
    let mut members: Vec<_> = display
        .members(layer)
        .iter()
        .filter_map(|&id| Some((display.submission_order(id)?, id)))
        .collect();
    members.sort_unstable();
    members
}

impl ObjectSubstrate {
    /// Inserts `id`, just submitted to Ground, where `0x00551A90` does:
    /// before the first member with a greater key. `fixed_key` is the part of
    /// its key described at [`GroundMember::fixed_key`]. Nothing in a match
    /// that does not keep the original's order.
    pub(crate) fn note_ground_submission(&mut self, id: u64, fixed_key: i32) {
        let Some(mut order) = self.original_order.take() else {
            return;
        };
        if let Some(ground) = &mut order.ground
            && !is_local_anim_id(id)
            && let Some(submission) = self.display.submission_order(id)
        {
            let member = GroundMember {
                id,
                submission,
                fixed_key,
            };
            let key = member.key(self);
            ground.retain(|other| other.id != id);
            let at = ground
                .iter()
                .position(|other| other.registered(&self.display) && other.key(self) > key)
                .unwrap_or(ground.len());
            ground.insert(at, member);
        }
        self.original_order = Some(order);
    }
}

impl Simulation {
    pub fn original_order(&self) -> KeptOriginalOrder {
        let order = self.substrate.original_order.as_deref();
        KeptOriginalOrder(
            order.map(|order| Box::new((order.clone(), self.substrate.display.clone()))),
        )
    }

    /// Goes on with the order of the match this one was restored from.
    /// `false` when that match had other objects.
    pub fn resume_original_order(&mut self, kept: &KeptOriginalOrder) -> bool {
        let Some((order, display)) = kept.0.as_deref() else {
            return true;
        };
        self.substrate.original_order = Some(Box::new(order.clone()));
        self.substrate.display.resume_submissions(display)
    }

    /// The per-frame sort of the Ground layer (`0x0055DBC8`), as Ares changes
    /// it (`0x00551A30`): one of fifteen parts and a quarter of the next.
    pub(in crate::sim::world) fn sort_original_ground(&mut self, rules: &RuleSet) {
        let mut ground = match self
            .substrate
            .original_order
            .get_or_insert_default()
            .ground
            .take()
        {
            Some(ground) => ground,
            None => self.opening_ground(rules),
        };
        let substrate = &self.substrate;
        ground.retain(|member| member.registered(&substrate.display));
        let part = self.session.binary_frame() as usize % SORT_PARTS;
        let window = sort_window(ground.len(), part);
        let mut keyed: Vec<_> = ground[window.clone()]
            .iter()
            .map(|&member| (member.key(substrate), member))
            .collect();
        std_sort(&mut keyed, SORT_DEPTH);
        for (slot, (_, member)) in ground[window].iter_mut().zip(keyed) {
            *slot = member;
        }
        let order = self.substrate.original_order.get_or_insert_default();
        order.ground = Some(ground);
    }

    /// The Ground layer as the start of the match filled it: in the order the
    /// objects were made.
    fn opening_ground(&self, rules: &RuleSet) -> Vec<GroundMember> {
        let view = self.draw_view(Some(rules));
        let mut members: Vec<_> = submitted(&self.substrate.display, DisplayLayer::GROUND)
            .into_iter()
            .map(|(submission, id)| {
                let key = view.key(id).unwrap_or(i32::MIN);
                let member = GroundMember {
                    id,
                    submission,
                    fixed_key: key.wrapping_sub(moving_key(&self.substrate, id)),
                };
                (self.entry_key(&view, id, rules).unwrap_or(key), key, member)
            })
            .collect();
        members.sort_unstable_by_key(|(_, _, member)| member.id);
        insert_in_turn(members)
    }

    /// The key a building's animation was inserted by, when it is not its
    /// present one: its slot replaces the type's adjustment only afterwards.
    fn entry_key(&self, view: &DrawView<'_>, id: u64, rules: &RuleSet) -> Option<i32> {
        let anim = view.anims.get(id)?;
        anim.building_slot()?;
        let coord = crate::sim::anim_class::anim_world_coords(anim, view.entities, None);
        let adjust = self
            .interner
            .anim_type_config(anim.type_id(), rules)
            .map_or(0, |config| config.y_sort_adjust);
        Some(coord.x.wrapping_add(coord.y).wrapping_add(adjust))
    }
}

/// Inserts each `(key on entry, key afterwards, member)` before the first
/// member with a greater key.
fn insert_in_turn<T>(members: Vec<(i32, i32, T)>) -> Vec<T> {
    let mut order: Vec<(i32, T)> = Vec::with_capacity(members.len());
    for (entry, key, member) in members {
        // The keys changed since, so the list need not be sorted.
        let at = order
            .iter()
            .position(|(other, _)| *other > entry)
            .unwrap_or(order.len());
        order.insert(at, (key, member));
    }
    order.into_iter().map(|(_, member)| member).collect()
}

fn sort_window(len: usize, part: usize) -> std::ops::Range<usize> {
    let width = len / SORT_PARTS;
    let end = if part + 1 == SORT_PARTS {
        len
    } else {
        (part + 1) * width + width / 4
    };
    part * width..end
}

/// The order Microsoft's `std::sort` leaves, equal keys included.
fn std_sort<T>(a: &mut [(i32, T)], depth: u32) {
    if a.len() <= INSERTION_SORT_MAX || depth == 0 {
        a.sort_by_key(|(key, _)| *key);
        return;
    }
    let equal = partition(a);
    std_sort(&mut a[..equal.start], depth - 1);
    std_sort(&mut a[equal.end..], depth - 1);
}

/// Splits `a` around a guessed median and returns where the keys equal to it
/// ended up.
fn partition<T>(a: &mut [(i32, T)]) -> std::ops::Range<usize> {
    let end = a.len();
    let mid = end / 2;
    guess_median(a, mid);
    let pivot = a[mid].0;
    let (mut first, mut last) = (mid, mid + 1);
    while first > 0 && a[first - 1].0 == pivot {
        first -= 1;
    }
    while last < end && a[last].0 == pivot {
        last += 1;
    }
    // Everything in `low..first` belongs left of the pivots, everything in
    // `last..high` right of them.
    let (mut low, mut high) = (first, last);
    loop {
        while high < end && a[high].0 >= pivot {
            if a[high].0 == pivot {
                a.swap(last, high);
                last += 1;
            }
            high += 1;
        }
        while low > 0 && a[low - 1].0 <= pivot {
            low -= 1;
            if a[low].0 == pivot {
                first -= 1;
                a.swap(first, low);
            }
        }
        match (low == 0, high == end) {
            (true, true) => return first..last,
            (true, false) => {
                // `last` may be `high`: then this moves one pivot only.
                a.swap(high, first);
                a.swap(high, last);
                first += 1;
                last += 1;
                high += 1;
            }
            (false, true) => {
                low -= 1;
                first -= 1;
                last -= 1;
                a.swap(low, first);
                a.swap(first, last);
            }
            (false, false) => {
                low -= 1;
                a.swap(high, low);
                high += 1;
            }
        }
    }
}

fn guess_median<T>(a: &mut [(i32, T)], mid: usize) {
    let last = a.len() - 1;
    let mut median = |i: usize, j: usize, k: usize| {
        for (x, y) in [(i, j), (j, k), (i, j)] {
            if a[x].0 > a[y].0 {
                a.swap(x, y);
            }
        }
    };
    if last > 40 {
        let step = (last + 1) / 8;
        for at in [step, mid, last - step] {
            median(at - step, at, at + step);
        }
        median(step, mid, last - step);
    } else {
        median(0, mid, last);
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::sim::game_entity::GameEntity;

    /// The numbers `0..keys.len()` as `std::sort` orders them by `keys`.
    fn sorted(keys: impl IntoIterator<Item = i32>) -> Vec<usize> {
        let mut rows: Vec<_> = keys.into_iter().zip(0..).collect();
        std_sort(&mut rows, SORT_DEPTH);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    #[test]
    fn a_short_range_keeps_equal_keys_in_order() {
        assert_eq!(sorted([2, 1, 2, 1]), [1, 3, 0, 2]);
    }

    /// Partitioning turns equal keys around, by hand on 33 rows: the pivot
    /// is row 16.
    #[test]
    fn a_partition_moves_equal_keys_past_each_other() {
        let left = sorted((0..33).map(|row| match row {
            14 => 18,
            15 => 16,
            _ => row,
        }));
        let expected: Vec<usize> = (0..14).chain([16, 15, 17, 14]).chain(18..33).collect();
        assert_eq!(left, expected);
        let right = sorted((0..33).map(|row| match row {
            17 => 16,
            18 => 14,
            _ => row,
        }));
        let expected: Vec<usize> = (0..15).chain([18, 15, 17, 16]).chain(19..33).collect();
        assert_eq!(right, expected);
    }

    /// From 42 rows on the pivot is the median of nine rows, not of three.
    #[test]
    fn the_pivot_comes_from_nine_rows_only_in_a_long_range() {
        for (rows, step, nine) in [(41, 5, false), (42, 5, true), (55, 6, true)] {
            let two = 2 * step;
            let order = sorted((0..rows).map(|row| match row {
                row if row == step => two,
                row if row == two => two - 1,
                _ => row,
            }));
            let two = two as usize;
            let equal = if nine { [two, two - 1] } else { [two - 1, two] };
            let at = order.iter().position(|row| equal.contains(row)).unwrap();
            assert_eq!(order[at..at + 2], equal, "{rows} rows");
        }
    }

    #[test]
    fn every_row_is_kept_and_sorted() {
        let mut rng = crate::sim::rng::SimRng::new(551);
        for case in 0..2000 {
            let rows = case % 160;
            let spread = [3, 20, 200][case % 3];
            let keys: Vec<_> = (0..rows)
                .map(|_| (rng.next_u32() % spread) as i32)
                .collect();
            let mut order = sorted(keys.iter().copied());
            assert!(order.is_sorted_by_key(|&row| keys[row]), "case {case}");
            order.sort_unstable();
            assert!(order.into_iter().eq(0..rows));
        }
    }

    #[test]
    fn a_frame_sorts_one_part_and_a_quarter_of_the_next() {
        assert_eq!(sort_window(151, 1), 10..22);
        assert_eq!(sort_window(151, 14), 140..151);
        // A layer shorter than fifteen waits for the last part.
        assert_eq!(sort_window(2, 13), 0..0);
        assert_eq!(sort_window(2, 14), 0..2);
    }

    #[test]
    fn the_start_inserts_by_the_key_an_animation_had_before_its_slot() {
        let rows = vec![
            (356, 356, 'a'),
            (100, 100, 'b'),
            (100, 100, 'c'),
            (100, 462, 'd'),
            (100, 462, 'e'),
        ];
        assert_eq!(insert_in_turn(rows), ['b', 'c', 'e', 'd', 'a']);
    }

    fn unit_at(sim: &mut Simulation, id: u64, rx: u16) {
        let entity = GameEntity::test_default(id, "MTNK", "Americans", rx, 5);
        sim.substrate.entities.insert(entity);
    }

    fn ground(sim: &Simulation) -> Vec<u64> {
        let order = sim.substrate.original_order.as_ref().unwrap();
        order.display_ids(&sim.substrate.display)
    }

    /// `0x00551A90` puts a member behind the ones with its key, wherever it
    /// was before; the match's own list only appends.
    #[test]
    fn a_submission_goes_behind_equal_keys() {
        let mut sim = Simulation::new();
        for (id, rx) in [(1, 9), (2, 5), (3, 5), (4, 7)] {
            unit_at(&mut sim, id, rx);
        }
        let rules = RuleSet::empty_for_test();
        sim.sort_original_ground(rules);
        let submit = |sim: &mut Simulation, id| {
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        };
        for id in [1, 2, 3, 4] {
            submit(&mut sim, id);
        }
        assert_eq!(ground(&sim), [2, 3, 4, 1]);
        submit(&mut sim, 2);
        assert_eq!(ground(&sim), [3, 2, 4, 1]);
        // A removal needs no notice, and a new place comes with the return.
        assert!(sim.substrate.display.remove(3));
        assert_eq!(ground(&sim), [2, 4, 1]);
        submit(&mut sim, 3);
        assert_eq!(ground(&sim), [2, 3, 4, 1]);
        let own = sim.substrate.display.members(DisplayLayer::GROUND);
        assert_ne!(own, ground(&sim));
    }

    /// The members move between two sorts, and only the sort notices.
    #[test]
    fn the_layer_is_sorted_by_present_keys_in_its_turn() {
        let mut sim = Simulation::new();
        for (id, rx) in [(1, 9), (2, 5)] {
            unit_at(&mut sim, id, rx);
            Simulation::submit_object_display(&mut sim.substrate, id, DisplayLayer::GROUND);
        }
        let rules = RuleSet::empty_for_test();
        sim.sort_original_ground(rules);
        assert_eq!(ground(&sim), [2, 1], "the start of the match");
        sim.substrate.entities.remove(2);
        unit_at(&mut sim, 2, 12);
        for frame in 1..15 {
            assert_eq!(ground(&sim), [2, 1], "frame {frame}");
            sim.session.set_binary_frame_for_test(frame);
            sim.sort_original_ground(rules);
        }
        assert_eq!(ground(&sim), [1, 2]);
    }

    #[test]
    fn the_other_layers_close_the_gap_of_a_removal() {
        let mut sim = Simulation::new();
        sim.substrate.original_order = Some(Default::default());
        for (layer, base) in [
            (DisplayLayer::SURFACE, 0),
            (DisplayLayer::AIR, 20),
            (DisplayLayer::TOP, 30),
        ] {
            for id in [1, 9, 3, 7] {
                assert!(sim.substrate.display.submit(base + id, Some(layer)));
            }
            assert!(sim.substrate.display.remove(base + 1));
        }
        assert_eq!(ground(&sim), [9, 3, 7, 29, 23, 27, 39, 33, 37]);
        let own: Vec<_> = sim.substrate.display.ordered_ids().copied().collect();
        assert_eq!(own, [7, 9, 3, 27, 29, 23, 37, 39, 33]);
    }

    #[test]
    fn a_vehicle_without_a_turret_keeps_the_facing_it_was_placed_with() {
        let mut order = OriginalOrder::default();
        assert!(order.unit_turret(1, 4).is_none(), "never placed");
        order.place_unit(1, 0x4000, 0);
        assert_eq!(order.hidden_turret(1, 1), 0x4000);
        order.unit_turret(1, 4).unwrap().set(0x8000, 1);
        assert_eq!(order.hidden_turret(1, 1), 0x4000);
        assert_eq!(order.hidden_turret(1, 100), 0x8000);
    }

    /// Only a match with a recording's rules keeps any of this.
    #[test]
    fn a_placed_vehicle_is_noted_only_for_a_recording() {
        use crate::rules::cncnet_client::CncnetClient;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::recording_rules::RecordingRules;
        let ini =
            IniFile::from_str("[VehicleTypes]\n0=AMCV\n[AMCV]\nStrength=100\nSpeed=4\nTurret=no\n");
        for recorded in [false, true] {
            let mut rules = RuleSet::from_ini(&ini).unwrap();
            rules.set_recording_for_test(
                recorded.then_some(RecordingRules::new(CncnetClient::V9_5_4)),
            );
            let mut sim = Simulation::new();
            let id = sim
                .spawn_object("AMCV", "Americans", 5, 5, 64, &rules)
                .expect("the vehicle is placed");
            let entity = sim.substrate.entities.get(id).unwrap();
            assert_eq!(entity.category(), EntityCategory::Unit);
            assert!(entity.barrel_facing.is_none());
            let noted = sim.substrate.original_order.as_ref();
            assert_eq!(
                noted.map(|order| order.hidden_turret(id, 1)),
                recorded.then_some(0x4000)
            );
        }
    }
}
