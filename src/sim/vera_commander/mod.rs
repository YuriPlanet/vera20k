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
mod capture_fate;
mod crew_plan;
mod groups;
mod harvester_route;
mod mirage;
pub(crate) mod model;
pub(crate) mod paradrop;
mod power_margin;
mod national;
mod production;
mod route;
mod supply;
mod team;
mod view;

use std::collections::BTreeMap;

use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::command::CommandEnvelope;
use crate::sim::commander_bridge::house_fire_percent;
use crate::sim::commander_state::Approach;
use crate::sim::ext_modules::module_claims;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::world::{FrameEffects, Simulation};

pub use crate::sim::commander_state::{CommanderState, FAILED_SITES, Plan};

const SITE_RETRY_FRAMES: u32 = 3000;
/// How near the straight way from its base to the enemy's a broken
/// bridge's hut stands for an engineer to mend it (`MendWays=`), in cells.
const MEND_WAY_CELLS: i32 = 12;
/// The engineers it may have before it builds none for its repair carriers
/// (`FillCarriers=`).
const REPAIR_ENGINEERS_MOST: usize = 3;

/// Whether VERA AI decision logging is active.
///
/// Unit tests always capture lines into their local `Vec<String>` buffers,
/// while production builds skip all log formatting unless `vera_ai=debug` is
/// enabled. Simulation state and orders never depend on this flag.
#[inline]
pub(crate) fn logging_enabled() -> bool {
    cfg!(test) || log::log_enabled!(target: "vera_ai", log::Level::Debug)
}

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

/// The commanders' profile table ([`model::Profiles`]), kept between thinks.
/// A table answers from its rules and from which of their objects the
/// interner names, so one stands while the rules and the interner are the
/// same ([`RuleSet::serial`], [`StringInterner::serial`]) and the interner
/// names no further object; a weapon's or an anim's name interned during
/// play keeps it. Never saved or hashed. A copy of the world starts without
/// one.
///
/// It also holds what each commander keeps between thinks for its
/// harvesters' trips (`HarvesterRoute=`, [`harvester_route::Routes`]), which
/// a loaded game rebuilds from the match.
#[derive(Default)]
pub struct ProfilesCache {
    kept: Option<KeptProfiles>,
    houses: BTreeMap<InternedId, HouseScratch>,
    /// Reusable per-frame entity/spatial index shared across due houses;
    /// rebuilt in-place each think tick to avoid repeated Vec allocations.
    world_index: view::FrameWorldIndex,
    #[cfg(test)]
    builds: usize,
}

/// Travels with one house's analysis and returns to the cache together.
/// Only the house's CommanderState is saved.
#[derive(Default)]
struct HouseScratch {
    memo: army::reach::Memo,
    routes: harvester_route::Routes,
    spy_cache: army::spy_watch::SpyWatchCache,
    dangers: route::Dangers,
}

impl Clone for ProfilesCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

/// The route planner remembers idle times, lost miners and destinations.
/// Tables, path memos and spatial indexes can be rebuilt from the world.
fn copy_replay_routes(
    source: &crate::sim::commander_bridge::CommanderProfilesSlot,
) -> crate::sim::commander_bridge::ReplayTrips {
    let mut result = BTreeMap::new();
    if let Some(previous) = source.downcast_ref::<ProfilesCache>() {
        for (&house, scratch) in &previous.houses {
            result.insert(house, scratch.routes.replay_trips());
        }
    }
    result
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
        for scratch in self.houses.values_mut() {
            scratch.spy_cache = Default::default();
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

/// The commander think, for [`SimDrivers`](crate::sim::drivers::SimDrivers).
#[inline]
pub fn driver() -> crate::sim::commander_bridge::CommanderTickFn {
    run_vera_commanders
}

/// Align nearby thinks so the commanders can share their world index
/// and plan in parallel. The first turn still runs when promised. The next
/// can move up to fourteen frames later, then the original interval holds.
/// Half a standard think period gives two surveys per cycle. Offset them
/// from the frame digest so neither has to share that tick.
fn next_think(frame: u32, interval: i32, group: bool) -> u32 {
    let next = frame.saturating_add(interval.max(1) as u32);
    if group && interval >= 30 && interval % 15 == 0 {
        next.saturating_add((17 - next % 15) % 15)
    } else {
        next
    }
}

/// Every VERA AI commander due this frame thinks and gives its orders.
/// Returns whether an order spawned an object.
pub fn run_vera_commanders(
    sim: &mut Simulation,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let frame = sim.session().battle_frame();
    // Observe the actual warp, including frames between strategic thinks.
    let shielded = army::superweapons::allied::cover_landings(sim, rules, effects);
    let due: Vec<_> = sim
        .houses()
        .order()
        .iter()
        .filter_map(|&owner| {
            let house = sim.houses().get(&owner)?;
            if house.is_defeated()
                || !house.plays_commander()
                || (house.vera_commander()?.next_think > frame
                    && !army::superweapons::allied::just_landed(sim, &house.vera_commander()?.army))
            {
                return None;
            }
            let forces = !module_claims(
                sim.houses(),
                sim.ext_modules(),
                owner,
                vera20k_wasm_ext_abi::DOMAIN_FORCES,
            );
            let production = !module_claims(
                sim.houses(),
                sim.ext_modules(),
                owner,
                vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
            );
            (forces || production).then_some((owner, forces, production))
        })
        .collect();
    if due.is_empty() {
        return shielded | army::specialists::between(sim, rules, effects, &[])
            | mirage::respond(sim, rules, effects);
    }
    // Alliance-level team coordination runs before individual thinks so all
    // commanders due this frame read a consistent directive and every house's
    // CommanderState is intact in `sim`. Only cliques with a member in `due`
    // re-evaluate on this frame so enemy stagger schedules don't couple them.
    let due_owners: Vec<InternedId> = due.iter().map(|&(owner, _, _)| owner).collect();
    let team_briefs = team::coordinate(sim, rules, frame, &due_owners);
    // Lent out for the thinks, which need the simulation.
    let mut cache = std::mem::take(
        sim.commander_profiles_mut()
            .get_or_insert_with(ProfilesCache::default),
    );
    for (house, trips) in sim.commander_profiles_mut().take_replay_trips() {
        cache.houses.entry(house).or_default().routes.resume(trips);
    }
    sim.commander_profiles_mut().set_replay_copy(copy_replay_routes);
    let profiles = cache.take(sim.interner(), rules);
    // Phase 1 (serial): apply naval reopen mutations in house order so every
    // house observes the same immutable world state during analysis.
    let mut prepared: Vec<(InternedId, bool, bool, BrainTuning)> = Vec::with_capacity(due.len());
    for (owner, forces, production) in due {
        let (tuning, reopen_naval) = {
            let Some(house) = sim.houses().get(&owner) else {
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
                && (army::expand::yard_can_build_naval(sim, rules, owner)
                    || (tuning.next_gen && sim.session().battle_frame() % 600 < 90
                        && crate::sim::ai_buildable::first_buildable_from_array(
                            rules, &rules.shipyard_types, sim.interner().resolve(house.house_type_id()),
                            house.side_index(), sim.session().game_options().super_weapons)
                            .is_some_and(|ty| crate::sim::commander_bridge::additional_sea(sim, rules, owner, ty).is_some())));
            (tuning, reopen_naval)
        };
        if reopen_naval {
            sim.allow_naval_production(owner);
            forgive_failed_sites_with_profiles(sim, rules, &profiles.table, owner, &tuning);
        }
        prepared.push((owner, forces, production, tuning));
    }
    if prepared.is_empty() {
        cache.keep(profiles);
        *sim.commander_profiles_mut()
            .get_or_insert_with(ProfilesCache::default) = cache;
        return false;
    }

    // Shared read-only per-frame snapshots rebuilt in-place once for all due houses.
    let group = sim.houses().order().len() >= 12
        && sim
            .session()
            .can_stagger_orders(rules, sim.ext_modules(), sim.entities().len());
    cache
        .world_index
        .rebuild(sim, rules, &profiles.table, group);
    let raw_ore = harvester_route::OreScan::default();

    struct HouseJob {
        due_order: usize,
        owner: InternedId,
        forces: bool,
        production: bool,
        tuning: BrainTuning,
        house_profiles: model::Profiles,
        team_brief: Option<team::TeamBrief>,
        state: CommanderState,
        dice: Dice,
        scratch: HouseScratch,
        own_count: usize,
        groups: Vec<Vec<CommandEnvelope>>,
        log: Vec<String>,
    }

    // Prepare each due house serially in exact house order so RNG draws are
    // deterministic and every allied house keeps its pre-frame `CommanderState`
    // readable through `&Simulation` during analysis.
    let mut jobs: Vec<HouseJob> = Vec::with_capacity(prepared.len());
    for (owner, forces, production, tuning) in prepared {
        let (own_fire, enemy_fire) = if tuning.house_fire {
            house_fires(sim, owner)
        } else {
            (100, 100)
        };
        // Allies read the last announced orders while the jobs run.
        // Only this commander reads its observations. Pass that storage
        // to the job after weighting the previous enemy contacts.
        let Some(previous) = sim.vera_commander_mut(owner) else {
            continue;
        };
        let memory = std::mem::take(&mut previous.memory);
        let state = CommanderState {
            memory,
            ..previous.clone()
        };
        let house_profiles = profiles
            .table
            .with_settings(tuning.focus_fire, own_fire, enemy_fire);
        // One draw of the match's RNG for the think's choices.
        let dice = Dice::new(sim.commander_turn_seed(owner));
        let scratch = std::mem::take(cache.houses.entry(owner).or_default());
        let team_brief = team_briefs.get(&owner).copied();
        let own_count = cache.world_index.owner_entity_count(owner);
        let due_order = jobs.len();
        jobs.push(HouseJob {
            due_order,
            owner,
            forces,
            production,
            tuning,
            house_profiles,
            team_brief,
            state,
            dice,
            scratch,
            own_count,
            groups: Vec::new(),
            log: Vec::new(),
        });
    }

    // Phase 2 (independent per-house analysis on immutable `&Simulation`):
    // hold the shared fallback cell detached unconditionally so single-house
    // and multi-house ticks produce bit-identical results across thread counts.
    let analyze = |job: &mut HouseJob| {
        let _detached = sim
            .resolved_terrain()
            .map(|terrain| terrain.detach_cell_dummy());
        let dice = std::mem::replace(&mut job.dice, Dice::new(0));
        (job.groups, job.log) = think_with_cache(
            sim,
            rules,
            &job.house_profiles,
            &job.tuning,
            job.owner,
            &mut job.state,
            dice,
            job.forces,
            &mut job.scratch,
            &raw_ore,
            Some(&cache.world_index),
            job.team_brief,
        );
    };
    if let [job] = jobs.as_mut_slice() {
        analyze(job);
    } else {
        // Start with the largest armies. Commit in house order.
        jobs.sort_unstable_by_key(|job| (std::cmp::Reverse(job.own_count), job.due_order));
        crate::sim::parallel::for_each_mut(&mut jobs, analyze);
        jobs.sort_unstable_by_key(|job| job.due_order);
    }

    // Phase 3 (serial deterministic commit in exact house order).
    let mut spawned = false;
    let mut removals = Vec::new();
    for mut job in jobs {
        if !job.state.team.report.as_ref().is_some_and(|r| {
            r.drop_request.is_some_and(|(at, _)| at == frame)
        }) && !army::superweapons::allied::claim_removal(
            sim, rules, job.owner, &mut job.groups, &mut removals,
        ) {
            job.log.retain(|line| !line.starts_with("superweapon: Chronosphere "));
        }
        cache.houses.insert(job.owner, job.scratch);
        job.state.next_think = next_think(frame, job.tuning.think_frames, group);
        // The binary countdown reaches zero one tick before the ready flag.
        // Survey the actual square on that frame, even between regular thinks.
        if let Some(plan) = job.state.army.warp_plan
            && plan.net > 0 && plan.eta > 0
        {
            job.state.next_think = job.state.next_think.min(frame.saturating_add(plan.eta as u32 + 1));
        }
        let wanted = job.state.wanted_building;
        let forgive = frame >= job.state.site_retry_frame;
        if forgive {
            job.state.site_retry_frame = frame.saturating_add(SITE_RETRY_FRAMES);
        }
        if let Some(saved) = sim.vera_commander_mut(job.owner) {
            use crate::sim::commander_state::Approach;
            let was = saved.army.strategy.approach == Approach::LastStand;
            let active = job.state.army.strategy.approach == Approach::LastStand;
            *saved = job.state;
            sim.record_commander_stance(job.owner, was, active);
        }
        report(sim, job.owner, frame, job.log);
        if job.production && forgive {
            forgive_failed_sites_with_profiles(sim, rules, &profiles.table, job.owner, &job.tuning);
        }
        if job.production
            && let Some(wanted) = wanted
        {
            move_building_ahead(sim, rules, job.owner, wanted, &job.tuning);
        }
        if !job.groups.is_empty() {
            spawned |= sim.apply_house_order_groups(job.groups, rules, effects);
        }
    }
    cache.keep(profiles);
    *sim.commander_profiles_mut()
        .get_or_insert_with(ProfilesCache::default) = cache;
    shielded | spawned | army::specialists::between(sim, rules, effects, &due_owners)
        | mirage::respond(sim, rules, effects)
}

/// `owner`'s fire and its enemies' (`HouseFire=`, [`model::Profiles::own_fire`]),
/// as their houses play. The enemies' is each enemy's by the share of the
/// objects it remembers that are that enemy's, one at least each: the house
/// it has seen most of counts most.
fn house_fires(sim: &Simulation, owner: InternedId) -> (i64, i64) {
    let houses = sim.houses();
    let Some(house) = houses.get(&owner) else {
        return (100, 100);
    };
    let own = house_fire_percent(house);
    let mut seen_by_owner: Vec<i64> = Vec::new();
    if let Some(memory) = house.vera_commander().map(|state| &state.memory) {
        for object in memory.objects.values() {
            let idx = object.owner.index() as usize;
            if seen_by_owner.len() <= idx {
                seen_by_owner.resize(idx + 1, 0);
            }
            seen_by_owner[idx] += 1;
        }
    }
    let (mut weighted, mut weights) = (0_i64, 0_i64);
    for &id in houses.order() {
        let Some(other) = houses.get(&id) else {
            continue;
        };
        if id == owner
            || other.multiplay_passive()
            || other.is_defeated()
            || sim.house_alliances().is_allied(sim.interner(), owner, id)
        {
            continue;
        }
        let seen = seen_by_owner.get(id.index() as usize).copied().unwrap_or(0);
        weighted += house_fire_percent(other) * (seen + 1);
        weights += seen + 1;
    }
    if weights == 0 {
        return (own, 100);
    }
    (own, (weighted + weights / 2) / weights)
}

/// `owner`'s unbuilt refineries, naval yards, radars and battle labs (plus
/// war factories and economy multipliers under `SmartMacro=`, tactical
/// superweapons/airfields under `MultiTactics=`, and its power plants under
/// `PowerMargin=`) that failed to find a site `FAILED_SITES` times start
/// counting again.
#[cfg(test)]
#[allow(
    clippy::too_many_arguments,
    reason = "test wrapper preserving original signature"
)]
fn forgive_failed_sites(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    smart_macro: bool,
    multi_tactics: bool,
    mcv_prerequisites: bool,
    power_margin: bool,
) {
    let profiles = model::Profiles::new(sim.interner(), rules);
    forgive_failed_sites_with_profiles(
        sim,
        rules,
        &profiles,
        owner,
        &BrainTuning {
            smart_macro,
            multi_tactics,
            mcv_prerequisites,
            power_margin,
            ..BrainTuning::default()
        },
    );
}

fn forgive_failed_sites_with_profiles(
    sim: &mut Simulation,
    rules: &RuleSet,
    profiles: &model::Profiles,
    owner: InternedId,
    tuning: &BrainTuning,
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
    if tuning.smart_macro {
        for name in &rules.build_weapons_types {
            if let Some(ty) = rules.object(name) {
                wanted.push(ty.base_plan_type_index);
            }
        }
        wanted.extend_from_slice(profiles.econ_multiplier_plan_indices());
    }
    // Its power plants, which `PowerMargin=` moves ahead.
    if tuning.power_margin {
        for name in rules
            .build_power_types
            .iter()
            .chain(rules.general.building_types.nod_advanced_power.iter())
        {
            if let Some(index) = rules.building_type_index(name) {
                wanted.push(index);
            }
        }
        if rules.ares_form() && let Some(house) = sim.houses().get(&owner) {
            wanted.extend(rules.ares_power_plants(
                sim.interner().resolve(house.house_type_id()),
                house.side_index(),
            ));
        }
    }
    if tuning.multi_tactics {
        // Offensive superweapons (`YAPPET`/`NAMISL`/`GAWEAT`) are
        // intentionally omitted here: on cramped maps, periodically
        // forgiving 4x4 placement failures causes repeated build/cancel
        // loops that clog the Construction Yard queue and block extra
        // War Factories.
        wanted.extend_from_slice(profiles.tactical_sw_plan_indices());
        wanted.extend_from_slice(profiles.airfield_plan_indices());
    }
    if tuning.mcv_prerequisites {
        wanted.extend_from_slice(profiles.mcv_prereq_plan_indices());
    }
    if tuning.rebuild_barracks {
        wanted.extend(barracks_indices(rules));
    }
    sim.forgive_failed_base_sites(owner, FAILED_SITES, |index| wanted.contains(&index));
}

fn barracks_indices(rules: &RuleSet) -> impl Iterator<Item = i32> + '_ {
    rules
        .build_barracks_types
        .iter()
        .filter_map(|name| rules.object(name))
        .map(|ty| ty.base_plan_type_index)
}

