//! VERA AI's commander: the Brutal VERA AI player's own mind
//! (docs/en/vera-ai.md).
//!
//! VERA improvement, only for a computer house whose VERA AI `Brain=` is
//! nonzero at its difficulty ([`HouseState::plays_commander`]); Original AI,
//! humans, campaigns and the other VERA AI difficulties never run it. Such a
//! house skips the match's global AI teams: every `ThinkFrames=` frames the
//! commander reads the match as the house sees it ([`view`]), weighs its
//! army against the enemy's ([`model`]), plans what its factories build
//! ([`production`]) and leads its army ([`army`]). Its base builds as VERA
//! AI's base planner has it, but where no land path leads to the enemy the
//! commander moves a naval yard, then a radar and a battle lab, ahead in the
//! plan, each once its player could build it.
//!
//! Its orders are player commands from the house itself
//! (`CommandSender::HouseOrder`), given after the frame's player and module
//! commands ([`Simulation::apply_house_order_groups`]), so they pass the
//! checks a player's would. Its state is saved with the house and hashed,
//! so every machine of a match and every loaded game thinks alike. It uses
//! the existing computer economy and production speed. Its reasoning goes to
//! the `vera_ai` log target.
//!
//! Where two choices are about equally good (the target, the way there,
//! when to set out, where to gather, which unit to build) it rolls between
//! them ([`Dice`]), so no two matches play the same; a clearly better
//! choice always wins.
//!
//! [`HouseState::plays_commander`]: crate::sim::house_state::HouseState::plays_commander

mod army;
mod groups;
pub(crate) mod model;
mod production;
mod route;
mod view;

use serde::{Deserialize, Serialize};

use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::command::CommandEnvelope;
use crate::sim::ext_modules::module_claims;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) use production::{Plan, player_can_build};

/// A wanted building whose node failed to find a site this often is no
/// longer moved ahead in the base plan, until its next try comes: every
/// `SITE_RETRY_FRAMES` the failures of the refineries, naval yard, radar and
/// battle lab it may want are forgiven, since a site blocked by units or
/// buildings now may be free then.
pub(crate) const FAILED_SITES: i32 = 2;
const SITE_RETRY_FRAMES: u32 = 3000;
/// How near the straight way from its base to the enemy's a broken
/// bridge's hut stands for an engineer to mend it (`MendWays=`), in cells.
const MEND_WAY_CELLS: i32 = 12;
/// The engineers it may have before it builds none for its repair carriers
/// (`FillCarriers=`).
const REPAIR_ENGINEERS_MOST: usize = 3;

/// The commander's dice for one think, from one draw of the match's
/// synchronized RNG ([`Simulation::run_vera_commanders`]), so every machine
/// of a match, a replay and a loaded game roll alike. They choose only
/// between options about equally good.
pub(crate) struct Dice(u64);

impl Dice {
    fn new(roll: u32) -> Self {
        Self(u64::from(roll))
    }

    /// The next number (SplitMix64 over the think's draw).
    pub(crate) fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        (z ^ (z >> 31)) as u32
    }
}

/// The commander's memory and plans, saved with its house.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CommanderState {
    next_think: u32,
    army: army::ArmyState,
    memory: view::Memory,
    plan: Plan,
    last_report: u32,
    /// The building it wants next, a BuildingType index.
    #[serde(default)]
    wanted_building: Option<i32>,
    /// The frame its wanted buildings' failed sites are next forgiven.
    #[serde(default)]
    site_retry_frame: u32,
}

impl CommanderState {
    #[cfg(test)]
    pub(crate) fn plan_mut_for_test(&mut self) -> &mut Plan {
        &mut self.plan
    }

    #[cfg(test)]
    pub(crate) fn set_wanted_building_for_test(&mut self, building: Option<i32>) {
        self.wanted_building = building;
    }

    /// What its factories build next.
    pub(crate) fn plan(&self) -> &Plan {
        &self.plan
    }

    /// The building the commander wants moved ahead in the base plan, if any.
    pub(crate) fn wanted_building(&self) -> Option<i32> {
        self.wanted_building
    }

    /// A commander seated at `frame` in house `array_index` first thinks
    /// that many frames later, wrapping at `think_frames`. A match's houses
    /// then spread their thinks over the frames instead of every commander
    /// thinking on the same one, as `HouseState::team_phase` spreads the
    /// first team checks.
    pub(crate) fn delay_first_think(&mut self, frame: i32, array_index: i32, think_frames: i32) {
        let phase = array_index.rem_euclid(think_frames.max(1));
        self.next_think = u32::try_from(frame.saturating_add(phase)).unwrap_or(0);
    }

    /// The frame it thinks next.
    #[cfg(test)]
    pub(crate) fn next_think_for_test(&self) -> u32 {
        self.next_think
    }
}

/// The commanders' profile table ([`model::Profiles`]), kept between thinks.
/// A table answers from its rules and from which of their objects the
/// interner names, so one stands while the rules and the interner are the
/// same ([`RuleSet::serial`], [`StringInterner::serial`]) and the interner
/// names no further object; a weapon's or an anim's name interned during
/// play keeps it. Never saved or hashed. A copy of the world starts without
/// one.
#[derive(Default)]
pub(crate) struct ProfilesCache {
    kept: Option<KeptProfiles>,
    #[cfg(test)]
    builds: usize,
}

impl Clone for ProfilesCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// A profile table and what it was built from.
struct KeptProfiles {
    table: model::Profiles,
    rules: u64,
    interner: u64,
    /// How many names the interner held when the table was last checked.
    names: usize,
    /// How many of the rules' objects the interner named then.
    objects: usize,
}

/// How many of `rules`' objects `interner` names: the ones
/// [`model::Profiles::new`] profiles. An interner only ever adds names, so
/// for the same rules and interner an equal count means the same objects.
fn named_objects(interner: &StringInterner, rules: &RuleSet) -> usize {
    rules
        .all_objects()
        .filter(|object| interner.get(&object.id).is_some())
        .count()
}

impl ProfilesCache {
    /// The table for `rules` and `interner`: the kept one while it answers
    /// for them, else a new one.
    fn take(&mut self, interner: &StringInterner, rules: &RuleSet) -> KeptProfiles {
        if let Some(mut kept) = self.kept.take()
            && kept.rules == rules.serial()
            && kept.interner == interner.serial()
            && (kept.names == interner.len() || kept.objects == named_objects(interner, rules))
        {
            kept.names = interner.len();
            return kept;
        }
        #[cfg(test)]
        {
            self.builds += 1;
        }
        KeptProfiles {
            table: model::Profiles::new(interner, rules),
            rules: rules.serial(),
            interner: interner.serial(),
            names: interner.len(),
            objects: named_objects(interner, rules),
        }
    }

    fn keep(&mut self, kept: KeptProfiles) {
        self.kept = Some(kept);
    }

    /// How many tables were built.
    #[cfg(test)]
    pub(crate) fn builds_for_test(&self) -> usize {
        self.builds
    }
}

/// An enemy object's terminal death that active VERA AI commanders can
/// fairly see as itself on a cell they know ([`kill_seen_by_commanders`]).
/// Each of them credits it if one of its objects has the cell in sight, or
/// its un-gapped Spy Satellite shows it ([`credit_witnessed_kills`]).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct WitnessedKill {
    victim: u64,
    cell: (u16, u16),
    cost: i64,
    building: bool,
    /// The commanders that see the death, in house order.
    witnesses: Vec<InternedId>,
    /// How many commander objects had fallen in the pass when it died
    /// ([`KillWitnesses::fall`]); those that fell after it saw it.
    fallen_before: usize,
}

