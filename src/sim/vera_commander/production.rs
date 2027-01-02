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
use super::view::{Memory, Seen, View};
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

// A shore battery does not need a land route to the enemy base. Compare
// the exposed hulls near our own buildings with the support already built.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ShoreRole {
    Lift,
    Air,
    Screen,
}

fn shore_role(rules: &RuleSet, ty: &ObjectType, p: &Profile, hull: &Profile) -> Option<ShoreRole> {
    if p.speed <= 0
        || p.naval
        || !p.hits_ships
        || p.only_submerged
        || p.airport_bound
        || p.ground_range <= 0
        || p.repairs()
        || p.kind.building()
    {
        return None;
    }
    let w = rules.weapon(ty.primary()?)?;
    let wh = rules.weapon_warhead(w)?;
    if w.never_use
        || w.suicide
        || w.drain_weapon
        || w.range_leptons <= w.minimum_range_leptons
        || wh.verses_f64[hull.armor] <= 0.0
        || !rules.weapon_projectile(w)?.ag
    {
        return None;
    }
    if wh.is_locomotor {
        return (!hull.organic
            && !p.flies
            && p.kind == Kind::Vehicle
            && wh.locomotor == crate::rules::locomotor_type::LocomotorKind::Jumpjet)
            .then_some(ShoreRole::Lift);
    }
    if w.damage <= 0 || wh.mind_control || wh.temporal || p.vs_ground[hull.armor] <= 0 {
        return None;
    }
    if super::army::air_screen::patrol(p, hull) {
        Some(ShoreRole::Air)
    } else {
        (p.kind == Kind::Vehicle && !p.flies && p.hits_air()).then_some(ShoreRole::Screen)
    }
}

