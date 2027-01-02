//! What VERA AI's commander has its factories build (docs/en/vera-ai.md).
//!
//! At each think it weighs every unit each of its factories can build
//! against the enemy it knows of, on its fronts: the units it has seen (and
//! before it has seen many, the enemy `PriorEnemy=` names), with `AirFront=`
//! its fliers apart from the rest, and the defenses and buildings it would
//! have to break. A candidate's worth is how much it
//! raises the army's Lanchester edge on each front, per credit
//! ([`super::model`]); an edge past `EDGE_ENOUGH` counts no more, so the
//! factories turn to the front the army is weaker on, such as fliers it has
//! nothing to shoot down with. The factories take the best they can pay for
//! ([`super::commander_choice`]); the harvester rule of the Unit chooser
//! still comes first. Of the choices worth at least `NEAR_UNIT_PERCENT` of
//! the best, the factory takes one at random. Where no land path leads to the enemy, its naval yard
//! builds transports for the land army first, and warships only where water
//! reaches the enemy.

use super::model::{Force, Kind, Part, Profile, Profiles, distance_sq, edge};
use super::view::{Memory, View};
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::vera_ai::BrainTuning;
use crate::sim::ai_unit_choice::UnitChoiceKind;
use crate::sim::commander_bridge::{PlayerBuildRoster, player_can_build};
use crate::sim::commander_state::{Approach, Plan};
use crate::sim::intern::InternedId;
use crate::sim::world::{Simulation, cost_of};

fn kind_slot(kind: UnitChoiceKind) -> usize {
    match kind {
        UnitChoiceKind::Unit => 0,
        UnitChoiceKind::NavalUnit => 1,
        UnitChoiceKind::Infantry => 2,
        UnitChoiceKind::Aircraft => 3,
    }
}

/// A unit worth at least this percent of the best counts as about as good.
const NEAR_UNIT_PERCENT: i128 = 90;

/// The house's factories.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Factories {
    pub barracks: i32,
    pub war_factories: i32,
    pub naval_yards: i32,
    pub airfields: i32,
    /// Docks of its airfields, for aircraft that land to reload.
    pub docks: i32,
}

impl Factories {
    pub(crate) fn of(view: &View, profiles: &Profiles, _rules: &RuleSet, _sim: &Simulation) -> Self {
        let mut factories = Self::default();
        for object in view
            .own
            .iter()
            .filter(|object| object.kind == Kind::Building || object.kind == Kind::Defense)
        {
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
            match profile.factory {
                Some(FactoryType::InfantryType) => factories.barracks += 1,
                Some(FactoryType::UnitType) if profile.naval_factory => factories.naval_yards += 1,
                Some(FactoryType::UnitType) => factories.war_factories += 1,
                Some(FactoryType::AircraftType) => {
                    factories.airfields += 1;
                    factories.docks += profile.docks;
                }
                _ => {}
            }
        }
        factories
    }
}