/// An active commander's object with a `Sight=` that died in the object
/// pass, where it fell: it saw the deaths the pass kept before its own.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct FallenSight {
    owner: InternedId,
    cell: (u16, u16),
    sight: i32,
}

/// The deaths the live object pass leaves for its end (VERA-only,
/// sim-scale). A commander credits a death that one of its objects has in
/// sight; asking that as each death happened walked every object of the
/// match once per death. The pass asks for all of its deaths together as it
/// ends, in one walk, from where the objects then stand
/// (`Simulation::advance_live_object_pass`), and from where the commanders'
/// objects that died in the pass after a death fell. Who saw the dead object
/// as itself is still decided as it dies. Outside the pass a death is
/// credited as it happens. Never saved or hashed: the pass ends with none.
#[derive(Debug, Clone, Default)]
pub(crate) struct KillWitnesses {
    batching: bool,
    kills: Vec<WitnessedKill>,
    fallen: Vec<FallenSight>,
}

impl KillWitnesses {
    /// Keep the deaths from here until [`Self::take`].
    pub(crate) fn begin(&mut self) {
        debug_assert!(
            !self.batching && self.kills.is_empty() && self.fallen.is_empty(),
            "one pass keeps deaths at a time"
        );
        self.batching = true;
    }

    /// Stop keeping deaths, and hand over those kept and the commanders'
    /// objects that fell among them.
    pub(crate) fn take(&mut self) -> (Vec<WitnessedKill>, Vec<FallenSight>) {
        self.batching = false;
        (
            std::mem::take(&mut self.kills),
            std::mem::take(&mut self.fallen),
        )
    }

    /// Keep `kill` for the end of the pass, or hand it back outside one.
    pub(crate) fn keep(&mut self, mut kill: WitnessedKill) -> Option<WitnessedKill> {
        if !self.batching {
            return Some(kill);
        }
        kill.fallen_before = self.fallen.len();
        self.kills.push(kill);
        None
    }

    /// Inside the pass, keep where `victim` falls if it is an active
    /// commander's object outside limbo with a `Sight=`: it saw the deaths
    /// kept before its own, though the pass's end no longer finds it.
    pub(crate) fn fall(
        &mut self,
        entities: &crate::sim::entity_store::EntityStore,
        interner: &crate::sim::intern::StringInterner,
        houses: &crate::sim::houses::Houses,
        rules: &RuleSet,
        victim: u64,
    ) {
        if !self.batching {
            return;
        }
        let Some(victim) = entities.get(victim) else {
            return;
        };
        let owner = victim.owner();
        if victim.in_limbo()
            || !houses
                .get(&owner)
                .is_some_and(|house| !house.is_defeated() && house.plays_commander())
        {
            return;
        }
        let sight = interner
            .object_type(victim.type_ref(), rules)
            .map_or(0, |ty| ty.sight.max(0));
        if sight > 0 {
            self.fallen.push(FallenSight {
                owner,
                cell: (victim.position.rx(), victim.position.ry()),
                sight,
            });
        }
    }
}

/// An enemy object's actual terminal death, at the moment it occurs, as the
/// active VERA AI commanders that can fairly see it see it (cloak, submerge
/// and disguise respected): none for Original AI, VERA Normal/Easy, sales,
/// morphs (`MCV`/`SMIN`), or mind-control owner changes.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs so record_kill does not hand the whole Simulation"
)]
pub(crate) fn kill_seen_by_commanders(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    session: &crate::sim::scenario_session::ScenarioSession,
    fog: &crate::sim::vision::FogState,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    victim_id: u64,
) -> Option<WitnessedKill> {
    use crate::map::entities::EntityCategory;

    let commanders: Vec<InternedId> = houses
        .order()
        .iter()
        .copied()
        .filter(|id| {
            houses
                .get(id)
                .is_some_and(|house| !house.is_defeated() && house.plays_commander())
        })
        .collect();
    if commanders.is_empty() {
        return None;
    }
    let victim = entities.get(victim_id)?;
    if victim.in_limbo()
        || victim.tracking_facts().dont_score()
        || (victim.category() == EntityCategory::Structure && victim.building_loss_index() == -1)
    {
        return None;
    }
    let victim_ty = interner.object_type(victim.type_ref(), rules)?;
    if victim_ty.insignificant || victim_ty.wall {
        return None;
    }
    let cost = i64::from(victim_ty.cost.max(0));
    if cost <= 0 {
        return None;
    }
    let victim_owner = victim.owner();
    if houses
        .get(&victim_owner)
        .is_none_or(|house| house.multiplay_passive())
    {
        return None;
    }
    // The commanders that may witness the death: enemies of its owner that
    // see its cell and see it as itself. Nothing below writes what these
    // read: a witness changes only its own memory and army.
    let witnesses: Vec<InternedId> = commanders
        .into_iter()
        .filter(|&owner| {
            victim_owner != owner
                && !house_alliances.is_allied(interner, owner, victim_owner)
                && crate::sim::world::object_visible_on_known_cell(
                    interner,
                    session,
                    fog,
                    house_alliances,
                    victim,
                    rules,
                    owner,
                )
                && !victim.is_disguised_to(owner, Some(fog), Some(house_alliances), interner)
        })
        .collect();
    (!witnesses.is_empty()).then(|| WitnessedKill {
        victim: victim_id,
        cell: (victim.position.rx(), victim.position.ry()),
        cost,
        building: victim.category() == EntityCategory::Structure,
        witnesses,
        fallen_before: 0,
    })
}

/// Each witness of each of `kills`, in order, credits the death when one of
/// its live objects outside limbo has the cell within its `Sight=`, or one
/// of its `fallen` that fell after the death had it within its own, or,
/// with fog of war off, its Spy Satellite shows the cell outside an enemy's
/// gap. A credited death leaves its memory, counts as destroyed, and moves
/// its advancing wave's progress on when it fell near the wave.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs so record_kill does not hand the whole Simulation"
)]
pub(crate) fn credit_witnessed_kills(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    house_alliances: &crate::sim::house_diplomacy::HouseAlliances,
    session: &crate::sim::scenario_session::ScenarioSession,
    houses: &mut crate::sim::houses::Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    power_states: &crate::sim::power_system::PowerStates,
    rules: &RuleSet,
    kills: &[WitnessedKill],
    fallen: &[FallenSight],
) {
    use crate::map::entities::EntityCategory;

    let frame = session.binary_frame();
    let fog_of_war = session.game_options().fog_of_war;
    // One death asks one walk of the witnesses' objects; several share one
    // walk and its buckets ([`SightIndex`]).
    let index = match kills {
        [] => return,
        [_] => None,
        _ => Some(SightIndex::of(entities, interner, rules, kills)),
    };
    for kill in kills {
        let death_cell = kill.cell;
        let unit_sees = match &index {
            Some(index) => kill
                .witnesses
                .iter()
                .map(|&owner| index.sees(owner, death_cell))
                .collect(),
            None => witnesses_with_sight(entities, interner, rules, &kill.witnesses, death_cell),
        };
        let fell_after = fallen.get(kill.fallen_before..).unwrap_or_default();
        for (&owner, &unit_sees) in kill.witnesses.iter().zip(&unit_sees) {
            let unit_sees = unit_sees
                || fell_after.iter().any(|source| {
                    source.owner == owner
                        && model::distance_sq(source.cell, death_cell)
                            <= source.sight * source.sight
                });
            // Without an object of its own that sees the death, a commander
            // still sees it by its spy satellite, which shows the map when
            // fog of war is off, unless an enemy's gap covers the cell.
            let satellite = !fog_of_war
                && houses
                    .get(&owner)
                    .is_some_and(|house| house.spy_sat_active());
            if !unit_sees
                && (!satellite
                    || entities.values().any(|entity| {
                        entity.is_alive()
                            && !entity.in_limbo()
                            && entity.owner() != owner
                            && entity.category() == EntityCategory::Structure
                            && crate::sim::world::hostile_gap_for_viewer(
                                entities,
                                interner,
                                house_alliances,
                                power_states,
                                resolved_terrain,
                                frame,
                                entity,
                                owner,
                                rules,
                            )
                            .is_some_and(|gap| {
                                gap.covers(i32::from(death_cell.0), i32::from(death_cell.1))
                            })
                    }))
            {
                continue;
            }
            let near_wave = houses
                .get(&owner)
                .and_then(|house| house.vera_commander())
                .is_some_and(|commander| {
                    commander.army.mode == army::Mode::Advance && {
                        let (mut sx, mut sy, mut n) = (0i64, 0i64, 0i64);
                        for &id in &commander.army.wave {
                            if let Some(unit) = entities.get(id)
                                && unit.is_alive()
                                && !unit.in_limbo()
                                && unit.owner() == owner
                            {
                                sx += i64::from(unit.position.rx());
                                sy += i64::from(unit.position.ry());
                                n += 1;
                            }
                        }
                        n > 0 && {
                            let center = ((sx / n) as u16, (sy / n) as u16);
                            model::distance_sq(death_cell, center)
                                <= army::PROGRESS_CELLS * army::PROGRESS_CELLS
                        }
                    }
                });
            if let Some(commander) = houses
                .get_mut(&owner)
                .and_then(|house| house.vera_commander_mut())
            {
                commander.memory.objects.remove(&kill.victim);
                commander.memory.destroyed += kill.cost;
                if !kill.building {
                    commander.memory.destroyed_units += kill.cost;
                }
                if near_wave {
                    commander.army.progress_frame = frame;
                    commander.army.progress_destroyed = commander.memory.destroyed;
                }
            }
        }
    }
}