fn site_failed(house: &crate::sim::house_state::HouseState, wanted: i32) -> bool {
    house
        .base_plan()
        .nodes()
        .iter()
        .any(|node| node.type_or_control == wanted && node.retry_count >= FAILED_SITES)
}

/// `owner`'s base plan builds a `wanted` BuildingType next
/// ([`Simulation::bring_base_building_forward`]), unless it is naval while
/// the house chooses no naval buildings, or a node of it twice found no
/// place to stand.
fn move_building_ahead(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    wanted: i32,
    tuning: &BrainTuning,
) {
    let Some(house) = sim.houses().get(&owner) else {
        return;
    };
    if rules.building_type_at(wanted).is_some_and(|ty| ty.naval)
        && !house.ai_production().naval_allowed()
    {
        return;
    }
    if site_failed(house, wanted) {
        return;
    }
    if tuning.rebuild_barracks && barracks_indices(rules).any(|index| index == wanted) {
        sim.reopen_lost_base_node(owner, wanted);
    }
    sim.bring_base_building_forward(owner, wanted);
}

/// The MCV of the house's country: the first `[General] BaseUnit=` type it
/// may own.
fn house_mcv<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    owner: InternedId,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    let house = sim.houses().get(&owner)?;
    let country_bit = rules.country_owner_mask(sim.interner().resolve(house.house_type_id()));
    crate::sim::ai_buildable::first_owner_compatible(
        rules,
        &rules.general.base_unit_types,
        crate::rules::object_type::ObjectCategory::Vehicle,
        country_bit,
    )
}

/// The building, as a BuildingType index, that the house's MCV lacks of its
/// `Prerequisite=` while its player may not build the MCV, if its player
/// could build that building now (`McvPrerequisites=`): of the list (Ares:
/// of the lists) it lacks least of, the first entry not on the map, a group
/// by its first member it could build. A building that twice found no place
/// to stand, or a naval one the house may not build, is passed over.
#[cfg(test)]
fn mcv_prerequisite(sim: &Simulation, rules: &RuleSet, view: &view::View) -> Option<i32> {
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner);
    mcv_prerequisite_with_roster(sim, rules, view, &roster, McvPriority::First)
}

#[cfg(test)]
fn mcv_prerequisite_buildings(rules: &RuleSet) -> Vec<i32> {
    let mut buildings = Vec::new();
    for name in &rules.general.base_unit_types {
        let Some(mcv) =
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, name)
        else {
            continue;
        };
        for list in mcv.ares_prerequisite_lists() {
            buildings.extend(building_members(list));
        }
    }
    buildings
}

fn mcv_prerequisite_lists<'a>(
    rules: &RuleSet,
    mcv: &'a crate::rules::object_type::ObjectType,
) -> impl Iterator<Item = &'a [crate::rules::prerequisite::Prerequisite]> {
    let ares = rules.ares_form();
    mcv.ares_prerequisite_lists()
        .enumerate()
        .filter_map(move |(i, list)| (i == 0 || ares).then_some(list))
}

/// Match the immediate members used by production's prerequisite check.
/// Ares can redefine a standard group as well as adding its own groups.
fn prerequisite_buildings(
    rules: &RuleSet,
    entry: crate::rules::prerequisite::Prerequisite,
) -> Vec<i32> {
    use crate::rules::prerequisite::Prerequisite;
    if rules.ares_form() && let Some(group) = rules.ares_prerequisite_group(entry) {
        return building_members(group.members());
    }
    match entry {
        Prerequisite::Building(index) => vec![index],
        Prerequisite::Group(group) => building_members(rules.prerequisite_list(group)),
        Prerequisite::GenericGroup(_) => Vec::new(),
    }
}

enum McvPriority {
    First,
    CheapestGrinder,
}

/// Both priorities follow the same country, alternative lists, prerequisite
/// groups, player build rules and placement limits.
fn mcv_prerequisite_with_roster(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    priority: McvPriority,
) -> Option<i32> {
    let mcv = house_mcv(sim, rules, view.owner)?;
    if roster.can_build(sim, rules, mcv) {
        return None;
    }
    missing_mcv_building(sim, rules, view, roster, mcv, priority)
}

/// A captured or alternate factory may already offer a replacement.
/// Do not spend money unlocking a second choice or a disallowed one.
fn replacement_prerequisite(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    profiles: &model::Profiles,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
) -> Option<i32> {
    use crate::rules::object_type::ObjectCategory;
    use crate::sim::ai_unit_choice::UnitChoiceKind;
    let mut missing = None;
    for &(_, id, slot) in profiles.production_candidates(UnitChoiceKind::Unit) {
        if profiles.profile_at(slot).kind != model::Kind::Mcv {
            continue;
        }
        let Some(mcv) = sim
            .interner()
            .object_type_in_category(id, ObjectCategory::Vehicle, rules)
        else {
            continue;
        };
        if roster.can_build(sim, rules, mcv) {
            return None;
        }
        if missing.is_none() && roster.prerequisites_can_unlock(sim, rules, mcv) {
            missing = missing_mcv_building(sim, rules, view, roster, mcv, McvPriority::First);
        }
    }
    missing
}

fn missing_mcv_building(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    mcv: &crate::rules::object_type::ObjectType,
    priority: McvPriority,
) -> Option<i32> {
    use crate::rules::prerequisite::Prerequisite;
    let house = sim.houses().get(&view.owner)?;
    let on_map = |entry: Prerequisite| {
        crate::sim::production::prerequisite_on_map(
            sim.entities(),
            sim.interner(),
            rules,
            house,
            entry,
        )
    };
    let missing = mcv_prerequisite_lists(rules, mcv)
        .map(|list| {
            list.iter()
                .copied()
                .filter(|&entry| !on_map(entry))
                .collect::<Vec<_>>()
        })
        .min_by_key(Vec::len)?;
    let mut candidates = missing
        .into_iter()
        .flat_map(|entry| prerequisite_buildings(rules, entry))
        .filter_map(|index| rules.building_type_at(index))
        .filter(|building| {
            !site_failed(house, building.base_plan_type_index)
                && (!building.naval || house.ai_production().naval_allowed())
                && roster.can_build(sim, rules, building)
        });
    match priority {
        McvPriority::First => candidates.next(),
        McvPriority::CheapestGrinder => candidates
            .filter(|building| building.grinding)
            .min_by_key(|building| (building.cost, building.base_plan_type_index)),
    }
    .map(|building| building.base_plan_type_index)
}

/// The BuildingTypes a prerequisite list names directly.
fn building_members(list: &[crate::rules::prerequisite::Prerequisite]) -> Vec<i32> {
    list.iter()
        .filter_map(|entry| match *entry {
            crate::rules::prerequisite::Prerequisite::Building(index) => Some(index),
            _ => None,
        })
        .collect()
}

/// [`think_with`] with nothing kept from an earlier think.
#[cfg(test)]
fn think(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &model::Profiles,
    tuning: &BrainTuning,
    owner: InternedId,
    state: &mut CommanderState,
    dice: Dice,
    controls_forces: bool,
) -> Vec<Vec<CommandEnvelope>> {
    think_with(
        sim,
        rules,
        profiles,
        tuning,
        owner,
        state,
        dice,
        controls_forces,
        &mut army::reach::Memo::default(),
    )
}

/// One think of `owner`'s commander: reads, remembers, plans and orders;
/// `memo` is what it keeps of its land reach from its last think, never
/// saved.
#[cfg(test)]
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn think_with(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &model::Profiles,
    tuning: &BrainTuning,
    owner: InternedId,
    state: &mut CommanderState,
    dice: Dice,
    controls_forces: bool,
    memo: &mut army::reach::Memo,
) -> Vec<Vec<CommandEnvelope>> {
    let mut scratch = HouseScratch {
        memo: std::mem::take(memo),
        ..Default::default()
    };
    let (groups, log) = think_with_cache(
        sim,
        rules,
        profiles,
        tuning,
        owner,
        state,
        dice,
        controls_forces,
        &mut scratch,
        &Default::default(),
        None,
        None,
    );
    *memo = scratch.memo;
    report(sim, owner, sim.session().battle_frame(), log);
    groups
}

/// One think: its orders, and its plans in `state`; `routes` is what it
/// keeps for its harvesters' trips, never saved.
#[cfg(test)]
#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn think_and_route(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &model::Profiles,
    tuning: &BrainTuning,
    owner: InternedId,
    state: &mut CommanderState,
    dice: Dice,
    controls_forces: bool,
    routes: &mut harvester_route::Routes,
) -> Vec<Vec<CommandEnvelope>> {
    let mut scratch = HouseScratch {
        routes: std::mem::take(routes),
        ..Default::default()
    };
    let (groups, log) = think_with_cache(
        sim,
        rules,
        profiles,
        tuning,
        owner,
        state,
        dice,
        controls_forces,
        &mut scratch,
        &Default::default(),
        None,
        None,
    );
    *routes = scratch.routes;
    report(sim, owner, sim.session().battle_frame(), log);
    groups
}

fn covers_tech(trip: Option<u64>, tech: &[(u64, (u16, u16))]) -> bool {
    trip.is_none_or(|goal| tech.iter().any(|&(id, _)| id == goal))
}

/// Use the same guards when training an engineer and sending one out.
fn safe_for_engineer(view: &view::View, next_gen: bool, cell: (u16, u16)) -> bool {
    let threat = |enemy: &view::Seen| {
        let distance = model::distance_sq(enemy.cell, cell);
        (enemy.kind.fights() && distance <= 64)
            || ((enemy.kind == model::Kind::Defense || !enemy.cargo.is_empty()) && distance <= 100)
    };
    !view.seen.iter().any(threat) && (!next_gen || !view.formation_members().any(threat))
}

/// A tech site must grant a defined power to justify the longer walk.
fn prefers_tech_power(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    id: u64,
    distance_sq: i32,
) -> bool {
    if distance_sq > 96 * 96 {
        return false;
    }
    let Some(building) = sim.entities().get(id).and_then(|entity| {
        sim.interner().object_type_in_category(
            entity.type_ref(),
            crate::rules::object_type::ObjectCategory::Building,
            rules,
        )
    }) else {
        return false;
    };
    building.capturable
        && building.needs_engineer
        && crate::sim::superweapon::capture_grants_power(sim, rules, owner, building, |_| true)
}

fn can_train_for_power(money:i32,reserve:i32,cost:i32)->bool{
    money.saturating_sub(reserve)>=cost
}

#[cfg(all(test,tests_sim_commander))]
#[test]
fn power_margin_keeps_construction_credits_before_ordering_an_initiate(){
    assert!(!can_train_for_power(700,600,200));
    assert!(can_train_for_power(800,600,200));
}