/// [`player_can_build`] in `sim`.
pub(crate) fn buildable(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> bool {
    player_can_build(
        sim.entities(),
        sim.interner(),
        sim.type_tech_levels(),
        sim.production(),
        sim.session(),
        sim.debug_tools(),
        sim.houses(),
        sim.trigger_runtime(),
        sim.ext_modules(),
        rules,
        owner,
        object,
    )
}

/// What the army stands against when it chooses what to build.
#[derive(Default)]
pub(crate) struct Situation {
    pub building_reserve: i32,
    pub approach: Approach,
    /// The enemy as one force, for the report.
    pub enemy: Force,
    /// The enemy's units (with `AirFront=`, those on the ground and the
    /// water), its fliers (with `AirFront=`), and its defenses and
    /// buildings.
    pub enemy_units: Force,
    pub enemy_air: Force,
    pub enemy_static: Force,
    /// The enemy vehicles it knows of, for the terror drones it builds
    /// (`DronePercent=`).
    pub enemy_vehicles: i32,
    /// Whether its land army can reach the enemy base.
    pub land_reach: bool,
    /// Whether ships can reach the enemy.
    pub naval_reach: bool,
    /// A building an engineer should take, if one is wanted.
    pub wants_engineer: bool,
    /// Transports carry the land army over the water.
    pub ferry: bool,
    /// How many more transports it wants.
    pub transports_wanted: i32,
    /// One construction vehicle needs a ferry during this production decision.
    pub island_load: Option<InternedId>,
    /// More land units wait at home than its transports carry in two trips.
    pub ferry_full: bool,
    pub ferry_room: i32,
    /// It has neither a construction yard nor a vehicle that deploys into one.
    pub wants_mcv: bool,
    /// Seats free in the army's carriers that infantry fires from
    /// ([`super::army::free_seats`]), by carrier type: each `Gunner=` carrier
    /// without its gunner, and each seat of `OpenTopped=` ones.
    pub gunner_seats: Vec<InternedId>,
    pub rider_seats: Vec<InternedId>,
    /// With `CrewPlan=`, one more `Gunner=` carrier would leave half of them
    /// or fewer empty past ten ([`super::army::free_seats`]): a new one
    /// counts empty.
    pub gunners_full: bool,
    /// The army wants more repairers ([`super::army::repair_need`]): an
    /// engineer for a carrier kept empty for one, and the carrier type to
    /// build while too few stand empty.
    pub repair_engineer: bool,
    pub repair_carrier: Option<InternedId>,
    /// A drop would pay with a flying transport the army lacks.
    pub lift_wanted: bool,
    pub raid_carrier: Option<InternedId>,
    /// A type that can actually carry the engineer to the island.
    pub tech_shuttle: Option<InternedId>,
    /// Open seats across staged flying transports waiting at home for combat
    /// drop infantry (`AirDrops=`).
    pub lift_seats: i64,
    /// Each front weighs by the root of the army's edge there
    /// (`BalanceFronts=`).
    pub balance: bool,
    pub incoming_siege: bool,
    /// Enemy defenses are heavy or prior attacks stalled/repulsed (`MultiTactics=`):
    /// shift factory priority toward siege/artillery units.
    pub siege_pressure: bool,
    /// Commander wants one Allied Spy to infiltrate an enemy building (`MultiTactics=`).
    pub wants_spy: bool,
    /// Over water, the requested spy must fit the available aircraft.
    pub spy_passenger: Option<InternedId>,
    /// The unit that sees through disguises it wants one more of at home
    /// (`SpyWatch=`, [`super::army::spy_watch`]).
    pub detector: Option<InternedId>,
    /// Its fliers were lost lately at `AIR_LESSON_HOLD` places or more
    /// (`AirLessons=`): its airfields build no new aircraft.
    pub hold_jets: bool,
    /// With no way over the water for its land units (`StrandedArmy=`):
    /// what its army may be worth before its factories stop building land
    /// units that cannot cross. 0: the usual [`FERRY_ARMY`].
    pub stranded_army: i64,
    /// No active income receipts are arriving (`!strategy::income_active`),
    /// so `SaveForBest=` must not hoard unspent credits waiting for an
    /// unaffordable unit.
    pub income_inactive: bool,
    /// Unit/naval production has waited long enough under trickle income or
    /// credit drain that `SaveForBest=` should relax when no retained choice
    /// is affordable.
    pub save_relaxed: bool,
    /// `ExpandEarly=`: it wants an MCV for a remote ore field and may expand
    /// now ([`super::army::expand::early_expansion`]): while its war factory
    /// can build that MCV, its factories start no fighting unit, so the
    /// money gathers for it.
    pub save_for_mcv: bool,
    /// With the yard gone, consider cheaper replacements if the first is unaffordable.
    pub replacing_yard: bool,
}

/// How near its base's middle, in cells, enemy land units raid it
/// ([`land_raid`]): as near as the strategy counts the local threat.
pub(crate) const LAND_RAID_CELLS: i32 = 16;

/// Whether an enemy land unit that fights (not a ship, not a flier) stands
/// within [`LAND_RAID_CELLS`] of its base's middle: its ships could not
/// stop it, its land units can.
pub(crate) fn land_raid(view: &View, profiles: &Profiles) -> bool {
    // Count every unit in a formation, even if its lead is outside the base.
    !view
        .nearby(
            std::iter::once((view.base_center, LAND_RAID_CELLS)),
            |enemy| {
                enemy.kind.fights()
                    && profiles
                        .get(enemy.type_id)
                        .is_some_and(|profile| !profile.naval && !profile.flies)
            },
        )
        .is_empty()
}

// The first controller needs one useful load. Additional controllers
// need enough legal targets for fresh captures after the initial fight.
fn control_demand(slots: usize, fielded_slots: usize) -> usize {
    slots.max(3).saturating_add(fielded_slots.saturating_mul(3))
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn more_controllers_require_more_capturable_targets() {
    assert_eq!(control_demand(3, 0), 3);
    assert_eq!(control_demand(3, 3), 12);
    assert_eq!(control_demand(4, 6), 22);
}

// A lift disables one hull, regardless of the weapon's nominal damage.
// Only count a working primary that actually installs an airborne locomotor.
fn lifts_armor(rules: &RuleSet, unit: &ObjectType) -> bool {
    unit.primary().and_then(|name| rules.weapon(name)).is_some_and(|w|
        !w.never_use && !w.suicide && w.range_leptons > 0
        && rules.weapon_warhead(w).is_some_and(|wh| wh.is_locomotor
            && wh.locomotor == crate::rules::locomotor_type::LocomotorKind::Jumpjet))
}

// A first specialist can cover a whole group. Ordinary production also
// weighs a guessed opening force. Only real contacts justify this priority.
fn specialist_for_group(
    rules: &RuleSet,
    sim: &Simulation,
    object: &ObjectType,
    profile: &Profile,
    view: &View,
    profiles: &Profiles,
) -> bool {
    let Some(weapon) = object.primary().and_then(|w| rules.weapon(w)) else {
        return false;
    };
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return false;
    };
    // A usable secondary must not qualify a disabled primary.
    if weapon.spawner
        || weapon.never_use
        || weapon.suicide
        || weapon.drain_weapon
        || warhead.bomb_disarm
        || (warhead.is_locomotor && !lifts_armor(rules, object))
        || warhead.temporal
        || weapon.range_leptons <= 0
        || weapon.minimum_range_leptons > weapon.range_leptons
        || profile.only_submerged
        || matches!(object.land_targeting, 1 | 2)
        || (!object.can_passive_acquire && !object.can_attack_move())
        || weapon
            .projectile
            .as_deref()
            .and_then(|id| rules.projectile(id))
            .is_some_and(|p| !p.ag || (rules.kratos() && p.aa && p.aa_only))
    {
        return false;
    }
    let range = weapon.range_leptons / 256;
    let (kind, needed) = if profile.kind == Kind::Vehicle && warhead.mind_control {
        let slots = |ty: &ObjectType| ty.primary().and_then(|id| rules.weapon(id))
            .filter(|w| !w.never_use && rules.weapon_warhead(w).is_some_and(|wh| wh.mind_control))
            .map_or(0, |w| w.damage.max(1) as usize);
        let installed = view.own.iter().filter(|u| u.kind == Kind::Vehicle)
            .filter_map(|u| sim.interner().object_type(u.type_id, rules))
            .map(slots).sum::<usize>();
        (Kind::Vehicle, control_demand(slots(object), installed))
    } else if profile.kind == Kind::Vehicle && lifts_armor(rules, object) {
        let installed = view.own.iter().map(|u| u.type_id).chain(super::supply::pending(sim, view))
            .filter_map(|id| sim.interner().object_type(id, rules))
            .filter(|ty| lifts_armor(rules, ty)).count();
        // Prefer one support vehicle for a group of tanks. Leave room
        // for line units before requesting another.
        (Kind::Vehicle, 4 + 7 * installed)
    } else if profile.kind == Kind::Infantry
        && !warhead.mind_control
        && !warhead.ivan_bomb
        && !warhead.psychedelic
        && !warhead.parasite
        && range >= 8
        && weapon.damage > 0
    {
        (Kind::Infantry, 4)
    } else {
        return false;
    };
    let Some(can_target) = crate::sim::commander_bridge::specialist_target_check(
        sim, rules, view.owner, object, weapon,
    ) else {
        return false;
    };
    let candidate = |id| {
        profiles.get(id).is_some_and(|p| {
            p.kind == kind
                && !p.flies
                && !p.naval
                && !p.underwater
                && (!warhead.is_locomotor || (!p.organic && p.ground_range < range
                    && profile.rate_vs(p) > 0))
                && (kind != Kind::Infantry || p.ground_range < range)
        })
    };
    let eligible = |e: &&super::view::Seen| {
        e.kind == kind && e.hp > 0 && !e.invulnerable && candidate(e.type_id) && can_target(e.id)
    };
    let individual = view.seen.iter().filter(eligible).take(needed).count();
    if individual == needed {
        return true;
    }
    // Avoid walking a grouped army that cannot supply the balance.
    // Its shares count bodies, but capture and immunity are per unit.
    let remaining = needed - individual;
    let support: i64 = view
        .formation
        .force
        .parts()
        .filter_map(|(part, share, _)| match part {
            Part::Plain(id) if candidate(id) => Some(share),
            _ => None,
        })
        .sum();
    support >= remaining as i64 * 100
        && view
            .formation_members()
            .filter(eligible)
            .take(remaining)
            .count()
            == remaining
}

/// Whether a factory keeps a choice worth `worth` beside the best, worth
/// `best`, with `SaveForBest=` at `percent`: one worth less than that share
/// of the best it would build only because it cannot pay for the best yet.
pub(crate) fn kept_for_best(best: i128, worth: i128, percent: i32) -> bool {
    percent <= 0 || best <= 0 || worth * 100 >= best * i128::from(percent)
}

/// Whether a barracks's best choice, worth `top`, is worth as much as the
/// best of the war factory's and the naval yard's (`SaveForBest=`): then it
/// does not wait for `InfantryCredits=`.
pub(crate) fn infantry_outranks(top: i128, unit_best: i128, naval_best: i128) -> bool {
    top > 0 && top >= unit_best.max(naval_best)
}

/// Whether a land unit at home counts as waiting for the transports: with
/// `FerryWalkers=`, only one that cannot cross the water by itself.
pub(crate) fn waits_for_ferry(profile: &Profile, walkers_only: bool) -> bool {
    !walkers_only || !crosses_water(profile)
}

/// What its army may be worth before its factories stop building land units
/// that neither reach the enemy nor have transports to carry them.
pub(crate) const FERRY_ARMY: i64 = 6000;

/// The enemy the factories plan against.
#[derive(Default)]
pub(crate) struct Planned {
    /// As one force.
    pub whole: Force,
    /// Its units; with `AirFront=`, those on the ground and the water.
    pub units: Force,
    /// Its fliers, with `AirFront=`.
    pub air: Force,
    /// Its defenses and buildings.
    pub statics: Force,
    /// Its vehicles on land, those a terror drone latches on to.
    pub vehicles: i32,
}

/// The enemy the factories plan against, from what the commander knows.
pub(crate) fn planning_enemy(
    view: &View,
    memory: &Memory,
    profiles: &Profiles,
    tuning: &BrainTuning,
    sim: &Simulation,
) -> Planned {
    let mut planned = Planned {
        whole: view.formation.force.clone(),
        units: view.formation.force.clone(),
        vehicles: view.formation.vehicles,
        ..Planned::default()
    };
    for object in memory.objects.values() {
        let Some(profile) = profiles.get(object.type_id) else {
            continue;
        };
        if matches!(profile.kind, Kind::Vehicle | Kind::Harvester)
            && !profile.naval
            && !profile.flies
        {
            planned.vehicles += 1;
        }
        let (percent, static_percent) = match profile.kind {
            Kind::Defense => (60, 100),
            Kind::Building => (15, 30),
            kind if kind.fights() => (100, 0),
            _ => (0, 0),
        };
        if percent > 0 {
            planned
                .whole
                .add_weighted(object.type_id, profile, object.hp, percent);
        }
        if static_percent > 0 {
            planned
                .statics
                .add_weighted(object.type_id, profile, object.hp, static_percent);
        } else if percent > 0 && tuning.air_front && profile.flies {
            planned.air.add(object.type_id, profile, object.hp);
        } else if percent > 0 {
            planned.units.add(object.type_id, profile, object.hp);
        }
    }
    if planned.units.value + planned.air.value < 4000 {
        for name in &tuning.prior_enemy {
            if let Some(type_id) = sim.interner().get(name)
                && let Some(profile) = profiles.get(type_id)
            {
                if tuning.air_front && profile.flies {
                    planned.air.add(type_id, profile, profile.hp);
                } else {
                    planned.units.add(type_id, profile, profile.hp);
                }
                if planned.whole.value < 4000 {
                    planned.whole.add(type_id, profile, profile.hp);
                }
            }
        }
    }
    planned
}

/// Whether a unit swims or hovers over the water.
pub(crate) fn crosses_water(profile: &Profile) -> bool {
    matches!(
        profile.zone,
        crate::rules::locomotor_type::MovementZone::Amphibious
            | crate::rules::locomotor_type::MovementZone::AmphibiousCrusher
            | crate::rules::locomotor_type::MovementZone::AmphibiousDestroyer
    )
}

/// The house's army as one force.
pub(crate) fn own_force(view: &View, profiles: &Profiles) -> Force {
    let mut force = Force::default();
    for object in view.army() {
        force.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
    }
    force
}

/// The share of the army's worth, in percent, past which infantry waits for
/// vehicles. Cheap infantry weigh well per credit, but a crowd of it fights
/// fewer at a time than it counts, dies to splash and crushing, and holds
/// nothing a tank force cannot: the army keeps a core of vehicles.
const INFANTRY_SHARE: i64 = 25;

/// Cheap infantry can fill the field before the first vehicle is even
/// available. Account for the starting force and for bodies as well as cost.
/// A rush at the base is a reason to keep the barracks running.
fn enough_on_foot(
    view: &View,
    factories: &Factories,
    infantry_value: i64,
    share: i64,
    rich: bool,
    vehicle_available: bool,
) -> bool {
    let danger = view
        .seen
        .iter()
        .any(|enemy| enemy.kind.fights() && distance_sq(enemy.cell, view.base_center) <= 22 * 22);
    let count = view
        .army()
        .filter(|unit| unit.kind == Kind::Infantry)
        .count();
    if factories.war_factories == 0 {
        // A cheap screen can be a little larger. Release this opening
        // limit even without a factory if production was interrupted.
        return view.frame < 4500 && !danger && (count >= 18 || infantry_value >= 2000);
    }
    if !vehicle_available {
        return false;
    }
    let budget = if danger {
        30
    } else if rich {
        24
    } else {
        16
    };
    share >= budget
        || (!danger && count >= 5 + view.army().filter(|u| u.kind == Kind::Vehicle).count())
}

/// The mobile core can both break a base and survive the approach. A
/// specialist may rate highly against one target but cannot do that job.
fn line_vehicle(p: &Profile) -> bool {
    p.kind == Kind::Vehicle
        && !p.parasite
        && p.hp >= 250
        && p.ground_range >= 4
        && p.rate_vs_buildings() > 0
        && p.crusher
        && !p.flies
}

fn air_pressure(total: i64, largest: i64, nearby: i64) -> i64 {
    // All planes already approaching us can combine. Distant rivals rarely
    // send their entire air forces to the same base at the same time.
    nearby.max(largest + total.saturating_sub(largest).max(0) / 5)
}

// A fast anti-air carrier can win on cost and speed even when most of
// the force already consists of support vehicles. Compare it with mobile
// ground armor, including lightly armored ambush vehicles.
fn gun_carrier(p: &Profile) -> bool {
    p.kind == Kind::Vehicle && p.gunner && p.hits_air() && !p.flies && !p.naval
}

fn ambush_vehicle(p: &Profile, ty: &ObjectType) -> bool {
    p.kind == Kind::Vehicle && ty.disguise_when_still && ty.spawns.is_none()
        && p.speed > 0 && !p.flies && !p.naval && !p.organic && !p.gunner
        && p.hits_land && p.hits_ground()
}

fn siege_weight(defenses: i64, share: i64) -> i128 {
    match (defenses, share) {
        (5000.., ..30) => 220,
        (5000.., _) => 150,
        _ => 135,
    }
}

// The generic and static-defense signals describe the same job.
fn siege_opportunity(weighted: i128, applied: i128) -> i128 {
    // Preserve independent modifiers such as veteran training.
    if applied >= 200 { weighted } else { weighted.saturating_mul(200) / applied }
}

fn ambush_target(gun: &Profile, target: &Profile) -> bool {
    target.kind == Kind::Vehicle && target.hits_ground()
        && gun.damaging_range[target.armor] > target.ground_range && gun.rate_vs(target) > 0
}

fn ambush_choice(score: i128, line: i128) -> i128 {
    if score <= 0 || line <= 0 {
        return score;
    }
    // Only reach the bottom of the existing near-tie band.
    score.max(line.saturating_mul(NEAR_UNIT_PERCENT).saturating_add(99) / 100)
}

fn balance_armor(carriers: i32, armor: i32, support: bool, line: bool) -> i128 {
    // When air cover is adequate, taper the score above one support
    // vehicle per four fighting vehicles. This never removes a choice.
    if support && carriers >= 2 && carriers * 4 > armor {
        (100 * armor.max(1) / (4 * carriers)).clamp(10, 90) as i128
    } else if line && carriers * 4 > armor {
        150
    } else {
        100
    }
}

/// Training improves fragile long-range and ambush vehicles too. They
/// need not meet the armor threshold for a front-line tank.
fn trained_vehicle(score: i128, ty: &ObjectType, p: &Profile) -> i128 {
    if !ty.trainable || p.naval || p.flies || p.kind != Kind::Vehicle {
        return score;
    }
    if p.chrono_striker || (ty.disguise_when_still && p.speed > 0
        && p.hits_ground() && p.hits_land && !p.only_submerged)
    {
        score.saturating_mul(2)
    } else if line_vehicle(p) {
        score.saturating_mul(3) / 2
    } else {
        score
    }
}

/// An edge past this, in millionths, counts no more: the army has enough on
/// that front.
const EDGE_ENOUGH: i128 = 4_000_000;

/// How much the units front weighs against the defenses' and buildings'.
/// With `AirFront=`, the units front's weight is shared between the enemy's
/// units on the ground and its fliers by their worth.
const UNITS_WEIGHT: i128 = 70;
const STATIC_WEIGHT: i128 = 30;

/// The army's edge on each front, each capped at [`EDGE_ENOUGH`] and with
/// `BalanceFronts=` taken to its root (in millionths still), and over the
/// enemy as one, uncapped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Edges {
    pub units: i128,
    pub air: i128,
    pub statics: i128,
    pub whole: i128,
}