/// Where the witnesses of several deaths have objects that see, from one
/// walk of their objects: each witness's live objects outside limbo with a
/// `Sight=`, in buckets of [`SightIndex::BUCKET`] cells a side. A cell asks
/// the witness's sources in its own bucket and the eight around it, and its
/// sources that see further than a bucket's side one by one, so it answers
/// as a walk of the witness's objects does.
struct SightIndex {
    /// The witnesses, sorted, each with its buckets (`rows[by][bx]`) and its
    /// far-seeing sources.
    owners: Vec<(InternedId, SightBuckets)>,
}

#[derive(Default)]
struct SightBuckets {
    rows: Vec<Vec<Vec<((u16, u16), i32)>>>,
    far: Vec<((u16, u16), i32)>,
}

impl SightIndex {
    const BUCKET: u16 = 16;

    fn of(
        entities: &crate::sim::entity_store::EntityStore,
        interner: &crate::sim::intern::StringInterner,
        rules: &RuleSet,
        kills: &[WitnessedKill],
    ) -> Self {
        let mut owners: Vec<InternedId> = kills
            .iter()
            .flat_map(|kill| kill.witnesses.iter().copied())
            .collect();
        owners.sort_unstable();
        owners.dedup();
        let position = |owner: InternedId| owners.binary_search(&owner).ok();
        let sources = entities.par_filter_map_of_owners(
            |owner| position(owner).is_some(),
            |_, entity| {
                if !entity.is_alive() || entity.in_limbo() {
                    return None;
                }
                let sight = interner
                    .object_type(entity.type_ref(), rules)
                    .map_or(0, |ty| ty.sight.max(0));
                if sight <= 0 {
                    return None;
                }
                Some((
                    position(entity.owner())?,
                    (entity.position.rx(), entity.position.ry()),
                    sight,
                ))
            },
        );
        let mut buckets: Vec<SightBuckets> = std::iter::repeat_with(SightBuckets::default)
            .take(owners.len())
            .collect();
        for (owner, cell, sight) in sources {
            let buckets = &mut buckets[owner];
            if sight > i32::from(Self::BUCKET) {
                buckets.far.push((cell, sight));
                continue;
            }
            let (bx, by) = (
                usize::from(cell.0 / Self::BUCKET),
                usize::from(cell.1 / Self::BUCKET),
            );
            if buckets.rows.len() <= by {
                buckets.rows.resize_with(by + 1, Vec::new);
            }
            let row = &mut buckets.rows[by];
            if row.len() <= bx {
                row.resize_with(bx + 1, Vec::new);
            }
            row[bx].push((cell, sight));
        }
        Self {
            owners: owners.into_iter().zip(buckets).collect(),
        }
    }

    /// Whether one of `owner`'s sources has `cell` within its sight.
    fn sees(&self, owner: InternedId, cell: (u16, u16)) -> bool {
        let Ok(found) = self
            .owners
            .binary_search_by_key(&owner, |&(owner, _)| owner)
        else {
            return false;
        };
        let buckets = &self.owners[found].1;
        let reaches = |&(source, sight): &((u16, u16), i32)| {
            model::distance_sq(source, cell) <= sight * sight
        };
        let (bx, by) = (
            usize::from(cell.0 / Self::BUCKET),
            usize::from(cell.1 / Self::BUCKET),
        );
        buckets
            .rows
            .iter()
            .take(by + 2)
            .skip(by.saturating_sub(1))
            .any(|row| {
                row.iter()
                    .take(bx + 2)
                    .skip(bx.saturating_sub(1))
                    .flatten()
                    .any(reaches)
            })
            || buckets.far.iter().any(reaches)
    }
}

/// For each of `witnesses`, in its order, whether it has a live object
/// outside limbo whose `Sight=` reaches `death_cell`.
///
/// One walk of the objects answers every witness, and the worker pool shares
/// it (VERA-only, sim-scale; answers unchanged): a kill in the scale battle
/// has some 27 witnesses, a walk of its 23,000 objects for each of them took
/// a quarter of the simulation thread's frame, and one walk on that thread
/// alone still took a twelfth. Whether a witness sees does not depend on
/// which of its objects is found first, so neither does the answer.
fn witnesses_with_sight(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    witnesses: &[InternedId],
    death_cell: (u16, u16),
) -> Vec<bool> {
    let mut by_owner: Vec<(InternedId, usize)> = witnesses
        .iter()
        .enumerate()
        .map(|(index, &owner)| (owner, index))
        .collect();
    by_owner.sort_unstable();
    debug_assert!(
        by_owner.windows(2).all(|pair| pair[0].0 != pair[1].0),
        "a house witnesses a death once"
    );
    let witness = |owner: InternedId| {
        by_owner
            .binary_search_by_key(&owner, |&(owner, _)| owner)
            .ok()
            .map(|found| by_owner[found].1)
    };
    let seeing = entities.par_filter_map_of_owners(
        |owner| witness(owner).is_some(),
        |_, entity| {
            if !entity.is_alive() || entity.in_limbo() {
                return None;
            }
            let sight = interner
                .object_type(entity.type_ref(), rules)
                .map_or(0, |ty| ty.sight.max(0));
            let reaches = sight > 0
                && model::distance_sq((entity.position.rx(), entity.position.ry()), death_cell)
                    <= sight * sight;
            reaches.then(|| witness(entity.owner())).flatten()
        },
    );
    let mut sees = vec![false; witnesses.len()];
    for index in seeing {
        sees[index] = true;
    }
    sees
}