fn shore_priority(
    sim: &Simulation,
    rules: &RuleSet,
    profiles: &Profiles,
    view: &View,
    ty: &ObjectType,
    p: &Profile,
    threats: &[(&Seen, &Profile)],
) -> Option<usize> {
    // Range and immunity must pass for the same hull. The first
    // raider in the survey may be immune or on a different coast.
    let w = rules.weapon(ty.primary()?)?;
    let allowed = if rules.weapon_warhead(w)?.is_locomotor {
        Some(crate::sim::commander_bridge::specialist_target_check(sim, rules, view.owner, ty, w)?)
    } else {
        None
    };
    let mut eligible = threats.iter().filter_map(|&(e, hull)| {
        let role = shore_role(rules, ty, p, hull)?;
        if allowed.as_ref().is_some_and(|check| !check(e.id)) {
            return None;
        }
        if !p.flies {
            let radius = p.ground_range.min(24);
            let at = super::army::reachable_near(sim, p.zone, view.base_center, e.cell, radius)?;
            if distance_sq(at, e.cell) > radius * radius {
                return None;
            }
        }
        Some((role, hull))
    });
    let (role, hull) = eligible.next()?;
    let total = 1 + eligible.count();
    let demand = match role {
        ShoreRole::Lift => total.div_ceil(2),
        ShoreRole::Air => total.saturating_mul(2),
        ShoreRole::Screen => total,
    };
    let same = |id| {
        sim.interner()
            .object_type(id, rules)
            .zip(profiles.get(id))
            .is_some_and(|(obj, prof)| shore_role(rules, obj, prof, hull) == Some(role))
    };
    if super::supply::pending(sim, view).any(same) {
        return None;
    }
    let count = view.own.iter().filter(|u| same(u.type_id)).take(demand).count();
    if count >= demand {
        return None;
    }
    let tie = match role {
        ShoreRole::Lift => 0,
        ShoreRole::Air => 1,
        ShoreRole::Screen => 2,
    };
    Some(100 * count / demand + tie)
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
    let yards: Vec<_> = if tuning.next_gen && !tuning.turtle && factories.naval_yards > 0 {
        view.own.iter()
            .filter(|u| profiles.get(u.type_id).is_some_and(super::army::shipyard::is_yard))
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
    let pressure = air_pressure(by_owner.values().sum(),by_owner.values().copied().max().unwrap_or(0),local_air);
    let urgent_air = local_air >= 1200 && aa_cover_cost * 2 < local_air;
    let needs_cover = tuning.next_gen && pressure >= 1200 && aa_cover_cost * 2 < pressure
        && (urgent_air || carriers < 2 || carriers * 2 < armor);

    let needs_armor = tuning.next_gen
        && situation.land_reach
        && !needs_cover
        && situation.enemy_air.value * 2 < situation.enemy_units.value
        && line_vehicle_cost < (army.value / 2).max(3500);
    // A larger army can afford to fly against more anti-air cover.
    // Keep the broader preference for fliers under a third of army value.
    let air_defense = if tuning.next_gen {
        situation.enemy.parts().filter_map(|(part, count, _)| {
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
    // Terror drones on land and the most it keeps (`DronePercent=`): a drone
    // catches one vehicle at a time.
    let drones_most = if tuning.drone_percent < 0 {
        i64::MAX
    } else {
        (i64::from(situation.enemy_vehicles) * i64::from(tuning.drone_percent) / 100).max(2)
    };
    // A test opponent's own units (`FavorUnits=`).
    let favored: Vec<InternedId> = tuning
        .favor_units
        .iter()
        .filter_map(|name| sim.interner().get(name))
        .collect();
    let coastal: Vec<_> = if tuning.next_gen && !situation.wants_mcv && !situation.save_for_mcv {
        super::army::air_screen::raiders(view, profiles).filter(|(e,p)|
            p.underwater && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id))
            .collect()
    } else { Vec::new() };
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
    // Keep shore fire in the mix on both shared and separate queues.
    // A funded screen can support another launcher for each three escorts.
    use super::army::shipyard::{bombardment, line_ship, needs_patrol};
    let mut launchers = 0;
    let mut screen = 0;
    for u in view.army().filter(|u| u.kind == Kind::Naval) {
        let Some(p) = profiles.get(u.type_id) else { continue };
        if bombardment(p) {
            launchers += 1;
        } else if !u.docked && u.hp > p.hp / 3 && p.hits_ships && p.hits_ground() {
            screen += 1;
        }
    }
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
    // Treat a sonic hull as a support ship when a conventional combatant
    // is available. Price-normalized splash damage can otherwise fill the
    // entire fleet with rescuers. Keep the fallback for custom rosters.
    let line_available = !yards.is_empty() && profiles.production_candidates(UnitChoiceKind::NavalUnit)
        .iter().any(|&(_, id, i)| {
            let p = profiles.profile_at(i);
            p.kind == Kind::Naval && p.hits_ships && !p.parasite && !bombardment(p)
                && sim.interner().object_type(id,rules).is_some_and(|ty|
                    super::army::sonar::wave(ty,rules,0).is_none() && can_build_obj(ty))
        });
    // Cheap line ships must not consume every instalment of a carrier.
    // Only suppress routine orders. Rescue, counterbattery and invasion
    // responses below still evaluate the actual sea under attack.
    let screen_stocked = tuning.next_gen && !tuning.turtle && screen >= 6
        && screen >= 3 * (launchers + 1) && incoming.is_empty()
        && !yards.is_empty() && yards.iter().all(|&yard| {
            let same = |cell| super::army::counterbattery::same_sea(sim, yard, cell);
            let mut line = 0;
            let mut artillery = 0;
            for ship in view.army().filter(|u| u.kind == Kind::Naval && same(u.cell)) {
                let Some(p) = profiles.get(ship.type_id) else {continue};
                if bombardment(p) { artillery += 1; }
                else if !ship.docked && ship.hp > p.hp / 3 && p.hits_ships && p.hits_ground() {line += 1;}
            }
            let hostiles = view.contacts().filter(|e| e.kind == Kind::Naval
                && profiles.get(e.type_id).is_some_and(|p|p.hits_ships) && same(e.cell)).count();
            line >= (3 * (artillery + 1)).max(2 * hostiles).max(6)
        });
    let mut want_ship = tuning.next_gen && !tuning.turtle
        && !situation.wants_mcv
        && (situation.naval_reach || raid_coast)
        && factories.naval_yards > 0
        && !situation.save_for_mcv
        && situation.approach != Approach::LastStand
        && !land_raid(view, profiles)
        && (launchers == 0 || (!situation.income_inactive && screen >= 3 * launchers))
        && !super::supply::pending(sim, view).any(|id| profiles.get(id).is_some_and(bombardment));
    let mut priority_ship = None;
    let mut sea_escort = None;
    // On a shared land and sea front, a transport or an AA-only hull
    // cannot hold the water. Count committed ships before requesting more.
    // A remote engineer can take the second launch. Do not let a
    // speculative pickup leave a contested sea without a combatant.
    let patrols = if situation.tech_shuttle.is_some() { 1 } else { 2 };
    let coastal_start = tuning.next_gen && tuning.smart_macro && situation.land_reach
        && situation.naval_reach && situation.island_load.is_none()
        && !situation.save_for_mcv && !situation.wants_mcv && !situation.incoming_siege
        && !situation.income_inactive && situation.approach != Approach::LastStand
        && !yards.is_empty() && !urgent_air && !land_raid(view, profiles)
        && !super::supply::pending(sim, view).any(|id| profiles.get(id).is_some_and(line_ship))
        && yards.iter().any(|&at| needs_patrol(sim, view, profiles, at, patrols));
    let mobile_drain=|p:&Profile|p.flies && p.drains_buildings && !p.airport_bound
        && p.speed>0 && p.hits_ground() && p.rate_vs_buildings()>0;
    let drain_count=view.army().filter(|u|profiles.get(u.type_id).is_some_and(mobile_drain)).count();
    let reserve=money.saturating_sub(situation.building_reserve);
    // An island can have a large army and still have no local AA.
    let alarm = (tuning.next_gen && tuning.air_defense && !tuning.turtle
        && !situation.wants_mcv && !situation.save_for_mcv)
        .then(|| super::army::air_alarm::incoming(view, profiles)).flatten().filter(|a| a.short);
    let air_expansion=tuning.next_gen && !tuning.turtle && reserve>=10000
        && !situation.save_for_mcv && !situation.wants_mcv && !situation.income_inactive
        && situation.approach != Approach::LastStand
        && !situation.incoming_siege
        && !situation.land_reach
        && air_defense < (army.value / 3).max(i64::from(reserve / 2));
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
        let mut shore_pick = None;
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
                    && (!situation.replacing_yard || !view.own.iter().any(|u| profiles.get(u.type_id).is_some_and(|p| p.construction_yard))
                        || super::house_mcv(sim, rules, owner)
                        .is_none_or(|m| !can_build_obj(m) || object.id.eq_ignore_ascii_case(&m.id)))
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
            if line_available && profile.kind == Kind::Naval
                && super::army::sonar::wave(object, rules, 0).is_some() {
                continue;
            }
            if screen_stocked && profile.kind == Kind::Naval && profile.hits_ships
                && profile.hits_ground() && !bombardment(profile) && !profile.parasite
            {
                continue;
            }
            // Warships only where water reaches the enemy.
            if profile.kind == Kind::Naval && !situation.naval_reach && !(Some(type_id) == raider) {
                continue;
            }
            let coastal_priority = if kind == UnitChoiceKind::Unit && !coastal.is_empty() {
                shore_priority(sim, rules, profiles, view, object, profile, &coastal)
            } else { None };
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
                && coastal_priority.is_none()
                && army.value > home_army_most(situation)
                && !alarm.as_ref().is_some_and(|a| a.mobile_cover(profile))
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
            } else if needs_armor && kind == UnitChoiceKind::Unit && line_vehicle(profile) {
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
            if (profile.naval && profile.hits_ships && naval_target.is_some_and(|ship| profile.rate_vs(ship) > 0))
                || (profile.flies && !situation.hold_jets && air_target.is_some_and(|ship| profile.rate_vs(ship) > 0))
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
            // Without this adjustment a launcher can still win the ordinary
            // comparison on building damage even when it has no escort.
            if tuning.next_gen && kind == UnitChoiceKind::NavalUnit && bombardment(profile)
                && launchers > 0 && screen < 3 * launchers && entry.0 > 0 {
                entry.0 = entry.0.saturating_mul(screen.max(1) as i128) / (3 * launchers) as i128;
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
            if let Some(rank) = coastal_priority
                && cost <= money.saturating_sub(situation.building_reserve)
                && (favored.is_empty() || favored.contains(&type_id))
                && shore_pick.is_none_or(|old| (rank,entry.1)<old) {
                shore_pick=Some((rank,entry.1));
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
        let interceptor = alarm.as_ref().filter(|_| kind == UnitChoiceKind::Unit)
            .and_then(|a| scored.iter().position(|entry| {
                profiles.get(entry.2).is_some_and(|p| a.mobile_cover(p))
                    && rules.type_array_at(category,entry.1).is_some_and(|ty|
                        cost_of(sim.interner(),sim.houses(),owner,ty,rules) <= reserve)
            }))
            .map(|at| scored.remove(at).1);
        // Where the factory can build a unit it favors, only those.
        if !favored.is_empty() && scored.iter().any(|entry| favored.contains(&entry.2)) {
            scored.retain(|entry| favored.contains(&entry.2));
        }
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
        let shore_guard = shore_pick.and_then(|(_,index)| {
            let at = scored.iter().position(|entry| entry.1 == index)?;
            Some(scored.remove(at).1)
        });
        // A mixed map can have a real sea battle even with a land route.
        // Pick from legal purchases only. Preserve construction savings,
        // emergency interceptors and the cost of the next front-line hull.
        if kind == UnitChoiceKind::Unit && tuning.next_gen && !tuning.turtle
            && situation.naval_reach && !situation.wants_mcv && !situation.save_for_mcv
            && !situation.income_inactive && situation.approach != Approach::LastStand
            && !situation.incoming_siege && !urgent_air && !land_raid(view, profiles)
            && interceptor.is_none() && transport.is_none() && !prep && !saving_for_mcv
            && super::army::sub_support::needs_wing(sim, rules, view, profiles)
        {
            let hull_cost = view.army().filter_map(|s| profiles.get(s.type_id))
                .filter(|p| super::army::sub_support::line(p)).map(|p| p.cost).max().unwrap_or(0);
            if let Some(at) = scored.iter().position(|e| {
                profiles.get(e.2).is_some_and(|p| super::army::sub_support::escort(sim, rules, p, e.2))
                    && rules.type_array_at(category, e.1).is_some_and(|ty| {
                        cost_of(sim.interner(), sim.houses(), owner, ty, rules)
                            <= reserve.saturating_sub(hull_cost.max(0))
                    })
            }) {
                sea_escort = Some(scored.remove(at).1);
            }
        }
        let raiding_air = (kind == UnitChoiceKind::Unit && sea_escort.is_none() && air_expansion && interceptor.is_none() && !prep && transport.is_none())
            .then(||scored.iter().position(|entry| profiles.get(entry.2).is_some_and(|p| mobile_drain(p)
                && p.cost > 0 && (drain_count < 6 || reserve >= 20000 || drain_count < (reserve / p.cost) as usize))))
            .flatten().map(|at| scored.remove(at).1);
        if coastal_start && kind == UnitChoiceKind::NavalUnit && !saving_for_mcv
            && let Some(at) = scored.iter().position(|e| {
                profiles.get(e.2).is_some_and(line_ship)
                    && rules.type_array_at(category, e.1).is_some_and(|ty| {
                        cost_of(sim.interner(), sim.houses(), owner, ty, rules)
                            <= money.saturating_sub(situation.building_reserve)
                    })
            })
        {
            // Optional flanking and crate trips can follow the first patrol.
            transport = None;
            priority_ship = Some(scored.remove(at).1);
        } else if want_ship
            && kind == UnitChoiceKind::NavalUnit
            && transport.is_none()
            && let Some(at) = scored.iter().position(|entry| {
                (if raid_coast {Some(entry.2)==raider} else {profiles.get(entry.2).is_some_and(bombardment)})
                    && rules.type_array_at(category, entry.1).is_some_and(|ty| {
                        let price = cost_of(sim.interner(), sim.houses(), owner, ty, rules);
                        let funded_screen = (launchers == 0 && screen >= 3 || screen_stocked)
                            && !situation.income_inactive && !situation.incoming_siege;
                        // Building bills are paid in instalments. With an escort
                        // already afloat, start saving before another cheap hull.
                        let deposit = if funded_screen { price / 2 }
                            else { price.saturating_mul(if launchers == 0 { 1 } else { 2 }) };
                        deposit <= money.saturating_sub(situation.building_reserve)
                    })
            })
        {
            priority_ship = Some(scored.remove(at).1);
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
            .chain(interceptor)
            .chain(transport)
            .chain(shore_guard)
            .chain(sea_escort.filter(|_| kind == UnitChoiceKind::Unit))
            .chain(raiding_air)
            .chain(priority_ship.filter(|_| kind == UnitChoiceKind::NavalUnit))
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
        let share = if situation.land_reach { 30 } else if tuning.next_gen && !situation.save_for_mcv && !situation.wants_mcv
            && money.saturating_sub(situation.building_reserve) >= 8000
            && view.contacts().any(|e| e.kind == Kind::Naval) { 85 } else { 50 };
        plan.naval_first = if tuning.smart_macro && situation.land_reach {
            situation.transports_wanted > 0 || plan.unit.is_empty()
        } else {
            situation.transports_wanted > 0
                || plan.unit.is_empty()
                || naval_value * 100 < (naval_value + land_value).max(1) * share
        };
        if priority_ship.is_some() {
            plan.naval_first = true;
        }
        // `RaidLandFirst=`: while enemy land units raid its base, a land
        // unit goes before a ship.
        if under_raid {
            plan.naval_first = false;
        }
    }
    if !situation.save_for_mcv && !situation.wants_mcv && (!situation.income_inactive || view.own.iter().any(|u|
        sim.entities().parasite(u.id).eater().is_some())) {
        use super::army::counterbattery::{hunter, same_sea, specialist};
        // Start a small screen before the first salvo. Count threats and
        // available interceptors separately for each connected body of water.
        let mut threats = incoming;
        // Look for raids on our coast before weighing distant fleets. A
        // transport with passengers need not be armed to justify a response.
        if !yards.is_empty() {
            for e in view.contacts().filter(|e| !e.invulnerable && matches!(e.kind,Kind::Naval | Kind::Transport)) {
                let Some(p) = profiles.get(e.type_id) else {continue};
                if !(p.hits_ships || super::army::counterbattery::invasion(sim,e,p))
                    || threats.iter().any(|a| a.id == e.id) {continue;}
                if yards.iter().any(|&at| distance_sq(at,e.cell)<=36*36 && same_sea(sim,at,e.cell)) {
                    threats.push(e);
                }
            }
        }
        let urgent = !threats.is_empty();
        if !urgent && !yards.is_empty() && !land_raid(view, profiles) {
            threats.extend(view.contacts().filter(|e| e.kind == Kind::Naval && !e.invulnerable
                && profiles.get(e.type_id).is_some_and(|p| p.hits_ships)
                && yards.iter().any(|&cell| same_sea(sim, cell, e.cell))));
        }
        threats.sort_by_key(|e| (!profiles.get(e.type_id).is_some_and(|p| p.underwater), e.id));
        let mut checked = Vec::new();
        for e in &threats {
            let Some(target) = profiles.get(e.type_id) else {continue};
            if checked.iter().any(|&(at, ty)| ty == e.type_id && same_sea(sim, at, e.cell)) {continue;}
            checked.push((e.cell,e.type_id));
            let demand = threats.iter().filter(|other| same_sea(sim, other.cell,e.cell)).take(12).count();
            let funded = money.saturating_sub(situation.building_reserve) >= 8000;
            let needed = if funded && urgent { coastal_screen(demand,launchers) }
                else if funded { super::army::flotilla::wave_size(demand,true) }
                else if urgent { (2*demand).min(8) }
                else { demand.min(2) };
            let fleet: Vec<_> = view.army().filter(|u| u.kind==Kind::Naval && !u.docked
                && (!urgent || distance_sq(u.cell,e.cell)<=36*36)
                && same_sea(sim,u.cell,e.cell)).filter_map(|u| profiles.get(u.type_id).filter(|p| u.hp > p.hp/3))
                .filter(|p| hunter(p,target)).collect();
            let best = profiles.production_candidates(UnitChoiceKind::NavalUnit).iter()
                .filter_map(|&(_,id,_)|sim.interner().object_type(id,rules))
                .filter(|ty|can_build_obj(ty))
                .filter_map(|ty|{
                    let p=profiles.get(sim.interner().get(&ty.id)?)?;
                    if !hunter(p,target) || (line_available && super::army::sonar::wave(ty,rules,0).is_some()) {return None;}
                    let cost=cost_of(sim.interner(),sim.houses(),owner,ty,rules).max(1);
                    let index=rules.type_array_index(crate::rules::object_type::ObjectCategory::Vehicle,&ty.id)?;
                    if money < situation.building_reserve.saturating_add(cost) {return None;}
                    let rate = p.rate_vs(target);
                    let close = p.ground_range <= 2;
                    let escorts = fleet.iter().filter(|q| specialist(q));
                    let total = escorts.clone().count();
                    let peers = escorts.filter(|q| (q.ground_range <= 2)==close).count();
                    // Keep ranged hunters in the screen as contact weapons
                    // commit to individual hulls.
                    let diversity = if close {peers*3 < total} else {peers*3 <= 2*total};
                    let rank = (ranged_counter(p,target), specialist(p), !target.underwater || ty.sensors,
                        diversity, rate.saturating_mul(1000)/i64::from(cost),std::cmp::Reverse(index));
                    Some((rank, p, index))
                }).max_by_key(|r|r.0);
            if let Some((_,p,index))=best {
                let ready = fleet.iter().filter(|q| (!specialist(p) || specialist(q))
                    && (!ranged_counter(p,target) || ranged_counter(q,target))
                    && q.rate_vs(target).saturating_mul(4) >= p.rate_vs(target)).count();
                // A remote patrol must not perpetually displace the
                // launcher once a minimum local screen exists.
                if ready >= needed || (!urgent && priority_ship.is_some() && ready >= 2) {
                    continue;
                }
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
        // A mixed sea can have vulnerable surface ships even when the
        // first threat in the list is a long-range submarine. Count only
        // targets this weapon can actually engage, in this yard's sea.
        for &yard in &yards {
            let here = |cell| same_sea(sim, yard, cell);
            let defenders = || view.army().filter(|u| u.kind == Kind::Naval && here(u.cell));
            let ranged = defenders()
                .filter(|u| {
                    !u.docked
                        && profiles.get(u.type_id).is_some_and(|p| {
                            specialist(p) && p.hits_ships && p.ground_range > 2 && u.hp > p.hp / 3
                        })
                })
                .count();
            if ranged < 2 {
                continue;
            }
            let enemies: Vec<_> = view
                .contacts()
                .filter(|e| e.kind == Kind::Naval && !e.invulnerable && e.hp > 0 && here(e.cell))
                .filter_map(|e| Some((e, profiles.get(e.type_id)?)))
                .collect();
            let launchers = enemies
                .iter()
                .filter(|(_, p)| p.underwater && p.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE)
                .count();
            let active = defenders()
                .filter(|u| {
                    sim.entities().parasite(u.id).class().is_some()
                })
                .count();
            if active >= contact_slots(ranged, enemies.len(), launchers) {
                continue;
            }
            let grabber = |id| {
                sim.interner().object_type(id, rules).is_some_and(|ty| {
                    ty.primary()
                        .and_then(|name| rules.weapon(name))
                        .filter(|w| !w.never_use)
                        .and_then(|w| rules.weapon_warhead(w))
                        .is_some_and(|wh| wh.parasite)
                })
            };
            let pending: usize = sim
                .production()
                .factories()
                .holders_insertion_ordered()
                .filter(|(_, f)| f.owner() == owner)
                .map(|(_, f)| {
                    usize::from(f.object().is_some_and(|o| grabber(o.type_id)))
                        + f.queue().iter().filter(|o| grabber(o.type_id)).count()
                })
                .sum();
            let choice = profiles
                .production_candidates(UnitChoiceKind::NavalUnit)
                .iter()
                .filter_map(|&(_, id, _)| {
                    let p = profiles.get(id)?;
                    if !specialist(p) || !grabber(id) {
                        return None;
                    }
                    let ty = sim.interner().object_type(id, rules)?;
                    let cost = cost_of(sim.interner(), sim.houses(), owner, ty, rules);
                    if cost > money.saturating_sub(situation.building_reserve) || !can_build_obj(ty) {
                        return None;
                    }
                    let victims = enemies
                        .iter()
                        .filter(|(e, q)| {
                            !q.organic
                                && hunter(p, q)
                                && !(q.underwater && q.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE)
                                && !crate::sim::commander_bridge::strike_sheltered(sim, rules, e.id)
                                && sim
                                    .entities()
                                    .get(e.id)
                                    .is_some_and(|s| sim.entities().parasite(s.stable_id()).eater().is_none())
                        })
                        .count();
                    if active + pending >= contact_slots(ranged, victims, launchers) {
                        return None;
                    }
                    let index =
                        rules.type_array_index(crate::rules::object_type::ObjectCategory::Vehicle, &ty.id)?;
                    Some((std::cmp::Reverse(victims), cost, index))
                })
                .min();
            if let Some((_, _, index)) = choice {
                plan.naval.retain(|&id| id != index);
                plan.naval.insert(0, index);
                plan.lead[1] = 1;
                plan.near[1] = 0;
                break;
            }
        }
        // Cover the first grappler before buying additional escorts.
        if !yards.is_empty() {
            let raided = land_raid(view, profiles);
            for &yard in &yards {
                let here = |cell| same_sea(sim, yard, cell);
                let fleet: Vec<_> = view.army().filter(|u| u.kind == Kind::Naval && here(u.cell)).collect();
                let caught: Vec<_> = view.own.iter().filter(|u| matches!(u.kind, Kind::Naval | Kind::Transport) && here(u.cell)
                    && sim.entities().parasite(u.id).eater().is_some()).collect();
                let grabbed = !caught.is_empty();
                if raided && !grabbed && fleet.is_empty() { continue; }
                let grapplers = view.contacts().any(|e| e.kind == Kind::Naval && here(e.cell)
                    && sim.entities().get(e.id).is_some_and(|s| sim.entities().parasite(s.stable_id()).class().is_some() || profiles.get(e.type_id).is_some_and(|p| p.naval && p.parasite)));
                let rescuers: Vec<_> = fleet.iter().filter(|u| {
                    !u.docked && profiles.get(u.type_id).is_some_and(|p| u.hp > p.hp / 2)
                        && sim.entities().get(u.id).is_some_and(|e| sim.entities().parasite(e.stable_id()).eater().is_none()
                            && sim.interner().object_type(u.type_id, rules).is_some_and(|ty|
                                super::army::sonar::wave(ty, rules, e.veterancy.rank()).is_some()))
                }).collect();
                let batteries = fleet.iter().filter(|u| profiles.get(u.type_id)
                    .is_some_and(|p| super::army::sonar::needs_screen(p))).count();
                let remote = caught.iter().any(|v| !rescuers.iter().any(|u|
                    super::army::sonar::within_call(u.cell, v.cell)));
                // An ordinary nearby ship also sets "urgent". Once
                // escorts are present, do not spend the last cash on
                // more escorts while several batteries share a rescuer.
                let defended = batteries > 0 && fleet.iter().any(|u| !u.docked
                    && profiles.get(u.type_id).is_some_and(|p| p.hits_ships
                        && !super::army::sonar::needs_screen(p) && u.hp > p.hp / 2));
                let rescue = need_rescuer(grabbed, grapplers, urgent && !defended && !rescuers.is_empty())
                    && thin_screen(rescuers.len(), batteries, caught.len(), remote);
                // A jet can sink a destroyer before the first carrier
                // launches. Count only ships that can intercept the threat
                // in this sea, independently of the land army's AA value.
                let mut exposed = 0;
                let mut capitals = 0;
                let mut raiders = 0;
                let mut raid = None;
                for ship in &fleet {
                    let Some(hull) = profiles.get(ship.type_id) else { continue };
                    if hull.hits_air() { continue; }
                    exposed += 1;
                    capitals += usize::from(hull.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE);
                }
                for e in view.contacts() {
                    let Some(plane) = profiles.get(e.type_id).filter(|p| p.flies) else { continue };
                    if e.invulnerable || !fleet.iter().any(|u| profiles.get(u.type_id)
                        .is_some_and(|hull| !hull.hits_air() && plane.rate_vs(hull) > 0)) {
                        continue;
                    }
                    let close = fleet.iter().any(|u| distance_sq(u.cell, e.cell) <= 28 * 28);
                    raiders += usize::from(close);
                    let priority = (close, plane.cost, e.hp);
                    if raid.is_none_or(|(prev, _)| priority > prev) { raid = Some((priority, plane)); }
                }
                let can_cover = |p: &Profile| p.hits_air() && p.air_range > 0
                    && raid.is_none_or(|(_, plane)| p.rate_vs(plane) > 0);
                let guards = fleet.iter().filter(|u| !u.docked && profiles.get(u.type_id)
                    .is_some_and(|p| u.hp > p.hp / 3 && can_cover(p))).count();
                let wanted = escort_demand(exposed, capitals, raiders,
                    raid.is_some() || situation.enemy_air.value > 0);
                let cover = guards < wanted && (plan.lead[1] == 0
                    || (exposed >= 2 && (guards == 0 || raiders > 0 || !urgent)));
                if !rescue && !cover { continue; }
                let support = profiles.production_candidates(UnitChoiceKind::NavalUnit).iter()
                    .filter_map(|&(_, id, _)| {
                        let ty = sim.interner().object_type(id, rules)?;
                        let p = profiles.get(id)?;
                        let saves = rescue && super::army::sonar::wave(ty, rules, 0).is_some();
                        if saves && super::supply::pending(sim, view).any(|ordered| ordered == id) { return None; }
                        if p.kind != Kind::Naval || p.speed <= 0 || !can_build_obj(ty)
                            || !(saves || (cover && can_cover(p))) {return None;}
                        let cost = cost_of(sim.interner(),sim.houses(),owner,ty,rules);
                        let reserve = if saves && (grabbed || rescuers.is_empty()) { 0 } else { situation.building_reserve };
                        if money < reserve.saturating_add(cost) {return None;}
                        let index = rules.type_array_index(crate::rules::object_type::ObjectCategory::Vehicle,&ty.id)?;
                        Some((saves, p.air_range, std::cmp::Reverse(cost), index))
                    }).max();
                if let Some((_,_,_,index)) = support {
                    plan.naval.retain(|&id| id != index);
                    plan.naval.insert(0,index);
                    plan.lead[1] = 1;
                    plan.near[1] = 0;
                    plan.naval_first = true;
                    break;
                }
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
    // The infantry line can reinforce a coast while the yard builds
    // hunters. Count active and queued orders against the same demand.
    if tuning.next_gen && !situation.wants_mcv && !situation.save_for_mcv
        && !situation.income_inactive && plan.lead[2] == 0
    {
        use super::army::air_screen::{patrol, raiders};
        let siege: Vec<_> = raiders(view, profiles).collect();
        if let Some(&(enemy, target)) = siege.iter()
            .min_by_key(|(e, _)| (distance_sq(e.cell, view.base_center), e.id))
        {
            let is_cover = |id| profiles.get(id).is_some_and(|p| patrol(p, target));
            let nearby = view.own.iter().filter(|u| !u.docked && is_cover(u.type_id)
                && distance_sq(u.cell, enemy.cell) <= 32 * 32).count();
            let pending: usize = sim.production().factories().holders_insertion_ordered()
                .filter(|(_, f)| f.owner() == owner)
                .map(|(_, f)| usize::from(f.object().is_some_and(|o| is_cover(o.type_id)))
                    + f.queue().iter().filter(|o| is_cover(o.type_id)).count())
                .sum();
            let cap = (siege.len() * 3).min(12);
            if nearby + pending < cap
                && view.own.iter().filter(|u| is_cover(u.type_id)).count() + pending < cap * 2
                && let Some((_, index)) = profiles.production_candidates(UnitChoiceKind::Infantry)
                    .iter().filter_map(|&(index, _, slot)| {
                        let p = profiles.profile_at(slot);
                        if !patrol(p, target) { return None; }
                        let ty = rules.type_array_at(crate::rules::object_type::ObjectCategory::Infantry, index as i32)?;
                        let cost = cost_of(sim.interner(), sim.houses(), owner, ty, rules);
                        (!super::national::skip(rules, ty, p) && can_build_obj(ty)
                            && cost <= money.saturating_sub(situation.building_reserve))
                            .then_some((cost, index as i32))
                    }).min()
            {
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
    if tuning.next_gen && naval_target.is_none() && !situation.land_reach
        && !situation.wants_mcv && !situation.save_for_mcv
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
    if sea_escort.is_some() && plan.unit.first().copied() == sea_escort
        && !under_raid && naval_target.is_none() && priority_ship.is_none() && screen >= 3
    {
        plan.naval_first = false;
    }
    // A preferred war-factory order can otherwise sit behind the naval
    // share forever on an island. Preserve rescue and local defense.
    if air_expansion && naval_target.is_none() && !under_raid
        && (screen >= 4 || !situation.naval_reach)
        && plan.unit.first().and_then(|&index| rules.type_array_at(
            crate::rules::object_type::ObjectCategory::Vehicle,index))
            .and_then(|ty|sim.interner().get(&ty.id)).and_then(|id|profiles.get(id))
            .is_some_and(mobile_drain)
    {
        plan.naval_first = false;
    }
    // In a shared vehicle queue a naval preference would still starve
    // an urgently needed ground interceptor on an island.
    if let Some(a) = alarm
        && plan.unit.first().and_then(|&index| rules.type_array_at(
            crate::rules::object_type::ObjectCategory::Vehicle,index))
            .and_then(|ty| sim.interner().get(&ty.id)).and_then(|id| profiles.get(id))
            .is_some_and(|p| a.mobile_cover(p)) {
        plan.naval_first = false;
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

fn escort_demand(exposed: usize, capitals: usize, raiders: usize, air_threat: bool) -> usize {
    if !air_threat || exposed == 0 {
        return 0;
    }
    let routine = if exposed >= 2 { exposed.div_ceil(5) } else { 0 };
    routine.max(capitals).max(raiders.div_ceil(3)).min(exposed)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn ordinary_warships_need_air_cover_before_the_first_launcher() {
    assert_eq!(escort_demand(12, 2, 0, false), 0);
    assert_eq!(escort_demand(2, 0, 0, true), 1);
    assert_eq!(escort_demand(7, 0, 0, true), 2);
    assert_eq!(escort_demand(7, 1, 8, true), 3);
    assert_eq!(escort_demand(1, 1, 1, true), 1);
}

// One rescue ship for a pair of bombardment hulls. A remote incident
// warrants one spare, never an unbounded stream from a distant yard.
fn thin_screen(ready: usize, batteries: usize, caught: usize, remote: bool) -> bool {
    ready < batteries.div_ceil(2).max(1).max(caught + usize::from(remote))
}

fn need_rescuer(grabbed: bool, grapplers: bool, bombardment: bool) -> bool {
    grabbed || (grapplers && !bombardment)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn prepare_for_grapplers_without_displacing_an_emergency_intercept() {
    assert!(thin_screen(1, 3, 0, false));
    assert!(thin_screen(1, 1, 1, true));
    assert!(!thin_screen(2, 1, 1, true));
    assert!(!thin_screen(1, 1, 1, false));
    assert!(need_rescuer(false, true, false));
    assert!(!need_rescuer(false, true, true));
    assert!(need_rescuer(true, false, true));
    assert!(!need_rescuer(false, false, false));
}


fn coastal_screen(hostiles: usize, launchers: usize) -> usize {
    (2 * hostiles + launchers).clamp(4, 18)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn escort_demand_grows_with_both_the_raid_and_our_bombardment_fleet() {
    assert_eq!(coastal_screen(1,0),4);
    assert_eq!(coastal_screen(4,3),11);
    assert_eq!(coastal_screen(12,8),18);
}

// Prefer ranged hunters against submerged launchers.
pub(super) fn ranged_counter(gun: &Profile, target: &Profile) -> bool {
    target.underwater && target.ground_range >= crate::sim::ai_tower_caps::SIEGE_RANGE
        && gun.hits_submerged && gun.ground_range > 2 && super::army::counterbattery::specialist(gun)
}

// A close specialist pins one hull at a time. Keep a ranged core even
// with many possible victims, especially against submerged launchers.
fn contact_slots(ranged: usize, victims: usize, launchers: usize) -> usize {
    (ranged.saturating_sub(launchers.min(4)) / 2).min(victims).min(6)
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn match_the_contact_screen_to_the_local_fleet() {
    assert_eq!(contact_slots(6, 0, 5), 0);
    assert_eq!(contact_slots(1, 5, 0), 0);
    assert_eq!(contact_slots(2, 1, 0), 1);
    assert_eq!(contact_slots(6, 5, 2), 2);
    assert_eq!(contact_slots(20, 1, 0), 1);
}