/// The army's edges against the enemy of `situation`.
pub(crate) fn edges(army: &Force, situation: &Situation, profiles: &Profiles) -> Edges {
    let front = |enemy: &Force| {
        if enemy.is_empty() {
            return 0;
        }
        let capped = edge(army, enemy, profiles).clamp(0, EDGE_ENOUGH);
        if situation.balance {
            (capped * 1_000_000).isqrt()
        } else {
            capped
        }
    };
    Edges {
        units: front(&situation.enemy_units),
        air: front(&situation.enemy_air),
        statics: front(&situation.enemy_static),
        whole: edge(army, &situation.enemy, profiles),
    }
}

/// The weights of the units front on the ground and in the air: the units
/// front's, shared by the worth of the enemy's units and fliers.
fn unit_weights(situation: &Situation) -> (i128, i128, i128) {
    let (units_weight, static_weight) = if situation.approach == Approach::Defend {
        (90, 10)
    } else if situation.siege_pressure {
        (45i128, 55i128)
    } else {
        (UNITS_WEIGHT, STATIC_WEIGHT)
    };
    let air = i128::from(situation.enemy_air.value.max(0));
    let ground = i128::from(situation.enemy_units.value.max(0));
    if air <= 0 {
        return (units_weight, 0, static_weight);
    }
    let air_weight = units_weight * air / (air + ground);
    (units_weight - air_weight, air_weight, static_weight)
}

/// One candidate's worth: the army's edge it adds on the fronts, per 1000
/// credits, `with` being the army with it; where it adds none on any, a
/// little for its edge over the enemy as one (computed lazily only when the
/// per-front gain is non-positive).
pub(crate) fn worth(
    with: &Force,
    situation: &Situation,
    base: Edges,
    speed: i32,
    cost: i32,
    profiles: &Profiles,
) -> i128 {
    let front = |enemy: &Force| {
        if enemy.is_empty() {
            return 0;
        }
        let capped = edge(with, enemy, profiles).clamp(0, EDGE_ENOUGH);
        if situation.balance {
            (capped * 1_000_000).isqrt()
        } else {
            capped
        }
    };
    let (ground_weight, air_weight, static_weight) = unit_weights(situation);
    let mut gain = ((front(&situation.enemy_units) - base.units) * ground_weight
        + (front(&situation.enemy_air) - base.air) * air_weight
        + (front(&situation.enemy_static) - base.statics) * static_weight)
        / 100;
    if gain <= 0 {
        gain = (edge(with, &situation.enemy, profiles) - base.whole) / 1000;
    }
    // Faster units reach fights and targets sooner.
    let speed = i128::from(speed.clamp(3, 12));
    gain * 1000 * (88 + speed) / 100 / i128::from(cost.max(100))
}

/// A carrier of `type_id` that fires with infantry aboard, weighed as the
/// army would field it: with the gunner of `crew` (`Gunner=`), or full of
/// riders of one type of it (`OpenTopped=`), whichever is worth most with
/// their cost counted; and that infantry type.
#[allow(
    clippy::too_many_arguments,
    reason = "a candidate's inputs, kept explicit"
)]
fn crewed_worth(
    army: &Force,
    with: &mut Force,
    situation: &Situation,
    base: Edges,
    type_id: InternedId,
    profile: &Profile,
    cost: i32,
    crew: &[(InternedId, i32)],
    profiles: &Profiles,
) -> Option<(i128, InternedId)> {
    if profile.no_manual_enter {
        return None;
    }
    let mut best: Option<(i128, InternedId)> = None;
    for &(member, member_cost) in crew {
        let Some(walking) = profiles.get(member) else {
            continue;
        };
        if walking.size > profile.size_limit.max(1) {
            continue;
        }
        with.clone_from(army);
        let total = if profile.gunner {
            let gunner = Part::Gunner(type_id, member);
            let Some(armed) = profiles.part(gunner) else {
                continue;
            };
            with.add_part(gunner, armed, armed.hp, 100);
            cost + member_cost
        } else if profile.open_topped {
            let rider = Part::Rider(type_id, member);
            let Some(riding) = profiles.part(rider) else {
                continue;
            };
            let seats = profile.passengers / walking.size.max(1);
            if seats <= 0 {
                continue;
            }
            with.add(type_id, profile, profile.hp);
            for _ in 0..seats {
                with.add_part(rider, riding, riding.hp, 100);
            }
            cost + member_cost * seats
        } else {
            return None;
        };
        let value = worth(with, situation, base, profile.speed, total, profiles);
        if best.is_none_or(|(top, _)| value > top) {
            best = Some((value, member));
        }
    }
    best
}

/// Infantry of `type_id` weighed in a free seat of the army's carriers
/// ([`Situation::gunner_seats`], [`Situation::rider_seats`]): as a gunner
/// or firing out of one, whichever is worth most; and the carrier type.
/// With `CrewPlan=`, only the seats it would board
/// ([`super::crew_plan::would_board`]).
#[allow(
    clippy::too_many_arguments,
    reason = "a candidate's inputs, kept explicit"
)]
fn seat_worth(
    army: &Force,
    with: &mut Force,
    situation: &Situation,
    base: Edges,
    type_id: InternedId,
    profile: &Profile,
    cost: i32,
    profiles: &Profiles,
    tuning: &BrainTuning,
) -> Option<(i128, InternedId)> {
    let mut best: Option<(i128, InternedId)> = None;
    let mut tried: Vec<InternedId> = Vec::new();
    let seats = situation.gunner_seats.iter().chain(&situation.rider_seats);
    for &carrier in seats {
        if tried.contains(&carrier) {
            continue;
        }
        tried.push(carrier);
        let Some(carrying) = profiles.get(carrier) else {
            continue;
        };
        if profile.size > carrying.size_limit.max(1) {
            continue;
        }
        if tuning.crew_plan
            && !super::crew_plan::would_board(army, &situation.enemy, profiles, carrier, type_id)
        {
            continue;
        }
        with.clone_from(army);
        if carrying.gunner {
            let gunner = Part::Gunner(carrier, type_id);
            let Some(armed) = profiles.part(gunner) else {
                continue;
            };
            with.remove(Part::Plain(carrier), carrying, carrying.hp);
            with.add_part(gunner, armed, armed.hp, 100);
        } else {
            let rider = Part::Rider(carrier, type_id);
            let Some(riding) = profiles.part(rider) else {
                continue;
            };
            with.add_part(rider, riding, riding.hp, 100);
        }
        let value = worth(with, situation, base, carrying.speed, cost, profiles);
        if best.is_none_or(|(top, _)| value > top) {
            best = Some((value, carrier));
        }
    }
    best
}

/// What its army may be worth before its factories stop building land units
/// that neither reach the enemy nor have transports to carry them: the
/// usual [`FERRY_ARMY`], or with no way over the water at all
/// (`StrandedArmy=`), what it may keep to guard its home.
pub(crate) fn home_army_most(situation: &Situation) -> i64 {
    if situation.stranded_army > 0 {
        situation.stranded_army
    } else {
        FERRY_ARMY
    }
}

/// The commander's production plan.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn plan(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    factories: &Factories,
    situation: &Situation,
    tuning: &BrainTuning,
) -> (Plan, Vec<String>) {
    let army = own_force(view, profiles);
    let roster = PlayerBuildRoster::of(sim, rules, view.owner);
    plan_with_roster(
        sim,
        rules,
        view,
        profiles,
        factories,
        situation,
        tuning,
        &army,
        Some(&roster),
    )
}