impl Simulation {
    /// Every VERA AI commander due this frame thinks and gives its orders.
    /// Returns whether an order spawned an object.
    pub(crate) fn run_vera_commanders(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let frame = self.session.binary_frame();
        let due: Vec<_> = self
            .houses
            .order()
            .iter()
            .filter_map(|&owner| {
                let house = self.houses.get(&owner)?;
                if house.is_defeated()
                    || !house.plays_commander()
                    || house.vera_commander()?.next_think > frame
                {
                    return None;
                }
                let forces = !module_claims(
                    &self.houses,
                    &self.ext_modules,
                    owner,
                    vera20k_wasm_ext::DOMAIN_FORCES,
                );
                let production = !module_claims(
                    &self.houses,
                    &self.ext_modules,
                    owner,
                    vera20k_wasm_ext::DOMAIN_PRODUCTION,
                );
                (forces || production).then_some((owner, forces, production))
            })
            .collect();
        if due.is_empty() {
            return false;
        }
        let mut profiles = self.commander_profiles.take(&self.interner, rules);
        let mut spawned = false;
        for (owner, forces, production) in due {
            let (tuning, reopen_naval) = {
                let Some(house) = self.houses.get(&owner) else {
                    continue;
                };
                let tuning = house
                    .ai_rules(rules)
                    .vera_brain_tuning()
                    .cloned()
                    .unwrap_or_default();
                let reopen_naval = production
                    && tuning.expand_bases
                    && !house.ai_production().naval_allowed()
                    && army::expand::yard_can_build_naval(self, rules, owner);
                (tuning, reopen_naval)
            };
            if reopen_naval {
                if let Some(house) = self.houses.get_mut(&owner) {
                    house.ai_production_mut().allow_naval();
                }
                self.forgive_failed_sites(rules, owner, tuning.smart_macro, tuning.multi_tactics);
            }
            let Some(house) = self.houses.get_mut(&owner) else {
                continue;
            };
            profiles.table.focus_fire = tuning.focus_fire;
            let Some(saved) = house.vera_commander_mut() else {
                continue;
            };
            let mut state = std::mem::take(saved);
            // One draw of the match's RNG for the think's choices.
            let dice = Dice::new(self.scenario_rng.next_u32());
            let groups = think(
                self,
                rules,
                &profiles.table,
                &tuning,
                owner,
                &mut state,
                dice,
                forces,
            );
            state.next_think = frame.saturating_add(tuning.think_frames.max(1) as u32);
            let wanted = state.wanted_building;
            let forgive = frame >= state.site_retry_frame;
            if forgive {
                state.site_retry_frame = frame.saturating_add(SITE_RETRY_FRAMES);
            }
            if let Some(saved) = self
                .houses
                .get_mut(&owner)
                .and_then(|house| house.vera_commander_mut())
            {
                *saved = state;
            }
            if production && forgive {
                self.forgive_failed_sites(rules, owner, tuning.smart_macro, tuning.multi_tactics);
            }
            if production && let Some(wanted) = wanted {
                self.move_building_ahead(rules, owner, wanted);
            }
            if !groups.is_empty() {
                spawned |= self.apply_house_order_groups(groups, rules, effects);
            }
        }
        self.commander_profiles.keep(profiles);
        spawned
    }

    /// `owner`'s unbuilt refineries, naval yards, radars and battle labs (plus
    /// war factories and economy multipliers under `SmartMacro=`, and tactical
    /// superweapons/airfields under `MultiTactics=`) that failed to find a site
    /// `FAILED_SITES` times start counting again.
    fn forgive_failed_sites(
        &mut self,
        rules: &RuleSet,
        owner: InternedId,
        smart_macro: bool,
        multi_tactics: bool,
    ) {
        let mut wanted: Vec<i32> = [
            &rules.build_refinery_types,
            &rules.shipyard_types,
            &rules.build_radar_types,
            &rules.build_tech_types,
        ]
        .into_iter()
        .flatten()
        .filter_map(|name| rules.object(name))
        .map(|ty| ty.base_plan_type_index)
        .collect();
        if smart_macro {
            for name in &rules.build_weapons_types {
                if let Some(ty) = rules.object(name) {
                    wanted.push(ty.base_plan_type_index);
                }
            }
            for id in rules.type_array_ids(crate::rules::object_type::ObjectCategory::Building) {
                if let Some(ty) = rules
                    .object_in_category(crate::rules::object_type::ObjectCategory::Building, id)
                    && (ty.ore_purifier || ty.factory_plant)
                {
                    wanted.push(ty.base_plan_type_index);
                }
            }
        }
        if multi_tactics {
            for id in rules.type_array_ids(crate::rules::object_type::ObjectCategory::Building) {
                let Some(ty) = rules
                    .object_in_category(crate::rules::object_type::ObjectCategory::Building, id)
                else {
                    continue;
                };
                // Offensive superweapons (`YAPPET`/`NAMISL`/`GAWEAT`) are
                // intentionally omitted here: on cramped maps, periodically
                // forgiving 4x4 placement failures causes repeated build/cancel
                // loops that clog the Construction Yard queue and block extra
                // War Factories.
                if is_tactical_superweapon_building(rules, ty)
                    || ty.factory_type() == Some(crate::rules::object_type::FactoryType::AircraftType)
                {
                    wanted.push(ty.base_plan_type_index);
                }
            }
        }
        if let Some(house) = self.houses.get_mut(&owner) {
            house
                .base_plan_mut()
                .forgive_failed_sites(FAILED_SITES, |index| wanted.contains(&index));
        }
    }