#[allow(
    clippy::too_many_arguments,
    reason = "the think's inputs, kept explicit"
)]
fn think_with_cache(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &model::Profiles,
    tuning: &BrainTuning,
    owner: InternedId,
    state: &mut CommanderState,
    mut dice: Dice,
    controls_forces: bool,
    scratch: &mut HouseScratch,
    raw_ore: &harvester_route::OreScan,
    world_index: Option<&view::FrameWorldIndex>,
    team_brief: Option<team::TeamBrief>,
) -> (Vec<Vec<CommandEnvelope>>, Vec<String>) {
    let HouseScratch {
        memo,
        routes,
        spy_cache,
        dangers: dangers_buf,
    } = scratch;
    let view = match world_index {
        Some(index) => view::View::read_with_index(
            sim,
            rules,
            profiles,
            owner,
            tuning.rate_garrisons,
            tuning.multi_tactics,
            index,
        ),
        None => view::View::read(
            sim,
            rules,
            profiles,
            owner,
            tuning.rate_garrisons,
            tuning.multi_tactics,
        ),
    };
    let Some(mut view) = view else {
        return (Vec::new(), Vec::new());
    };
    if tuning.keep_capture_fate {
        capture_fate::leave_to_fate(&mut view, sim, rules, &mut state.army.raiders);
    }
    let sell_captures = controls_forces && tuning.next_gen;
    view.remember(&mut state.memory);
    state.army.scout = None;
    state.army.strategy.scouting = Default::default();
    state.army.strategy.perimeter = None;
    state.army.explore_again = false;
    if tuning.expand_bases || (controls_forces && tuning.mend_routes) {
        raw_ore.survey(sim, rules, &view, &mut state.army);
    }
    let frame = view.frame;
    let log_on = logging_enabled();
    let mut log = Vec::new();
    // A paradrop that is ready and its own to drop (`ParaDrops=`).
    let paradrop = if controls_forces {
        paradrop::land(&view, &state.memory, profiles, tuning, &mut state.army);
        paradrop::ready_drop(
            sim.interner(),
            sim.houses(),
            sim.ext_modules(),
            sim.super_weapons(),
            rules,
            tuning,
            owner,
        )
    } else {
        None
    };
    let plans_strategy = tuning.next_gen
        && controls_forces
        && !module_claims(
            sim.houses(),
            sim.ext_modules(),
            owner,
            vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
        );
    let evacuation = (tuning.next_gen && controls_forces).then(|| {
        army::evacuation::prepare(sim, rules, profiles, &view, &state.army, plans_strategy)
    }).unwrap_or_default();
    if plans_strategy {
        let was_defending = state.army.strategy.approach == Approach::Defend;
        army::strategy::assess(
            sim,
            rules,
            &view,
            profiles,
            &state.memory,
            &mut state.army,
            team_brief,
            &mut log,
        );
        // Start the expansion quiet period after the defense ends. A minor
        // intrusion must never prolong defense just to delay an MCV.
        if was_defending
            && tuning.early_expansion_enabled()
            && state.army.strategy.approach != Approach::Defend
        {
            state.army.strategy.last_alarm = frame;
        }
    }
    if !plans_strategy || state.army.strategy.approach == Approach::LastStand {
        state.outpost_refinery = None;
    }
    if plans_strategy && state.army.strategy.approach == Approach::LastStand {
        let mut orders = army::Orders::new(owner, sim.session().tick(), frame)
            .with_commander_control(tuning.commander_control)
            .with_structure_avoidance(army::StructureAvoidance::new(
                sim,
                rules,
                &view,
                profiles,
            ));
        state.wanted_building = None;
        state.team.report = None;
        // If this house was in an active alliance, leave any owned `team.plan`
        // intact until the next `team::coordinate` tick hands it off to the new
        // canonical leader (and clears this house's team state).
        if team_brief.is_none() {
            state.team.plan = None;
        }
        state.plan = army::last_stand::run(
            sim,
            rules,
            &view,
            &state.memory,
            profiles,
            tuning,
            &mut state.army,
            &mut orders,
            &mut log,
        );
        if let Some(sw) = paradrop {
            paradrop::drop(
                sim.interner(),
                rules,
                &view,
                &state.memory,
                profiles,
                tuning,
                &state.army,
                sw,
                &mut orders,
                &mut log,
            );
        }
        // Last Stand owns liquidation. It weighs outstanding production
        // and the last building before issuing a single sale.
        state.army.pending_sales.clear();
        let mut groups = orders.into_groups();
        evacuation.apply(&mut state.army, &mut groups);
        return (groups, log);
    }
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, owner);
    let mut orders = army::Orders::new(owner, sim.session().tick(), frame)
        .with_commander_control(tuning.commander_control);
    // At spawn a single rally across the truck can invalidate a legal
    // deployment during the engine's turn animation.
    if controls_forces && tuning.next_gen && tuning.expand_bases {
        army::expand::open_yard(sim, rules, &view, profiles, &mut state.army, &mut orders);
    }
    // A module can own production without taking over existing units.
    let directs_supers = controls_forces && tuning.next_gen && tuning.multi_tactics
        && !tuning.turtle && sim.session().game_options().super_weapons
        && !module_claims(sim.houses(), sim.ext_modules(), owner, vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS);
    if directs_supers {
        // Reserve the payload before any home alarm or tactical assignment.
        army::superweapons::prepare(
            sim, rules, &view, &state.memory, profiles, tuning, &mut state.army, &mut orders,
        );
    } else {
        state.army.warp_plan = None;
    }
    let curtain = plans_strategy && directs_supers;
    if curtain {
        army::superweapons::party::mark(sim, rules, &mut view, profiles, &mut state.army, &mut orders);
    } else {
        state.army.curtain_party = None;
    }
    if controls_forces && tuning.next_gen && !tuning.turtle && (tuning.multi_tactics || tuning.air_drops) {
        orders.begin_jobs(&state.army, &view);
    }
    let advance_power = if controls_forces && tuning.next_gen && tuning.fill_bio_reactors
        && tuning.power_margin && !module_claims(sim.houses(), sim.ext_modules(), owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES)
    {
        army::prepare_power(sim, rules, &mut view, profiles, tuning, &mut state.army,
            &mut orders, &roster, &mut log)
    } else { None };
    // Reserve conversion recruits before routine recycling and guard
    // selection. A wounded recruit has the same conversion value.
    let batch = if plans_strategy && tuning.multi_tactics {
        army::mutation::manage(sim, rules, &mut view, profiles, &mut state.army, &mut orders, &roster)
    } else {
        None
    };
    let urgent_depot = if controls_forces && tuning.next_gen {
        army::salvage::plan(sim, rules, &mut view, profiles, &mut state.army, &mut orders)
    } else { None };
    // Units that see through disguises guard its buildings against enemy
    // spies, apart from the army (`SpyWatch=`); the strategy above still
    // counts them, and in a last stand every unit fights.
    let watch = if controls_forces && state.army.strategy.approach != Approach::LastStand {
        army::spy_watch::plan_with_cache(
            sim,
            rules,
            &view,
            &state.memory,
            profiles,
            tuning,
            &state.army,
            Some(&roster),
            spy_cache,
        )
    } else {
        army::spy_watch::Watch::default()
    };
    army::spy_watch::mark(&mut view, &watch);
    let mut orders = orders
        .with_structure_avoidance(army::StructureAvoidance::new(
            sim,
            rules,
            &view,
            profiles,
        ));
    let mut outlook = army::reach::Outlook::default();
    if controls_forces {
        let (army_outlook, team_report) = army::think_keeping(
            sim,
            rules,
            &view,
            &state.memory,
            profiles,
            tuning,
            &mut state.army,
            &mut orders,
            &[],
            &mut dice,
            memo,
            dangers_buf,
            team_brief,
            &mut log,
        );
        outlook = army_outlook;
        state.team.report = team_report;
        if team_brief.is_none() {
            state.team.plan = None;
        }
        army::spy_watch::post(
            sim,
            &view,
            profiles,
            &mut state.army,
            &mut orders,
            &watch,
            &mut log,
        );
        if let Some(sw) = paradrop {
            paradrop::drop(
                sim.interner(),
                rules,
                &view,
                &state.memory,
                profiles,
                tuning,
                &state.army,
                sw,
                &mut orders,
                &mut log,
            );
        }
    }
    army::captured_sites::sell_captures(
        sim, rules, &view, profiles, &mut state.army, &mut orders, sell_captures,
    );
    let mut groups = orders.take_groups();
    // Where its harvesters mine, weighed for each trip (`HarvesterRoute=`).
    // Nothing commits it yet to open a way it cannot drive.
    if controls_forces && tuning.harvester_route {
        harvester_route::route(
            tuning.next_gen,
            sim,
            rules,
            &view,
            &state.memory,
            profiles,
            routes,
            raw_ore,
            &|_, _| false,
            &mut groups,
            &mut log,
        );
    }
    let factories = production::Factories::of(&view, profiles, rules, sim);
    let mut free_engineers = 0usize;
    let mut covering_tech = 0usize;
    let mut has_engineer = false;
    let mut engineers = 0usize;
    let mut transports = 0i32;
    let mut capacity = 0i32;
    let mut yard_count = 0usize;
    let mut has_mcv = false;
    let mut refineries = 0u32;
    let mut harvesters = 0u32;
    let mut has_live_spy = false;
    for object in &view.own {
        let profile = profiles.get(object.type_id);
        match object.kind {
            model::Kind::Engineer => {
                has_engineer = true;
                if !object.in_team {
                    engineers += 1;
                    if (!tuning.next_gen || supply::for_demand(sim, &view, profiles, object))
                        && !state.army.boarding.contains_key(&object.id)
                        && state.army.tech_ride.is_none_or(|r| r.engineer != object.id)
                    {
                        free_engineers += 1;
                        if !tuning.next_gen
                            || covers_tech(
                                state.army.hut_trips.get(&object.id).map(|trip| trip.hut),
                                &view.tech,
                            )
                        {
                            covering_tech += 1;
                        }
                    }
                }
            }
            model::Kind::Transport if !object.in_team => {
                if let Some(p) = profile
                    && !p.flies
                {
                    if (tuning.early_expansion_enabled() || tuning.next_gen) && army::island_ore::aboard(sim, profiles, object) {
                        has_mcv = true;
                    }
                    transports += 1;
                    capacity += p.passengers;
                }
            }
            model::Kind::Mcv => has_mcv = true,
            model::Kind::Harvester => harvesters += 1,
            _ => {}
        }
        if let Some(p) = profile {
            if object.kind.building() {
                if p.construction_yard {
                    yard_count += 1;
                }
                if p.refinery {
                    refineries += 1;
                }
            } else if p.deploys_into_refinery {
                refineries += 1;
            }
            if !object.in_team && p.spy {
                has_live_spy = true;
            }
        }
    }
    // An engineer for a tech building near the base, for a broken bridge
    // near it (`MendBridges=`) or near the way to the enemy (`MendWays=`),
    // or for any broken bridge while the land army cannot reach the enemy.
    // A bridge it broke itself stays broken while the land army reaches the
    // enemy (`BlowBridges=`).
    let enemy_way =
        (state.army.land_reach.is_some() && tuning.mend_ways).then_some(state.army.reach_cell);
    let home_infantry_reach = army::infantry_reach_near(sim, view.base_center);
    let reachable_tech = |&(id, cell): &(u64, (u16, u16))| {
        !army::hut_given_up(&state.army, id, view.frame)
            && state.army.tech_ride.is_none_or(|r| r.returning || r.target != id)
            && safe_for_engineer(&view, tuning.next_gen, cell)
            && home_infantry_reach.is_none_or(|home| {
                army::tech_rides::site_reach(sim, home.zone(), cell) == Some(home)
            })
    };
    let pending_engineers = if tuning.next_gen {
        supply::pending(sim, &view)
            .filter(|&id| {
                profiles
                    .get(id)
                    .is_some_and(|p| p.kind == model::Kind::Engineer)
            })
            .count()
    } else {
        0
    };
    let wants_tech_engineer = if tuning.smart_macro {
        let nearby_tech = view
            .tech
            .iter()
            .filter(|tech| {
                let d = model::distance_sq(tech.1, view.base_center);
                (d <= 65 * 65 || (tuning.next_gen && prefers_tech_power(sim, rules, owner, tech.0, d)))
                    && reachable_tech(tech)
            })
            .count();
        covering_tech + pending_engineers < nearby_tech.min(2)
    } else {
        !has_engineer
            && pending_engineers == 0
            && view.tech.iter().any(|tech| {
                model::distance_sq(tech.1, view.base_center) <= 45 * 45 && reachable_tech(tech)
            })
    };
    // A reachable bridge hut can justify training an engineer.
    let mends = &outlook.mends;
    let cut_off = state.army.land_reach == Some(false);
    let wants_engineer = wants_tech_engineer
        || (!has_engineer
            && pending_engineers == 0
            && view.huts.iter().any(|&(id, cell)| {
                let near = model::distance_sq(cell, view.base_center) <= 45 * 45
                    || enemy_way.is_some_and(|enemy| {
                        army::distance_to_way_sq(cell, view.base_center, enemy)
                            <= MEND_WAY_CELLS * MEND_WAY_CELLS
                    });
                if !tuning.next_gen {
                    return cut_off
                        || tuning.mend_bridges
                            && (mends.ore.contains(&id)
                                || (near
                                    && !army::blew(&state.army, cell)
                                    && !army::hut_given_up(&state.army, id, view.frame)));
                }
                (cut_off || (tuning.mend_bridges && (near || mends.ore.contains(&id))))
                    && army::usable_hut(&view, &state.army, tuning, id, cell)
                    && (sim.zone_grid().is_none()
                        || home_infantry_reach
                            .is_some_and(|home| army::reaches(sim, home, cell, 2)))
            }));
    // A way it mends or breaks open counts as open (`RepairableReach=`).
    let land_reach = outlook
        .land
        .as_ref()
        .map_or(state.army.land_reach.unwrap_or(true), army::reach::LandReach::open);
    // Outstanding orders reduce the shortage but do not give a troop
    // convoy any usable seats or make an island reachable.
    let ferries = || supply::pending_ferries(sim, &view, profiles);
    let ordered_ferries = if tuning.next_gen { ferries().count() as i32 } else { 0 };
    let flank_lift = tuning.next_gen && !tuning.turtle && tuning.multi_tactics && land_reach
        && factories.naval_yards > 0 && state.army.naval_reach == Some(true)
        && transports + ordered_ferries == 0 && view.army().filter(|u|matches!(u.kind,model::Kind::Infantry|model::Kind::Vehicle))
            .take(16).count() >= 16;
    let ferry = !land_reach && factories.naval_yards > 0;
    // Land units at home past two loads of its transports wait for nothing.
    let home_radius =
        model::isqrt(model::distance_sq(state.army.rally, view.base_center)) + tuning.base_radius;
    // With `FerryWalkers=`, a unit that crosses the water by itself (a Robot
    // Tank, a Navy SEAL) waits for no transport.
    let waiting: i32 = if ferry {
        view.army()
            .filter(|object| matches!(object.kind, model::Kind::Infantry | model::Kind::Vehicle))
            .filter(|object| {
                model::distance_sq(object.cell, view.base_center) <= home_radius * home_radius
            })
            .filter_map(|object| profiles.get(object.type_id))
            .filter(|profile| production::waits_for_ferry(profile, tuning.ferry_walkers))
            .map(|profile| profile.size)
            .sum()
    } else {
        0
    };
    let planned = production::planning_enemy(&view, &state.memory, profiles, tuning, sim);
    let seats = army::free_seats(&view, profiles, tuning, &state.army);
    // Repairers it wants more of: an engineer for an empty carrier kept for
    // one, else such a carrier first.
    let repair =
        army::repair_need(&view, profiles, tuning, &state.army).filter(|need| need.more > 0);
    let free_engineer = repair.as_ref().is_some_and(|need| {
        view.own.iter().any(|object| {
            object.kind == model::Kind::Engineer
                && !object.in_team
                && profiles.repairs_in(need.carrier, object.type_id)
        })
    });
    // Should its engineers not mend from the carrier (one taken from another
    // side, whose engineer its barracks cannot build), it still builds no
    // more for repairs once it has REPAIR_ENGINEERS_MOST.
    let empty_carriers = repair.as_ref().map_or(0, |need| {
        view.army()
            .filter(|object| object.type_id == need.carrier && object.passengers == 0)
            .count() as i64
    });
    let repair_engineer = repair.is_some()
        && empty_carriers > 0
        && seats.can_crew_existing
        && !free_engineer
        && !repair.as_ref().is_some_and(|need| {
            supply::pending(sim, &view).any(|id| profiles.repairs_in(need.carrier, id))
        })
        && engineers < REPAIR_ENGINEERS_MOST;
    let repair_carrier = repair
        .as_ref()
        .filter(|need| {
            seats.can_crew_new
                && (empty_carriers
                    + supply::pending(sim, &view)
                        .filter(|&id| id == need.carrier)
                        .count() as i64)
                    < need.more
        })
        .map(|need| need.carrier);
    let has_yard = yard_count > 0;
    let wanted_refinery = wanted_from_roster(
        sim,
        rules,
        &view,
        Some(&roster),
        &rules.build_refinery_types,
    );
    let slave_miner_economy = tuning.smart_macro
        && wanted_refinery
            .and_then(|idx| rules.building_type_at(idx))
            .is_some_and(|ty| ty.undeploys_into.is_some());
    let money = crate::sim::credit_income::available_money(sim.houses(), owner);
    let own_army = production::own_force(&view, profiles);
    let own_army_value = own_army.value;
    let raids_enabled = plans_strategy && tuning.multi_tactics && !tuning.turtle
        && !module_claims(sim.houses(), sim.ext_modules(), owner, vera20k_wasm_ext_abi::DOMAIN_ABILITIES);
    let raid_engineer = raids_enabled && pending_engineers == 0 && free_engineers == 0 && state.army.insertions.len() < 2
        && frame >= state.army.insertion_retry && own_army_value >= 5000 && money >= 2000
        && army::insertion::opportunity(sim, rules, &view, profiles, &state.army, &roster);
    let wants_engineer = wants_engineer || raid_engineer;
    let expand_early = tuning.early_expansion_enabled();
    let last_raid = (state.army.raid > 0)
        .then_some(state.army.raid_frame)
        .max((state.army.strategy.last_alarm > 0).then_some(state.army.strategy.last_alarm));
    // Check pending and queued vehicles even when a raid has just interrupted
    // expansion. Another factory must not order the same replacement MCV.
    let mut vehicle_busy = false;
    let mut ship_busy = false;
    let replace_yard = tuning.next_gen && !has_yard && !has_mcv && factories.war_factories > 0;
    let mut mcv_owed = None;
    let mut current_ship = None;
    for (_, factory) in sim.production().factories().holders_insertion_ordered() {
        if factory.owner() != owner {
            continue;
        }
        match factory.category() {
            crate::sim::production::ProductionCategory::Vehicle => {
                vehicle_busy |= factory.object().is_some()
            }
            crate::sim::production::ProductionCategory::Ship => {
                current_ship = current_ship.or_else(|| factory.object().map(|o| o.type_id));
                ship_busy |= factory.object().is_some()
            }
            _ => continue,
        }
        if (expand_early || (tuning.next_gen && yard_count <= 1))
            && !has_mcv && mcv_owed.is_none()
        {
            let is_mcv = |id| profiles.get(id).is_some_and(|p| p.kind == model::Kind::Mcv);
            mcv_owed = if factory.object().is_some_and(|o| is_mcv(o.type_id)) {
                Some(factory.balance().max(0))
            } else {
                factory.queue().iter().find(|o| is_mcv(o.type_id)).and_then(|o| {
                    sim.interner().object_type_in_category(
                        o.type_id, crate::rules::object_type::ObjectCategory::Vehicle, rules,
                    )
                }).map(|mcv| crate::sim::world::cost_of(sim.interner(), sim.houses(), owner, mcv, rules))
            };
        }
    }
    let committed_mcv = has_mcv || mcv_owed.is_some();
    // Defer discretionary expansion on a working land economy. Still
    // replace a lost yard and secure new ore when local fields run out.
    let rebuild_line = tuning.next_gen && tuning.smart_macro
        && has_yard && factories.war_factories > 0 && refineries >= REFINERIES_FIRST
        && !slave_miner_economy
        && ((land_reach && production::rebuilding_line(&view, profiles, yard_count as usize)
            && production::can_reinforce(sim, rules, profiles, &roster, false))
            || (factories.naval_yards > 0 && production::rebuilding_fleet(sim, &view, profiles)
                && production::can_reinforce(sim, rules, profiles, &roster, true)))
        && army::strategy::income_active(&view, sim, rules, profiles, &state.army.strategy)
        && view.own.iter().any(|u| u.kind.building()
            && profiles.get(u.type_id).is_some_and(|p| p.refinery)
            && army::expand::count_ore_near(sim, u.cell, 16) >= 12);
    let expansion_ready = expand_early && !rebuild_line
        && army::expand::early_expansion(
            frame,
            refineries,
            REFINERIES_FIRST,
            factories.war_factories,
            own_army_value,
            last_raid,
            matches!(
                state.army.strategy.approach,
                Approach::Defend | Approach::LastStand
            ),
        );
    let warp_guns = if state.army.warp_plan.is_some_and(|p| p.net > 0) {
        army::superweapons::strike::payload(&view, profiles, &orders)
    } else {
        Vec::new()
    };
    let staging = state.army.warp_plan.is_some_and(|plan|
        army::superweapons::strike::preparing_first_raid(sim, rules, &view, &warp_guns, plan, money));
    let early_mcv = !staging && expansion_ready
        && army::expand::wants_early_expansion_mcv(
            sim,
            &view,
            &state.memory,
            rules,
            &state.army,
            land_reach,
            yard_count,
            committed_mcv,
            slave_miner_economy,
        );
    let island_site = (expansion_ready && !early_mcv && !committed_mcv
        && (1..army::expand::EARLY_EXPAND_YARDS).contains(&yard_count)
        && !tuning.turtle && !slave_miner_economy
        && (money >= 3000 || (transports > 0 && money >= 1500)))
        .then(|| army::island_ore::site(sim, rules, &view, &state.memory, &state.army)).flatten();
    // Match the land queue's first legal expansion MCV. The owner list
    // can start with an unavailable or differently sized vehicle.
    let island_mcv = island_site.and_then(|_| {
        use crate::sim::ai_unit_choice::UnitChoiceKind;
        let mut unlockable = None;
        for &(_, id, slot) in profiles.production_candidates(UnitChoiceKind::Unit) {
            let profile = profiles.profile_at(slot);
            if profile.kind != model::Kind::Mcv
                || !army::expand::mcv_deploy_building(sim, rules, id).is_some_and(|b| b.construction_yard)
            {
                continue;
            }
            let Some(ty) = sim.interner().object_type(id, rules) else { continue };
            if tuning.next_gen && national::skip(rules, ty, profile) {
                continue;
            }
            if roster.can_build(sim, rules, ty) {
                return Some(ty);
            }
            if unlockable.is_none() && roster.prerequisites_can_unlock(sim, rules, ty) {
                unlockable = Some(ty);
            }
        }
        unlockable
    });
    let island = island_mcv.is_some();
    let have_lift = island_site.is_some_and(|goal| view.own.iter().any(|ship| {
        ship.kind == model::Kind::Transport && ship.passengers == 0 && !ship.in_team
            && state.army.tech_ride.is_none_or(|ride| ride.carrier != ship.id)
            && !state.army.trips.iter().any(|trip| trip.transport == ship.id)
            && profiles.get(ship.type_id).zip(sim.interner().object_type(ship.type_id, rules))
                .zip(island_mcv)
                .is_some_and(|((p, craft), mcv)| army::island_ore::carries(rules, p, craft, mcv))
            && army::reach_of(sim, profiles, ship).is_some_and(|r| {
                army::reaches(sim, r, goal, 0) && army::reaches(sim, r, view.base_center, 4)
            })
    }));
    let crate_lift = tuning.next_gen && ordered_ferries == 0 && !tuning.turtle && factories.naval_yards > 0
        && money >= 2500 && has_yard && !committed_mcv && !early_mcv
        && transports < tuning.ferry_transports.max(1).saturating_add(1)
        && army::pickups::wants_boat(sim, rules, &view, profiles, &state.army);
    let ordered_lift = tuning.next_gen && island_mcv.is_some_and(|mcv| {
        ferries().any(|id| profiles.get(id).zip(sim.interner().object_type(id, rules))
            .is_some_and(|(p, craft)| army::island_ore::carries(rules, p, craft, mcv)))
    });
    let need_lift = island && !have_lift && !ordered_lift && factories.naval_yards > 0
        && transports < tuning.ferry_transports.max(1);
    let wants_mcv = early_mcv || have_lift
        || (!has_yard && !committed_mcv)
        || (!staging && tuning.expand_bases && !rebuild_line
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
                committed_mcv,
                slave_miner_economy,
                money,
                own_army_value,
                tuning,
            ));
    // An MCV its player may not build yet: the building it lacks, such as
    // the service depot the retail MCVs need and the original AI's base plan
    // leaves out (`AIBuildThis=no`, `McvPrerequisites=`).
    // Get the missing prerequisite before the last yard can be lost,
    // including on islands where no new outpost calls for an MCV.
    let protect_yard = tuning.next_gen && yard_count == 1 && !committed_mcv
        && factories.war_factories > 0 && refineries >= REFINERIES_FIRST;
    let mcv_prerequisite = if !tuning.mcv_prerequisites || !has_yard {
        None
    } else if protect_yard {
        replacement_prerequisite(sim, rules, &view, profiles, &roster)
    } else if wants_mcv {
        mcv_prerequisite_with_roster(sim, rules, &view, &roster, McvPriority::First)
    } else {
        None
    };
    let enemy_defenses_value: i64 = state
        .memory
        .objects
        .values()
        .filter_map(|object| {
            let profile = profiles.get(object.type_id)?;
            if profile.kind == model::Kind::Defense || view::is_garrisoned(object, profile) {
                Some(model::unit_value(profiles, object.type_id, object.hp, &object.cargo))
            } else {
                None
            }
        })
        .sum();
    let siege_pressure = tuning.multi_tactics
        && (state.army.strategy.approach == Approach::Siege
            || enemy_defenses_value >= 3000
            || !state.army.stalled.is_empty()
            || state.army.doubt > 0
            || state.army.distrust >= 20);
    let spy_window = tuning.multi_tactics
        && !tuning.turtle
        && factories.barracks > 0
        && !state.army.insertions.iter().any(|r| r.spy)
        && frame >= 3600
        && own_army_value >= 5000
        && money >= 1500
        && !has_live_spy
        && ((frame % 4500) < 900 || (tuning.next_gen && (2250..3150).contains(&(frame % 4500))
            && state.memory.objects.values().any(|object| {
                object.building && !object.lost && view.enemies.contains(&object.owner)
                    && profiles.get(object.type_id).is_some_and(|p| p.spyable)
                    && sim.interner().object_type(object.type_id, rules)
                        .is_some_and(|ty| army::rewards::follow_up(sim, rules, owner, ty))
            })));
    let spy_passenger = if spy_window && !land_reach && raids_enabled {
        army::insertion::spy_for_ride(sim, rules, &view, profiles, &state.army, &roster)
    } else {
        None
    };
    let wants_spy = spy_window
        && (spy_passenger.is_some() || (land_reach && profiles.spy_infantry_ids().iter().any(|&type_id| {
            sim.interner().object_type(type_id, rules)
                .is_some_and(|object| roster.can_build(sim, rules, object))
        })))
        && state.memory.objects.values().any(|object| {
            object.building
                && profiles
                    .get(object.type_id)
                    .is_some_and(|profile| profile.spyable)
                && (!tuning.next_gen || sim.interner().object_type(object.type_id,rules)
                    .is_some_and(|ty| (rules.ares_form() && ty.infiltration_rules().custom) || army::rewards::score(sim,rules,owner,object.owner,ty,
                        state.army.mode==army::Mode::Advance,0).is_some()))
        })
        && !supply::pending(sim, &view).any(|id| profiles.get(id).is_some_and(|p| p.spy))
        && !module_claims(
            sim.houses(),
            sim.ext_modules(),
            owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        );
    let mut situation = production::Situation {
        building_reserve: 0,
        approach: state.army.strategy.approach,
        enemy: planned.whole,
        enemy_units: planned.units,
        enemy_air: planned.air,
        enemy_static: planned.statics,
        enemy_vehicles: planned.vehicles,
        land_reach,
        naval_reach: state.army.naval_reach.unwrap_or(false),
        wants_engineer,
        ferry: ferry || need_lift || flank_lift,
        warp_plan: state.army.warp_plan,
        warp_guns,
        island_load: island_mcv.filter(|_| need_lift).and_then(|mcv| sim.interner().get(&mcv.id)),
        transports_wanted: if ferry {
            // Enough to carry what waits at home in two trips.
            let load = if transports > 0 {
                (capacity / transports).max(1)
            } else {
                FERRY_LOAD
            };
            let most = tuning.ferry_transports.max(1);
            ((waiting + 2 * load - 1) / (2 * load)).clamp(most.min(2), most) - transports - ordered_ferries
        } else {
            0
        }
        .max(i32::from(need_lift || flank_lift || crate_lift)),
        ferry_full: ferry && waiting > capacity.max(12) * 2,
        ferry_room: capacity.saturating_sub(waiting),
        wants_mcv,
        gunner_seats: seats.gunners,
        rider_seats: seats.riders,
        gunners_full: !seats.can_crew_new,
        repair_engineer,
        repair_carrier,
        lift_wanted: state.army.lift_wanted,
        tech_shuttle: None,
        raid_carrier: None,
        lift_seats: army::lift_seats_needed(&view, &state.memory, profiles, tuning, &state.army),
        balance: tuning.balance_fronts,
        incoming_siege: tuning.next_gen && groups::siege_inbound(&view, profiles, &state.army.groups),
        siege_pressure,
        wants_spy,
        spy_passenger,
        detector: watch
            .short()
            .then(|| army::spy_watch::detector_with_roster(sim, rules, profiles, owner, Some(&roster)))
            .flatten(),
        hold_jets: tuning.air_lessons
            && army::air_marks(&state.army, frame).count() >= army::AIR_LESSON_HOLD,
        stranded_army: stranded_army(tuning, land_reach, factories.naval_yards, has_yard, has_mcv),
        save_for_mcv: early_mcv || have_lift || (replace_yard && !committed_mcv),
        replacing_yard: replace_yard,
        income_inactive: !army::strategy::income_active(
            &view,
            sim,
            rules,
            profiles,
            &state.army.strategy,
        ),
        save_relaxed: {
            let income_active = army::strategy::income_active(
                &view,
                sim,
                rules,
                profiles,
                &state.army.strategy,
            );
            let unit_factory_idle = if rules.npatch() {
                (factories.war_factories > 0 && !vehicle_busy)
                    || (factories.naval_yards > 0 && !ship_busy)
            } else {
                (factories.war_factories > 0 || factories.naval_yards > 0)
                    && !vehicle_busy
                    && !ship_busy
            };
            income_active
                && unit_factory_idle
                && (frame.saturating_sub(state.army.mode_frame) >= 900
                    || frame.saturating_sub(state.army.strategy.last_receipt) >= 600)
        },
    };
    let remote_tech = plans_strategy
        && !tuning.turtle
        && (factories.war_factories > 0 || factories.naval_yards > 0 || factories.airfields > 0)
        && state.army.tech_ride.is_none()
        && army::tech_rides::needs_crossing(sim, rules, &view, &state.army);
    let needs_shuttle_yard = remote_tech
        && army::tech_rides::request_shuttle(
            sim, rules, &view, profiles, &roster, &state.army, &factories, &mut situation,
        );
    let prepare_spy = spy_window && spy_passenger.is_none();
    let prepare_capture = !has_live_spy && free_engineers == 0 && frame >= 3600
        && frame % 4500 < 900 && own_army_value >= 5000 && money >= 2000;
    if raids_enabled && factories.war_factories > 0 && factories.barracks > 0
        && frame >= state.army.insertion_retry && state.army.mode != army::Mode::Retreat
        && state.army.insertions.is_empty() && !situation.incoming_siege && !situation.income_inactive
        && !situation.lift_wanted && situation.transports_wanted == 0 && situation.repair_carrier.is_none()
        && !situation.wants_mcv && !situation.save_for_mcv && !situation.wants_engineer
    {
        let request = |spy| army::insertion::request_carrier(
            sim, rules, &view, profiles, &state.army, &roster, spy,
        );
        situation.raid_carrier = prepare_spy.then(|| request(true)).flatten()
            .or_else(|| prepare_capture.then(|| request(false)).flatten());
    }
    // More refineries as the match goes on, what an island base needs, and
    // a radar, battle lab and economy multipliers once the base has its
    // first refineries and war factory (`RadarFrames=`, `LabFrames=`).
    let max_refineries = if tuning.expand_bases && !slave_miner_economy && yard_count >= 2 {
        REFINERIES_MOST + 1
    } else {
        REFINERIES_MOST
    };
    // `RefineriesPerField=` and `RefineryNeedsOre=` share a single ore-site
    // evaluation per think, queried at most once and only when needed.
    let per_field = !slave_miner_economy && tuning.refinery_at_ore && tuning.refineries_per_field;
    let needs_ore = !slave_miner_economy && tuning.refinery_at_ore && tuning.refinery_needs_ore;
    let best_ore_cell: std::cell::OnceCell<Option<i64>> = std::cell::OnceCell::new();
    // A refinery adds a free miner and raises the automatic miner quota.
    // Require another field to pay for that capacity on a mature economy.
    let best_ore_min = if tuning.next_gen && needs_ore && refineries >= REFINERIES_FIRST {
        additional_ore_needed(refineries, harvesters)
    } else if needs_ore {
        NEEDS_ORE_VALUE
    } else {
        FIELD_MIN_VALUE
    };
    let best_ore_value = || {
        *best_ore_cell.get_or_init(|| {
            wanted_refinery
                .and_then(|index| rules.building_type_at(index))
                .and_then(|building| {
                    crate::sim::commander_bridge::refinery_field_best_value(
                        sim,
                        rules,
                        view.owner,
                        building,
                        best_ore_min,
                    )
                })
        })
    };
    // Only the commander steering this MCV and building its refinery can reserve it.
    let reserve_field = per_field
        && plans_strategy
        && tuning.expand_bases
        && has_yard
        && (REFINERIES_FIRST..FIELD_REFINERIES_MOST).contains(&refineries)
        && wanted_refinery
            .and_then(|i| rules.building_type_at(i))
            .is_some_and(crate::sim::commander_bridge::stationary_refinery);
    let landed = (reserve_field && tuning.next_gen && yard_count > 1)
        .then(|| army::island_ore::unserved_yard(
            sim, rules, &view, profiles, rules.building_type_at(wanted_refinery?)?,
        ))
        .flatten();
    let arriving = landed.or_else(|| reserve_field
        .then(|| army::expand::arriving(sim, rules, &view, &state.memory, profiles, &state.army))
        .flatten());
    let field_target = || {
        if refineries < REFINERIES_FIRST {
            REFINERIES_FIRST
        } else if refineries >= FIELD_REFINERIES_MOST {
            refineries
        } else {
            let open = best_ore_value().is_some_and(|v| v >= FIELD_MIN_VALUE);
            refineries + u32::from(open || arriving.is_some())
        }
    };
    let ore_open = || best_ore_value().is_some();
    let schedule = || {
        let schedule = (REFINERIES_FIRST + frame / REFINERY_FRAMES).min(max_refineries);
        if needs_ore {
            ore_schedule(refineries, schedule, ore_open)
        } else {
            schedule
        }
    };
    let refinery_target = || {
        if slave_miner_economy {
            (REFINERIES_FIRST + frame / 5000).min(5)
        } else if per_field {
            // One more refinery every `REFINERY_FRAMES` as before, and one
            // more sooner for an ore field no refinery of it serves.
            per_field_target(refineries, schedule(), field_target)
        } else {
            schedule()
        }
    };
    let mobile_refinery_in_production = slave_miner_economy
        && supply::pending(sim, &view)
            .any(|id| profiles.get(id).is_some_and(|p| p.deploys_into_refinery));
    let econ_ready = if slave_miner_economy {
        refineries >= 1 && (refineries >= 2 || harvesters >= 10 || money >= 1500)
    } else {
        refineries >= REFINERIES_FIRST && (harvesters >= 3 || money >= 1500)
    };
    let tech_time = |frames: i32| {
        frame >= u32::try_from(frames).unwrap_or(0)
            && (state.army.strategy.approach != Approach::Defend || money >= 3500)
            && factories.war_factories > 0
            && if tuning.smart_macro {
                econ_ready && (own_army_value >= 4000 || money >= 2000)
            } else {
                money >= LAB_CREDITS
            }
    };
    let (wants_radar, wants_lab) = if land_reach {
        // A protected economy can race to the lab. Fortifications and
        // aircraft are also reasons to unlock specialist counters early.
        let adapt = tuning.next_gen
            && (siege_pressure
                || situation.enemy_air.value >= 1500
                || (money >= 2500 && own_army_value >= 5500));
        let by = |normal: i32, early: i32| if adapt { normal.min(early) } else { normal };
        (tech_time(by(tuning.radar_frames, 3300)), tech_time(by(tuning.lab_frames, 5400)))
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
            .production()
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
                    .and_then(|object| sim.interner().object_type(object.type_id, rules))
                    .is_some_and(|ty| {
                        rules
                            .build_weapons_types
                            .iter()
                            .any(|id| id.eq_ignore_ascii_case(&ty.id))
                    })
            })
            || sim
                .houses()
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
            wanted_from_roster(
                sim,
                rules,
                &view,
                Some(&roster),
                &rules.build_weapons_types,
            )
        } else {
            None
        }
    };
    let refinery = || {
        let target =
            if tuning.smart_macro && factories.war_factories == 0 && !war_factory_in_production {
                1
            } else {
                refinery_target()
            };
        if refineries < target && !mobile_refinery_in_production {
            wanted_refinery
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
    let wants_offensive_sw =
        wants_tactical_buildings && (money >= 4000 || (frame >= 18_000 && money >= 2000));
    let tech = || {
        if wants_radar {
            wanted_building_with_context(
                sim,
                rules,
                &view,
                profiles,
                Some(&roster),
                !land_reach || island || needs_shuttle_yard,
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
    // `RefineriesPerField=`: the refinery for such a field goes ahead of the
    // radar, battle lab and multipliers.
    let field_first = || {
        per_field
            && refineries >= first_refineries
            && !mobile_refinery_in_production
            && field_target() > refineries
    };
    // Once two delivery points have a working income, spend the next
    // building slot on the next legal unlock. Construction draws money
    // over time, so a low cash balance between deliveries is normal.
    let opening_tech = || {
        if !tuning.next_gen || !tuning.smart_macro || factories.war_factories == 0
            || refineries < first_refineries
        {
            return None;
        }
        // A cut-off base needs a route off its island before pursuing
        // technology. If no yard is legal here, still try the next unlock.
        if !land_reach && factories.naval_yards == 0
            && let Some(index) = tech()
            && rules.building_type_at(index).is_some_and(|ty| ty.naval)
        {
            return Some(index);
        }
        let income = !slave_miner_economy && harvesters >= REFINERIES_FIRST && !situation.income_inactive;
        let index = wanted_building_with_context(
            sim, rules, &view, profiles, Some(&roster),
            false, true, true, false, false, factories.airfields,
        )?;
        let ty = rules.building_type_at(index)?;
        let unlock = rules.build_radar_types.iter().chain(&rules.build_tech_types)
            .any(|name| name.eq_ignore_ascii_case(&ty.id));
        let funded = money >= 2 * LAB_CREDITS && sim.cost_of(owner, ty, rules) <= money - LAB_CREDITS;
        // Even between loads, prefer this unlock over another fixed
        // refinery. The landing and income recovery paths run separately.
        let expanding = !slave_miner_economy && refinery().is_some();
        (unlock && (income || funded || expanding)).then_some(index)
    };
    let wanted_before = state.wanted_building;
    // Spare power (`PowerMargin=`): a power plant first while on low power,
    // else ahead of the rest once the base has its war factory and
    // refineries.
    let power = power_margin::need_with_context(
        sim,
        rules,
        &view,
        profiles,
        Some(&roster),
        tuning,
        factories.war_factories,
        refineries,
        slave_miner_economy,
    );
    // Idle infantry at home goes into its Bio Reactors first; a power plant
    // only for what they do not cover (`FillBioReactors=`).
    // Use the full building price here, even when a later emergency
    // exception would release those credits to the army.
    let construction_reserve = sim.houses().get(&owner)
        .and_then(|h| rules.building_type_at(h.ai_production().building_choice()))
        .map_or(0, |t| sim.cost_of(owner, t, rules).max(t.cost).max(0));
    let mut reactor_recruit = None;
    let power = if controls_forces
        && tuning.fill_bio_reactors
        && !module_claims(
            sim.houses(),
            sim.ext_modules(),
            owner,
            vera20k_wasm_ext_abi::DOMAIN_ABILITIES,
        ) {
        let power = army::fill_bio_reactors(
            sim,
            rules,
            &view,
            profiles,
            tuning,
            &mut state.army,
            &mut orders,
            power,
            &mut log,
        );
        groups.extend(orders.into_groups());
        let recruits = || {
            use crate::sim::ai_unit_choice::UnitChoiceKind;
            profiles.production_candidates(UnitChoiceKind::Infantry).iter().filter_map(
                |&(index, id, profile)| {
                    let p = profiles.profile_at(profile);
                    if p.kind != model::Kind::Infantry || p.spy || p.c4 || p.can_c4
                        || p.detect_disguise || p.flies || p.no_manual_enter
                    {
                        return None;
                    }
                    let ty = sim.interner().object_type(id, rules)?;
                    roster.can_build(sim, rules, ty).then_some((index, ty))
                },
            )
        };
        let mut covered = false;
        if let Some(need) = power.or(advance_power)
            && tuning.next_gen && factories.barracks > 0
            && !situation.wants_engineer && !situation.repair_engineer && !situation.wants_spy
            && situation.detector.is_none()
            && !matches!(situation.approach, Approach::LastStand | Approach::Defend)
            && let Some((index, ty, enough)) =
                army::train_for_power(sim, rules, &view, &state.army, need, recruits(), power.is_none())
            && can_train_for_power(money, construction_reserve, sim.cost_of(owner, ty, rules))
        {
            let pending = sim.production().factories().holders_insertion_ordered()
                .filter(|(_, f)| f.owner() == owner)
                .filter_map(|(_, f)| f.object())
                .filter_map(|o| sim.interner().object_type(o.type_id, rules))
                .find(|t| t.category == crate::rules::object_type::ObjectCategory::Infantry);
            if pending.is_none() {
                reactor_recruit = Some(index as i32);
            }
            covered = enough && pending.is_none_or(|t| t.id.eq_ignore_ascii_case(&ty.id));
        }
        if covered {None} else {power}
    } else {
        power
    };
    let wanted_power_cell: std::cell::OnceCell<Option<i32>> = std::cell::OnceCell::new();
    let wanted_power = || {
        *wanted_power_cell.get_or_init(|| {
            if tuning.power_margin {
                power_margin::available_plant(sim, rules, &view, &roster, true)
            } else {
                wanted_from_roster(sim, rules, &view, Some(&roster), &rules.build_power_types)
            }
        })
    };
    // Start charging before optional production upgrades and additional ore fields.
    // A base that is losing its income or needs a replacement yard cannot race.
    let mut direct_order = None;
    let mut race_reserve = 0;
    let early_launcher = || {
        if !tuning.next_gen || !tuning.multi_tactics || tuning.turtle
            || !sim.session().game_options().super_weapons
            || !has_yard || refineries == 0 || factories.war_factories == 0
            || situation.income_inactive || situation.approach == Approach::LastStand
            || (own_army_value < 3000 && money < 4000)
            || (situation.approach == Approach::Defend && money < 2500)
            || module_claims(sim.houses(), sim.ext_modules(), owner, vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS)
        {
            return None;
        }
        let established = refineries >= REFINERIES_FIRST && harvesters >= REFINERIES_FIRST;
        if !established && (situation.incoming_siege || situation.approach == Approach::Defend
            || situation.wants_mcv || situation.save_for_mcv) {
            return None;
        }
        let (next, launcher, reserve) = army::superweapons::strike::launcher(
            sim, rules, &view, profiles, &roster, money, established,
        )?;
        let ty = rules.building_type_at(next)?;
        let concurrent = plans_strategy.then(|| {
            army::superweapons::strike::overlap(sim, rules, &view, ty, !established, money)
        }).flatten();
        // Do not complete a powered launcher into a blackout.
        if sim.power_states().get(&owner).is_some_and(|grid| {
            let (out, drain) = grid.effective_totals();
            out.saturating_add(ty.power) < drain
                && grid.blackout_remaining(sim.session().binary_frame()) == 0
                && !grid.has_drained_power_source()
        }) && let Some(plant) = wanted_power() {
            // A funded lab can start in the free building queue. Leave the
            // next building request on power while this order finishes.
            if plans_strategy && next != launcher && !situation.incoming_siege
                && situation.approach != Approach::Defend
                && let Some(id) = army::superweapons::strike::lab_first(
                    sim, rules, &view, !established, money, ty, launcher, plant)
            {
                return Some((plant, Some(id), reserve));
            }
            return Some((plant, concurrent, reserve));
        }
        Some((next, concurrent, reserve))
    };
    let extend_navy = || {
        if !tuning.next_gen || !tuning.expand_bases || factories.war_factories == 0
            || !econ_ready || money < 4500 || view.frame % 600 >= 90 || situation.income_inactive
        { return None; }
        let house = sim.houses().get(&owner)?;
        let index = wanted_from_roster(sim, rules, &view, Some(&roster), &rules.shipyard_types)?;
        let yard = rules.building_type_at(index)?;
        let failed = site_failed(house, index);
        if factories.naval_yards == 0 && !failed { return None; }
        // Extra yards share the ship queue. Only invest in faster production
        // when a warship is in production and another yard really speeds it up.
        let capacity = (!land_reach || view.contacts().any(|e| e.kind == model::Kind::Naval)) && !situation.save_for_mcv && !situation.wants_mcv
            && current_ship.and_then(|id| profiles.get(id)).is_some_and(|p|
                p.kind == model::Kind::Naval && p.hits_ships)
            && !yard.exclude_from_multiple_factory_bonus()
            && yard_capacity(factories.naval_yards, money.saturating_sub(situation.building_reserve),
                yard.cost, rules.production.multiple_factory.bits())
            && sim.power_states().get(&owner).is_some_and(|power| {
                let (output, drain) = power.effective_totals();
                output.saturating_add(yard.power) > drain
            });
        let site = crate::sim::commander_bridge::planned_sea(
            sim, rules, owner, yard, capacity, &state.memory);
        match site {
            Some(true) if factories.naval_yards > 0 && !failed && house.ai_production().naval_allowed() => Some(index),
            None if failed && factories.naval_yards == 0 => {
                let plant = wanted_power()?;
                let ty = rules.building_type_at(plant)?;
                (ty.base_normal
                    && ty.power > 0
                    && crate::sim::commander_bridge::safe_shore_power(rules, ty)
                    && !site_failed(house, plant)
                    && view.own.iter().filter(|u| sim.interner().resolve(u.type_id) == ty.id).count() < 4
                    && crate::sim::commander_bridge::planned_sea(sim, rules, owner, ty, false, &state.memory) == Some(true))
                    .then_some(plant)
            }
            _ => None,
        }
    };
    let power_plant = |low: bool| power.filter(|need| need.low == low).and_then(|_| wanted_power());
    // While the enemy aircraft it remembers near its base outweigh its
    // anti-aircraft defenses, one more goes ahead of the rest
    // (`AirDefense=`). With `TowerCaps=`, the fliers that threaten its
    // buildings weigh, and only while its towers' cap and power have room
    // for one (`sim::ai_tower_caps`).
    let air_defense = || {
        if !tuning.air_defense || tuning.turtle {
            return None;
        }
        if !tuning.tower_caps {
            let raid = army::air_raid(&view, &state.memory, profiles, tuning);
            return (raid.value > anti_air_defenses(&view, profiles))
                .then(|| anti_air_defense_with_roster(sim, rules, &view, profiles, &roster, None))
                .flatten();
        }
        let mut towers = crate::sim::ai_tower_caps::Towers::of(
            sim.entities(),
            sim.interner(),
            rules,
            owner,
            Some(&state.memory),
            crate::sim::ai_tower_caps::recent_raid(state.army.raid, state.army.raid_frame, frame),
            tuning.next_gen,
        );
        if towers.air.salvo > 0 && let Some(power) = sim.power_states().get(&owner) {
            towers.limit_to_grid(power, sim.session().binary_frame());
        }
        if !towers.anti_air_room()
            || (towers.air.salvo == 0 && towers.air.value <= anti_air_defenses(&view, profiles))
        {
            return None;
        }
        anti_air_defense_with_roster(
            sim, rules, &view, profiles, &roster, Some((&towers, &state.memory)),
        )
    };
    // `RebuildBarracks=`: a barracks it lost comes back ahead of the rest.
    let training_capacity = || {
        // Only an actual shortage of profitable conversion recruits
        // warrants spending on another infantry production bonus.
        let (_, price) = batch?;
        if !has_yard || situation.income_inactive || situation.save_for_mcv
            || situation.wants_mcv || tuning.turtle || !tuning.next_gen
            || matches!(situation.approach, Approach::LastStand | Approach::Defend)
        {
            return None;
        }
        let index = wanted_from_roster(sim, rules, &view, Some(&roster), &rules.build_barracks_types)?;
        let ty = rules.building_type_at(index)?;
        let house = sim.houses().get(&owner)?;
        if site_failed(house, index) || ty.exclude_from_multiple_factory_bonus()
            || profiles.get(sim.interner().get(&ty.id)?)?.factory != Some(crate::rules::object_type::FactoryType::InfantryType)
            || !sim.power_states().get(&owner).is_some_and(|power| {
                let (output, drain) = power.effective_totals();
                output.saturating_add(ty.power) > drain
            }) {
            return None;
        }
        extra_training(factories.barracks, money.saturating_sub(situation.building_reserve),
            sim.cost_of(owner, ty, rules), price, rules.production.multiple_factory.bits())
            .then_some(index)
    };
    let lost_barracks = || {
        // Do not let the surviving oil post mask a lost home barracks.
        let lone_post = plans_strategy && has_yard && tuning.rebuild_barracks
            && factories.barracks == 1
            && army::oil_post::cannot_supply_home(
                sim, rules, &view, profiles, home_infantry_reach,
            );
        let count = if lone_post { 0 } else { factories.barracks };
        if !rebuilds_barracks(tuning, count, refineries, first_refineries) {
            return None;
        }
        let index = wanted_from_roster(
            sim,
            rules,
            &view,
            Some(&roster),
            &rules.build_barracks_types,
        )?;
        (!site_failed(sim.houses().get(&owner)?, index)).then_some(index)
    };
    // Low power first (AA defenses go dark without it), then the first war
    // factory, a lost barracks and anti-aircraft defense, then spare power, a
    // field's refinery, and the building its MCV lacks ahead of tech.
    // Establish the core before spare power, defenses and tech. Only
    // promote legal orders, so alternative tech trees can still progress.
    let opening = || {
        if frame >= crate::sim::commander_bridge::OPENING_FRAMES
            || !tuning.next_gen || !tuning.smart_macro || !has_yard
            || factories.war_factories > 0 || war_factory_in_production
        {
            return None;
        }
        let powered = power_margin::owns_plant(sim, rules, &view, profiles, tuning);
        let pick = |list: &[String]| {
            wanted_from_roster(sim, rules, &view, Some(&roster), list)
                .filter(|&idx| !site_failed(&sim.houses()[&owner], idx))
        };
        if !powered {
            let plant = if tuning.power_margin && rules.ares_form() {
                wanted_power()
            } else {
                pick(&rules.build_power_types)
            };
            if plant.is_some() {
                return plant;
            }
        }
        if factories.barracks == 0 && let Some(idx) = pick(&rules.build_barracks_types) {
            return Some(idx);
        }
        if refineries == 0 { refinery() } else { first_war_factory() }
    };
    let can_defend = econ_ready && money >= 2000;
    let outpost_raids = if tuning.next_gen && yard_count >= 2
        && (can_defend || view.formation.force.hp > 0)
    {
        outpost_raiders(sim.entities(), sim.interner(), rules, &view, profiles)
    } else {
        Vec::new()
    };
    let exposed_yard = || {
        if !can_defend || outpost_raids.is_empty() {
            return None;
        }
        let house = sim.houses().get(&owner)?;
        let mut caps = crate::sim::ai_tower_caps::Towers::with_commander(
            sim.entities(), sim.interner(), sim.houses(), rules, owner, frame, Some(state),
        );
        if let Some(power) = sim.power_states().get(&owner) {
            caps.limit_to_grid(power, sim.session().binary_frame());
        }
        expansion_defense(rules, sim.interner(), profiles, &caps, &outpost_raids, |tower, raid| {
            if site_failed(house, tower.base_plan_type_index) || !roster.can_build(sim, rules, tower) {
                return None;
            }
            let cost = sim.cost_of(owner, tower, rules).max(0);
            if cost > money / 2 {
                return None;
            }
            sim.yard_tower_site(rules, owner, tower, raid)?;
            Some(cost)
        })
    };
    // Secure the PCV prerequisite before late-game structures consume
    // the remaining build area. A Slave Miner needs no refinery chain.
    let grinder = || {
        if !tuning.next_gen
            || !slave_miner_economy
            || factories.war_factories == 0
            || !has_yard
            || money < 2500
        {
            return None;
        }
        mcv_prerequisite_with_roster(sim, rules, &view, &roster, McvPriority::CheapestGrinder)
    };
    let oil_post = || {
        if !plans_strategy
            || !has_yard
            || !econ_ready
            || factories.barracks < 1
            || factories.war_factories < 1
            || situation.income_inactive
            || situation.incoming_siege
            || situation.save_for_mcv
            || situation.wants_mcv
            || army::oil_post::emergency(&view, &state.army)
            || !state
                .memory
                .objects
                .values()
                .any(|e| e.building && !e.lost && e.hp > 0)
        {
            return None;
        }
        army::oil_post::building(
            sim,
            rules,
            &view,
            profiles,
            &roster,
            state,
            factories.barracks,
            money,
            i64::from(own_army_value),
        )
    };
    let gap_generator = || {
        if !tuning.next_gen || !econ_ready || situation.income_inactive
            || frame % 300 >= tuning.think_frames.max(1) as u32
        {
            return None;
        }
        let house = sim.houses().get(&owner)?;
        let grid = sim.power_states().get(&owner)?;
        if crate::sim::commander_bridge::gap_order_pending(
            house, sim.production(), sim.interner(), rules, owner,
        ) {
            return None;
        }
        rules.all_objects()
            .filter(|ty| {
                ty.gap_generator && ty.gap_radius_in_cells > 0
                    && ty.category == crate::rules::object_type::ObjectCategory::Building
                    && !site_failed(house, ty.base_plan_type_index)
                    && crate::sim::commander_bridge::gap_budget(
                        grid, sim.session().binary_frame(), money, sim.cost_of(owner, ty, rules), ty.power,
                    )
                    && roster.can_build(sim, rules, ty)
                    && sim.gap_site(rules, owner, ty).is_some()
            })
            .max_by_key(|ty| ty.gap_radius_in_cells)
            .map(|ty| ty.base_plan_type_index)
    };
    state.wanted_building = power_plant(true)
        .or_else(|| (tuning.next_gen && tuning.multi_tactics && !tuning.turtle
            && army::superweapons::strike::needs_plant(sim, rules, owner))
            .then(wanted_power).flatten())
        .or(urgent_depot)
        .or_else(opening)
        .or_else(first_war_factory)
        .or_else(lost_barracks)
        // Secure the landing before a local defense fills the only foundation.
        .or_else(|| landed.and_then(|_| refinery()))
        .or_else(|| {
            // Respond to actual aircraft first. A precautionary tower can
            // wait until the first charge starts.
            if let Some((next, concurrent, reserve)) = early_launcher() {
                let raid = army::air_raid(&view, &state.memory, profiles, tuning);
                let cover = view.army().filter(|u| !u.docked && !u.in_team
                    && model::distance_sq(u.cell, view.base_center) <= 16 * 16)
                    .filter_map(|u| profiles.get(u.type_id).filter(|p| p.hits_air())
                        .map(|p| p.value(u.hp))).sum::<i64>();
                if raid.value > cover + anti_air_defenses(&view, profiles)
                    && let Some(tower) = air_defense()
                {
                    return Some(tower);
                }
                race_reserve = reserve;
                direct_order = concurrent;
                return Some(next);
            }
            air_defense()
        })
        .or_else(exposed_yard)
        .or_else(grinder)
        .or_else(|| {
        if refineries >= first_refineries && (tuning.smart_macro || money >= TECH_FIRST_CREDITS) {
            power_plant(false)
                .or_else(opening_tech)
                .or_else(|| field_first().then(refinery).flatten())
                .or_else(extend_navy)
                .or(mcv_prerequisite)
                .or_else(oil_post)
                .or_else(|| {
                    if !tuning.next_gen || !tuning.smart_macro || !econ_ready
                        || factories.war_factories == 0 || situation.income_inactive
                        || money < 3000 || own_army_value < 6000 {return None;}
                    national::expansion(sim,rules,&view,state,profiles,&factories,&roster,
                        situation.hold_jets,wanted_power)
                })
                .or_else(training_capacity)
                .or_else(tech)
                .or_else(refinery)
                .or_else(gap_generator)
        } else {
            refinery().or(mcv_prerequisite).or_else(tech)
        }
    });
    if arriving.is_some() || state.outpost_refinery.is_some() {
        let active = sim
            .production()
            .factories()
            .holders_insertion_ordered()
            .filter(|(_, f)| {
                f.owner() == owner
                    && f.category() == crate::sim::production::ProductionCategory::Building
            })
            .filter_map(|(_, f)| f.object())
            .find(|o| {
                sim.interner()
                    .object_type(o.type_id, rules)
                    .is_some_and(crate::sim::commander_bridge::stationary_refinery)
            })
            .and_then(|o| o.entity_id);
        let requesting = wanted_refinery.is_some() && state.wanted_building == wanted_refinery;
        state.outpost_refinery = match (state.outpost_refinery, active) {
            (Some(mut trip), Some(id)) if trip.product.is_none_or(|p| p == id) => {
                trip.product = Some(id);
                Some(trip)
            }
            (prior, None) if requesting && (landed.is_some() || best_ore_value().is_none_or(|v| v < FIELD_MIN_VALUE)) => {
                arriving.map(|goal| {
                    // Repeated requests while the yard is busy must not reset the deadline.
                    prior.filter(|r| r.goal == goal && r.product.is_none()).unwrap_or(
                        crate::sim::commander_state::OutpostRefinery {
                            goal,
                            product: None,
                            since: frame,
                        },
                    )
                })
            }
            // The last move ends before the yard becomes a build provider.
            // Keep its brief claim while the old product is being placed.
            (Some(trip), None) if tuning.next_gen && trip.product.is_none()
                && frame.saturating_sub(trip.since) < 180 => Some(trip),
            _ => None,
        };
    }
    if log_on {
        if let Some(index) = mcv_prerequisite
            && state.wanted_building == Some(index)
            && (frame % 900 < tuning.think_frames.max(1) as u32 || wanted_before != Some(index))
            && let Some(building) = rules.building_type_at(index)
        {
            log.push(format!(
                "wants an MCV it may not build yet: builds its {} first",
                building.id
            ));
        }
        if let Some(need) = power
            && wanted_before != state.wanted_building
            && state.wanted_building == wanted_power()
        {
            log.push(format!(
                "power: output {} drain {} wants {} spare{}: a power plant first",
                need.output,
                need.drain,
                need.reserve,
                if need.low { ", low power" } else { "" },
            ));
        }
    }
    // The factories leave the credits the base's next building needs, unless
    // it is a defense or a wall. Under `SmartMacro=yes`, never freeze combat
    // production for superweapons, and once the core economy is online, only
    // reserve for power while the standing army is depleted.
    situation.building_reserve = sim.houses().get(&owner).map_or(0, |house| {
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
    let (mut plan, notes) = production::plan_with_roster(
        sim,
        rules,
        &view,
        profiles,
        &factories,
        &situation,
        tuning,
        &own_army,
        Some(&roster),
    );
    if controls_forces && tuning.next_gen && factories.naval_yards > 1 {
        let mut launch = army::Orders::new(owner, sim.session().tick(), frame);
        army::shipyard::select_primary_yard(
            sim,
            &view,
            profiles,
            current_ship,
            plan.naval.first().copied(),
            &mut launch,
        );
        groups.extend(launch.into_groups());
    }
    if let Some(type_id) = direct_order {
        groups.push(vec![CommandEnvelope::new(
            owner, sim.session().tick(), crate::sim::command::Command::QueueProduction { type_id },
        )]);
    }
    plan.reserve = situation.building_reserve;
    if staging && plan.lead[0] > 0 && army::superweapons::sphere_eta(sim, rules, owner).is_some()
        && let Some(gun) = plan.unit.first().and_then(|&idx| {
            rules.type_array_at(crate::rules::object_type::ObjectCategory::Vehicle, idx)
        })
        && sim.interner().get(&gun.id) == state.army.warp_plan.and_then(|p| p.striker)
        && let Some(ty) = sim.houses().get(&owner).and_then(|h| rules.building_type_at(h.ai_production().building_choice()))
        && ty.power <= 0 && !ty.construction_yard
    {
        // Leave enough for one gun. Keep the rest of the construction
        // reserve intact so smaller purchases cannot drain the ore delivery.
        let price = sim.cost_of(owner, gun, rules).max(1);
        // The building may debit several ticks between planning and purchase.
        if money >= price {
            plan.reserve = plan.reserve.min((money - price - price / 3).max(0));
        }
    }
    // A house without a yard cannot spend a stale building reserve.
    // Use the vehicle the factory can actually build. A captured factory
    // can offer a different MCV, and a started one only needs its balance.
    if tuning.next_gen && !has_yard {
        plan.reserve = 0;
    }
    if replace_yard {
        let replacement = mcv_owed.or_else(|| {
            let first = *plan.unit.first()?;
            let mcv = rules.type_array_at(crate::rules::object_type::ObjectCategory::Vehicle, first)?;
            let profile = profiles.get(sim.interner().get(&mcv.id)?)?;
            if profile.kind != model::Kind::Mcv {
                return None;
            }
            let price = crate::sim::world::cost_of(sim.interner(), sim.houses(), owner, mcv, rules);
            (!situation.income_inactive || money >= price).then_some(price)
        });
        plan.reserve = replacement.unwrap_or(0).max(0);
    }
    if staging && !situation.incoming_siege && !situation.wants_mcv && !situation.save_for_mcv
        && !matches!(situation.approach, Approach::Defend | Approach::LastStand)
        && let Some(gun) = state.army.warp_plan.and_then(|p| p.striker)
    {
        race_reserve = army::superweapons::strike::payload_cost(sim, rules, &view, &situation.warp_guns, gun);
    }
    if race_reserve > 0 {
        let gun = state.army.warp_plan.filter(|_| staging).and_then(|p| p.striker);
        army::superweapons::strike::optional_orders(sim, rules, owner, &mut plan, money, race_reserve, gun);
    }
    let tops = |plan: &Plan| {
        (
            plan.unit.first().copied(),
            plan.naval.first().copied(),
            plan.infantry.first().copied(),
            plan.aircraft.first().copied(),
        )
    };
    let batch_recruit = batch.and_then(|(index, cost)| {
        (factories.barracks > 0 && !situation.wants_engineer && !situation.repair_engineer
            && !situation.wants_spy && situation.detector.is_none()
            && money >= cost).then_some(index)
    });
    if let Some(index) = reactor_recruit.or(batch_recruit) {
        plan.infantry.retain(|&i|i!=index);
        plan.infantry.insert(0,index);
        plan.lead[2]=1;
        plan.near[2]=0;
    }
    if tuning.next_gen && !tuning.turtle && factories.barracks > 0
        && reactor_recruit.is_none() && !situation.wants_engineer && !situation.repair_engineer
        && !situation.wants_spy && situation.detector.is_none()
        && !matches!(situation.approach, Approach::LastStand | Approach::Defend)
    {
        use crate::sim::ai_unit_choice::UnitChoiceKind;
        // An affordable fast scout can start collecting long before
        // teleport technology or an advanced infantry factory is available.
        let runner = |p: &model::Profile| p.kind == model::Kind::Infantry
            && (p.teleport_move || (p.detect_disguise && p.hits_ground && p.speed>=6))
            && p.speed > 0 && !p.flies && !p.spy && !p.c4 && !p.repairs;
        let have = view.own.iter().filter(|u| profiles.get(u.type_id).is_some_and(runner)).count();
        if have < 2 && profiles.production_candidates(UnitChoiceKind::Infantry).iter()
            .any(|&(_, _, i)| runner(profiles.profile_at(i)))
            && have < army::pickups::remote_land(sim, rules, &view, profiles)
            && !supply::pending(sim, &view).any(|id| profiles.get(id).is_some_and(runner))
            && let Some((_, index)) = profiles
                .production_candidates(UnitChoiceKind::Infantry)
                .iter()
                .filter_map(|&(index, id, i)| {
                    let ty = sim.interner().object_type(id, rules)?;
                    let cost = sim.cost_of(owner, ty, rules);
                    (runner(profiles.profile_at(i)) && roster.can_build(sim, rules, ty)
                        && money.saturating_sub(situation.building_reserve) >= cost.saturating_mul(2))
                        .then_some(((!profiles.profile_at(i).teleport_move,cost), index as i32))
                }).min()
        {
            plan.infantry.retain(|&i| i != index);
            plan.infantry.insert(0, index);
            plan.lead[2] = 1;
            plan.near[2] = 0;
        }
    }
    if plans_strategy
        && factories.barracks > 1
        && !groups.iter().flatten().any(|env| match env.payload {
            crate::sim::command::Command::TogglePrimaryFactory { entity_id } => view
                .unit(entity_id)
                .and_then(|b| profiles.get(b.type_id))
                .is_some_and(|p| {
                    p.factory == Some(crate::rules::object_type::FactoryType::InfantryType)
                }),
            _ => false,
        })
    {
        let allow = !replace_yard
            && has_yard
            && reactor_recruit.is_none()
            && !situation.income_inactive
            && !situation.incoming_siege
            && !situation.wants_mcv
            && !situation.save_for_mcv
            && !situation.repair_engineer
            && !situation.wants_spy;
        let mut local = army::Orders::new(owner, sim.session().tick(), frame)
            .with_structure_avoidance(army::StructureAvoidance::new(sim, rules, &view, profiles));
        army::oil_post::train(
            sim,
            rules,
            &view,
            profiles,
            &roster,
            &state.army,
            &mut plan,
            allow,
            &mut local,
        );
        groups.extend(local.into_groups());
    }
    if curtain {
        army::superweapons::party::train(sim, rules, &view, profiles, &roster,
            &mut state.army, &mut plan, &situation, money);
    }
    if log_on && tops(&plan) != tops(&state.plan) {
        log.push(format!("builds {}", notes.join(" ")));
    }
    state.plan = plan;
    if frame >= state.last_report.saturating_add(900) {
        state.last_report = frame;
        if log_on {
        let army = &own_army;
        let (enemy_units, enemy_defenses) = view.known_enemy(&state.memory, profiles);
        let buildings = state
            .memory
            .objects
            .values()
            .filter(|object| object.building)
            .count();
        let money = crate::sim::credit_income::available_money(sim.houses(), owner);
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
        let base_plan = sim.houses().get(&owner).map_or_else(String::new, |house| {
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
                    crate::sim::commander_bridge::base_node_building(sim, owner, node).is_none()
                })
                .take(3)
                .map(|node| format!("{}x{}", building(node.type_or_control), node.retry_count))
                .collect();
            let yards: Vec<String> = sim
                .production()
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
                            .map_or("-", |object| sim.interner().resolve(object.type_id)),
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
            sim.houses()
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
            model::ratio(army, &situation.enemy, profiles),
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
    }
    // Placement runs after this think. Keep the actual local contact
    // even if the unit representing its formation is far from the yard.
    // Do this after the force totals already counted those members.
    for (raid, _) in outpost_raids {
        if state.memory.objects.contains_key(&raid.id) {
            continue;
        }
        state.memory.objects.insert(raid.id, view::Remembered {
            owner: raid.owner,
            type_id: raid.type_id,
            cell: raid.cell,
            hp: raid.hp,
            seen: frame,
            building: false,
            lost: false,
            cargo: raid.cargo.clone(),
        });
    }
    evacuation.apply(&mut state.army, &mut groups);
    (groups, log)
}

/// With no way over the water for its land units (`StrandedArmy=`): its land
/// army reaches no enemy, and it has no naval yard to build transports, no
/// construction yard to build one and no vehicle that deploys into one. What
/// its army may then be worth before it stops building land units, else 0.
fn stranded_army(
    tuning: &BrainTuning,
    land_reach: bool,
    naval_yards: i32,
    has_yard: bool,
    has_mcv: bool,
) -> i64 {
    if tuning.stranded_army > 0 && !land_reach && naval_yards == 0 && !has_yard && !has_mcv {
        i64::from(tuning.stranded_army)
    } else {
        0
    }
}

/// `RebuildBarracks=`: with no barracks standing once it has its first
/// refineries, it wants one back ahead of its tech; its base plan alone puts
/// the barracks behind every building the commander brings forward.
fn rebuilds_barracks(
    tuning: &BrainTuning,
    barracks: i32,
    refineries: u32,
    first_refineries: u32,
) -> bool {
    tuning.rebuild_barracks && barracks == 0 && refineries >= first_refineries
}

fn report(sim: &Simulation, owner: InternedId, frame: u32, log: Vec<String>) {
    if log::log_enabled!(target: "vera_ai", log::Level::Debug) {
        let name = sim.house_display_name(owner);
        for line in log {
            log::debug!(target: "vera_ai", "{name} f={frame}: {line}");
        }
    }
}

/// What one transport is counted to carry before it has any: a landing
/// craft's or a hovercraft's twelve places.
const FERRY_LOAD: i32 = 12;

/// The refineries a base wants at first, one more each `REFINERY_FRAMES`,
/// and the most.
const REFINERIES_FIRST: u32 = 2;
const REFINERY_FRAMES: u32 = 6000;
const REFINERIES_MOST: u32 = 4;
/// `RefineriesPerField=`: the ore no refinery of it serves that a site it
/// may build on holds for one more refinery sooner than the schedule.
const FIELD_MIN_VALUE: i64 = 4_000;
/// `RefineryNeedsOre=`: the ore no refinery of it serves that a site it may
/// build on holds for a refinery the clock adds: what `RefineryAtOre=` puts a
/// refinery by.
const NEEDS_ORE_VALUE: i64 = 1_500;

fn additional_ore_needed(refineries: u32, harvesters: u32) -> i64 {
    // A new field must support the refinery, plus another miner load
    // for each existing miner beyond one per refinery.
    FIELD_MIN_VALUE + i64::from(harvesters.saturating_sub(refineries)) * NEEDS_ORE_VALUE
}

#[test]
fn mature_fields_need_more_ore_when_miners_already_share_refineries() {
    assert_eq!(additional_ore_needed(2, 1), FIELD_MIN_VALUE);
    assert_eq!(additional_ore_needed(3, 6), 8500);
    assert_eq!(additional_ore_needed(6, 12), 13000);
}
/// `RefineriesPerField=`: the most refineries standing it builds more for.
const FIELD_REFINERIES_MOST: u32 = 6;

/// A base whose army reaches the enemy by land wants a radar and a battle
/// lab while it has `LAB_CREDITS` to spare, and puts them ahead of its
/// refineries past `REFINERIES_FIRST` while it has `TECH_FIRST_CREDITS`.
const LAB_CREDITS: i32 = 3000;
const TECH_FIRST_CREDITS: i32 = 10000;

/// The first type of `list` the house's player could build now, as a
/// BuildingType index.
fn wanted_from_roster(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    roster: Option<&crate::sim::commander_bridge::PlayerBuildRoster<'_>>,
    list: &[String],
) -> Option<i32> {
    let house = sim.houses().get(&view.owner)?;
    let building = crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        list,
        sim.interner().resolve(house.house_type_id()),
        house.side_index(),
        sim.session().game_options().super_weapons,
    )?;
    roster
        .is_some_and(|r| r.can_build(sim, rules, building))
        .then_some(building.base_plan_type_index)
}

#[cfg_attr(not(test), allow(dead_code))]
fn wanted_from(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    list: &[String],
) -> Option<i32> {
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner);
    wanted_from_roster(sim, rules, view, Some(&roster), list)
}

#[cfg(test)]
fn field_refinery_target(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    refineries: u32,
) -> u32 {
    if refineries < REFINERIES_FIRST {
        return REFINERIES_FIRST;
    }
    if refineries >= FIELD_REFINERIES_MOST {
        return refineries;
    }
    let Some(building) = wanted_from(sim, rules, view, &rules.build_refinery_types)
        .and_then(|index| rules.building_type_at(index))
    else {
        return refineries;
    };
    let open = crate::sim::commander_bridge::refinery_field_best_value(
        sim,
        rules,
        view.owner,
        building,
        FIELD_MIN_VALUE,
    )
    .is_some();
    refineries + u32::from(open)
}

/// `RefineriesPerField=`: the refineries it wants, never fewer than the
/// `schedule`; once it has them, the field's target, asked only then.
fn per_field_target(refineries: u32, schedule: u32, field: impl FnOnce() -> u32) -> u32 {
    if refineries < schedule {
        schedule
    } else {
        field().max(schedule)
    }
}

/// `RefineryNeedsOre=`: the refineries the `schedule` wants, but past its
/// first ones not one more than it has while no site it may build on holds
/// ore no refinery of it serves (`open`, asked only then).
fn ore_schedule(refineries: u32, schedule: u32, open: impl FnOnce() -> bool) -> u32 {
    if refineries >= REFINERIES_FIRST && refineries < schedule && !open() {
        refineries
    } else {
        schedule
    }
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

/// What its standing anti-aircraft defenses cost (`AirDefense=`).
fn anti_air_defenses(view: &view::View, profiles: &model::Profiles) -> i64 {
    view.own
        .iter()
        .filter(|object| object.kind == model::Kind::Defense)
        .filter_map(|object| profiles.get(object.type_id))
        .filter(|profile| profile.hits_air())
        .map(|profile| i64::from(profile.cost))
        .sum()
}

/// The cheapest anti-aircraft defense it may build now, as a BuildingType
/// index (`AirDefense=`): a base defense that hits aircraft, of a kind
/// whose site has not failed twice.
#[cfg(test)]
fn anti_air_defense(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    profiles: &model::Profiles,
) -> Option<i32> {
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner);
    anti_air_defense_with_roster(sim, rules, view, profiles, &roster, None)
}

/// The nearest uncovered raider of each type at each remote yard.
fn outpost_raiders<'a>(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    view: &'a view::View,
    profiles: &model::Profiles,
) -> Vec<(&'a view::Seen, crate::sim::ai_tower_caps::YardRaid)> {
    use crate::sim::ai_tower_caps::{industrial_center, yard_raiders};
    let owner = view.owner;
    let Some(core) = industrial_center(entities, interner, rules, owner) else {
        return Vec::new();
    };
    let mut result = Vec::new();
    for yard in view
        .own
        .iter()
        .filter(|u| u.cell != core && profiles.get(u.type_id).is_some_and(|p| p.construction_yard))
    {
        let Some(building) = entities.get(yard.id) else {
            continue;
        };
        let intruders = view.intruders(profiles, std::iter::once((yard.cell, 24)));
        let contacts = intruders
            .iter()
            .filter(|e| e.hp > 0 && view.enemies.contains(&e.owner))
            .map(|e| (e.type_id, e.cell));
        for threat in yard_raiders(entities, interner, rules, owner, core, building, contacts) {
            if let Some(raid) = intruders.iter().copied().find(|e| {
                e.type_id == threat.type_id
                    && e.cell == threat.cell
                    && e.hp > 0
                    && view.enemies.contains(&e.owner)
            }) {
                result.push((raid, threat));
            }
        }
    }
    result
}

/// A nearby short-range attacker may warrant a tower even if all of
/// the existing towers are near the home yard.
fn expansion_defense(
    rules: &RuleSet,
    interner: &StringInterner,
    profiles: &model::Profiles,
    caps: &crate::sim::ai_tower_caps::Towers,
    raids: &[(&view::Seen, crate::sim::ai_tower_caps::YardRaid)],
    price: impl Fn(
        &crate::rules::object_type::ObjectType,
        &crate::sim::ai_tower_caps::YardRaid,
    ) -> Option<i32>,
) -> Option<i32> {
    use crate::rules::object_type::ObjectCategory;
    use crate::sim::ai_tower_caps::yard_gun;
    raids.iter().find_map(|(raid, approach)| {
        let target = profiles.get(raid.type_id)?;
        let threat = interner.object_type(raid.type_id, rules)?;
        rules
            .type_array_ids(ObjectCategory::Building)
            .iter()
            .filter_map(|id| rules.building_type_at(rules.building_type_index(id)?))
            .filter(|b| yard_gun(rules, b, threat) && caps.allows(rules, b))
            .filter(|b| {
                interner
                    .get(&b.id)
                    .and_then(|id| profiles.get(id))
                    .is_some_and(|gun| gun.rate_vs(target) > 0)
            })
            .filter_map(|b| Some((price(b, approach)?, b.base_plan_type_index)))
            .min()
            .map(|(_, index)| index)
    })
}

fn anti_air_defense_with_roster(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    profiles: &model::Profiles,
    roster: &crate::sim::commander_bridge::PlayerBuildRoster<'_>,
    survey: Option<(
        &crate::sim::ai_tower_caps::Towers,
        &crate::sim::commander_state::Memory,
    )>,
) -> Option<i32> {
    let house = sim.houses().get(&view.owner)?;
    let nodes = house.base_plan().nodes();
    profiles
        .aa_defense_plan_indices()
        .iter()
        .copied()
        .filter_map(|index| rules.building_type_at(index))
        .filter(|building| {
            let index = building.base_plan_type_index;
            !nodes
                .iter()
                .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES)
        })
        // The cheapest defense may draw more power than the next one,
        // or already be at the cap for powered towers.
        .filter(|building| roster.can_build(sim, rules, building))
        .filter(|building| {
            survey.is_none_or(|(caps, memory)| {
                caps.allows_request(
                    rules,
                    building,
                    sim.power_states().get(&view.owner),
                    sim.session().binary_frame(),
                ) && (caps.air.uncovered_missiles.is_empty()
                    || (caps.air.can_intercept(rules, building)
                        && sim.missile_tower_site(rules, view.owner, building, memory).is_some()))
            })
        })
        .min_by_key(|building| (building.cost, building.base_plan_type_index))
        .map(|building| building.base_plan_type_index)
}

/// The next of a naval yard (where `naval`), a radar and a battle lab
/// (where `lab`) the house lacks, while its player could build it; none
/// once it lacks one it cannot build yet. A building that twice found no
/// place to stand, or a naval one the house may not build, is passed over.
#[cfg(test)]
#[allow(
    clippy::too_many_arguments,
    reason = "test wrapper preserving original signature"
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
    let profiles = model::Profiles::new(sim.interner(), rules);
    let roster = crate::sim::commander_bridge::PlayerBuildRoster::of(sim, rules, view.owner);
    wanted_building_with_context(
        sim,
        rules,
        view,
        &profiles,
        Some(&roster),
        naval,
        lab,
        smart_macro,
        tactical_buildings,
        offensive_superweapons,
        airfields,
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "base tech priority inputs, kept explicit"
)]
fn wanted_building_with_context(
    sim: &Simulation,
    rules: &RuleSet,
    view: &view::View,
    profiles: &model::Profiles,
    roster: Option<&crate::sim::commander_bridge::PlayerBuildRoster<'_>>,
    naval: bool,
    lab: bool,
    smart_macro: bool,
    tactical_buildings: bool,
    offensive_superweapons: bool,
    airfields: i32,
) -> Option<i32> {
    let house = sim.houses().get(&view.owner)?;
    let country = sim.interner().resolve(house.house_type_id());
    let side = house.side_index();
    let super_weapons = sim.session().game_options().super_weapons;
    let naval_allowed = house.ai_production().naval_allowed();
    let nodes = house.base_plan().nodes();
    let can_build = |building| roster.is_some_and(|r| r.can_build(sim, rules, building));
    let lists = [
        &rules.shipyard_types,
        &rules.build_radar_types,
        &rules.build_tech_types,
    ];
    let wanted = 1 + usize::from(naval) + usize::from(lab);
    for list in lists.into_iter().skip(usize::from(!naval)).take(wanted) {
        let owned = view.own.iter().any(|object| {
            let name = sim.interner().resolve(object.type_id);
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
        let failed = nodes
            .iter()
            .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES);
        if failed || building.naval && !naval_allowed {
            continue;
        }
        if !can_build(building) {
            return None;
        }
        return Some(index);
    }
    let pick_unowned = |plan_indices: &[i32], check_owned: bool| -> Option<i32> {
        for &index in plan_indices {
            let Some(building) = rules.building_type_at(index) else {
                continue;
            };
            if check_owned {
                let target_id = sim.interner().get(&building.id);
                let owned = if let Some(tid) = target_id {
                    view.own.iter().any(|object| object.type_id == tid)
                } else {
                    view.own.iter().any(|object| {
                        sim.interner()
                            .resolve(object.type_id)
                            .eq_ignore_ascii_case(&building.id)
                    })
                };
                if owned {
                    continue;
                }
            }
            let failed = nodes
                .iter()
                .any(|node| node.type_or_control == index && node.retry_count >= FAILED_SITES);
            if failed || (building.naval && !naval_allowed) {
                continue;
            }
            if can_build(building) {
                return Some(index);
            }
        }
        None
    };
    if smart_macro && lab
        && let Some(idx) = pick_unowned(profiles.econ_multiplier_plan_indices(), true)
    {
        return Some(idx);
    }
    if tactical_buildings {
        if super_weapons
            && let Some(idx) = pick_unowned(profiles.tactical_sw_plan_indices(), true)
        {
            return Some(idx);
        }
        if super_weapons
            && offensive_superweapons
            && let Some(idx) = pick_unowned(profiles.offensive_sw_plan_indices(), true)
        {
            return Some(idx);
        }
        if airfields == 0
            && let Some(idx) = pick_unowned(profiles.airfield_plan_indices(), false)
        {
            return Some(idx);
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
                model::Part::Plain(type_id) => sim.interner().resolve(type_id).to_owned(),
                model::Part::Gunner(carrier, gunner) => format!(
                    "{}+{}",
                    sim.interner().resolve(carrier),
                    sim.interner().resolve(gunner)
                ),
                model::Part::Rider(carrier, rider) => format!(
                    "{}@{}",
                    sim.interner().resolve(rider),
                    sim.interner().resolve(carrier)
                ),
                model::Part::Hull(carrier) => format!("{}(hull)", sim.interner().resolve(carrier)),
                model::Part::AirHull(carrier) => {
                    format!("{}(air-hull)", sim.interner().resolve(carrier))
                }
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

#[cfg(all(test, tests_sim_commander))]
mod tests;

#[cfg(all(test, tests_sim_commander))]
#[path = "air_tests.rs"]
mod air_tests;

#[cfg(all(test, tests_sim_commander))]
#[path = "island_tests.rs"]
mod island_tests;

#[cfg(all(test, tests_sim_commander))]
#[path = "rebuild_barracks_tests.rs"]
mod rebuild_barracks_tests;

#[cfg(all(test, tests_sim_commander))]
#[test]
fn shared_thinks_hold_the_period_after_one_phase_change() {
    for frame in 0..30 {
        for interval in [1, 25, 30, 31, 35, 45, 60] {
            let ordinary = next_think(frame, interval, false);
            let aligned = next_think(frame, interval, true);
            assert_eq!(ordinary, frame + interval as u32);
            if matches!(interval, 30 | 45 | 60) {
                assert_eq!(aligned % 15, 2);
                assert!((ordinary..ordinary + 15).contains(&aligned));
            } else {
                assert_eq!(aligned, ordinary);
            }
            assert_eq!(next_think(aligned, interval, true) - aligned, interval as u32);
        }
    }
    assert_eq!(next_think(u32::MAX - 2, 30, true), u32::MAX);
}

#[cfg(all(test, tests_sim_commander))]
#[path = "home_rally_tests.rs"]
mod home_rally_tests;

fn yard_capacity(yards: i32, spare: i32, cost: i32, multiplier: u32) -> bool {
    // Positive IEEE-754 factors below one reduce the time per ship.
    (1..=2).contains(&yards) && multiplier > 0 && multiplier < 1.0f32.to_bits()
        && spare >= cost.max(1500).saturating_mul(4 * yards)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn extra_yards_need_surplus_and_a_real_speed_bonus() {
    let fast = 0.8f32.to_bits();
    assert!(yard_capacity(1, 9000, 2000, fast));
    assert!(!yard_capacity(2, 9000, 2000, fast));
    assert!(yard_capacity(2, 20000, 2000, fast));
    assert!(!yard_capacity(3, 90000, 2000, fast));
    for factor in [0.0f32, 1.0, 1.5, -0.8] {
        assert!(!yard_capacity(1, 90000, 2000, factor.to_bits()));
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn grinder_priority_follows_the_house_mcv_prerequisites() {
    check_grinder_priority("FACT,RIGHT", false, false);
    check_grinder_priority("FACT,TECH", true, false);
    check_grinder_priority(
        "FACT,RIGHT\nPrerequisite.Lists=1\nPrerequisite.List1=FACT,YARD",
        true,
        true,
    );
}

#[cfg(all(test, tests_sim_commander))]
fn check_grinder_priority(requirement: &str, ares: bool, alternative: bool) {
    use crate::rules::vera_ai::AiProfile;
    use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
    use crate::sim::house_state::HouseDifficulty;

    // Both grinders are buildable. Ares can redefine the stock TECH group.
    let _ares = crate::rules::ares_switch::read_ares_way(ares);
    let ini = clear_ground_ini(&format!(
        "[General]\nBaseUnit=OTHER,TRUCK\nPrerequisiteTech=CHEAP\n\
         [GenericPrerequisites]\nTECH=RIGHT,LAB\n\
         [AI]\nBuildConst=YARD\nBuildRefinery=MOBILE\nBuildWeapons=FACT\n\
         [Countries]\n0=Americans\n1=Russians\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [BuildingTypes]\n0=YARD\n1=MOBILE\n2=FACT\n3=CHEAP\n4=RIGHT\n5=LAB\n\
         [VehicleTypes]\n0=OTHER\n1=TRUCK\n2=MINER\n\
         [YARD]\nStrength=1000\nOwner=Russians\nConstructionYard=yes\nFactory=BuildingType\nUndeploysInto=TRUCK\nTechLevel=1\n\
         [MOBILE]\nStrength=1000\nOwner=Russians\nPrerequisite=YARD\nRefinery=yes\nUndeploysInto=MINER\nTechLevel=1\n\
         [FACT]\nStrength=1000\nOwner=Russians\nPrerequisite=YARD\nFactory=UnitType\nTechLevel=1\n\
         [CHEAP]\nStrength=800\nCost=100\nOwner=Americans,Russians\nPrerequisite=YARD\nGrinding=yes\nTechLevel=1\n\
         [RIGHT]\nStrength=800\nCost=900\nOwner=Americans,Russians\nPrerequisite=YARD\nGrinding=yes\nTechLevel=1\n\
         [LAB]\nStrength=800\nOwner=Russians\nTechLevel=1\n\
         [OTHER]\nStrength=1000\nOwner=Americans\nPrerequisite=FACT,CHEAP\nTechLevel=1\n\
         [TRUCK]\nStrength=1000\nSpeed=4\nOwner=Russians\nPrerequisite={requirement}\nDeploysInto=YARD\nTechLevel=1\n\
         [MINER]\nStrength=1000\nOwner=Russians\nDeploysInto=MOBILE\nTechLevel=1\n",
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &ini,
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .unwrap();
    assert_eq!(rules.ares_form(), ares);
    let mut sim = rival_arena_with_size(&rules, 1, 64);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.interner().get("Russians").unwrap();
    let house = sim.houses_mut_for_test().get_mut(&owner).unwrap();
    house.set_country_for_test(Some(owner));
    house.set_difficulty_for_test(HouseDifficulty::Hard);
    house.play_ai_profile(AiProfile::Adaptive, &rules, 0, 0);
    house.set_base_center_for_test(Some((10, 20)));
    house.economy_mut_for_test().set_credits_for_test(20_000);
    for (name, x, y) in [
        ("YARD", 10, 20),
        ("FACT", 14, 26),
        ("MOBILE", 4, 14),
        ("MOBILE", 4, 26),
    ] {
        sim.spawn_object(name, "Russians", x, y, 0, &rules).unwrap();
    }
    assert_eq!(house_mcv(&sim, &rules, owner).unwrap().id, "TRUCK");
    let tuning = BrainTuning {
        next_gen: true,
        smart_macro: true,
        ..Default::default()
    };
    let wanted = |sim: &Simulation| {
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let mut state = CommanderState::default();
        think(
            sim,
            &rules,
            &profiles,
            &tuning,
            owner,
            &mut state,
            Dice::new(1),
            true,
        );
        state.wanted_building
    };
    let wants_inland = |sim: &Simulation| {
        let profiles = model::Profiles::new(sim.interner(), &rules);
        let view = view::View::read(sim, &rules, &profiles, owner, false, false).unwrap();
        army::expand::wants_expansion_mcv(
            sim,
            &view,
            &view::Memory::default(),
            &rules,
            &army::ArmyState::default(),
            true,
            0,
            1,
            1,
            false,
            true,
            6000,
            4000,
            &tuning,
        )
    };
    // Reach the crowded-base threshold without adding a grinder.
    for x in 25..31 {
        sim.spawn_object("FACT", "Russians", x, 22, 0, &rules)
            .unwrap();
    }
    let right = rules.building_type_index("RIGHT").unwrap();
    if alternative {
        assert_eq!(
            house_mcv(&sim, &rules, owner)
                .unwrap()
                .ares_prerequisite_lists()
                .count(),
            2
        );
        assert_eq!(wanted(&sim), None, "the second list is already satisfied");
        assert!(
            wants_inland(&sim),
            "an alternative permits inland expansion"
        );
        return;
    }
    assert_eq!(wanted(&sim), Some(right));
    sim.spawn_object("CHEAP", "Russians", 17, 17, 0, &rules)
        .unwrap();
    assert_eq!(
        wanted(&sim),
        Some(right),
        "an unrelated grinder is no substitute"
    );
    assert!(!wants_inland(&sim), "only the foreign grinder is present");
    sim.spawn_object("RIGHT", "Russians", 20, 20, 0, &rules)
        .unwrap();
    assert_ne!(wanted(&sim), Some(right), "the prerequisite is satisfied");
    assert!(wants_inland(&sim));
    if ares {
        use crate::sim::command::Command;
        let truck = sim
            .spawn_object("TRUCK", "Russians", 12, 22, 0, &rules)
            .unwrap();
        let orders = |rules: &RuleSet| {
            let profiles = model::Profiles::new(sim.interner(), rules);
            let mut state = CommanderState::default();
            let mut tuning = tuning.clone();
            tuning.expand_bases = true;
            think(
                &sim,
                rules,
                &profiles,
                &tuning,
                owner,
                &mut state,
                Dice::new(1),
                true,
            )
            .into_iter()
            .flatten()
            .map(|order| order.payload)
            .collect::<Vec<_>>()
        };
        assert!(
            orders(&rules).iter().any(
                |order| matches!(order, Command::Move { entity_id, .. } if *entity_id == truck)
            )
        );
        // Sharing TECH alone must not trigger the mobile economy's
        // inland extension. With no new field, keep the spare mobile.
        rules.object_mut_for_test("MOBILE").unwrap().undeploys_into = None;
        assert!(!orders(&rules).iter().any(|order| matches!(
            order,
            Command::Move { entity_id, .. } | Command::DeployMcv { entity_id }
                if *entity_id == truck
        )));
    }
}


// Preserve cash for the recruits themselves. Each additional factory
// costs more relative to the time saved by a multiplicative bonus.
fn extra_training(count: i32, spare: i32, cost: i32, price: i32, multiplier: u32) -> bool {
    (1..4).contains(&count) && (1..1.0f32.to_bits()).contains(&multiplier)
        && spare >= cost.saturating_mul(count).saturating_add(price.saturating_mul(12))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn conversion_capacity_requires_cash_and_a_real_production_bonus() {
    let fast = 0.8f32.to_bits();
    assert!(extra_training(1, 3200, 500, 150, fast));
    assert!(extra_training(3, 4000, 500, 150, fast));
    assert!(!extra_training(3, 3200, 500, 150, fast));
    assert!(!extra_training(4, 50000, 500, 150, fast));
    assert!(!extra_training(1, 50000, 500, 150, 1.0f32.to_bits()));
}