#[allow(
    clippy::too_many_arguments,
    reason = "reuses precomputed own_force and PlayerBuildRoster from the commander think"
)]
pub(crate) fn plan_with_roster(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    factories: &Factories,
    situation: &Situation,
    tuning: &BrainTuning,
    army: &Force,
    roster: Option<&PlayerBuildRoster<'_>>,
) -> (Plan, Vec<String>) {
    let owner = view.owner;
    let can_build_obj = |object: &ObjectType| {
        roster.is_some_and(|r| r.can_build(sim, rules, object))
    };
    let base = edges(army, situation, profiles);
    let money = crate::sim::credit_income::available_money(sim.houses(), owner);
    let want_notes = super::logging_enabled();
    let is_siege_breaker = |profile: &Profile| profile.siege_breaker(tuning);
    let drone = |profile: &Profile| profile.parasite && !profile.naval;
    let mut aa_cover_cost: i64 = 0;
    let mut line_vehicle_cost: i64 = 0;
    let (mut carriers, mut armor, mut ambush) = (0, 0, 0);
    let can_raid_land = |p: &Profile| {
        p.flies && !p.airport_bound && p.hits_land && !p.only_submerged && p.hits_ground()
    };
    let airborne_infantry = |p: &Profile| {
        can_raid_land(p) && p.passengers == 0 && !p.repairs() && p.speed > 0
    };
    let mut mobile_air_count = 0;
    let mut air_wing_cost: i64 = 0;
    let mut airport_bound: i32 = 0;
    let mut infantry_value: i64 = 0;
    let mut siege_value: i64 = 0;
    let mut drones: i64 = 0;
    for object in view.army() {
        let Some(p) = profiles.get(object.type_id) else {
            continue;
        };
        let c = i64::from(p.cost);
        if p.hits_air() && !p.airport_bound {
            aa_cover_cost += c;
        }
        if tuning.next_gen && gun_carrier(p) {
            carriers += 1;
        } else if p.kind == Kind::Vehicle {
            let hidden = tuning.next_gen && sim.interner().object_type(object.type_id, rules)
                .is_some_and(|ty| ambush_vehicle(p, ty));
            if hidden || line_vehicle(p) {
                line_vehicle_cost += c;
                ambush += i32::from(hidden);
                armor += 1;
            }
        }
        if p.flies && !p.airport_bound {
            // Count every flier eligible for either recruitment bonus once.
            if can_raid_land(p)
                && (p.mobile_gunship()
                    || p.rate_vs_buildings() > 0
                    || (object.category.is_infantry()
                        && airborne_infantry(p)))
            {
                mobile_air_count += 1;
            }
            air_wing_cost += c;
        }
        if p.airport_bound {
            airport_bound += 1;
        }
        if object.kind == Kind::Infantry {
            infantry_value += c;
        }
        if is_siege_breaker(p) {
            siege_value += c;
        }
        if drone(p) {
            drones += 1;
        }
    }
    let incoming: Vec<_> = if tuning.next_gen && !tuning.turtle {
        view.contacts().filter(|e| e.kind == Kind::Naval
            && super::army::counterbattery::threatens(e, view, profiles)).collect()
    } else {
        Vec::new()
    };
    let air_target = incoming.first().and_then(|e| profiles.get(e.type_id));
    // Restrict both the normal naval score and priority builds to seas
    // reached by a friendly shipyard. Aircraft can cross between seas.
    let yards: Vec<_> = if !incoming.is_empty() && factories.naval_yards > 0 {
        view.own.iter()
            .filter(|u| profiles.get(u.type_id).is_some_and(|p| p.naval_factory))
            .filter_map(|u| super::army::zone_cell(
                sim, crate::rules::locomotor_type::MovementZone::Water, u.cell,
            )).collect()
    } else {
        Vec::new()
    };
    let incoming: Vec<_> = incoming.into_iter().filter(|e| {
        yards.iter().any(|&cell| super::army::counterbattery::same_sea(sim, cell, e.cell))
    }).collect();
    let naval_target = incoming.first().and_then(|e| profiles.get(e.type_id));
    let mut by_owner = std::collections::BTreeMap::new();
    let mut local_air = 0i64;
    if tuning.next_gen {
        for e in view.contacts() {
            let Some(p) = profiles.get(e.type_id).filter(|p| p.flies && p.hits_ground()
                && !p.only_submerged && p.speed > 0) else {continue};
            let value = p.value(e.hp);
            *by_owner.entry(e.owner).or_insert(0i64) += value;
            if distance_sq(e.cell,view.base_center) <= 36*36 {
                local_air += value;
            }
        }
    }
    let air_value = air_pressure(by_owner.values().sum(),by_owner.values().copied().max().unwrap_or(0),local_air);
    let urgent_air = local_air >= 1200 && aa_cover_cost * 2 < local_air;
    let needs_cover = tuning.next_gen && air_value >= 1200 && aa_cover_cost * 2 < air_value
        && (urgent_air || carriers < 2 || carriers * 2 < armor);

    let needs_armor = tuning.next_gen
        && situation.land_reach
        && !needs_cover
        && situation.enemy_air.value * 2 < situation.enemy_units.value
        && line_vehicle_cost < (army.value / 2).max(3500);
    // A larger army can afford to fly against more anti-air cover.
    // Keep the broader preference for fliers under a third of army value.
    let air_defense = if tuning.next_gen {
        let seats = view.contacts().filter(|e|profiles.get(e.type_id).is_some_and(|p|p.open_topped))
            .flat_map(|e|e.cargo.iter().filter_map(move |&id|profiles.part(Part::Rider(e.type_id,id))))
            .map(|r|i64::from(r.cost.max(0))).sum::<i64>();
        seats + situation.enemy.parts().filter_map(|(part, count, _)| {
            let p = profiles.part(part)?;
            p.hits_air().then_some(count * i64::from(p.cost) / 100)
        }).sum::<i64>()
    } else {
        0
    };
    let room = tuning.next_gen
        && !needs_cover
        && !situation.hold_jets
        && situation.enemy_static.value >= 1500
        && wing_room(mobile_air_count, air_wing_cost, army.value, situation.land_reach);
    let open_sky = room && air_defense < 1200 && air_wing_cost * 3 < army.value.max(4500);
    // A grounded army still needs armor. Over water the same factory can
    // invest more of its budget in gunships that can reach the target.
    let build_fliers = room
        && air_defense < (army.value / 8).clamp(1200, 4000)
        && !situation.income_inactive
        && !situation.save_for_mcv
        && !situation.wants_mcv
        && !matches!(situation.approach, Approach::Defend | Approach::LastStand);
    let build_wing = build_fliers && tuning.kite_air && (!needs_armor || line_vehicle_cost >= 3500);
    let house = sim.houses().get(&owner);
    let mut plan = Plan::default();
    let mut notes = Vec::new();
    // Infantry's share of the army's worth, in percent: cheap infantry
    // crowd, die to splash and crushing, and cannot break a base alone.
    // One drop holds nine vehicles, across every eligible type.
    let striker = |id| profiles.get(id).is_some_and(|p| p.chrono_striker);
    let prep = tuning.next_gen && tuning.multi_tactics && !tuning.turtle
        && !situation.income_inactive && !needs_cover && !situation.wants_mcv
        && !matches!(situation.approach, Approach::Defend | Approach::LastStand)
        && sim.session().game_options().super_weapons
        && super::army::sphere_eta(sim, rules, owner).is_some_and(|eta| eta <= 1800)
        && view.army().filter(|u| striker(u.type_id)).take(9).count() < 9;
    let infantry_share = infantry_value * 100 / army.value.max(1);
    let siege_share = siege_value * 100 / army.value.max(1);
    // Infantry the barracks may build for the carriers that fire with it
    // aboard, and what each costs.
    let crew: Vec<(InternedId, i32)> = if tuning.fill_carriers && factories.barracks > 0 {
        roster.map_or_else(Vec::new, |r| {
            super::crew_plan::crew_types_with_roster(sim, rules, owner, profiles, r)
        })
    } else {
        Vec::new()
    };
    let seats = tuning.fill_carriers
        && (!situation.gunner_seats.is_empty() || !situation.rider_seats.is_empty());
    // Count the capacity of live control weapons. A single multi-target
    // controller can take an entire line even before another one appears.
    let mut slots = 0i64;
    let mut captures = 0i64;
    let mut controllers = Vec::new();
    if tuning.next_gen && situation.land_reach && !tuning.turtle {
        for e in view.contacts() {
            let Some(p) = profiles.get(e.type_id) else { continue };
            if !p.vs_ground.iter().zip(&p.vs_plain).any(|(all, plain)| all > plain) {
                continue;
            }
            let manager = sim.entities().get(e.id).and_then(|u| u.capture_manager());
            slots += i64::from(manager.map_or(1, |m| m.max_control().max(1)));
            if let Some(m) = manager {
                captures += m.victims().filter(|&id| m.original_owner(id) == Some(owner)).count() as i64;
            }
            controllers.push(p);
        }
    }
    let pressure = control_pressure(slots, captures);
    let aa = |p:&Profile| p.hits_air() && p.air_range>0;
    let aa_reach = |e:&super::view::Seen| {
        let hull=profiles.get(e.type_id).filter(|q|aa(q)).map_or(0,|q|q.air_range);
        e.cargo.iter().filter_map(|&id|profiles.part(Part::Rider(e.type_id,id)))
            .filter(|r|aa(r)).fold(hull,|range,r|range.max(r.air_range))
    };
    let air_gap = pressure && view.contacts().any(|e| e.kind.building()
        && !e.invulnerable && profiles.get(e.type_id).is_some_and(|p| p.cost>=600 && !p.is_wall)
        && !view.contacts().any(|gun| {let r=aa_reach(gun);r>0
            && distance_sq(gun.cell,e.cell)<=(r.min(100)+2).pow(2)}));
    let mobile_screen = tuning.next_gen && view.contacts().filter(|e| profiles.get(e.type_id)
        .is_some_and(|p| aa_reach(e)>0 && p.speed>0)).take(4).count() >= 4;
    let drones_most = if tuning.drone_percent < 0 {
        i64::MAX
    } else {
        let usual = (i64::from(situation.enemy_vehicles) * i64::from(tuning.drone_percent) / 100).max(2);
        if pressure && tuning.drone_percent > 0 {
            usual.max(i64::from(situation.enemy_vehicles) / 2)
        } else { usual }
    };
    let reserve_for_counters = pressure && !situation.income_inactive
        && !situation.save_for_mcv && !situation.wants_mcv
        && money.saturating_sub(situation.building_reserve) >= 5000;
    let mut wing = 0;
    let mut air_screen_count = 0;
    let mut answers = [0i64; 2];
    let mut hunters = 0;
    if reserve_for_counters {
        for id in super::supply::supplied(sim, view, profiles, |u| u.kind.fights()) {
            let Some(p) = profiles.get(id) else { continue };
            wing += i64::from(p.sustained_raider()
                && sim.interner().object_type(id, rules).is_some_and(|ty| ty.ammo <= 0));
            if let Some(role) = land_answer(p, &controllers) { answers[role] += 1; }
            hunters += i64::from(drone(p) && p.immune_psionics);
            air_screen_count += i64::from(p.kind == Kind::Vehicle && p.hits_air());
        }
    }
    let wing_goal = if air_gap { (slots * 3).clamp(6, 24) } else { 0 };
    let screen_goal = if needs_cover || local_air >= 1200 {
        // Build a screen before a large raid reaches the perimeter.
        (local_air.max(air_value / 2) / 1000).clamp(4, 18)
    } else { 0 };
    // A test opponent's own units (`FavorUnits=`).
    let favored: Vec<InternedId> = tuning
        .favor_units
        .iter()
        .filter_map(|name| sim.interner().get(name))
        .collect();
    let mut best_vehicle: i128 = 0;
    let mut best_vehicle_saving_cost: i32 = 0;
    // `SaveForBest=`: not while defending, making a last stand, or without
    // active income (e.g. depleted/island maps where owning a harvester keeps
    // LastStand off).
    let save_for_best = if matches!(situation.approach, Approach::Defend | Approach::LastStand)
        || situation.income_inactive
    {
        0
    } else {
        tuning.save_for_best
    };
    // Reusable Force buffer so candidate evaluations avoid per-unit allocations.
    let mut scratch_with = Force::default();
    // Each kind's best choice, in slot order, and whether any unit retained by
    // SaveForBest (before relaxation) is currently affordable.
    let mut kind_best: [i128; 4] = [0; 4];
    let mut kind_kept_affordable: [bool; 4] = [false; 4];
    // `ExpandEarly=`: the war factory may build the MCV it saves for.
    let mut saving_for_mcv = false;
    // A shared queue with land access otherwise always serves the war
    // factory first. Reserve one affordable shore bombardment ship.
    let bombardment = |p: &Profile| {
        p.kind == Kind::Naval && p.ground_range >= 14 && p.rate_vs_buildings() > 0
    };
    let raid_coast = tuning.next_gen && !tuning.turtle && factories.naval_yards > 0 && !land_raid(view,profiles)
        && !situation.save_for_mcv && situation.approach!=Approach::LastStand
        && !view.army().any(|u| u.kind == Kind::Naval)
        && !super::supply::pending(sim, view)
            .any(|id| profiles.get(id).is_some_and(|p| p.kind == Kind::Naval));
    let raider = raid_coast.then(|| profiles.production_candidates(UnitChoiceKind::NavalUnit).iter()
        .filter_map(|&(_,id,_)|sim.interner().object_type(id,rules))
        .filter(|ty|ty.naval && can_build_obj(ty))
        .filter_map(|ty| {
            let id = sim.interner().get(&ty.id)?;
            let ship=profiles.get(id)?;
            let cost=cost_of(sim.interner(),sim.houses(),owner,ty,rules);
            if cost > money.saturating_sub(situation.building_reserve) {return None;}
            super::army::coastal_raid(sim,view,profiles,ship,None)?;
            Some((cost,id))
        }).min().map(|(_,id)|id)).flatten();
    let raid_coast = raider.is_some();
    let mut want_ship = tuning.next_gen
        && !rules.npatch()
        && (situation.naval_reach || raid_coast)
        && factories.naval_yards > 0
        && !situation.save_for_mcv
        && situation.approach != Approach::LastStand
        && !land_raid(view, profiles)
        && !view.army().any(|u| profiles.get(u.type_id).is_some_and(bombardment))
        && !super::supply::pending(sim, view).any(|id| profiles.get(id).is_some_and(bombardment));
    let mut first_ship = None;
    for kind in [
        UnitChoiceKind::Unit,
        UnitChoiceKind::NavalUnit,
        UnitChoiceKind::Infantry,
        UnitChoiceKind::Aircraft,
    ] {
        let has_factory = match kind {
            UnitChoiceKind::Unit => factories.war_factories > 0,
            UnitChoiceKind::NavalUnit => {
                factories.naval_yards > 0 && (situation.naval_reach || situation.ferry || raid_coast || situation.transports_wanted > 0)
            }
            UnitChoiceKind::Infantry => factories.barracks > 0,
            UnitChoiceKind::Aircraft => factories.airfields > 0,
        };
        if !has_factory {
            continue;
        }
        // Infantry waits for money while vehicles can be built, but for
        // engineers, requested spies, and the seats free in the army's carriers.
        let infantry_waits = situation.approach != Approach::LastStand
            && kind == UnitChoiceKind::Infantry
            && factories.war_factories > 0
            && (money < tuning.infantry_credits
                || (save_for_best > 0 && money < best_vehicle_saving_cost))
            && !situation.wants_engineer
            && !situation.repair_engineer
            && !situation.wants_spy;
        // A waiting barracks still builds the watch's infantry detector, and
        // only it (and the seats): the list below keeps nothing else.
        let detector_waits = infantry_waits
            && situation
                .detector
                .and_then(|detector| profiles.get(detector))
                .is_some_and(|profile| profile.kind == Kind::Infantry);
        // With `SaveForBest=`, a barracks whose best is worth as much as the
        // best of the war factory and naval yard does not wait: it decides
        // once it has weighed its choices.
        let infantry_saves = save_for_best > 0 && infantry_waits;
        let mut infantry_waits = infantry_waits;
        if infantry_waits
            && !seats
            && situation.lift_seats == 0
            && !detector_waits
            && !infantry_saves
        {
            continue;
        }
        let category = kind.category();
        // Worth, index, type, the infantry a carrier counts with or the
        // carrier infantry counts in, and whether that is a free seat.
        let mut unlocked = std::collections::BTreeSet::new();
        let mut raiders = std::collections::BTreeSet::new();
        let mut scored: Vec<(i128, i32, InternedId, Option<InternedId>, bool)> = Vec::new();
        let mut field_guard = None;
        let mut line_guard = None;
        let mut engineer = None;
        let mut spy = None;
        let mut detector = None;
        let mut repairer = None;
        let mut transport = None;
        let mut lift = None;
        let mut raid_carrier = None;
        let mut mcv = None;
        let mut mcv_price = i32::MAX;
        let type_ids = rules.type_array_ids(category);
        for &(index, type_id, profile_idx) in profiles.production_candidates(kind) {
            let Some(id) = type_ids.get(index) else {
                continue;
            };
            let Some(object) = rules.object_in_category(category, id) else {
                continue;
            };
            let profile = profiles.profile_at(profile_idx);
            if tuning.next_gen && super::national::skip(rules, object, profile) {
                continue;
            }
            if situation.raid_carrier == Some(type_id) && kind == UnitChoiceKind::Unit
                && !situation.wants_mcv && !situation.save_for_mcv
                && cost_of(sim.interner(), sim.houses(), owner, object, rules)
                    <= money.saturating_sub(situation.building_reserve)
                && can_build_obj(object)
            {
                raid_carrier = Some(index as i32);
                continue;
            }
            if profile.kind == Kind::Engineer {
                if (situation.wants_engineer || situation.repair_engineer)
                    && engineer.is_none()
                    && can_build_obj(object)
                {
                    engineer = Some(index as i32);
                }
                continue;
            }
            if tuning.multi_tactics && profile.spy {
                if situation.wants_spy && spy.is_none()
                    && situation.spy_passenger.is_none_or(|id| id == type_id)
                    && can_build_obj(object)
                {
                    spy = Some(index as i32);
                }
                continue;
            }
            // A unit that sees through disguises, for the watch at home.
            if situation.detector == Some(type_id) {
                if detector.is_none() && can_build_obj(object) {
                    detector = Some(index as i32);
                }
                continue;
            }
            // A carrier for a repairer the army wants comes first.
            if situation.repair_carrier == Some(type_id)
                && repairer.is_none()
                && can_build_obj(object)
            {
                repairer = Some(index as i32);
            }
            // A house without a construction yard builds one first.
            if profile.kind == Kind::Mcv {
                if situation.wants_mcv
                    && (mcv.is_none() || (situation.replacing_yard && mcv_price > money))
                    && can_build_obj(object)
                {
                    let price = cost_of(sim.interner(), sim.houses(), owner, object, rules);
                    if mcv.is_none() || price < mcv_price {
                        mcv = Some(index as i32);
                        mcv_price = price;
                    }
                }
                continue;
            }
            if profile.kind == Kind::Transport
                && situation.tech_shuttle.is_some_and(|shuttle| shuttle != type_id)
            {
                continue;
            }
            if profile.kind == Kind::Transport && profile.flies && !profile.no_manual_enter {
                // A flying transport only for a drop that would pay.
                if situation.lift_wanted && lift.is_none() && can_build_obj(object) {
                    lift = Some(index as i32);
                }
                continue;
            }
            if profile.kind == Kind::Transport && !profile.no_manual_enter {
                if situation.transports_wanted > 0
                    && (situation.island_load.is_none_or(|id| sim.interner().object_type(id, rules)
                        .is_some_and(|mcv| super::army::island_ore::carries(rules, profile, object, mcv))))
                    && transport.is_none()
                    && matches!(
                        profile.zone,
                        crate::rules::locomotor_type::MovementZone::Amphibious
                            | crate::rules::locomotor_type::MovementZone::AmphibiousCrusher
                            | crate::rules::locomotor_type::MovementZone::AmphibiousDestroyer
                    )
                    && can_build_obj(object)
                {
                    transport = Some(index as i32);
                }
                continue;
            }
            if !profile.kind.fights() {
                continue;
            }
            // A coast can be defended from land even with no path to the enemy base.
            if tuning.next_gen && tuning.deploy_infantry && profile.field_radius > 0
                && kind == UnitChoiceKind::Infantry && !situation.save_for_mcv
                && field_guard.is_none() && can_build_obj(object)
                && cost_of(sim.interner(), sim.houses(), owner, object, rules)
                    <= money.saturating_sub(situation.building_reserve)
                && super::army::fields::needed(sim, rules, view, profiles, type_id)
            {
                field_guard = Some(index as i32);
                continue;
            }
            // Defenders need no land route to a rival. Keep building savings,
            // critical recruits and the crews already waiting for seats ahead.
            if kind == UnitChoiceKind::Infantry && profile.deploys
                && super::army::line_guard::enabled(tuning)
                && !situation.save_for_mcv && !situation.income_inactive
                && situation.approach != Approach::LastStand && !infantry_waits
                && line_guard.is_none() && can_build_obj(object)
                && ((tuning.rich_infantry_credits > 0
                    && money.saturating_sub(situation.building_reserve) >= tuning.rich_infantry_credits)
                    || land_raid(view, profiles) || situation.enemy_air.value > 0)
                && super::army::line_guard::needed(
                    sim, view, profiles, profile,
                    money.saturating_sub(situation.building_reserve).saturating_sub(tuning.infantry_credits),
                    cost_of(sim.interner(), sim.houses(), owner, object, rules),
                )
            {
                line_guard = Some(index as i32);
            }
            if drone(profile) && drones >= drones_most {
                continue;
            }
            // Warships only where water reaches the enemy.
            if profile.kind == Kind::Naval && !situation.naval_reach && !(Some(type_id) == raider) {
                continue;
            }
            // Land units only where they reach the enemy or transports carry
            // them, or to defend. A unit that swims or hovers over the water
            // (a Navy SEAL, a Robot Tank) gets there by itself.
            if matches!(profile.kind, Kind::Infantry | Kind::Vehicle)
                && !situation.land_reach
                && !(prep && profile.chrono_striker)
                && !(tuning.next_gen && profile.teleport_move && profile.speed > 0
                    && crate::sim::commander_bridge::lab_infantry(rules,object)
                    && super::model::raid_weapon(object,rules).is_some())
                && !crosses_water(profile)
                && (!situation.ferry || situation.ferry_full)
                && army.value > home_army_most(situation)
            {
                continue;
            }
            if profile.airport_bound && (airport_bound >= factories.docks || situation.hold_jets) {
                continue;
            }
            if !can_build_obj(object) {
                continue;
            }
            let cost = cost_of(sim.interner(), sim.houses(), owner, object, rules);
            let bomber = tuning.next_gen && super::army::bomb_drop(profile);
            if bomber && !can_field_bomber(sim, view, profiles, profile, cost, mobile_screen, air_defense) {
                continue;
            }
            scratch_with.clone_from(army);
            scratch_with.add(type_id, profile, profile.hp);
            let mut score = worth(&scratch_with, situation, base, profile.speed, cost, profiles);
            let mut siege_applied = 100;
            if situation.siege_pressure && situation.enemy_static.value >= 3000 {
                if is_siege_breaker(profile) && siege_share < 35 {
                    siege_applied = siege_weight(situation.enemy_static.value, siege_share);
                    score = score * siege_applied / 100;
                } else if profile.rate_vs_buildings() == 0
                    && !profile.hits_air()
                    && siege_share < 30
                {
                    score = score * 70 / 100;
                }
            }
            let mut entry = (score, index as i32, type_id, None, false);
            // A carrier that fires with infantry aboard counts with the
            // infantry it would carry; infantry, in a free seat of one.
            // While seats of its type wait at home, one more counts empty.
            // With `CrewPlan=`, only the infantry that would board it, and
            // a `Gunner=` one empty where more than half must stay so.
            let crewed = (profile.gunner || profile.open_topped)
                && !profile.no_manual_enter
                && !situation.gunner_seats.contains(&type_id)
                && !situation.rider_seats.contains(&type_id)
                && !(profile.gunner && situation.gunners_full);
            let boarding;
            let crew_for: &[(InternedId, i32)] = if crewed && tuning.crew_plan {
                boarding = super::crew_plan::boarding_crew(
                    army,
                    &situation.enemy,
                    profiles,
                    type_id,
                    &crew,
                );
                &boarding
            } else {
                &crew
            };
            if crewed
                && let Some((value, member)) = crewed_worth(
                    army,
                    &mut scratch_with,
                    situation,
                    base,
                    type_id,
                    profile,
                    cost,
                    crew_for,
                    profiles,
                )
                && value > entry.0
            {
                entry = (value, index as i32, type_id, Some(member), false);
            }
            if seats
                && profile.kind == Kind::Infantry
                && let Some((value, carrier)) = seat_worth(
                    army,
                    &mut scratch_with,
                    situation,
                    base,
                    type_id,
                    profile,
                    cost,
                    profiles,
                    tuning,
                )
                && value > 0
                && (value > entry.0 || infantry_waits)
            {
                entry = (
                    value.max(entry.0),
                    index as i32,
                    type_id,
                    Some(carrier),
                    true,
                );
            }
            // When Nighthawk drop seats are waiting at home, train combat drop
            // infantry (GIs, Guardian GIs, SEALs, Tanya — never engineers, spies,
            // dogs, or low-building-DPS snipers) without letting InfantryCredits
            // or INFANTRY_SHARE stall them.
            if situation.lift_seats > 0
                && profile.kind == Kind::Infantry
                && !profile.spy
                && profile.size <= 2
                && (profile.rate_vs_buildings() >= super::army::DROP_MIN_BUILDING_RATE
                    || profile.c4)
                && infantry_share < 50
            {
                if profile.c4 {
                    entry.0 = entry.0.saturating_mul(150) / 100;
                }
                if !seats {
                    entry.4 = true;
                }
            }
            // Promotion is valuable even when it is unsafe to expand a whole
            // wing. Do not bypass the budget, seat, reach or defense checks.
            if tuning.next_gen && kind == UnitChoiceKind::Unit
                && house.is_some_and(|h| h.veteran_units())
            {
                entry.0 = trained_vehicle(entry.0, object, profile);
            }
            let flying = kind == UnitChoiceKind::Infantry && airborne_infantry(profile);
            if tuning.next_gen && flying && object.trainable
                && house.is_some_and(|h| h.veteran_infantry())
            {
                entry.0 = entry.0.saturating_mul(3) / 2;
            }
            if build_fliers && flying {
                entry.0 = entry.0.saturating_mul(4);
            } else if needs_cover && profile.hits_air() && !profile.airport_bound {
                entry.0 = entry.0.saturating_mul(3);
            } else if build_wing && can_raid_land(profile) && profile.mobile_gunship() {
                entry.0 = entry.0.saturating_mul(4);
            } else if open_sky && can_raid_land(profile) && profile.rate_vs_buildings() > 0 {
                entry.0 = entry.0.saturating_mul(3);
            } else if tuning.next_gen
                && situation.siege_pressure
                && siege_share < 30
                && is_siege_breaker(profile)
            {
                let applied = if entry.3.is_some() { 100 } else { siege_applied };
                entry.0 = siege_opportunity(entry.0, applied);
            } else if needs_armor && kind == UnitChoiceKind::Unit && line_vehicle(profile)
                && (!pressure || land_answer(profile, &controllers).is_some()) {
                entry.0 = entry.0.saturating_mul(2);
            }
            if prep && profile.chrono_striker && money >= cost {
                entry.0=entry.0.saturating_mul(4);
            }
            // Mobility pays more on short-lived openings. Cheap units can
            // get out of a threatened factory before the enemy reaches it.
            if situation.incoming_siege && !needs_cover
                && ((line_vehicle(profile) && profile.speed >= 5 && profile.ground_range < crate::sim::ai_tower_caps::SIEGE_RANGE)
                    || (profile.airport_bound && profile.hits_ground() && !situation.hold_jets)) {
                entry.0 = entry.0.saturating_mul(3);
            }
            // A close-range bomb drop can demolish a base, but its nominal
            // damage against ship armor is not a reason to chase a moving fleet.
            if (profile.naval && profile.hits_ships && naval_target.is_some_and(|ship| profile.rate_vs(ship) > 0))
                || (profile.flies && !bomber && !situation.hold_jets && air_target.is_some_and(|ship| profile.rate_vs(ship) > 0))
            {
                entry.0 = entry.0.saturating_mul(3);
            }
            if tuning.next_gen && super::national::strike_jet(object,profile) && !needs_cover && !situation.hold_jets {
                entry.0=entry.0.saturating_mul(3)/2;
            }
            let speed = i128::from(profile.speed.clamp(3, 10) - 3);
            let bonus = match situation.approach {
                Approach::Raid if profile.hits_ground() => speed * speed,
                Approach::Counter if line_vehicle(profile) => speed * 4,
                Approach::Defend | Approach::LastStand => 30000 / (i128::from(cost.max(200)) + 600),
                _ => 0,
            };
            entry.0 = entry.0.saturating_mul(100 + bonus) / 100;
            if bomber && entry.0 > 0 && (mobile_screen || air_defense >= i64::from(cost)) {
                entry.0 /= if air_defense >= i64::from(cost) * 4 { 4 } else { 2 };
            }
            if pressure && entry.0>0 && (profile.hits_ground() || drone(profile)) {
                let immune = profile.immune_psionics;
                let favorable = land_answer(profile, &controllers).is_some();
                let fast_wing = airborne_infantry(profile) && profile.speed > 6
                    && profile.ground_range > 3;
                let factor = if fast_wing && air_gap && mobile_air_count < 24 { 190 }
                    else if drone(profile) && immune && drones < drones_most { 240 }
                    else if !profile.flies && favorable && !profile.naval { 165 }
                    else if !immune && !profile.flies && profile.kind==Kind::Vehicle
                        && !profile.hits_air() && !profile.repairs() { 70 }
                    else { 100 };
                entry.0 = entry.0.saturating_mul(factor) / 100;
            }
            if tuning.next_gen && situation.land_reach && !needs_cover
                && kind == UnitChoiceKind::Unit && entry.0 > 0
            {
                let factor = balance_armor(carriers, armor, gun_carrier(profile), line_vehicle(profile));
                entry.0 = entry.0.saturating_mul(factor) / 100;
            }
            if tuning.next_gen && crate::sim::commander_bridge::lab_infantry(rules, object)
                && let Some(h) = house
            {
                if !crate::sim::commander_bridge::raider_room(
                    rules, h, sim.entities(), sim.interner(), sim.production(), object,
                ) {
                    continue;
                }
                if !needs_cover && !situation.incoming_siege && !situation.income_inactive
                    && money.saturating_sub(situation.building_reserve) >= cost
                {
                    if let Some(w) = super::model::raid_weapon(object, rules)
                        && let Some(wh) = rules.weapon_warhead(w)
                        && !wh.mind_control && !w.suicide && profile.hits_ground()
                    {
                        // Mind controllers compete on the same terms as ordinary
                        // controllers. Teleporting gunners cannot rely on attack-move.
                        if profile.teleport_move && !wh.ivan_bomb && !wh.temporal && w.damage>0 && profile.hits_land && !profile.only_submerged {
                            raiders.insert(type_id);
                            unlocked.insert(type_id);
                        } else if !wh.ivan_bomb {
                            entry.0 = entry.0.saturating_mul(4);
                            unlocked.insert(type_id);
                        }
                    }
                }
            }
            scored.push(entry);
        }
        // An ambusher that outranges enemy armor can join the close choices
        // for a tank order. Never use crew or bombardment value as its floor.
        if tuning.next_gen && kind == UnitChoiceKind::Unit
            && (situation.land_reach || (situation.ferry && !situation.ferry_full && situation.ferry_room > 0))
            && !needs_cover && !situation.incoming_siege && !situation.wants_mcv
            && !situation.save_for_mcv && situation.enemy_vehicles >= 3 && armor >= 2
            && ambush * 3 < armor && situation.approach != Approach::LastStand
        {
            let line = scored.iter().filter_map(|e| {
                let p = profiles.get(e.2)?;
                let ty = rules.type_array_at(category, e.1)?;
                (line_vehicle(p) && !p.open_topped && !p.gunner
                    && !ambush_vehicle(p, ty) && !is_siege_breaker(p)).then_some(e.0)
            }).max().unwrap_or(0);
            if line > 0 {
                for entry in &mut scored {
                    let Some(ty) = rules.type_array_at(category, entry.1) else { continue };
                    if profiles.get(entry.2).is_some_and(|g| ambush_vehicle(g, ty)
                        && (situation.land_reach || situation.ferry_room >= g.size.max(1))
                        && situation.enemy_units.parts().any(|(part, _, _)| profiles.part(part)
                            .is_some_and(|t| ambush_target(g, t))))
                        && cost_of(sim.interner(), sim.houses(), owner, ty, rules)
                            <= money.saturating_sub(situation.building_reserve)
                    {
                        entry.0 = ambush_choice(entry.0, line);
                    }
                }
            }
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        // Where the factory can build a unit it favors, only those.
        if !favored.is_empty() && scored.iter().any(|entry| favored.contains(&entry.2)) {
            scored.retain(|entry| favored.contains(&entry.2));
        }
        let counter = if reserve_for_counters
            && (kind == UnitChoiceKind::Unit || (kind == UnitChoiceKind::Infantry
                && !infantry_waits && !scored.iter().any(|entry| entry.4)))
            && (!needs_cover || air_screen_count > 0 || kind == UnitChoiceKind::Unit)
        {
            // Ties retain the normal score order. Use only legal, affordable
            // candidates and count hosts that the actual weapon can take.
            scored.iter().enumerate().filter_map(|(i, entry)| {
                let p = profiles.get(entry.2)?;
                let ty = rules.type_array_at(category, entry.1)?;
                if entry.0 <= 0 || cost_of(sim.interner(), sim.houses(), owner, ty, rules)
                    > money.saturating_sub(situation.building_reserve) { return None; }
                let share = if p.kind == Kind::Vehicle && p.hits_air() {
                    if urgent_air && air_screen_count < 3 { Some(0) }
                    else { counter_share(air_screen_count, screen_goal) }
                } else if drone(p) && p.immune_psionics && tuning.drone_percent != 0 {
                    let hosts = view.contacts().filter(|e| {
                        if e.invulnerable || e.kind != Kind::Vehicle
                            || !profiles.get(e.type_id).is_some_and(|q| p.rate_vs(q) > 0) { return false; }
                        let Some((unit, core)) = sim.entities().get_with_core(e.id) else { return false };
                        sim.interner().object_type(e.type_id, rules).is_some_and(|victim|
                            crate::sim::combat::combat_weapon::ParasiteVictimFacts::of(
                                unit, core.status(), core.health(), victim, sim.resolved_terrain(),
                                sim.entities().parasite(e.id).eater(),
                            ).admits(false))
                    }).count() as i64;
                    counter_share(hunters, hosts.min(drones_most))
                } else if let Some(role) = land_answer(p, &controllers) {
                    // A small ranged battery and an immune screen can
                    // share the queue with air cover and airborne raiders.
                    let need = (slots + captures).clamp(3, 10);
                    counter_share(answers[role], if role == 0 { need } else { (need + 1) / 2 })
                } else if p.sustained_raider() && ty.ammo <= 0 {
                    counter_share(wing, wing_goal)
                } else { None };
                Some((share?, i))
            }).min().map(|(_, i)| scored.remove(i).1)
        } else { None };
        let mut specialist = None;
        if tuning.next_gen
            && !needs_cover
            && !prep
            && situation.land_reach
            && !situation.save_for_mcv
            && !situation.wants_mcv
            && !situation.income_inactive
            && !situation.incoming_siege
            && situation.approach != Approach::LastStand
            && matches!(kind, UnitChoiceKind::Infantry | UnitChoiceKind::Unit)
            && let Some(at) = scored.iter().position(|entry| {
                let Some(object) = rules.type_array_at(category, entry.1) else {
                    return false;
                };
                profiles.get(entry.2).is_some_and(|p| {
                    specialist_for_group(rules, sim, object, p, view, profiles)
                }) && cost_of(sim.interner(), sim.houses(), owner, object, rules)
                    <= money.saturating_sub(situation.building_reserve)
                    && house.is_some_and(|h| {
                        !crate::sim::commander_bridge::owns_or_ordered(
                            h, sim.production(), object, entry.2,
                        ) || (kind == UnitChoiceKind::Unit
                            && view.own.iter().any(|u| u.type_id == entry.2)
                            && !super::supply::pending(sim, view).any(|id| id == entry.2))
                    })
            })
        {
            let top = scored[0].0.max(1);
            scored[..=at].rotate_right(1);
            scored[0].0 = top;
            specialist = Some(scored[0].2);
        }
        if kind == UnitChoiceKind::Unit {
            best_vehicle = scored.first().map_or(0, |entry| entry.0);
        }
        if infantry_saves {
            let top = scored.first().map_or(0, |entry| entry.0);
            if infantry_outranks(top, kind_best[0], kind_best[1]) {
                infantry_waits = false;
            } else if !seats && situation.lift_seats == 0 && !detector_waits {
                continue;
            }
        }
        // Infantry worth more in the free seats of the carriers than on foot
        // comes first: they were built to carry it. Past its share, infantry
        // waits while vehicles
        // can be built, unless there is more money than the war factories
        // spend and the infantry walks to the enemy: over the water,
        // transports carry few. Infantry for the free seats does not wait.
        if kind == UnitChoiceKind::Infantry {
            let rich = tuning.rich_infantry_credits > 0
                && money >= tuning.rich_infantry_credits
                && situation.land_reach;
            let enough = if tuning.next_gen {
                enough_on_foot(
                    view,
                    factories,
                    infantry_value,
                    infantry_share,
                    rich,
                    best_vehicle > 0,
                )
            } else {
                best_vehicle > 0
                    && infantry_share >= INFANTRY_SHARE
                    && (!rich || (tuning.smart_macro && infantry_share >= 45))
            };
            if situation.approach != Approach::LastStand {
                if infantry_waits || scored.iter().any(|entry| entry.4) {
                    // Flying bypasses the foot quota only. Keep saving for
                    // vehicles and give waiting passengers their seats first.
                    scored.retain(|entry| entry.4);
                } else if enough {
                    scored.retain(|entry| {
                        unlocked.contains(&entry.2) || profiles.get(entry.2).is_some_and(|p| {
                            airborne_infantry(p) && (build_fliers || (room
                                && house.is_some_and(|h| h.veteran_infantry())
                                && sim.interner().object_type(entry.2, rules).is_some_and(|ty| ty.trainable)))
                        })
                    });
                }
            }
        }
        // Keep compulsory orders and waiting crews ahead of the raid.
        // Cost-normalized combat scores alone undervalue a short-range
        // demolition weapon and a teleport that bypasses the front line.
        if !raiders.is_empty() && !situation.save_for_mcv && !situation.wants_mcv
            && situation.approach != Approach::LastStand && !infantry_waits
            && let Some(at) = scored.iter().position(|e| raiders.contains(&e.2))
        {
            let top = scored[0].0.max(1);
            scored[..=at].rotate_right(1);
            scored[0].0 = top;
            specialist = Some(scored[0].2);
        }
        if want_ship
            && kind == UnitChoiceKind::NavalUnit
            && transport.is_none()
            && let Some(at) = scored.iter().position(|entry| {
                (if raid_coast {Some(entry.2)==raider} else {profiles.get(entry.2).is_some_and(bombardment)})
                    && rules.type_array_at(category, entry.1).is_some_and(|ty| {
                        cost_of(sim.interner(), sim.houses(), owner, ty, rules)
                            <= money.saturating_sub(situation.building_reserve)
                    })
            })
        {
            first_ship = Some(scored.remove(at).1);
        }
        let best = scored.first().map_or(0, |entry| entry.0);
        kind_best[kind_slot(kind)] = best;
        let kept_affordable = scored.iter().any(|entry| {
            kept_for_best(best, entry.0, save_for_best)
                && profiles.get(entry.2).is_some_and(|p| p.cost <= money)
        });
        kind_kept_affordable[kind_slot(kind)] = kept_affordable;
        let relax_here = situation.save_relaxed && !kept_affordable;
        if !relax_here {
            scored.retain(|entry| kept_for_best(best, entry.0, save_for_best));
        }
        if kind == UnitChoiceKind::Unit && save_for_best > 0 && !relax_here && !kept_affordable {
            best_vehicle_saving_cost = scored
                .iter()
                .filter_map(|entry| profiles.get(entry.2).map(|p| p.cost))
                .min()
                .unwrap_or(0);
        }
        if kind == UnitChoiceKind::Unit {
            // The land queue is planned first. A buildable replacement MCV
            // has priority even when the house is not saving for expansion.
            want_ship &= mcv.is_none();
            // Keep payable combat choices if saving cannot make progress.
            saving_for_mcv = situation.save_for_mcv
                && mcv.is_some_and(|index| {
                    !situation.income_inactive
                        || rules.type_array_at(category, index).is_some_and(|object| {
                            cost_of(sim.interner(), sim.houses(), owner, object, rules) <= money
                        })
                });
        }
        if saving_for_mcv {
            scored.clear();
        }
        if scored.iter().any(|entry| entry.4) {
            line_guard = None;
        } else if let Some(index) = line_guard {
            scored.retain(|entry| entry.1 != index);
        }
        let mut list: Vec<i32> = mcv
            .into_iter()
            .chain(engineer)
            .chain(spy)
            .chain(detector)
            .chain(field_guard)
            .chain(line_guard)
            .chain(repairer)
            .chain(counter)
            .chain(transport)
            .chain(first_ship.filter(|_| kind == UnitChoiceKind::NavalUnit))
            .chain(lift)
            .chain(raid_carrier)
            .collect();
        plan.lead[kind_slot(kind)] = list.len() as u8;
        plan.near[kind_slot(kind)] = scored
            .iter()
            .take(3)
            .take_while(|entry| best > 0 && entry.0 * 100 >= best * NEAR_UNIT_PERCENT)
            .count() as u8;
        // A score tie ordinarily randomizes the factory order. Keep its
        // mandatory orders ahead of this one, and the other troops behind.
        if scored.first().is_some_and(|entry| Some(entry.2) == specialist) {
            plan.near[kind_slot(kind)] = 1;
        }
        // Keep even the cheapest payable fallback in a final push, when income
        // is inactive, or when SaveForBest relaxed after a bounded wait.
        let limit = if situation.approach == Approach::LastStand
            || situation.income_inactive
            || relax_here
        {
            scored.len()
        } else {
            3
        };
        list.extend(scored.iter().take(limit).map(|entry| entry.1));
        if want_notes {
            if let Some(index) = mcv {
                notes.push(format!(
                    "{:?}:{}(construction yard)",
                    kind,
                    rules
                        .type_array_ids(category)
                        .get(index as usize)
                        .map_or("?", String::as_str)
                ));
            }
            if let Some(index) = detector {
                notes.push(format!(
                    "{:?}:{}(spy watch)",
                    kind,
                    rules
                        .type_array_ids(category)
                        .get(index as usize)
                        .map_or("?", String::as_str)
                ));
            }
            if let Some(index) = transport {
                notes.push(format!(
                    "{:?}:{}(transport)",
                    kind,
                    rules
                        .type_array_ids(category)
                        .get(index as usize)
                        .map_or("?", String::as_str)
                ));
            }
            if let Some(index) = lift {
                notes.push(format!(
                    "{:?}:{}(drop)",
                    kind,
                    rules
                        .type_array_ids(category)
                        .get(index as usize)
                        .map_or("?", String::as_str)
                ));
            }
            if !scored.is_empty() {
                let best: Vec<String> = scored
                    .iter()
                    .take(3)
                    .map(|&(value, _, type_id, with, seat)| {
                        let name = sim.interner().resolve(type_id);
                        match (with, seat) {
                            (Some(member), false) => {
                                format!("{}+{}({})", name, sim.interner().resolve(member), value)
                            }
                            (Some(carrier), true) => {
                                format!("{}>{}({})", name, sim.interner().resolve(carrier), value)
                            }
                            (None, _) => format!("{}({})", name, value),
                        }
                    })
                    .collect();
                notes.push(format!("{:?}:{}", kind, best.join(">")));
            }
        }
        match kind {
            UnitChoiceKind::Unit => plan.unit = list,
            UnitChoiceKind::NavalUnit => plan.naval = list,
            UnitChoiceKind::Infantry => plan.infantry = list,
            UnitChoiceKind::Aircraft => plan.aircraft = list,
        }
    }
    // One suggestion for war factory and naval yard (no NPatch): with
    // `SaveForBest=`, the list whose best is worth less than that share of
    // the other's keeps only what the house needs, unless bounded-wait
    // relaxation kicked in because the dominant factory's unrelaxed best is
    // unaffordable.
    // While enemy land units raid its base (`RaidLandFirst=`), the land list
    // stays whole.
    // Both ordinary and last-stand production pass through this choice.
    let under_raid = tuning.raid_land_first
        && !rules.npatch()
        && !plan.naval.is_empty()
        && !plan.unit.is_empty()
        && land_raid(view, profiles);
    // Comparing scores across queues makes sense only when money is
    // scarce. Keep both lists if we can already fund both first choices.
    let price = |list: &[i32]| {
        let ty = rules.type_array_at(crate::rules::object_type::ObjectCategory::Vehicle, *list.first()?)?;
        Some(cost_of(sim.interner(), sim.houses(), owner, ty, rules))
    };
    let funded = tuning.next_gen && !situation.save_for_mcv && !situation.wants_mcv
        && price(&plan.unit).zip(price(&plan.naval)).is_some_and(|(a, b)| {
            a.saturating_add(b) <= money.saturating_sub(situation.building_reserve)
        });
    if save_for_best > 0 && !rules.npatch() && !funded {
        let (unit_best, naval_best) = (kind_best[0], kind_best[1]);
        if !kept_for_best(unit_best, naval_best, save_for_best)
            && !(situation.save_relaxed && !kind_kept_affordable[0])
        {
            plan.naval.truncate(usize::from(plan.lead[1]));
            plan.near[1] = 0;
        } else if !kept_for_best(naval_best, unit_best, save_for_best)
            && !under_raid
            && !(situation.save_relaxed && !kind_kept_affordable[1])
        {
            plan.unit.truncate(usize::from(plan.lead[0]));
            plan.near[0] = 0;
        }
    }
    // One queue for war factory and naval yard (no NPatch): transports
    // first, then ships while they are short of their share of what the two
    // factories built that still stands.
    if !rules.npatch() && !plan.naval.is_empty() {
        let (mut naval_value, mut land_value) = (0i64, 0i64);
        for object in view.own.iter().filter(|object| !object.in_team) {
            if !(object.kind.fights() || object.kind == Kind::Transport) {
                continue;
            }
            if !object.category.is_unit() {
                continue;
            }
            let Some(p) = profiles.get(object.type_id) else {
                continue;
            };
            if p.naval_vehicle {
                naval_value += i64::from(p.cost);
            } else {
                land_value += i64::from(p.cost);
            }
        }
        let share = if situation.land_reach { 30 } else { 50 };
        plan.naval_first = if tuning.smart_macro && situation.land_reach {
            situation.transports_wanted > 0 || plan.unit.is_empty()
        } else {
            situation.transports_wanted > 0
                || plan.unit.is_empty()
                || naval_value * 100 < (naval_value + land_value).max(1) * share
        };
        if first_ship.is_some() {
            plan.naval_first = true;
        }
        // `RaidLandFirst=`: while enemy land units raid its base, a land
        // unit goes before a ship.
        if under_raid {
            plan.naval_first = false;
        }
    }
    if !situation.save_for_mcv && !situation.wants_mcv && !situation.income_inactive {
        for e in incoming {
            let Some(target) = profiles.get(e.type_id) else {continue};
            let hunter = |p:&Profile| p.kind==Kind::Naval && p.rate_vs(target)>0
                && (!p.only_submerged || target.underwater);
            let response_range = if target.underwater { 64 } else { 32 };
            if view.army().any(|u| !u.docked && profiles.get(u.type_id).is_some_and(hunter)
                && distance_sq(u.cell, e.cell) <= response_range * response_range
                && super::army::counterbattery::same_sea(sim,u.cell,e.cell)) {continue;}
            let best = profiles.production_candidates(UnitChoiceKind::NavalUnit).iter()
                .filter_map(|&(_,id,_)|sim.interner().object_type(id,rules))
                .filter(|ty|can_build_obj(ty))
                .filter_map(|ty|{
                    let p=profiles.get(sim.interner().get(&ty.id)?)?;
                    let cost=cost_of(sim.interner(),sim.houses(),owner,ty,rules).max(1);
                    if !hunter(p) || money < situation.building_reserve.saturating_add(cost) {return None;}
                    let index=rules.type_array_index(crate::rules::object_type::ObjectCategory::Vehicle,&ty.id)?;
                    Some((!target.underwater || ty.sensors, p.rate_vs(target).saturating_mul(1000)/i64::from(cost),std::cmp::Reverse(index)))
                }).max();
            if let Some((_,_,std::cmp::Reverse(index)))=best {
                plan.naval.retain(|&id| id != index);
                plan.naval.insert(0, index);
                plan.lead[1] = 1;
                plan.near[1] = 0;
                plan.naval_first = !(tuning.raid_land_first
                    && !rules.npatch()
                    && !plan.unit.is_empty()
                    && land_raid(view, profiles));
                break;
            }
        }
    }
    if tuning.next_gen && !situation.wants_mcv && !situation.save_for_mcv && !situation.income_inactive
        && !needs_cover
        // Keep requested engineers, spies and detectors ahead of coil crews.
        && plan.lead[kind_slot(UnitChoiceKind::Infantry)] == 0
    {
        let sites = view.own.iter().filter(|u| {
            u.kind.building() && profiles.get(u.type_id).is_some_and(|p| p.overpowerable)
        }).count();
        let wanted = sites.saturating_mul(super::army::CHARGERS_PER_BUILDING);
        let available = || super::supply::supplied(sim, view, profiles, |u| u.kind == Kind::Infantry)
            .filter(|&id| profiles.get(id).is_some_and(|p| p.kind == Kind::Infantry && p.charges_buildings))
            .take(wanted).count();
        if wanted > 0 && available() < wanted {
            let choice = profiles.production_candidates(UnitChoiceKind::Infantry).iter()
                .filter_map(|&(index, _, slot)| {
                    let p = profiles.profile_at(slot);
                    if p.kind != Kind::Infantry || !p.charges_buildings {
                        return None;
                    }
                    let ty = rules.type_array_at(crate::rules::object_type::ObjectCategory::Infantry, index as i32)?;
                    let cost = cost_of(sim.interner(), sim.houses(), owner, ty, rules);
                    (!super::national::skip(rules, ty, p)
                        && cost <= money.saturating_sub(situation.building_reserve) && can_build_obj(ty))
                        .then_some((cost, index as i32))
                }).min();
            if let Some((_, index)) = choice {
                plan.infantry.retain(|&id| id != index);
                plan.infantry.insert(0, index);
                plan.lead[2] = 1;
                plan.near[2] = 0;
            }
        }
    }
    // Advertise the first amphibious tank only when there is a factory,
    // a surface target and enough money for the unlock and the tank.
    // The chooser checks prerequisites again before starting production.
    if tuning.next_gen && !situation.land_reach && !situation.wants_mcv && !situation.save_for_mcv
        && !needs_cover && !situation.income_inactive && factories.war_factories > 0
        && !matches!(situation.approach, Approach::Defend | Approach::LastStand)
        && situation.enemy_static.value > 0 && plan.lead[0] == 0
        && let Some((ready, index)) = first_powered_tank(
            sim, rules, view, profiles, money, situation.building_reserve, can_build_obj,
        )
    {
        plan.unit.retain(|&id| id != index);
        if ready {
            plan.unit.insert(0, index);
            plan.lead[0] = 1;
            plan.near[0] = 0;
            plan.naval_first = false;
        } else {
            plan.unit.push(index);
        }
    }
    (plan, notes)
}

/// Prefer an existing control center, then the least expensive pair.
/// A missing center may be the only thing stopping a legal order.
fn first_powered_tank(
    sim: &Simulation,
    rules: &RuleSet,
    view: &View,
    profiles: &Profiles,
    money: i32,
    reserve: i32,
    can_build: impl Fn(&ObjectType) -> bool,
) -> Option<(bool, i32)> {
    use crate::rules::object_type::ObjectCategory;
    let house = sim.houses().get(&view.owner)?;
    let cost = |ty| cost_of(sim.interner(), sim.houses(), view.owner, ty, rules);
    let mut best = None;
    for &(site, index) in profiles.powered_vehicles() {
        let Some(center) = rules.building_type_at(site) else { continue };
        let Some(tank) = rules.type_array_at(ObjectCategory::Vehicle, index) else { continue };
        let Some(id) = sim.interner().get(&tank.id) else { continue };
        let Some(p) = profiles.get(id) else { continue };
        if !tank.powered_unit || tank.naval || p.kind != Kind::Vehicle || p.speed <= 0
            || !crosses_water(p) || !p.hits_land || p.only_submerged || p.rate_vs_buildings() <= 0
            || super::national::skip(rules, tank, p)
        {
            continue;
        }
        if view.own.iter().any(|u| u.type_id == id)
            || super::supply::pending(sim, view).any(|ordered| ordered == id)
        {
            return None;
        }
        let Some(center_id) = sim.interner().get(&center.id) else { continue };
        let ready = view.own.iter().any(|u| u.kind.building() && u.type_id == center_id);
        let needed = cost(tank).saturating_add(if ready { reserve } else { reserve.max(cost(center)) });
        if needed > money {
            continue;
        }
        if ready {
            if !can_build(tank) {
                continue;
            }
        } else if house.planned_robot_center(sim.entities(), sim.interner(), rules, tank) != Some(site)
            || !can_build(center) || !center_unlocks(rules, site, tank, &can_build)
        {
            continue;
        }
        let candidate = (!ready, needed, index);
        best = Some(best.map_or(candidate, |old| std::cmp::min(old, candidate)));
    }
    best.map(|(missing, _, index)| (!missing, index))
}

/// Check the same country, factory, build limits and other prerequisites
/// as a real purchase, assuming just this one center has been built.
fn center_unlocks(
    rules: &RuleSet,
    site: i32,
    tank: &ObjectType,
    can_build: impl Fn(&ObjectType) -> bool,
) -> bool {
    super::mcv_prerequisite_lists(rules, tank).any(|list| {
        let supplied = |entry| super::prerequisite_buildings(rules, entry).contains(&site);
        if !list.iter().copied().any(supplied) {
            return false;
        }
        let mut after = tank.clone();
        after.prerequisite = list.iter().copied().filter(|&entry| !supplied(entry)).collect();
        can_build(&after)
    })
}

#[cfg(all(test, tests_sim_commander))]
#[path = "production_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_commander))]
#[path = "raid_land_first_tests.rs"]
mod raid_land_first_tests;

// Separate a land gun's actual reach against each controller from
// its best weapon against unrelated armor. Immunity also lets it close.
fn land_answer(gun: &Profile, controllers: &[&Profile]) -> Option<usize> {
    if gun.kind != Kind::Vehicle || gun.flies || gun.naval || gun.parasite || gun.speed <= 0
        || gun.repairs() || gun.gunner || gun.open_topped || !gun.hits_land {
        return None;
    }
    controllers.iter().any(|c| gun.vs_plain[c.armor] > 0
        && (gun.immune_psionics || gun.damaging_range[c.armor] >= c.ground_range.saturating_add(2)))
        .then_some(usize::from(gun.immune_psionics))
}

fn control_pressure(slots: i64, captives: i64) -> bool {
    slots + captives >= 3
}

#[test]
fn control_capacity_counts_multiple_slots_and_current_losses() {
    assert!(control_pressure(3, 0));
    assert!(control_pressure(2, 1));
    assert!(!control_pressure(1, 0));
    assert!(!control_pressure(0, 0));
}

// Compare how much of each force is already in service or on order.
// An immediate air raid gets the first screen. Once it exists a persistent
// deficit in one role must not consume every production cycle.
fn counter_share(have: i64, want: i64) -> Option<i64> {
    (want > have).then(|| (have + 1) * 1000 / want)
}

#[test]
fn mixed_defense_refills_the_missing_role_before_extending_the_screen() {
    assert!(counter_share(0, 6) < counter_share(5, 10));
    assert!(counter_share(1, 12) < counter_share(4, 6));
    assert_eq!(counter_share(6, 6), None);
    assert_eq!(counter_share(0, 0), None);
}

// A production commitment and its object in the factory exit count once.
// Completed production less survivors is a conservative attrition signal,
// not a kill count. Reassess the enemy screen before replacing a loss.
fn can_field_bomber(
    sim: &Simulation, view: &View, profiles: &Profiles, bomber: &Profile, cost: i32,
    mobile_screen: bool, air_defense: i64,
) -> bool {
    let matches = |id| profiles.get(id).is_some_and(super::army::bomb_drop);
    let live = view.own.iter().filter(|u| u.hp > 0 && matches(u.type_id)).count();
    if live >= 2 || super::supply::pending(sim, view).any(matches) {
        return false;
    }
    let Some(house) = sim.houses().get(&view.owner) else { return false };
    let mut built = 0;
    for kind in [UnitChoiceKind::Unit, UnitChoiceKind::NavalUnit,
                 UnitChoiceKind::Infantry, UnitChoiceKind::Aircraft] {
        for &(index, _, idx) in profiles.production_candidates(kind) {
            if super::army::bomb_drop(profiles.profile_at(idx)) {
                built += house.produced_count(kind.category(), index as i32).max(0) as usize;
            }
        }
    }
    let screened = mobile_screen || air_defense >= i64::from(cost.max(1));
    let Some(budget) = bomber_risk_budget(live, built, screened) else { return false };
    view.contacts().any(|e| {
        e.kind.building() && e.hp > 0 && !e.invulnerable
            && profiles.get(e.type_id).is_some_and(|b| !b.is_wall && !b.is_insignificant
                && !b.capturable_tech && bomber.rate_vs(b) > 0
                && (b.construction_yard || b.is_tech_building || b.factory.is_some() || b.refinery)
                && b.cost >= cost / 2)
            && super::army::approach_loss(view, profiles, view.base_center, bomber.hp, bomber, e.cell) <= budget
    })
}

// Maximum forecast damage in thousandths of a full hull. Only expand
// an intact wing against an exposed objective. A screen that has already
// stopped a wave needs to be dismantled before sending another one.
fn bomber_risk_budget(live: usize, built: usize, screened: bool) -> Option<i64> {
    if live >= 2 || (screened && (live > 0 || built > 0)) || (live > 0 && built > live) {
        None
    } else if screened || built > 0 || live > 0 {
        Some(0)
    } else {
        Some(350)
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn replacing_an_intercepted_bomber_requires_a_new_opening() {
    assert_eq!(bomber_risk_budget(0, 0, false), Some(350));
    assert_eq!(bomber_risk_budget(0, 0, true), Some(0));
    assert_eq!(bomber_risk_budget(0, 1, true), None);
    assert_eq!(bomber_risk_budget(0, 1, false), Some(0));
    assert_eq!(bomber_risk_budget(1, 1, true), None);
    assert_eq!(bomber_risk_budget(1, 1, false), Some(0));
    assert_eq!(bomber_risk_budget(1, 2, false), None);
    assert_eq!(bomber_risk_budget(2, 2, false), None);
}

/// Stop the extra preference at three dozen. This is neither a quota nor a
/// minimum group size for an attack.
fn wing_room(count: usize, air: i64, army: i64, land: bool) -> bool {
    count < 36 && air * 100 < army.max(4500) * if land { 50 } else { 70 }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn gunship_wing_grows_past_a_third_without_crowding_out_the_army() {
    assert!(wing_room(20, 22000, 34000, false));
    assert!(!wing_room(20, 22000, 34000, true));
    assert!(wing_room(20, 22000, 50000, true));
    assert!(wing_room(24, 26400, 60000, false));
    assert!(!wing_room(36, 39600, 90000, false));
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn counter_armor_uses_actual_reach_or_immunity_and_drops_lost_capabilities() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &retail.rules;
    let profile = |id| Profile::of(rules.object(id).unwrap(), rules);
    let control = profile("YURI");
    let targets = [&control];
    assert_eq!(land_answer(&profile("MTNK"), &targets), None);
    let mut ranged = profile("SREF");
    assert_eq!(land_answer(&ranged, &targets), Some(0));
    ranged.damaging_range[control.armor] = control.ground_range + 1;
    assert_eq!(land_answer(&ranged, &targets), None);
    ranged.immune_psionics = true;
    assert_eq!(land_answer(&ranged, &targets), Some(1));
    ranged.vs_plain[control.armor] = 0;
    assert_eq!(land_answer(&ranged, &targets), None);
}