    /// `owner`'s base plan builds a `wanted` BuildingType next: its first
    /// node of that type not standing moves ahead of the first open node, or
    /// a new one goes there.
    fn move_building_ahead(&mut self, rules: &RuleSet, owner: InternedId, wanted: i32) {
        let substrate = &self.substrate;
        let Some(house) = self.houses.get_mut(&owner) else {
            return;
        };
        if rules.building_type_at(wanted).is_some_and(|ty| ty.naval)
            && !house.ai_production().naval_allowed()
        {
            return;
        }
        let stands = |node: &crate::sim::base_plan::BasePlanNode| {
            crate::sim::ai_base_building::node_building(substrate, owner, node).is_some()
        };
        let nodes = house.base_plan().nodes();
        // A building that twice found no place to stand waits its turn.
        if nodes
            .iter()
            .any(|node| node.type_or_control == wanted && node.retry_count >= FAILED_SITES)
        {
            return;
        }
        let Some(open) = nodes.iter().position(|node| !node.filled && !stands(node)) else {
            return;
        };
        let at = nodes
            .iter()
            .enumerate()
            .skip(open)
            .find(|(_, node)| node.type_or_control == wanted && !stands(node))
            .map(|(index, _)| index);
        match at {
            Some(at) if at == open => {}
            Some(at) => house.base_plan_mut().move_ahead(at, open),
            None => house.base_plan_mut().insert(
                open,
                crate::sim::base_plan::BasePlanNode {
                    type_or_control: wanted,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            ),
        }
    }
}

/// One think of `owner`'s commander: reads, remembers, plans and orders.
fn think(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &model::Profiles,
    tuning: &BrainTuning,
    owner: InternedId,
    state: &mut CommanderState,
    mut dice: Dice,
    controls_forces: bool,
) -> Vec<Vec<CommandEnvelope>> {
    let Some(view) = view::View::read_with_memory(
        sim,
        rules,
        profiles,
        owner,
        tuning.rate_garrisons,
        tuning.multi_tactics,
        Some(&state.memory),
    ) else {
        return Vec::new();
    };
    let unexplored_before = view
        .starts
        .iter()
        .skip(1)
        .filter(|&&cell| !state.memory.start_seen(cell))
        .count();
    let mut destroyed_at = Vec::new();
    let forgotten = view.remember(
        sim,
        profiles,
        &mut state.memory,
        tuning.memory_frames,
        &mut destroyed_at,
    );
    let frame = view.frame;
    let mut log = Vec::new();
    for (type_id, cell) in forgotten {
        log.push(format!(
            "{} at {:?} is gone",
            sim.interner.resolve(type_id),
            cell
        ));
    }
    let unexplored: Vec<(u16, u16)> = view
        .starts
        .iter()
        .skip(1)
        .copied()
        .filter(|&cell| !state.memory.start_seen(cell))
        .collect();
    if frame < tuning.think_frames.max(1) as u32 || unexplored_before != unexplored.len() {
        log.push(format!(
            "start places {:?}, not yet seen {:?}",
            view.starts, unexplored
        ));
    }
    let mut orders = army::Orders::new(owner, sim.session.tick(), frame)
        .with_commander_control(tuning.commander_control);
    if controls_forces {
        army::think(
            sim,
            rules,
            &view,
            &state.memory,
            profiles,
            tuning,
            &mut state.army,
            &mut orders,
            &destroyed_at,
            &mut dice,
            &mut log,
        );
    }
    if state.army.explore_again {
        state.army.explore_again = false;
        state.army.explore_frame = frame;
        state.memory.explored.clear();
        state.memory.seen_starts.clear();
        log.push("nothing left to look at: exploring the map again".to_owned());
    }
    let factories = production::Factories::of(&view, profiles, rules, sim);
    let free_engineers = view
        .own
        .iter()
        .filter(|object| {
            object.kind == model::Kind::Engineer
                && !object.in_team
                && !state.army.boarding.contains_key(&object.id)
        })
        .count();
    let has_engineer = view
        .own
        .iter()
        .any(|object| object.kind == model::Kind::Engineer);
    // An engineer for a tech building near the base, for a broken bridge
    // near it (`MendBridges=`) or near the way to the enemy (`MendWays=`),
    // or for any broken bridge while the land army cannot reach the enemy.
    // A bridge it broke itself stays broken while the land army reaches the
    // enemy (`BlowBridges=`).
    let enemy_way =
        (state.army.land_reach.is_some() && tuning.mend_ways).then_some(state.army.reach_cell);
    let home_infantry_reach = army::infantry_reach_near(sim, view.base_center);
    let safe_tech = |cell: (u16, u16)| {
        !view.seen.iter().any(|enemy| {
            (enemy.kind.fights() && model::distance_sq(enemy.cell, cell) <= 64)
                || ((enemy.kind == model::Kind::Defense || !enemy.cargo.is_empty())
                    && model::distance_sq(enemy.cell, cell) <= 100)
        })
    };
    let reachable_tech = |&(id, cell): &(u64, (u16, u16))| {
        !army::hut_given_up(&state.army, id, view.frame)
            && safe_tech(cell)
            && home_infantry_reach.is_none_or(|reach| army::reaches(sim, reach, cell, 3))
    };
    let wants_tech_engineer = if tuning.smart_macro {
        let nearby_tech = view
            .tech
            .iter()
            .filter(|tech| {
                model::distance_sq(tech.1, view.base_center) <= 65 * 65 && reachable_tech(tech)
            })
            .count();
        free_engineers < nearby_tech.min(2)
    } else {
        !has_engineer
            && view.tech.iter().any(|tech| {
                model::distance_sq(tech.1, view.base_center) <= 45 * 45 && reachable_tech(tech)
            })
    };
    let wants_engineer = wants_tech_engineer
        || (!has_engineer
            && (state.army.land_reach == Some(false) && !view.huts.is_empty()
                || tuning.mend_bridges
                    && view.huts.iter().any(|&(id, cell)| {
                        !army::blew(&state.army, cell)
                            && !army::hut_given_up(&state.army, id, view.frame)
                            && (model::distance_sq(cell, view.base_center) <= 45 * 45
                                || enemy_way.is_some_and(|enemy| {
                                    army::distance_to_way_sq(cell, view.base_center, enemy)
                                        <= MEND_WAY_CELLS * MEND_WAY_CELLS
                                }))
                    })));
    let land_reach = state.army.land_reach.unwrap_or(true);
    let ferries = |object: &&view::Own| {
        object.kind == model::Kind::Transport
            && !object.in_team
            && profiles
                .get(object.type_id)
                .is_some_and(|profile| !profile.flies)
    };
    let transports = view.own.iter().filter(ferries).count() as i32;
    let ferry = !land_reach && factories.naval_yards > 0;
    // Land units at home past two loads of its transports wait for nothing.
    let capacity: i32 = view
        .own
        .iter()
        .filter(ferries)
        .filter_map(|object| profiles.get(object.type_id))
        .map(|profile| profile.passengers)
        .sum();
    let home_radius =
        model::isqrt(model::distance_sq(state.army.rally, view.base_center)) + tuning.base_radius;
    let waiting: i32 = view
        .army()
        .filter(|object| matches!(object.kind, model::Kind::Infantry | model::Kind::Vehicle))
        .filter(|object| {
            model::distance_sq(object.cell, view.base_center) <= home_radius * home_radius
        })
        .filter_map(|object| profiles.get(object.type_id))
        .map(|profile| profile.size)
        .sum();
    let planned = production::planning_enemy(&state.memory, profiles, tuning, sim);
    let (gunner_seats, rider_seats) = army::free_seats(&view, profiles, tuning, &state.army);
    // Repairers it wants more of: an engineer for an empty carrier kept for
    // one, else such a carrier first.
    let repair =
        army::repair_need(&view, profiles, tuning, &state.army).filter(|need| need.more > 0);
    let free_engineer = view.own.iter().any(|object| {
        object.kind == model::Kind::Engineer
            && !object.in_team
            && repair
                .as_ref()
                .is_some_and(|need| profiles.repairs_in(need.carrier, object.type_id))
    });
    // Should its engineers not mend from the carrier (one taken from another
    // side, whose engineer its barracks cannot build), it still builds no
    // more for repairs once it has REPAIR_ENGINEERS_MOST.
    let engineers = view
        .own
        .iter()
        .filter(|object| object.kind == model::Kind::Engineer && !object.in_team)
        .count();
    let empty_carriers = repair.as_ref().map_or(0, |need| {
        view.army()
            .filter(|object| object.type_id == need.carrier && object.passengers == 0)
            .count() as i64
    });
    let repair_engineer = repair.is_some()
        && empty_carriers > 0
        && !free_engineer
        && engineers < REPAIR_ENGINEERS_MOST;
    let repair_carrier = repair
        .as_ref()
        .filter(|need| empty_carriers < need.more)
        .map(|need| need.carrier);
    // The base: a construction yard, else a vehicle that deploys into one.
    let is_type = |type_id, test: fn(&crate::rules::object_type::ObjectType) -> bool| {
        sim.interner.object_type(type_id, rules).is_some_and(test)
    };
    let yard_count = view
        .own
        .iter()
        .filter(|object| object.kind.building() && is_type(object.type_id, |ty| ty.construction_yard))
        .count();
    let has_yard = yard_count > 0;
    let has_mcv = view
        .own
        .iter()
        .any(|object| object.kind == model::Kind::Mcv);
    // Refineries, and miners that deploy into one (Yuri's slave miners).
    let refineries = view
        .own
        .iter()
        .filter(|object| {
            sim.interner
                .object_type(object.type_id, rules)
                .is_some_and(|ty| {
                    if object.kind.building() {
                        model::is_refinery(rules, ty)
                    } else {
                        ty.deploys_into
                            .as_deref()
                            .and_then(|name| rules.object(name))
                            .is_some_and(|building| model::is_refinery(rules, building))
                    }
                })
        })
        .count() as u32;
    let slave_miner_economy = tuning.smart_macro
        && wanted_from(sim, rules, &view, &rules.build_refinery_types)
            .and_then(|idx| rules.building_type_at(idx))
            .is_some_and(|ty| ty.undeploys_into.is_some());
    let money = crate::sim::credit_income::available_money(&sim.houses, owner);
    let harvesters = view
        .own
        .iter()
        .filter(|object| object.kind == model::Kind::Harvester)
        .count() as u32;
    let own_army_value = production::own_force(&view, profiles).value;
    let wants_mcv = (!has_yard && !has_mcv)
        || (tuning.expand_bases
            && army::expand::wants_expansion_mcv(
                sim,
                &view,
                &state.memory,
                rules,
                &state.army,
                land_reach,
                factories.naval_yards,
                factories.war_factories,
                yard_count,
                has_mcv,
                slave_miner_economy,
                money,
                own_army_value,
            ));
    let (_, enemy_defenses_seen) = view.known_enemy(&state.memory, profiles);
    let siege_pressure = tuning.multi_tactics
        && (enemy_defenses_seen.value >= 3000
            || !state.army.stalled.is_empty()
            || state.army.doubt > 0
            || state.army.distrust >= 20);
    let has_live_spy = view.own.iter().any(|object| {
        !object.in_team
            && profiles
                .get(object.type_id)
                .is_some_and(|profile| profile.spy)
    });
    let has_known_spyable = state.memory.objects.values().any(|object| {
        object.building
            && profiles
                .get(object.type_id)
                .is_some_and(|profile| profile.spyable)
    });
    let can_build_spy = tuning.multi_tactics
        && !tuning.turtle
        && factories.barracks > 0
        && rules
            .type_array_ids(crate::rules::object_type::ObjectCategory::Infantry)
            .iter()
            .any(|id| {
                let Some(object) = rules.object_in_category(
                    crate::rules::object_type::ObjectCategory::Infantry,
                    id,
                ) else {
                    return false;
                };
                sim.interner
                    .get(&object.id)
                    .and_then(|type_id| profiles.get(type_id))
                    .is_some_and(|profile| profile.spy)
                    && production::buildable(sim, rules, owner, object)
            });
    let spy_in_production = tuning.multi_tactics
        && sim
            .production
            .factories()
            .iter_insertion_ordered()
            .into_iter()
            .filter(|factory| {
                factory.owner() == owner
                    && factory.category() == crate::sim::production::ProductionCategory::Infantry
            })
            .any(|factory| {
                factory
                    .object()
                    .and_then(|object| profiles.get(object.type_id))
                    .is_some_and(|profile| profile.spy)
            });
    let wants_spy = can_build_spy
        && land_reach
        && frame >= 3600
        && (frame % 4500) < 900
        && !spy_in_production
        && own_army_value >= 5000
        && money >= 1500
        && !has_live_spy
        && has_known_spyable
        && !module_claims(
            &sim.houses,
            &sim.ext_modules,
            owner,
            vera20k_wasm_ext::DOMAIN_ABILITIES,
        );
    let situation = production::Situation {
        enemy: planned.whole,
        enemy_units: planned.units,
        enemy_air: planned.air,
        enemy_static: planned.statics,
        enemy_vehicles: planned.vehicles,
        land_reach,
        naval_reach: state.army.naval_reach.unwrap_or(false),
        wants_engineer,
        ferry,
        transports_wanted: if ferry {
            // Enough to carry what waits at home in two trips.
            let load = if transports > 0 {
                (capacity / transports).max(1)
            } else {
                FERRY_LOAD
            };
            let most = tuning.ferry_transports.max(1);
            ((waiting + 2 * load - 1) / (2 * load)).clamp(most.min(2), most) - transports
        } else {
            0
        }
        .max(0),
        ferry_full: ferry && waiting > capacity.max(12) * 2,
        wants_mcv,
        gunner_seats,
        rider_seats,
        repair_engineer,
        repair_carrier,
        lift_wanted: state.army.lift_wanted,
        lift_seats: army::lift_seats_needed(&view, &state.memory, profiles, tuning, &state.army),
        balance: tuning.balance_fronts,
        siege_pressure,
        wants_spy,
    };
    // More refineries as the match goes on, what an island base needs, and
    // a radar, battle lab and economy multipliers once the base has its
    // first refineries and war factory (`RadarFrames=`, `LabFrames=`).
    let max_refineries = if tuning.expand_bases && !slave_miner_economy && yard_count >= 2 {
        REFINERIES_MOST + 1
    } else {
        REFINERIES_MOST
    };
    let refinery_target = if slave_miner_economy {
        (REFINERIES_FIRST + frame / 5000).min(5)
    } else {
        (REFINERIES_FIRST + frame / REFINERY_FRAMES).min(max_refineries)
    };
    let mobile_refinery_in_production = slave_miner_economy
        && sim
            .production
            .factories()
            .iter_insertion_ordered()
            .into_iter()
            .filter(|factory| factory.owner() == owner)
            .any(|factory| {
                factory
                    .object()
                    .and_then(|object| sim.interner.object_type(object.type_id, rules))
                    .and_then(|ty| ty.deploys_into.as_deref())
                    .and_then(|name| rules.object(name))
                    .is_some_and(|building| model::is_refinery(rules, building))
            });
    let econ_ready = if slave_miner_economy {
        refineries >= 1 && (refineries >= 2 || harvesters >= 10 || money >= 1500)
    } else {
        refineries >= REFINERIES_FIRST && (harvesters >= 3 || money >= 1500)
    };
    let tech_time = |frames: i32| {
        frame >= u32::try_from(frames).unwrap_or(0)
            && factories.war_factories > 0
            && if tuning.smart_macro {
                econ_ready && (own_army_value >= 4000 || money >= 2000)
            } else {
                money >= LAB_CREDITS
            }
    };
    let (wants_radar, wants_lab) = if land_reach {
        (tech_time(tuning.radar_frames), tech_time(tuning.lab_frames))
    } else {
        (true, true)
    };
    // With money to spare (or under `SmartMacro=` once economy and defense are
    // online), the radar, battle lab and economy multipliers go ahead of
    // refineries past the first ones. Under `SmartMacro=`, the first war
    // factory precedes a second refinery; once it is chosen or under
    // construction, the second refinery immediately moves ahead of defenses.
    let war_factory_in_production = tuning.smart_macro
        && factories.war_factories == 0
        && (sim
            .production
            .factories()
            .iter_insertion_ordered()
            .into_iter()
            .filter(|factory| {
                factory.owner() == owner
                    && factory.category() == crate::sim::production::ProductionCategory::Building
            })
            .any(|factory| {
                factory
                    .object()
                    .and_then(|object| sim.interner.object_type(object.type_id, rules))
                    .is_some_and(|ty| {
                        rules
                            .build_weapons_types
                            .iter()
                            .any(|id| id.eq_ignore_ascii_case(&ty.id))
                    })
            })
            || sim
                .houses
                .get(&owner)
                .and_then(|house| rules.building_type_at(house.ai_production().building_choice()))
                .is_some_and(|ty| {
                    rules
                        .build_weapons_types
                        .iter()
                        .any(|id| id.eq_ignore_ascii_case(&ty.id))
                }));
    let first_war_factory = || {
        if tuning.smart_macro
            && refineries >= 1
            && factories.war_factories == 0
            && !war_factory_in_production
        {
            wanted_from(sim, rules, &view, &rules.build_weapons_types)
        } else {
            None
        }
    };
    let refinery = || {
        let target = if tuning.smart_macro
            && factories.war_factories == 0
            && !war_factory_in_production
        {
            1
        } else {
            refinery_target
        };
        if refineries < target && !mobile_refinery_in_production {
            wanted_from(sim, rules, &view, &rules.build_refinery_types)
        } else {
            None
        }
    };
    let wants_tactical_buildings = tuning.multi_tactics
        && wants_lab
        && factories.war_factories > 0
        && econ_ready
        && own_army_value >= 8000
        && (money >= 2500 || (frame >= 15000 && money >= 1500));
    let wants_offensive_sw = wants_tactical_buildings
        && (money >= 4000 || (frame >= 18_000 && money >= 2000));
    let tech = || {
        if wants_radar {
            wanted_building(
                sim,
                rules,
                &view,
                !land_reach,
                wants_lab,
                tuning.smart_macro,
                wants_tactical_buildings,
                wants_offensive_sw,
                factories.airfields,
            )
        } else {
            None
        }
    };
    let first_refineries = if slave_miner_economy {
        1
    } else {
        REFINERIES_FIRST
    };
    state.wanted_building = first_war_factory().or_else(|| {
        if refineries >= first_refineries && (tuning.smart_macro || money >= TECH_FIRST_CREDITS) {
            tech().or_else(refinery)
        } else {
            refinery().or_else(tech)
        }
    });
    let (mut plan, notes) =
        production::plan(sim, rules, &view, profiles, &factories, &situation, tuning);
    // The factories leave the credits the base's next building needs, unless
    // it is a defense or a wall. Under `SmartMacro=yes`, never freeze combat
    // production for superweapons, and once the core economy is online, only
    // reserve for power while the standing army is depleted.
    plan.reserve = sim.houses.get(&owner).map_or(0, |house| {
        let choice = house.ai_production().building_choice();
        let Some(ty) = rules
            .building_type_at(choice)
            .filter(|ty| !ty.is_base_defense && !ty.wall && !ty.gate)
        else {
            return 0;
        };
        if tuning.smart_macro {
            // Only skip reserve for actual tactical/offensive superweapon
            // structures — not Radars/Battle Labs that carry support
            // `SuperWeapon=` powers (Force Shield, Spy Plane, ParaDrop, etc.).
            if is_tactical_superweapon_building(rules, ty)
                || is_offensive_superweapon_building(rules, ty)
            {
                return 0;
            }
            if factories.war_factories > 0
                && refineries >= first_refineries
                && own_army_value < 4000
                && ty.power <= 0
            {
                return 0;
            }
        }
        ty.cost.max(0)
    });
    let tops = |plan: &Plan| {
        (
            plan.unit.first().copied(),
            plan.naval.first().copied(),
            plan.infantry.first().copied(),
            plan.aircraft.first().copied(),
        )
    };
    if tops(&plan) != tops(&state.plan) {
        log.push(format!("builds {}", notes.join(" ")));
    }
    state.plan = plan;
    if frame >= state.last_report.saturating_add(900) {
        state.last_report = frame;
        let army = production::own_force(&view, profiles);
        let (enemy_units, enemy_defenses) = view.known_enemy(&state.memory, profiles);
        let buildings = state
            .memory
            .objects
            .values()
            .filter(|object| object.building)
            .count();
        let money = crate::sim::credit_income::available_money(&sim.houses, owner);
        let mut own_buildings = model::Force::default();
        let mut gatherers = model::Force::default();
        for object in &view.own {
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
            if object.kind.building() {
                own_buildings.add(object.type_id, profile, profile.hp);
            } else if object.kind == model::Kind::Harvester {
                gatherers.add(object.type_id, profile, profile.hp);
            }
        }
        let building = |index: i32| match index {
            -1 => "defense".to_owned(),
            -2 => "none".to_owned(),
            -3 => "perimeter".to_owned(),
            index => rules
                .building_type_at(index)
                .map_or_else(|| format!("#{index}"), |ty| ty.id.clone()),
        };
        let wanted = state.wanted_building;
        let base_plan = sim.houses.get(&owner).map_or_else(String::new, |house| {
            let nodes = house.base_plan().nodes();
            let wants = wanted.map_or_else(
                || "-".to_owned(),
                |wanted| {
                    let tries = nodes
                        .iter()
                        .filter(|node| node.type_or_control == wanted && !node.filled)
                        .map(|node| node.retry_count)
                        .max();
                    format!(
                        "{}{}",
                        building(wanted),
                        tries.map_or_else(String::new, |tries| format!("x{tries}"))
                    )
                },
            );
            let open: Vec<String> = nodes
                .iter()
                .filter(|node| {
                    crate::sim::ai_base_building::node_building(&sim.substrate, owner, node)
                        .is_none()
                })
                .take(3)
                .map(|node| format!("{}x{}", building(node.type_or_control), node.retry_count))
                .collect();
            let yards: Vec<String> = sim
                .production
                .factories()
                .iter_insertion_ordered()
                .into_iter()
                .filter(|factory| factory.owner() == owner)
                .map(|factory| {
                    format!(
                        "{:?}:{}@{}{}{}",
                        factory.category(),
                        factory
                            .object()
                            .map_or("-", |object| sim.interner.resolve(object.type_id)),
                        factory.progress(),
                        if factory.on_hold() { "(hold)" } else { "" },
                        if factory.suspended() {
                            "(suspended)"
                        } else {
                            ""
                        }
                    )
                })
                .collect();
            format!(
                "building {} | wants {} | plan {} nodes, open {} | factories {}",
                building(house.ai_production().building_choice()),
                wants,
                nodes.len(),
                open.join(","),
                yards.join(",")
            )
        });
        log.push(format!(
            "report: money {} spent {} gatherers {} army {} ({} units: {}; {} deployed) mode {:?} (doubt {}%) | enemy seen: army {} defenses {} buildings {}, unseen {} | odds {}% | {} | base: {} | {}",
            money,
            sim.houses
                .get(&owner)
                .map_or(0, |house| house.economy().spent_credits()),
            mix(sim, &gatherers, 4),
            army.value,
            view.army().count(),
            enemy_mix(sim, &army),
            view.army().filter(|unit| unit.deployed).count(),
            state.army.mode,
            state.army.doubt,
            enemy_units.value,
            enemy_defenses.value,
            buildings,
            army::hidden_enemy(sim, &view, &state.memory, profiles, tuning, &enemy_units, state.army.start_army).value,
            model::ratio(&army, &situation.enemy, profiles),
            enemy_mix(sim, &enemy_units),
            mix(sim, &own_buildings, 12),
            base_plan,
        ));
        if state.army.land_reach == Some(false) || !state.army.trips.is_empty() {
            let trips: Vec<String> = state
                .army
                .trips
                .iter()
                .map(|trip| {
                    let aboard = view
                        .own
                        .iter()
                        .find(|object| object.id == trip.transport)
                        .map_or(0, |transport| transport.passengers);
                    format!(
                        "{:?}/{}@{}",
                        trip.leg,
                        aboard,
                        frame.saturating_sub(trip.frame)
                    )
                })
                .collect();
            log.push(format!(
                "ferry: {} transports, trips [{}], landing {:?}",
                transports,
                trips.join(","),
                state.army.landing
            ));
        }
    }
    if log::log_enabled!(target: "vera_ai", log::Level::Info) {
        let name = sim.interner.resolve(owner);
        for line in log {
            log::info!(target: "vera_ai", "{name} f={frame}: {line}");
        }
    }
    orders.groups
}

/// What one transport is counted to carry before it has any: a landing
/// craft's or a hovercraft's twelve places.
const FERRY_LOAD: i32 = 12;

/// The refineries a base wants at first, one more each `REFINERY_FRAMES`,
/// and the most.
const REFINERIES_FIRST: u32 = 2;
const REFINERY_FRAMES: u32 = 6000;
const REFINERIES_MOST: u32 = 4;

/// A base whose army reaches the enemy by land wants a radar and a battle
/// lab while it has `LAB_CREDITS` to spare, and puts them ahead of its
/// refineries past `REFINERIES_FIRST` while it has `TECH_FIRST_CREDITS`.
const LAB_CREDITS: i32 = 3000;
const TECH_FIRST_CREDITS: i32 = 10000;

/// The first type of `list` the house's player could build now, as a
/// BuildingType index.
fn wanted_from(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    list: &[String],
) -> Option<i32> {
    let house = sim.houses.get(&view.owner)?;
    let building = crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        list,
        sim.interner.resolve(house.house_type_id()),
        house.side_index(),
        sim.session.game_options().super_weapons,
    )?;
    production::buildable(sim, rules, view.owner, building).then_some(building.base_plan_type_index)
}

fn is_tactical_superweapon_building(
    rules: &RuleSet,
    building: &crate::rules::object_type::ObjectType,
) -> bool {
    building
        .super_weapon
        .as_deref()
        .and_then(|name| rules.super_weapon(name))
        .is_some_and(|sw| {
            matches!(
                sw.kind,
                crate::rules::superweapon_type::SuperWeaponKind::IronCurtain
                    | crate::rules::superweapon_type::SuperWeaponKind::ChronoSphere
                    | crate::rules::superweapon_type::SuperWeaponKind::GeneticConverter
            )
        })
}

fn is_offensive_superweapon_building(
    rules: &RuleSet,
    building: &crate::rules::object_type::ObjectType,
) -> bool {
    building
        .super_weapon
        .as_deref()
        .and_then(|name| rules.super_weapon(name))
        .is_some_and(|sw| {
            matches!(
                sw.kind,
                crate::rules::superweapon_type::SuperWeaponKind::PsychicDominator
                    | crate::rules::superweapon_type::SuperWeaponKind::MultiMissile
                    | crate::rules::superweapon_type::SuperWeaponKind::LightningStorm
            )
        })
}

/// The next of a naval yard (where `naval`), a radar and a battle lab
/// (where `lab`) the house lacks, while its player could build it; none
/// once it lacks one it cannot build yet. A building that twice found no
/// place to stand, or a naval one the house may not build, is passed over.
#[allow(
    clippy::too_many_arguments,
    reason = "base tech priority inputs, kept explicit"
)]
fn wanted_building(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    naval: bool,
    lab: bool,
    smart_macro: bool,
    tactical_buildings: bool,
    offensive_superweapons: bool,
    airfields: i32,
) -> Option<i32> {
    let house = sim.houses.get(&view.owner)?;
    let country = sim.interner.resolve(house.house_type_id());
    let side = house.side_index();
    let super_weapons = sim.session.game_options().super_weapons;
    let lists = [
        &rules.shipyard_types,
        &rules.build_radar_types,
        &rules.build_tech_types,
    ];
    let wanted = 1 + usize::from(naval) + usize::from(lab);
    for list in lists.into_iter().skip(usize::from(!naval)).take(wanted) {
        let owned = view.own.iter().any(|object| {
            let name = sim.interner.resolve(object.type_id);
            list.iter().any(|id| id.eq_ignore_ascii_case(name))
        });
        if owned {
            continue;
        }
        let building = crate::sim::ai_buildable::first_buildable_from_array(
            rules,
            list,
            country,
            side,
            super_weapons,
        )?;
        let index = building.base_plan_type_index;
        let failed = house
            .base_plan()
            .nodes()
            .iter()
            .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES);
        if failed || building.naval && !house.ai_production().naval_allowed() {
            continue;
        }
        if !production::buildable(sim, rules, view.owner, building) {
            return None;
        }
        return Some(index);
    }
    if smart_macro && lab {
        for id in rules.type_array_ids(crate::rules::object_type::ObjectCategory::Building) {
            let Some(building) = rules.object_in_category(
                crate::rules::object_type::ObjectCategory::Building,
                id,
            ) else {
                continue;
            };
            if !(building.ore_purifier || building.factory_plant) {
                continue;
            }
            let owned = view.own.iter().any(|object| {
                sim.interner
                    .resolve(object.type_id)
                    .eq_ignore_ascii_case(&building.id)
            });
            if owned {
                continue;
            }
            let index = building.base_plan_type_index;
            let failed = house
                .base_plan()
                .nodes()
                .iter()
                .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES);
            if failed || (building.naval && !house.ai_production().naval_allowed()) {
                continue;
            }
            if production::buildable(sim, rules, view.owner, building) {
                return Some(index);
            }
        }
    }
    if tactical_buildings {
        if super_weapons {
            for id in rules.type_array_ids(crate::rules::object_type::ObjectCategory::Building) {
                let Some(building) = rules.object_in_category(
                    crate::rules::object_type::ObjectCategory::Building,
                    id,
                ) else {
                    continue;
                };
                if !is_tactical_superweapon_building(rules, building) {
                    continue;
                }
                let owned = view.own.iter().any(|object| {
                    sim.interner
                        .resolve(object.type_id)
                        .eq_ignore_ascii_case(&building.id)
                });
                if owned {
                    continue;
                }
                let index = building.base_plan_type_index;
                let failed = house
                    .base_plan()
                    .nodes()
                    .iter()
                    .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES);
                if failed || (building.naval && !house.ai_production().naval_allowed()) {
                    continue;
                }
                if production::buildable(sim, rules, view.owner, building) {
                    return Some(index);
                }
            }
        }
        if super_weapons && offensive_superweapons {
            for id in rules.type_array_ids(crate::rules::object_type::ObjectCategory::Building) {
                let Some(building) = rules.object_in_category(
                    crate::rules::object_type::ObjectCategory::Building,
                    id,
                ) else {
                    continue;
                };
                if !is_offensive_superweapon_building(rules, building) {
                    continue;
                }
                let owned = view.own.iter().any(|object| {
                    sim.interner
                        .resolve(object.type_id)
                        .eq_ignore_ascii_case(&building.id)
                });
                if owned {
                    continue;
                }
                let index = building.base_plan_type_index;
                let failed = house
                    .base_plan()
                    .nodes()
                    .iter()
                    .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES);
                if failed || (building.naval && !house.ai_production().naval_allowed()) {
                    continue;
                }
                if production::buildable(sim, rules, view.owner, building) {
                    return Some(index);
                }
            }
        }
        if airfields == 0 {
            for id in rules.type_array_ids(crate::rules::object_type::ObjectCategory::Building) {
                let Some(building) = rules.object_in_category(
                    crate::rules::object_type::ObjectCategory::Building,
                    id,
                ) else {
                    continue;
                };
                if building.factory_type()
                    != Some(crate::rules::object_type::FactoryType::AircraftType)
                {
                    continue;
                }
                let index = building.base_plan_type_index;
                let failed = house
                    .base_plan()
                    .nodes()
                    .iter()
                    .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES);
                if failed || (building.naval && !house.ai_production().naval_allowed()) {
                    continue;
                }
                if production::buildable(sim, rules, view.owner, building) {
                    return Some(index);
                }
            }
        }
    }
    None
}

/// A force by type, for the log.
fn enemy_mix(sim: &Simulation, force: &model::Force) -> String {
    mix(sim, force, 6)
}

pub(crate) fn mix(sim: &Simulation, force: &model::Force, most: usize) -> String {
    let mut parts: Vec<(i64, String)> = force
        .parts()
        .map(|(part, count, _)| {
            let name = match part {
                model::Part::Plain(type_id) => sim.interner.resolve(type_id).to_owned(),
                model::Part::Gunner(carrier, gunner) => format!(
                    "{}+{}",
                    sim.interner.resolve(carrier),
                    sim.interner.resolve(gunner)
                ),
                model::Part::Rider(carrier, rider) => format!(
                    "{}@{}",
                    sim.interner.resolve(rider),
                    sim.interner.resolve(carrier)
                ),
            };
            (count, name)
        })
        .collect();
    parts.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    parts
        .iter()
        .take(most)
        .map(|(count, name)| format!("{}x{}", (count + 50) / 100, name))
        .collect::<Vec<_>>()
        .join(",")
}

#[cfg(all(test, tests_sim_t_z))]
mod tests;
