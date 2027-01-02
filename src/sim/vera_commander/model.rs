//! How VERA AI's commander weighs objects and fights (docs/en/vera-ai.md).
//!
//! Each type gets a [`Profile`] from its rules: what it costs, its health
//! and armor, and how much damage its weapons deal each armor on the ground
//! and in the air. A [`Force`] is a set of objects; two forces weigh against
//! each other by Lanchester's square law: a side's strength is the damage it
//! deals the other per frame times the health it has, each of its objects
//! spreading its fire over the enemies it can hit by their health. A weapon
//! with splash counts for the units it hits around its target. All of it is
//! integer math on the rules' values, so every machine weighs alike.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;

use crate::rules::armor::armor_index;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::intern::{InternedId, StringInterner};

/// The retail armor classes.
pub(crate) const ARMORS: usize = 11;

/// What an object is to the commander.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Kind {
    Infantry,
    Vehicle,
    Air,
    Naval,
    /// An armed `IsBaseDefense=` building.
    Defense,
    Building,
    Harvester,
    Mcv,
    Engineer,
    /// An unarmed carrier of passengers.
    Transport,
    /// Neither fights nor counts: spies, spawned missiles and drones, walls.
    Other,
}

impl Kind {
    /// A unit the army leads.
    pub(crate) fn fights(self) -> bool {
        matches!(
            self,
            Self::Infantry | Self::Vehicle | Self::Air | Self::Naval
        )
    }

    pub(crate) fn building(self) -> bool {
        matches!(self, Self::Defense | Self::Building)
    }
}

/// Benefits worth recapturing, and armed repair sites that threaten engineers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TechSite {
    Support,
    Outpost,
}

/// One type as the commander weighs it.
#[derive(Clone, Debug)]
pub(crate) struct Profile {
    pub kind: Kind,
    pub cost: i32,
    pub hp: i32,
    pub armor: usize,
    /// Sight, in cells.
    pub sight: i32,
    pub speed: i32,
    /// The longest reach of its weapons, in cells, and of those that hit
    /// the ground.
    pub range: i32,
    pub ground_range: i32,
    /// The farthest reach of its weapons that hit aircraft, in cells.
    pub air_range: i32,
    pub high_air_bonus: i32,
    /// The widest splash of its weapons that hit the ground, in cells,
    /// rounded up (`CellSpread=`).
    pub splash: i32,
    pub air_splash: i32,
    /// Damage per 1000 frames against a ground (or naval) object of each
    /// armor.
    pub vs_ground: [i32; ARMORS],
    /// Longest ground weapon that actually damages each armor class.
    pub damaging_range: [i32; ARMORS],
    /// The same without its mind control, which takes no building and no
    /// unit immune to it (`ImmuneToPsionics=`).
    pub vs_plain: [i32; ARMORS],
    /// Mind control cannot take it.
    pub immune_psionics: bool,
    /// Damage per 1000 frames against an aircraft of each armor.
    pub vs_air: [i32; ARMORS],
    /// For an aircraft that reloads at an airfield: the damage one full
    /// load deals a ground object of each armor.
    pub sortie: [i32; ARMORS],
    /// Direct load on one target without incidental damage to neighbours.
    pub direct_load: [i32; ARMORS],
    /// One projectile from an airfield aircraft, before subsequent shots.
    pub direct_hit: [i32; ARMORS],
    /// Its weapon latches onto a vehicle and keeps hurting it from inside
    /// (a terror drone, `Parasite=`), out of reach of the victim's friends.
    pub parasite: bool,
    /// Firing this loadout consumes the attacker.
    pub expendable: bool,
    /// A vehicle that runs infantry over (`Crusher=`, `OmniCrusher=`), and
    /// infantry that can be run over (`Crushable=`).
    pub crusher: bool,
    pub crushable: bool,
    /// A submarine: only what hunts submarines hits it.
    pub underwater: bool,
    /// It flies (an aircraft, `ConsideredAircraft=`, `JumpJet=`): only
    /// anti-aircraft fire hits it.
    pub flies: bool,
    /// A ship, or a building on water.
    pub naval: bool,
    /// What its weapons may fire on (`LandTargeting=`,
    /// `NavalTargeting=`): land objects, ships, submarines, and only
    /// submarines.
    pub hits_land: bool,
    pub hits_ships: bool,
    pub hits_submerged: bool,
    pub only_submerged: bool,
    /// Flies back to its airfield to reload (`AirportBound=`, ammo).
    pub airport_bound: bool,
    /// What it carries (`Passengers=`), the most one passenger may take
    /// (`SizeLimit=`) and what it takes in a transport (`Size=`).
    pub passengers: i32,
    pub size_limit: i32,
    pub count_heads: bool,
    pub size: i32,
    /// Ares `NoManualEnter=yes`: units cannot be ordered to board this carrier.
    pub no_manual_enter: bool,
    /// A carrier its passengers fire out of (`OpenTopped=`: a Battle
    /// Fortress), and one whose weapon its gunner picks (`Gunner=`: an IFV).
    pub open_topped: bool,
    pub gunner: bool,
    /// A building infantry occupies and fires out of (`CanBeOccupied=`,
    /// `CanOccupyFire=`: a Battle Bunker, a garrisoned house), and how many
    /// it holds (`MaxNumberOccupants=`).
    pub occupy_fire: bool,
    pub occupants_most: i32,
    /// Where it moves (`MovementZone=`).
    pub speed_type: crate::rules::locomotor_type::SpeedType,
    pub zone: MovementZone,
    /// The factory that builds it, for a building that is one.
    pub factory: Option<FactoryType>,
    /// The kind of a building: a naval yard.
    pub naval_factory: bool,
    pub capturable_tech: bool,
    pub tech_site: Option<TechSite>,
    /// A building that takes in ore ([`is_refinery`]).
    pub refinery: bool,
    /// A mobile/undeploying refinery (Yuri's Slave Miner, `YAREFN`).
    pub mobile_refinery: bool,
    /// What a building makes (positive) or draws (negative) of power
    /// (`Power=`), and whether it stops while its owner draws more than it
    /// makes (`Powered=`): a prism tower, a tesla coil, a psychic tower.
    pub power: i32,
    pub powered: bool,
    pub overpowerable: bool,
    pub charges_buildings: bool,
    /// A bridge repair hut (`BridgeRepairHut=`): an engineer that enters it
    /// mends its broken bridge.
    pub bridge_hut: bool,
    /// The damage one shot deals of its weapon that hits the ground with a
    /// warhead that breaks walls (`Wall=`): a shot at a bridge's deck breaks
    /// the bridge when that damage beats a roll of up to
    /// `BridgeStrength=` (`sim::bridge_state::damage_dispatch`). 0: none.
    pub bridge_blow: i32,
    /// Infantry that deploys to fire another weapon (`Deployer=`,
    /// `DeployFire=`): a GI, a Guardian GI. A Desolator's radiation and a
    /// psychic wave need separate safety checks before deployment.
    pub deploys: bool,
    /// Radius of a damaging site created by deploying here.
    pub field_radius: i32,
    /// For infantry that deploys: its deployed weapon's damage per 1000
    /// frames against a ground object and an aircraft of each armor, and
    /// that weapon's reach in cells; and the same of the weapon it fires on
    /// the move.
    pub deployed_vs: [i32; ARMORS],
    pub deployed_vs_air: [i32; ARMORS],
    /// The deployed weapon may acquire this armour without an attack order.
    pub deployed_auto: [bool; ARMORS],
    pub deployed_range: i32,
    pub walking_vs: [i32; ARMORS],
    pub walking_vs_air: [i32; ARMORS],
    /// Health per 1000 frames its weapon mends on an object of each armor
    /// (`Damage=` below zero: an IFV's RepairBullet with an engineer
    /// aboard), and that weapon's reach in cells.
    pub repair: [i32; ARMORS],
    pub repair_range: i32,
    /// A vehicle simple deployer that deploys to fire its artillery weapon
    /// (`IsSimpleDeployer=`, `DeployFire=`: a Siege Chopper).
    pub simple_deployer: bool,
    /// Has a weapon with `DrainWeapon=yes` (a Floating Disc that drains enemy
    /// Power Plants, Refineries, or defenses).
    pub drains_buildings: bool,
    /// An infiltration spy (`Agent=`, `Infiltrate=`, `CanDisguise=`: Spy).
    pub spy: bool,
    /// C4 sabotage commando (`C4=`: Tanya, Navy SEAL).
    pub c4: bool,
    /// Ordinary fire has negligible effect on hard targets. A separate
    /// demolition action must not make the rifle look like an anti-tank gun.
    pub personnel_only: bool,
    pub infantry: bool,
    /// This loaded carrier can fight with this passenger's weapon.
    combat_gunner: bool,
    /// A building that C4 can destroy (`CanC4=`).
    pub can_c4: bool,
    /// A building a spy can infiltrate (`Spyable=`).
    pub spyable: bool,
    /// Spots disguised spies (`DetectDisguise=`: Attack Dog, Psychic Sensor).
    pub detect_disguise: bool,
    pub teleport_move: bool,
    /// Building that a `DrainWeapon=yes` unit (Floating Disc) can drain (`Drainable=`).
    pub drainable: bool,
    /// Organic unit (`Organic=yes`), killed by Iron Curtain / Chronosphere.
    pub organic: bool,
    /// Longest standoff range against ground/building targets (including
    /// deployed artillery range).
    pub siege_range: i32,
    /// Cached summary flags/metadata so hot commander loops avoid repeated
    /// array scans and `interner.object_type` lookups.
    pub hits_ground: bool,
    pub hits_air: bool,
    pub repairs: bool,
    pub rate_vs_buildings_cached: i64,
    pub construction_yard: bool,
    pub docks: i32,
    pub deploys_into_refinery: bool,
    pub foundation: (u16, u16),
    pub is_wall: bool,
    pub is_insignificant: bool,
    pub is_tech_building: bool,
    pub is_weapons_factory: bool,
    pub is_power_plant: bool,
    pub invisible: bool,
    pub building_worth: i64,
    pub naval_vehicle: bool,
    /// A mobile siege gun for a Chronosphere strike.
    pub chrono_striker: bool,
    pub show_occupant_pips: bool,
}

/// Damage per 1000 frames a mind controller is counted to deal: it takes
/// a unit about every 150 frames.
const MIND_CONTROL_RATE: i64 = 4000;

/// A crusher in a fight with infantry runs one over about every this many
/// frames: a computer's vehicle drives over the infantry that fire on it from
/// close by (`AutoCrush=`), and infantry crowd around the vehicles they fight.
const CRUSH_FRAMES: i64 = 300;

/// The frames a fight lasts, for a weapon that fires once.
const FIGHT_FRAMES: i64 = 300;

/// The most damage per 1000 frames a magnetic beam and a psychedelic gas
/// are counted to deal: what a heavy tank's gun deals, and a little more.
const MAG_BEAM_RATE: i64 = 1500;
const PSYCHEDELIC_RATE: i64 = 2500;

/// A unit whose ground weapons reach this many cells farther than a
/// defense's takes this share of the defense's fire.
const OUTRANGE_CELLS: i32 = 2;
const OUTRANGED_PERCENT: i64 = 30;

/// The most a splash (`CellSpread=`) is counted to multiply a weapon's
/// damage, in percent: infantry crowd a cell, vehicles stand side by side.
const SPLASH_INFANTRY_MAX: i64 = 400;
const SPLASH_VEHICLE_MAX: i64 = 250;

/// The fineness of a fight's phases in [`Force::rate_vs`]: a phase's time
/// is counted in 1000 / `FIRE_SCALE` frames.
const FIRE_SCALE: i128 = 1_000_000;

/// A parasite's damage to a vehicle, in percent of its weapon's: once it
/// latches on nothing but a repair shakes it off, so it outlasts the fire
/// it would face in the open.
const PARASITE_PERCENT: i64 = 300;

/// About the frames a spawned missile takes from its launcher to its target,
/// and a spawned aircraft to strike and fly home.
const MISSILE_FLIGHT_FRAMES: i64 = 120;
const SORTIE_FRAMES: i64 = 200;

/// The least reach, in cells, of infantry that fires out of an open-topped
/// carrier: a dog's bite or a Brute's punch does not.
const RIDER_REACH: i32 = 2;

/// What a spawner's spawns deal: their damage per 1000 frames, before the
/// warhead's verses, the warhead, and whether it reaches aircraft and the
/// ground.
struct SpawnBlows {
    rate: i64,
    warhead: String,
    aa: bool,
    ag: bool,
}

/// The blows of `object`'s spawns (`Spawns=`, `SpawnsNumber=`) that its
/// `launcher` (`Spawner=`) sends, or none for spawns it does not count. A
/// missile (V3, Dreadnought, Boomer) strikes once with its family's damage
/// and warhead (`[General] V3RocketDamage=`, `[CombatDamage] V3Warhead=` and
/// theirs), and its place regrows it `SpawnRegenRate=` frames later; an
/// aircraft (a Carrier's Hornet) strikes with its own weapon, every round of
/// its ammunition, flies home and reloads for `SpawnReloadRate=` frames.
fn spawn_blows(
    object: &ObjectType,
    launcher: &crate::rules::weapon_type::WeaponType,
    rules: &RuleSet,
) -> Option<SpawnBlows> {
    let name = object.spawns.as_deref()?;
    let spawn = rules.object(name)?;
    // Spawns that strike only under the water (a Destroyer's anti-submarine
    // Osprey, `LandTargeting=1`) are left out: the profile could not keep
    // their blows off the land.
    if spawn.land_targeting == 1 {
        return None;
    }
    let count = i64::from(object.spawns_number.max(1));
    let launch = i64::from(launcher.rof.max(1));
    if let Some(family) = rules.missile_spawn.family_of(name) {
        let missile = rules.missile_spawn.params(family);
        let cycle = (i64::from(object.spawn_regen_rate) + MISSILE_FLIGHT_FRAMES).max(launch);
        return Some(SpawnBlows {
            rate: i64::from(missile.damage.max(0)) * count * 1000 / cycle,
            warhead: missile.warhead.clone(),
            aa: false,
            ag: true,
        });
    }
    let weapon = spawn
        .weapon_list
        .first()?
        .as_deref()
        .and_then(|name| rules.weapon(name))?;
    let (aa, ag) = reach_of(weapon, rules);
    let blow = i64::from(weapon.damage.max(0))
        * i64::from(weapon.burst.max(1))
        * i64::from(spawn.ammo.max(1));
    let cycle = (i64::from(object.spawn_reload_rate) + SORTIE_FRAMES).max(launch);
    Some(SpawnBlows {
        rate: blow * count * 1000 / cycle,
        warhead: weapon.warhead.clone()?,
        aa,
        ag,
    })
}

/// Whether `weapon`'s projectile reaches aircraft (`AA=`) and the ground
/// (`AG=`).
fn reach_of(weapon: &crate::rules::weapon_type::WeaponType, rules: &RuleSet) -> (bool, bool) {
    weapon
        .projectile
        .as_deref()
        .and_then(|name| rules.projectile(name))
        .map_or((false, true), |projectile| (projectile.aa, projectile.ag))
}

/// Keep the projectile, effect and reach from the same mobile weapon.
/// Some units force slot two on land or have an anti-air primary.
pub(crate) fn raid_weapon<'a>(
    unit: &ObjectType,
    rules: &'a RuleSet,
) -> Option<&'a crate::rules::weapon_type::WeaponType> {
    if unit.land_targeting == 1 || unit.is_gattling || unit.uses_multi_weapon(rules.phobos()) {
        return None;
    }
    unit.weapon_list.iter().take(2)
        .skip(usize::from(unit.land_targeting == 2))
        .filter_map(|name| rules.weapon(name.as_deref()?))
        .find(|w| !w.never_use && !w.suicide && !w.spawner && w.range_leptons > 0
            && w.minimum_range_leptons <= 0 && reach_of(w, rules).1
            && rules.weapon_warhead(w).is_some_and(|wh|
                wh.verses_f64.iter().any(|&v| v > 0.0)
                    && (w.damage > 0 || wh.mind_control || wh.ivan_bomb)))
}

// The deployed infantry guard handler always fires slot 1 at the current cell.
pub(super) const FIELD_SLOT: usize = 1;

pub(super) fn field_radius(object: &ObjectType, rules: &RuleSet, gun: &crate::rules::weapon_type::WeaponType) -> i32 {
    if object.category != ObjectCategory::Infantry || !object.deployer || !object.deploy_fire
        || object.undeploy_delay >= 0 || !object.immune_to_radiation
        || (rules.ares() && !object.techno_combat().roles().is_desolator())
    {
        return 0;
    }
    let rad = crate::rules::phobos_radiation::effective_radiation(rules, gun.rad_type.as_deref());
    let min_level = if rules.phobos() && rules.ares() { 1 } else { 3 };
    if gun.rad_level < min_level || rad.level_factor <= 0.0 || rad.level_max <= 0
        || (rules.phobos() && !rules.radiation.use_global_rad_application_delay && rad.application_delay <= 0)
        || rules.warhead(rad.site_warhead).is_none_or(|wh| !wh.verses_f64.iter().any(|&v| v > 0.0))
    {
        return 0;
    }
    gun.warhead.as_deref().and_then(|id| rules.warhead(id))
        .map_or(0, |wh| wh.cell_spread_f64 as i32).max(0)
}

impl Profile {
    /// Remaining value of this part, before adding any passengers.
    pub(crate) fn value(&self, hp: i32) -> i64 {
        i64::from(self.cost) * i64::from(hp.clamp(0, self.hp)) / i64::from(self.hp.max(1))
    }

    /// `object`'s profile. A `Gunner=` carrier without its gunner fires the
    /// first weapon of its list.
    pub(crate) fn of(object: &ObjectType, rules: &RuleSet) -> Self {
        let mut profile = Self::arming(object, rules, object.gunner.then_some(0));
        // The squad must be able to fire on a base as soon as it lands.
        // Check the mobile gun itself so a long-range secondary or a
        // deployed weapon cannot qualify a short-range primary.
        let siege_gun = |name: &str| {
            rules.weapon(name).is_some_and(|gun| {
                gun.range_leptons >= crate::sim::ai_tower_caps::SIEGE_RANGE * 256
                    && gun.minimum_range_leptons <= 0
                    && gun.damage > 0 && !gun.suicide && !gun.spawner && !gun.never_use
                    && reach_of(gun, rules).1
                    && rules.weapon_warhead(gun).is_some_and(|wh| {
                        // Prefer steel or concrete over every vehicle armor.
                        let buildings = wh.verses_f64[7].max(wh.verses_f64[8]);
                        let armor = wh.verses_f64[3..6].iter().copied().fold(0.0, f64::max);
                        buildings > armor
                    })
            })
        };
        profile.chrono_striker = profile.kind == Kind::Vehicle
            && profile.speed > 0
            && !profile.organic && !profile.naval && !profile.flies
            && profile.hits_land && !profile.only_submerged && !profile.gunner
            && object.land_targeting != 2 && !object.is_gattling
            && !object.uses_multi_weapon(rules.phobos())
            && profile.rate_vs_buildings() > 0
            && (!rules.ares_form() || object.ares_chronoshift().allow && object.warpable)
            && object.primary().is_some_and(siege_gun)
            && object.elite_weapon_at(0).is_none_or(siege_gun);
        profile
    }

    /// A `Gunner=` carrier's profile with `gunner` aboard: it fires the one
    /// weapon of its `WeaponN=` list that the gunner's `IFVMode=` picks, as
    /// `receive_gunner` (`sim::passenger`) sets it: an IFV with a GI fires a
    /// machine gun, with a Guardian GI missiles at tanks and aircraft. The
    /// gunner's cost is in its cost, and its health, behind the carrier's
    /// armor: see [`Part::Rider`]. None where that slot holds no weapon.
    fn with_gunner(carrier: &ObjectType, gunner: &ObjectType, rules: &RuleSet) -> Option<Self> {
        // A gunner that sets the weapon the carrier fires empty (`IFVMode=0`:
        // a dog) changes nothing.
        let slot = usize::try_from(gunner.ifv_mode)
            .ok()
            .filter(|&slot| slot > 0)?;
        carrier.weapon_list.get(slot)?.as_ref()?;
        let mut profile = Self::arming(carrier, rules, Some(slot));
        let empty = Self::of(carrier, rules);
        profile.kind = empty.kind;
        // Giving up AA for essentially the passenger's deployed gun costs
        // two firing positions. Keep genuinely stronger or longer guns.
        let redundant = empty.hits_air() && !profile.hits_air() && gunner.deployer && {
            let foot = Self::of(gunner, rules);
            foot.deploys && foot.deployed_range + 1 >= profile.ground_range
                && profile.vs_ground.iter().zip(foot.deployed_vs).all(|(&mounted, dug_in)| mounted <= dug_in)
        };
        // A crew can select a different slot on each carrier. Keep repair,
        // disguise and expendable weapons out of the regular combat plan.
        let usable = |name: &str| {
            rules.weapon(name).is_some_and(|weapon| {
                let (air, ground) = reach_of(weapon, rules);
                (air || ground)
                    && !weapon.never_use
                    && !weapon.suicide
                    && weapon.range_leptons >= RIDER_REACH * 256
                    && weapon.damage > 0
                    && rules.weapon_warhead(weapon).is_some_and(|wh| {
                        !wh.makes_disguise && !wh.ivan_bomb && !wh.electric_assault
                            && wh.verses_f64.iter().take(ARMORS).any(|&v| v > 0.0)
                    })
            })
        };
        let limit = if rules.ares() {
            carrier.weapon_count
        } else {
            crate::rules::object_type::WEAPON_SLOT_COUNT as i32
        };
        // The transport accepts the passenger's exact size and type before
        // the gun changes. Counting heads still enforces SizeLimit.
        use crate::sim::passenger::PassengerCargo;
        let fits = if rules.ares_form() && !carrier.ares_passengers_by_size {
            PassengerCargo::size_within_limit(gunner.size, carrier.size_limit)
        } else {
            PassengerCargo::size_fits_transport(0, gunner.size, carrier.passengers, carrier.size_limit)
        };
        // The same transport restrictions apply to a repair kit and a gun.
        profile.no_manual_enter |= !fits || carrier.category != ObjectCategory::Vehicle
            || (rules.ares_form()
                && !carrier.techno_combat().movement().passenger_allowed(gunner.category, &gunner.id))
            || carrier.gunner_turrets.is_charge_turret() || gunner.ifv_mode >= limit;
        profile.combat_gunner = !profile.no_manual_enter
            && !gunner.engineer
            && !gunner.balloon_hover
            && !redundant
            && (profile.hits_ground() || profile.hits_air())
            && carrier.weapon_at(slot).is_some_and(usable)
            && carrier.elite_weapon_at(slot).is_none_or(usable);
        profile.cost += gunner.cost.max(0);
        profile.hp += gunner.strength.max(1);
        profile.refresh_cached_rates();
        Some(profile)
    }

    /// Infantry's profile as it fires out of the `OpenTopped=` `carrier`: the
    /// weapon its `OpenTransportWeapon=` names, else its own, at
    /// `OpenToppedDamageMultiplier=` times the damage and
    /// `OpenToppedRangeBonus=` cells farther, behind the carrier's armor:
    /// what hits it hits the carrier. Nothing runs it over, and it does not
    /// deploy. None for infantry that hurts nothing from there or only bites
    /// and punches up close.
    fn riding(object: &ObjectType, carrier: &ObjectType, rules: &RuleSet) -> Option<Self> {
        let slot = usize::try_from(object.open_transport_weapon).ok();
        let mut profile = Self::arming(object, rules, slot);
        if profile.kind != Kind::Infantry || profile.range < RIDER_REACH {
            return None;
        }
        let shell = Self::of(carrier, rules);
        profile.armor = shell.armor;
        profile.naval = shell.naval;
        profile.underwater = shell.underwater;
        profile.flies = shell.flies;
        let garrison = &rules.garrison_rules;
        // Percent, rounded: like the warheads' verses, a float read once.
        let percent = (f64::from(garrison.open_topped_damage_multiplier).clamp(0.0, 10.0) * 100.0)
            .round() as i64;
        let boost = |values: &mut [i32; ARMORS]| {
            for value in values.iter_mut() {
                *value = i32::try_from(i64::from(*value) * percent / 100).unwrap_or(i32::MAX);
            }
        };
        boost(&mut profile.vs_ground);
        boost(&mut profile.vs_plain);
        boost(&mut profile.vs_air);
        let bonus = garrison.open_topped_range_bonus.max(0);
        profile.range += bonus;
        if profile.ground_range > 0 {
            profile.ground_range += bonus;
            for r in profile.damaging_range.iter_mut().filter(|r| **r > 0) {
                *r = r.saturating_add(bonus);
            }
        }
        profile.crushable = false;
        profile.deploys = false;
        profile.refresh_cached_rates();
        Some(profile)
    }

    /// Infantry's profile as it fires out of the building `shell` it
    /// occupies (`Occupier=`; [`ObjectType::occupants_fire`]): the weapon its
    /// `OccupyWeapon=` names, else its own first, at
    /// `OccupyDamageMultiplier=` times the damage and `OccupyROFMultiplier=`
    /// times as often, as far as an occupied building reaches
    /// (`OccupyWeaponRange=` past half its foundation), behind the
    /// building's armor: what hits it hits the building. A Battle Bunker with
    /// five GIs fires five machine guns of 30 damage every 12 frames, six
    /// cells out. None for infantry that does not occupy buildings or hurts
    /// nothing from there.
    ///
    /// In RA2 Mode the building fires its own Primary instead
    /// (`AlliedOccupyW`, 30 damage every 15 frames, 7 cells), once per
    /// occupant and at its plain damage, as the sim's garrison gun does
    /// (`combat_weapon::get_weapon_record`): Red Alert 2 has no
    /// `OccupyWeapon=` or `OccupyDamageMultiplier=`.
    fn occupying(object: &ObjectType, shell: &ObjectType, rules: &RuleSet) -> Option<Self> {
        if !object.occupier || object.category != ObjectCategory::Infantry {
            return None;
        }
        let ra2 = rules.ra2();
        let weapon = if ra2 {
            shell.weapon_list.first().cloned().flatten()?
        } else {
            object
                .occupy_weapon
                .clone()
                .or_else(|| object.weapon_list.first().cloned().flatten())?
        };
        let mut armed = object.clone();
        armed.weapon_list = vec![Some(weapon)];
        let mut profile = Self::arming(&armed, rules, Some(0));
        if profile.kind != Kind::Infantry {
            return None;
        }
        let building = Self::of(shell, rules);
        profile.armor = building.armor;
        profile.naval = false;
        profile.underwater = false;
        profile.flies = false;
        let garrison = &rules.garrison_rules;
        // Percent, rounded: like the warheads' verses, floats read once.
        let damage = if ra2 {
            100
        } else {
            (f64::from(garrison.occupy_damage_multiplier).clamp(0.0, 10.0) * 100.0).round() as i64
        };
        let rate = if garrison.occupy_rof_multiplier > 0.0 {
            (f64::from(garrison.occupy_rof_multiplier).clamp(0.1, 10.0) * 100.0).round() as i64
        } else {
            100
        };
        let percent = damage * rate / 100;
        let boost = |values: &mut [i32; ARMORS]| {
            for value in values.iter_mut() {
                *value = i32::try_from(i64::from(*value) * percent / 100).unwrap_or(i32::MAX);
            }
        };
        boost(&mut profile.vs_ground);
        boost(&mut profile.vs_plain);
        boost(&mut profile.vs_air);
        let reach = crate::sim::commander_bridge::occupied_reach_cells(shell, rules).max(1);
        profile.range = reach;
        if profile.ground_range > 0 {
            profile.ground_range = reach;
            for r in profile.damaging_range.iter_mut().filter(|r| **r > 0) {
                *r = reach;
            }
        }
        profile.speed = 0;
        profile.crushable = false;
        profile.deploys = false;
        profile.refresh_cached_rates();
        Some(profile)
    }

    /// `object`'s profile, armed with its weapons or only the one in `only`
    /// of its weapon list.
    fn arming(object: &ObjectType, rules: &RuleSet, only: Option<usize>) -> Self {
        Self::arm_with(object, rules, only, None)
    }

    /// Compare the weapons an actual carrier would use before and after boarding.
    pub(super) fn live_gun(
        object: &ObjectType,
        rules: &RuleSet,
        slot: usize,
        weapon: &str,
    ) -> Self {
        Self::arm_with(object, rules, Some(slot), Some(weapon))
    }

    fn arm_with(
        object: &ObjectType,
        rules: &RuleSet,
        only: Option<usize>,
        selected: Option<&str>,
    ) -> Self {
        let mut profile = Self {
            kind: Kind::Other,
            cost: object.cost.max(0),
            hp: object.strength.max(1),
            armor: armor_index(&object.armor).index().min(ARMORS - 1),
            sight: i32::from(crate::sim::vision::sight_radius(object.sight, rules.ares())),
            speed: object.speed.max(0),
            range: 0,
            ground_range: 0,
            air_range: 0,
            high_air_bonus: object.air_range_bonus.map_or(0, |v| v.to_num::<i32>()),
            splash: 0,
            air_splash: 0,
            vs_ground: [0; ARMORS],
            damaging_range: [0; ARMORS],
            vs_plain: [0; ARMORS],
            immune_psionics: object.immune_to_psionics
                || object.category == ObjectCategory::Building,
            vs_air: [0; ARMORS],
            sortie: [0; ARMORS],
            direct_load: [0; ARMORS],
            direct_hit: [0; ARMORS],
            parasite: false,
            expendable: false,
            crusher: object.category == ObjectCategory::Vehicle
                && !object.naval
                && (object.crusher || object.omni_crusher),
            crushable: object.category == ObjectCategory::Infantry && object.crushable,
            underwater: object.underwater,
            flies: object.category == ObjectCategory::Aircraft
                || object.considered_aircraft
                || object.jumpjet,
            naval: object.naval,
            // As `TechnoClass::SelectNavalTargetingWeapon` and the fire
            // error read them (`sim::combat`): 0 spares a submerged
            // submarine, 2 hits only submarines, 6 nothing on water.
            hits_land: object.land_targeting != 1,
            hits_ships: object.naval_targeting != 6,
            hits_submerged: !matches!(object.naval_targeting, 0 | 6),
            only_submerged: object.naval_targeting == 2,
            airport_bound: object.airport_bound && object.ammo > 0,
            passengers: object.passengers.max(0),
            size_limit: object.size_limit.round() as i32,
            count_heads: rules.ares_form() && !object.ares_passengers_by_size,
            size: (object.size.round() as i32).max(1),
            no_manual_enter: rules.ares() && object.techno_combat().movement().no_manual_enter(),
            open_topped: object.open_topped && object.passengers > 0,
            gunner: object.gunner && object.passengers > 0,
            occupy_fire: object.category == ObjectCategory::Building
                && object.can_be_occupied
                && object.occupants_fire()
                && object.max_number_occupants > 0
                && (!rules.ra2() || Self::ra2_garrison_gun_usable(object, rules)),
            occupants_most: i32::try_from(object.max_number_occupants).unwrap_or(0),
            speed_type: object.speed_type,
            zone: object.movement_zone,
            factory: object.factory_type(),
            naval_factory: object.category == ObjectCategory::Building && object.naval,
            capturable_tech: object.category == ObjectCategory::Building
                && object.capturable
                && object.needs_engineer,
            tech_site: None,
            refinery: object.category == ObjectCategory::Building && is_refinery(rules, object),
            mobile_refinery: object.category == ObjectCategory::Building
                && is_refinery(rules, object)
                && object.undeploys_into.is_some(),
            bridge_hut: object.bridge_repair_hut,
            bridge_blow: 0,
            power: if object.category == ObjectCategory::Building {
                object.power
            } else {
                0
            },
            powered: object.category == ObjectCategory::Building && object.powered,
            overpowerable: object.category == ObjectCategory::Building && object.overpowerable,
            charges_buildings: false,
            field_radius: if only.is_none() && object.deployer {
                object.weapon_at(FIELD_SLOT).and_then(|id| rules.weapon(id))
                    .map_or(0, |gun| field_radius(object, rules, gun))
            } else { 0 },
            deploys: object.category == ObjectCategory::Infantry
                && object.deployer
                && object.deploy_fire
                && object.undeploy_delay < 0
                && !object.immune_to_radiation,
            deployed_vs: [0; ARMORS],
            deployed_vs_air: [0; ARMORS],
            deployed_auto: [false; ARMORS],
            deployed_range: 0,
            walking_vs: [0; ARMORS],
            walking_vs_air: [0; ARMORS],
            repair: [0; ARMORS],
            repair_range: 0,
            simple_deployer: object.category == ObjectCategory::Vehicle
                && object.is_simple_deployer
                && object.deploy_fire
                && object.passengers <= 0
                && !object.harvester
                && !object.weeder
                && object.deploys_into.is_none(),
            drains_buildings: false,
            spy: object.category == ObjectCategory::Infantry
                && object.agent
                && object.infiltrate
                && object.can_disguise,
            personnel_only: false,
            infantry: object.category == ObjectCategory::Infantry,
            c4: object.category == ObjectCategory::Infantry && object.c4,
            combat_gunner: false,
            can_c4: object.category == ObjectCategory::Building && object.can_c4,
            spyable: object.category == ObjectCategory::Building && object.spyable,
            detect_disguise: object.detect_disguise,
            teleport_move: object.locomotor == crate::rules::locomotor_type::LocomotorKind::Teleport,
            drainable: object.category == ObjectCategory::Building && object.drainable,
            organic: object.organic,
            siege_range: 0,
            hits_ground: false,
            hits_air: false,
            repairs: false,
            rate_vs_buildings_cached: 0,
            construction_yard: object.category == ObjectCategory::Building
                && object.construction_yard,
            docks: object.number_of_docks.max(1),
            deploys_into_refinery: object.category != ObjectCategory::Building
                && object
                    .deploys_into
                    .as_deref()
                    .and_then(|name| rules.object(name))
                    .is_some_and(|building| is_refinery(rules, building)),
            foundation: object.foundation.dimensions(),
            is_wall: object.wall,
            is_insignificant: object.insignificant,
            is_tech_building: object.category == ObjectCategory::Building
                && rules
                    .build_tech_types
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&object.id)),
            is_weapons_factory: object.category == ObjectCategory::Building
                && rules
                    .build_weapons_types
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&object.id)),
            is_power_plant: object.category == ObjectCategory::Building
                && rules
                    .build_power_types
                    .iter()
                    .any(|id| id.eq_ignore_ascii_case(&object.id)),
            invisible: object.invisible
                || (object.category == ObjectCategory::Building && object.invisible_in_game),
            building_worth: {
                let cost = i64::from(object.cost.max(100));
                if object.construction_yard {
                    cost * 4
                } else if object.factory_type().is_some() {
                    cost * 3
                } else if is_refinery(rules, object) || object.is_base_defense {
                    cost * 2
                } else if object.wall {
                    0
                } else {
                    cost
                }
            },
            naval_vehicle: object.category == ObjectCategory::Vehicle && object.naval,
            chrono_striker: false,
            show_occupant_pips: object.show_occupant_pips
                && object.pip_scale != crate::rules::object_type::PipScale::Tiberium,
        };
        // The weapon slot a deployed unit fires (`DeployFireWeapon=`).
        let deployed_slot = usize::try_from(object.deploy_fire_weapon).unwrap_or(1);
        // A gattling's weapons speed up as it keeps firing: its middle stage
        // stands for a fight.
        let stage = usize::from(
            object.is_gattling && object.weapon_list.get(2).is_some_and(Option::is_some),
        ) * 2;
        // A single weapon counts as no deployed one. An occupiable building's
        // own weapon slots are its RA2 garrison guns, fired only per occupant
        // (`Profile::occupying`) and never while empty.
        let arms: Vec<(usize, &Option<String>)> = match only {
            Some(index) => object
                .weapon_list
                .get(index)
                .map(|weapon| (usize::MAX, weapon))
                .into_iter()
                .collect(),
            None if object.category == ObjectCategory::Building && object.can_be_occupied => {
                Vec::new()
            }
            None => object
                .weapon_list
                .iter()
                .skip(stage)
                .take(2)
                .enumerate()
                .collect(),
        };
        for (slot, weapon) in arms {
            let Some(weapon) = selected.or(weapon.as_deref()).and_then(|name| rules.weapon(name)) else {
                continue;
            };
            // A weapon it never fires (`NeverUse=`: the scanner that lets a
            // dog, a Terror Drone or an engineer look farther for targets)
            // hurts nothing.
            if weapon.never_use {
                continue;
            }
            profile.drains_buildings |= weapon.drain_weapon;
            let deployed = slot == deployed_slot;
            // A spawner's own weapon only launches (`Spawner=`): what it
            // deals is its spawns' blows.
            let spawns = if weapon.spawner {
                match spawn_blows(object, weapon, rules) {
                    Some(spawns) => Some(spawns),
                    // The launcher itself deals nothing, however far its
                    // spawns fly (`Range=-2`).
                    None => continue,
                }
            } else {
                None
            };
            let warhead_name = match &spawns {
                Some(spawns) => Some(spawns.warhead.as_str()),
                None => weapon.warhead.as_deref(),
            };
            let Some(warhead) = warhead_name.and_then(|name| rules.warhead(name)) else {
                continue;
            };
            let (aa, ag) = match &spawns {
                Some(spawns) => (spawns.aa, spawns.ag),
                None => reach_of(weapon, rules),
            };
            // Disguise selection consumes the shot without dealing its
            // nominal damage. Do not extend the range of the real weapon.
            if warhead.makes_disguise {
                use crate::sim::projectile::{
                    SpecialDetonationAction, SpecialDetonationFlags, SpecialDetonationTarget,
                    projectile_special_detonation_action,
                };
                if projectile_special_detonation_action(
                    SpecialDetonationFlags::of(warhead),
                    SpecialDetonationTarget::default(),
                ) == SpecialDetonationAction::MakesDisguise
                {
                    continue;
                }
            }
            let rof = i64::from(weapon.rof.max(1));
            let mut rate = match &spawns {
                Some(spawns) => spawns.rate,
                None => {
                    i64::from(weapon.damage.max(0)) * i64::from(weapon.burst.max(1)) * 1000 / rof
                }
            };
            if warhead.mind_control {
                rate = rate.max(MIND_CONTROL_RATE);
            }
            if warhead.ivan_bomb {
                // The bomb goes off `IvanTimedDelay=` frames after it is
                // planted, one to a target.
                let damage = &rules.combat_damage;
                rate = i64::from(damage.ivan_damage.max(0)) * 1000
                    / (i64::from(damage.ivan_timed_delay.max(0)) + rof);
            }
            if weapon.suicide {
                profile.expendable |= weapon.damage > 0 && warhead.verses_f64.iter().any(|&v| v > 0.0);
                // One blast in a fight of about `FIGHT_FRAMES`.
                rate = i64::from(weapon.damage.max(0)) * 1000 / FIGHT_FRAMES;
            }
            if weapon.is_mag_beam {
                // The beam holds one vehicle at a time; it hurts when it
                // drops it.
                rate = rate.min(MAG_BEAM_RATE);
            }
            if warhead.psychedelic {
                // Its gas turns units on their own side for a while.
                rate = rate.min(PSYCHEDELIC_RATE);
            }
            // One load: every shot of its ammunition.
            let load = i64::from(weapon.damage.max(0))
                * i64::from(weapon.burst.max(1))
                * i64::from(object.ammo.max(1));
            if profile.airport_bound {
                // Strikes, flies home and reloads: about a third of its time
                // over the target.
                rate /= 3;
            }
            let parasite = warhead.parasite && !warhead.culling;
            // It hunts vehicles if it latches on them: a Terror Drone, not a
            // dog, whose bite hurts infantry only.
            profile.parasite |= parasite
                && rate > 0
                && warhead
                    .verses_f64
                    .iter()
                    .skip(3)
                    .take(3)
                    .any(|&verses| verses > 0.0);
            // Splash hits the units around the one it aims at as well,
            // falling off to `PercentAtMax=` at its edge; read in hundredths,
            // so the weighing stays integer math.
            let spread = (warhead.cell_spread_f64.clamp(0.0, 10.0) * 100.0).round() as i64;
            let falloff = 100 + (warhead.percent_at_max_f64.clamp(0.0, 1.0) * 100.0).round() as i64;
            let splash_infantry = (100 + spread * falloff / 100).min(SPLASH_INFANTRY_MAX);
            let splash_vehicle = (100 + spread * falloff * 3 / 1000).min(SPLASH_VEHICLE_MAX);
            let range = if weapon.range_leptons < 0 {
                64
            } else {
                weapon.range_leptons / 256
            };
            if weapon.damage < 0 {
                // It mends what its warhead's verses let it.
                let mend =
                    i64::from(weapon.damage).abs() * i64::from(weapon.burst.max(1)) * 1000 / rof;
                for (armor, verses) in warhead.verses_f64.iter().enumerate().take(ARMORS) {
                    let percent = (verses * 100.0).round() as i64;
                    let value = i32::try_from((mend * percent / 100).max(0)).unwrap_or(i32::MAX);
                    profile.repair[armor] = profile.repair[armor].max(value);
                }
                profile.repair_range = profile.repair_range.max(range.max(1));
            }
            if rate > 0 {
                profile.range = profile.range.max(range);
                if aa {
                    profile.air_range = profile.air_range.max(range);
                    profile.air_splash=profile.air_splash.max(warhead.cell_spread_f64.clamp(0.0,10.0).ceil() as i32);
                }
                if ag {
                    profile.ground_range = profile.ground_range.max(range);
                    profile.splash = profile
                        .splash
                        .max(warhead.cell_spread_f64.clamp(0.0, 10.0).ceil() as i32);
                }
                // A shell of its own, not a spawn's or a bomb it plants.
                if ag && warhead.wall && spawns.is_none() && !warhead.ivan_bomb && !weapon.suicide {
                    profile.bridge_blow = profile.bridge_blow.max(weapon.damage);
                }
                if (profile.deploys || profile.simple_deployer) && deployed {
                    profile.deployed_range = profile.deployed_range.max(range);
                }
            }
            for (armor, verses) in warhead.verses_f64.iter().enumerate().take(ARMORS) {
                // Percent, rounded: the one float this model reads.
                let percent = (verses * 100.0).round() as i64;
                let value = (rate * percent / 100).max(0);
                // The infantry armors, then the vehicles'.
                let splash = match armor {
                    0..=2 => splash_infantry,
                    3..=5 => splash_vehicle,
                    _ => 100,
                };
                let latched = if parasite && (3..=5).contains(&armor) {
                    PARASITE_PERCENT
                } else {
                    100
                };
                let ground =
                    i32::try_from(value * splash / 100 * latched / 100).unwrap_or(i32::MAX);
                let air = i32::try_from(value).unwrap_or(i32::MAX);
                if ag {
                    if ground > 0 {
                        profile.damaging_range[armor] = profile.damaging_range[armor].max(range);
                    }
                    profile.vs_ground[armor] = profile.vs_ground[armor].max(ground);
                    if !warhead.mind_control {
                        profile.vs_plain[armor] = profile.vs_plain[armor].max(ground);
                    }
                    if profile.airport_bound {
                        let hit = (i64::from(weapon.damage.max(0)) * percent / 100).max(0);
                        profile.direct_hit[armor] = profile.direct_hit[armor]
                            .max(i32::try_from(hit).unwrap_or(i32::MAX));
                        let direct = (load * percent / 100).max(0);
                        profile.direct_load[armor] = profile.direct_load[armor]
                            .max(i32::try_from(direct).unwrap_or(i32::MAX));
                        let sortie = direct * splash / 100;
                        profile.sortie[armor] =
                            profile.sortie[armor].max(i32::try_from(sortie).unwrap_or(i32::MAX));
                    }
                }
                if aa {
                    profile.vs_air[armor] = profile.vs_air[armor].max(air);
                }
                if profile.deploys || profile.simple_deployer {
                    // The deployed infantry scan uses the warhead interaction
                    // directly and skips land for LandTargeting=2.
                    if deployed && object.land_targeting != 2 {
                        let hit = warhead.interaction(crate::rules::armor::ArmorId::from_index(armor));
                        profile.deployed_auto[armor] = hit.can_fire() && hit.can_passively_acquire();
                    }
                    let (vs, vs_air) = if deployed {
                        (&mut profile.deployed_vs, &mut profile.deployed_vs_air)
                    } else {
                        (&mut profile.walking_vs, &mut profile.walking_vs_air)
                    };
                    if ag {
                        vs[armor] = vs[armor].max(ground);
                    }
                    if aa {
                        vs_air[armor] = vs_air[armor].max(air);
                    }
                }
            }
        }
        if object.category == ObjectCategory::Infantry {
            // A friendly attack must still select a charging weapon after promotion.
            let charges = |name: &str| {
                rules.weapon(name).is_some_and(|weapon| {
                    !weapon.never_use
                        && !weapon.suicide
                        && reach_of(weapon, rules).1
                        && rules.weapon_warhead(weapon).is_some_and(|wh| {
                            wh.electric_assault && !wh.airstrike && !wh.ivan_bomb && !wh.mind_control
                                && (!rules.phobos() || wh.electric_assault_level > 0)
                        })
                })
            };
            // These selectors run before the allied charging check. A
            // regular attack order must never fall back to the primary.
            let switches_on_empty = rules.ares() && object.ammo >= 0
                && object.techno_combat().ammo().no_ammo_weapon(0).is_some_and(|slot| slot != 1);
            let resolves = |name: &str| rules.weapon(name).is_some();
            let c4 = crate::rules::object_type::Ability::C4;
            profile.charges_buildings = !object.infiltrate && !profile.c4
                && !object.veteran_abilities.has(c4) && !object.elite_abilities.has(c4)
                && !object.deploy_fire && !object.is_gattling && object.turret_count <= 0
                && !object.uses_multi_weapon(rules.phobos()) && !switches_on_empty
                && object.weapon_at(0).is_some_and(resolves)
                && object.elite_weapon_at(0).is_none_or(resolves)
                && object.weapon_at(1).is_some_and(charges)
                && object.elite_weapon_at(1).is_none_or(charges);
        }
        profile.siege_range = profile.ground_range.max(profile.deployed_range);
        profile.personnel_only = crate::sim::combat::combat_weapon::personnel_fire_only(
            object, 0, only.unwrap_or_default() as i32, rules,
        );
        profile.refresh_cached_rates();
        let armed = profile.hits_ground() || profile.hits_air();
        let takes_manual_passengers = object.passengers > 0 && !profile.no_manual_enter;
        if profile.capturable_tech && !profile.bridge_hut && !object.wall {
            if object.unit_repair && profile.hits_land && !profile.only_submerged && profile.hits_ground() {
                profile.tech_site = Some(TechSite::Outpost);
            } else if object.produce_cash_amount > 0
                || crate::sim::commander_bridge::support_benefit(object, rules)
            {
                profile.tech_site = Some(TechSite::Support);
            }
        }
        profile.kind = match object.category {
            ObjectCategory::Building if object.wall => Kind::Other,
            ObjectCategory::Building if object.is_base_defense && armed => Kind::Defense,
            ObjectCategory::Building => Kind::Building,
            // A Slave Miner's slaves (`Slaved=`) gather too.
            _ if object.harvester || object.resource_gatherer || object.slaved => Kind::Harvester,
            _ if object
                .deploys_into
                .as_deref()
                .and_then(|name| rules.object(name))
                .is_some_and(|building| building.construction_yard) =>
            {
                Kind::Mcv
            }
            _ if object.engineer => Kind::Engineer,
            _ if object.spawned || object.missile_spawn => Kind::Other,
            _ if !armed && takes_manual_passengers => Kind::Transport,
            // A carrier that fires only where it is told to, neither on its
            // way (`PreventAttackMove=`) nor at what comes near
            // (`CanPassiveAquire=no`): a Nighthawk does nothing in the fights
            // the army moves through, and carries.
            _ if takes_manual_passengers
                && !object.can_attack_move()
                && !object.can_passive_acquire =>
            {
                Kind::Transport
            }
            _ if !armed => Kind::Other,
            ObjectCategory::Aircraft => Kind::Air,
            _ if object.considered_aircraft || object.jumpjet => Kind::Air,
            _ if object.naval => Kind::Naval,
            ObjectCategory::Infantry => Kind::Infantry,
            ObjectCategory::Vehicle => Kind::Vehicle,
        };
        profile
    }

    /// An unarmed carrier with a fixed fighting crew belongs to the army
    /// only while that crew is aboard. Empty hulls keep their production role.
    pub(super) fn field_kind(&self, profiles: &Profiles, id: InternedId, cargo: &[InternedId]) -> Kind {
        if self.kind != Kind::Other || !self.no_manual_enter || cargo.is_empty() {
            return self.kind;
        }
        let armed = |part| profiles.part(part).is_some_and(|p| p.hits_ground() || p.hits_air());
        let fights = if self.gunner {
            armed(Part::Gunner(id, cargo[0]))
        } else {
            self.open_topped && cargo.iter().any(|&rider| armed(Part::Rider(id, rider)))
        };
        if !fights {
            self.kind
        } else if self.flies {
            Kind::Air
        } else if self.naval {
            Kind::Naval
        } else {
            Kind::Vehicle
        }
    }

    /// In RA2 Mode, an occupiable building fires its own Primary weapon once
    /// per occupant; without a usable Primary weapon it cannot fire when
    /// occupied.
    fn ra2_garrison_gun_usable(object: &ObjectType, rules: &RuleSet) -> bool {
        let Some(weapon) = object
            .weapon_list
            .first()
            .and_then(|name| name.as_deref())
            .and_then(|name| rules.weapon(name))
        else {
            return false;
        };
        !weapon.never_use
            && weapon.damage > 0
            && weapon
                .warhead
                .as_deref()
                .and_then(|name| rules.warhead(name))
                .is_some()
    }

    fn refresh_cached_rates(&mut self) {
        self.hits_ground = self.vs_ground.iter().any(|&value| value > 0);
        self.hits_air = self.vs_air.iter().any(|&value| value > 0);
        self.repairs = self.repair.iter().any(|&value| value > 0);
        self.rate_vs_buildings_cached = i64::from(self.vs_plain[8].max(self.vs_plain[7]));
    }

    /// The same unit firing nothing: its armor, health, cost and speed
    /// alone, and the infantry it runs over.
    pub(crate) fn hull(&self) -> Self {
        let mut hull = self.clone();
        hull.vs_ground = [0; ARMORS];
        hull.vs_plain = [0; ARMORS];
        hull.vs_air = [0; ARMORS];
        hull.sortie = [0; ARMORS];
        hull.repair = [0; ARMORS];
        hull.deployed_vs = [0; ARMORS];
        hull.deployed_vs_air = [0; ARMORS];
        hull.deployed_auto = [false; ARMORS];
        hull.walking_vs = [0; ARMORS];
        hull.walking_vs_air = [0; ARMORS];
        hull.range = 0;
        hull.ground_range = 0;
        hull.air_range = 0;
        hull.deployed_range = 0;
        hull.repair_range = 0;
        hull.splash = 0;
        hull.siege_range = 0;
        hull.bridge_blow = 0;
        hull.personnel_only = false;
        hull.parasite = false;
        hull.expendable = false;
        hull.drains_buildings = false;
        hull.refresh_cached_rates();
        hull
    }

    /// The same unit firing only at aircraft: its armor, health, cost, speed,
    /// and anti-aircraft fire alone (`CrewPlan=`, `crew_plan`).
    pub(crate) fn air_hull(&self) -> Self {
        let mut hull = self.hull();
        hull.vs_air = self.vs_air;
        hull.air_range = self.air_range;
        hull.range = self.air_range;
        hull.refresh_cached_rates();
        hull
    }

    #[inline]
    pub(crate) fn hits_ground(&self) -> bool {
        self.hits_ground
    }

    /// A gunship kept in flight cannot supply its deployed artillery range.
    pub(crate) fn stays_mobile(&self, tuning: &crate::rules::vera_ai::BrainTuning) -> bool {
        tuning.next_gen && tuning.kite_air && self.mobile_gunship()
    }

    pub(crate) fn mobile_gunship(&self) -> bool {
        self.simple_deployer
            && self.deployed_range > 0
            && self.flies
            && self.walking_vs.iter().any(|&rate| rate > 0)
    }

    pub(crate) fn siege_breaker(&self, tuning: &crate::rules::vera_ai::BrainTuning) -> bool {
        !self.stays_mobile(tuning)
            && (self.siege_range >= 8 || self.drains_buildings)
            && self.rate_vs_buildings() > 0
    }

    /// Whether it mends anything.
    #[inline]
    pub(crate) fn repairs(&self) -> bool {
        self.repairs
    }

    #[inline]
    pub(crate) fn hits_air(&self) -> bool {
        self.hits_air
    }

    /// For infantry that deploys: how much more its deployed weapon does to
    /// `target` than the weapon it fires on the move, per 1000 frames.
    pub(crate) fn deploy_gain(&self, target: &Profile) -> i64 {
        if !self.deploys || target.underwater {
            return 0;
        }
        let (deployed, walking) = if target.flies {
            (
                self.deployed_vs_air[target.armor],
                self.walking_vs_air[target.armor],
            )
        } else {
            (
                self.deployed_vs[target.armor],
                self.walking_vs[target.armor],
            )
        };
        i64::from(deployed) - i64::from(walking)
    }

    /// Damage per 1000 frames it deals `target`.
    pub(crate) fn rate_vs(&self, target: &Profile) -> i64 {
        if target.flies {
            return i64::from(self.vs_air[target.armor]);
        }
        if self.personnel_only && !target.infantry {
            return 0;
        }
        let may = if target.underwater {
            self.hits_submerged
        } else if target.naval {
            self.hits_ships && !self.only_submerged
        } else {
            self.hits_land && !self.only_submerged
        };
        let fire = if may && target.immune_psionics {
            i64::from(self.vs_plain[target.armor])
        } else if may {
            i64::from(self.vs_ground[target.armor])
        } else {
            0
        };
        if self.crusher && target.crushable {
            fire + i64::from(target.hp) * 1000 / CRUSH_FRAMES
        } else {
            fire
        }
    }

    /// The damage one full load of an aircraft that reloads at an airfield
    /// deals `target` on the ground.
    pub(crate) fn sortie_vs(&self, target: &Profile) -> i64 {
        if target.flies || self.rate_vs(target) <= 0 {
            return 0;
        }
        i64::from(self.sortie[target.armor])
    }

    /// Damage per 1000 frames it deals buildings, concrete armor.
    #[inline]
    pub(crate) fn rate_vs_buildings(&self) -> i64 {
        if self.personnel_only { 0 } else { self.rate_vs_buildings_cached }
    }
}

const MISSING_PROFILE: u32 = u32::MAX;

/// Immutable, shared profile table indexed densely by `InternedId::index()`.
struct ProfilesTable {
    profiles: Vec<Profile>,
    by_type: Vec<u32>,
    /// Each `Gunner=` carrier's profile with each infantry type as its
    /// gunner ([`Profile::with_gunner`]), sorted by `(carrier, gunner)`.
    gunners: Vec<((InternedId, InternedId), u32)>,
    /// Each infantry type's profile as it fires out of an `OpenTopped=`
    /// carrier or occupied building, sorted by `(carrier, rider)`.
    riders: Vec<((InternedId, InternedId), u32)>,
    /// Each `Gunner=` carrier's profile as a hull (`Part::Hull`) and as an
    /// anti-aircraft hull (`Part::AirHull`), indexed by `InternedId::index()`.
    hulls: Vec<u32>,
    air_hulls: Vec<u32>,
    /// Flying transports (`Kind::Transport && flies && passengers > 0`), sorted by `InternedId`.
    lifts: Vec<(InternedId, u32)>,
    /// First `(carrier, gunner, profile_idx)` whose gunner profile repairs.
    repair_kit: Option<(InternedId, InternedId, u32)>,
    /// Estimate enemy occupants from the pip a player sees.
    occupant_by_pip: Vec<(u32, InternedId)>,
    /// Pre-indexed rules lookups for commander planning and spy watch.
    spy_infantry_ids: Vec<InternedId>,
    spy_infantry_rules_indices: Vec<usize>,
    spy_max_speed: i32,
    detector_types: Vec<(ObjectCategory, usize, InternedId)>,
    aa_defense_plan_indices: Vec<i32>,
    econ_multiplier_plan_indices: Vec<i32>,
    tactical_sw_plan_indices: Vec<i32>,
    offensive_sw_plan_indices: Vec<i32>,
    airfield_plan_indices: Vec<i32>,
    mcv_prereq_plan_indices: Vec<i32>,
    /// Building and vehicle indices linked by PowersUnit.
    powered_vehicles: Vec<(i32, i32)>,
    /// Pre-interned production candidates per `UnitChoiceKind`:
    /// `(type_array_index, type_id, profile_idx)`.
    unit_candidates: Vec<(usize, InternedId, u32)>,
    naval_candidates: Vec<(usize, InternedId, u32)>,
    infantry_candidates: Vec<(usize, InternedId, u32)>,
    aircraft_candidates: Vec<(usize, InternedId, u32)>,
}

/// Every type's profile, by its interned name, paired with per-house combat
/// weighing flags so multiple houses can analyze concurrently over one shared
/// immutable table.
#[derive(Clone)]
pub(crate) struct Profiles {
    table: Arc<ProfilesTable>,
    /// How a force's fire is weighed (`FocusFire=`): see [`Force::rate_vs`].
    pub focus_fire: bool,
    /// The fire of the house that weighs a fight and of its enemies, in
    /// percent of a house whose `Firepower=` and `ROF=` are 1 (`HouseFire=`,
    /// `commander_bridge::house_fire_percent`): [`ratio`] and [`edge`] scale
    /// each side's strength by its own, its forces first and the enemy's
    /// second. 100 each with the key off.
    pub own_fire: i64,
    pub enemy_fire: i64,
}

fn set_slot(vec: &mut Vec<u32>, id: InternedId, value: u32) {
    let idx = id.index() as usize;
    if vec.len() <= idx {
        vec.resize(idx + 1, MISSING_PROFILE);
    }
    vec[idx] = value;
}

impl Profiles {
    pub(crate) fn new(interner: &StringInterner, rules: &RuleSet) -> Self {
        let objects: Vec<(InternedId, &ObjectType)> = rules
            .all_objects()
            .filter_map(|object| Some((interner.get(&object.id)?, object)))
            .collect();
        let max_id = objects
            .iter()
            .map(|&(id, _)| id.index() as usize)
            .max()
            .map_or(0, |m| m + 1);
        let mut profiles = Vec::with_capacity(objects.len() + 64);
        let mut by_type = vec![MISSING_PROFILE; max_id];
        let mut lifts = Vec::new();
        for &(type_id, object) in &objects {
            let profile = Profile::of(object, rules);
            let idx = profiles.len() as u32;
            let is_lift = profile.kind == Kind::Transport
                && profile.flies
                && profile.passengers > 0
                && !profile.no_manual_enter;
            profiles.push(profile);
            set_slot(&mut by_type, type_id, idx);
            if is_lift {
                lifts.push((type_id, idx));
            }
        }
        lifts.sort_by_key(|&(id, _)| id);

        let infantry: Vec<(InternedId, &ObjectType)> = objects
            .iter()
            .copied()
            .filter(|(_, object)| object.category == ObjectCategory::Infantry)
            .collect();
        let mut gunners_map = BTreeMap::new();
        let mut riders_map = BTreeMap::new();
        let mut hulls = vec![MISSING_PROFILE; max_id];
        let mut air_hulls = vec![MISSING_PROFILE; max_id];
        for &(carrier_id, carrier) in objects.iter().filter(|(_, object)| object.passengers > 0) {
            if carrier.gunner {
                let base_idx = by_type[carrier_id.index() as usize] as usize;
                let base = profiles[base_idx].clone();
                if base.hits_air() {
                    let idx = profiles.len() as u32;
                    profiles.push(base.air_hull());
                    set_slot(&mut air_hulls, carrier_id, idx);
                }
                let idx = profiles.len() as u32;
                profiles.push(base.hull());
                set_slot(&mut hulls, carrier_id, idx);
            }
            for &(member_id, member) in &infantry {
                if carrier.gunner
                    && let Some(profile) = Profile::with_gunner(carrier, member, rules)
                {
                    let idx = profiles.len() as u32;
                    profiles.push(profile);
                    gunners_map.insert((carrier_id, member_id), idx);
                } else if carrier.open_topped
                    && !carrier.gunner
                    && let Some(profile) = Profile::riding(member, carrier, rules)
                {
                    let idx = profiles.len() as u32;
                    profiles.push(profile);
                    riders_map.insert((carrier_id, member_id), idx);
                }
            }
        }
        // Infantry firing out of the buildings it occupies rides them too.
        for &(shell_id, shell) in objects.iter().filter(|(_, object)| {
            object.category == ObjectCategory::Building
                && object.can_be_occupied
                && object.occupants_fire()
                && object.max_number_occupants > 0
        }) {
            for &(member_id, member) in &infantry {
                if let Some(profile) = Profile::occupying(member, shell, rules) {
                    let idx = profiles.len() as u32;
                    profiles.push(profile);
                    riders_map.insert((shell_id, member_id), idx);
                }
            }
        }
        let gunners: Vec<((InternedId, InternedId), u32)> = gunners_map.into_iter().collect();
        let riders: Vec<((InternedId, InternedId), u32)> = riders_map.into_iter().collect();
        let repair_kit = gunners
            .iter()
            .copied()
            .find(|&(_, idx)| {
                let kit = &profiles[idx as usize];
                kit.repairs() && !kit.no_manual_enter
            })
            .map(|((carrier, gunner), idx)| (carrier, gunner, idx));

        let mut occupant_map = BTreeMap::new();
        for &(id, object) in &infantry {
            if object.occupier {
                let representative = occupant_map.entry(object.occupy_pip()).or_insert(id);
                *representative = id.min(*representative);
            }
        }
        let occupant_by_pip: Vec<(u32, InternedId)> = occupant_map.into_iter().collect();

        // Pre-index rules lists used repeatedly during commander thinks.
        let mut spy_infantry_ids = Vec::new();
        let mut spy_infantry_rules_indices = Vec::new();
        let mut spy_max_speed = None;
        for (idx, id) in rules.type_array_ids(ObjectCategory::Infantry).iter().enumerate() {
            let Some(object) = rules.object_in_category(ObjectCategory::Infantry, id) else {
                continue;
            };
            if object.agent && object.infiltrate && object.can_disguise {
                spy_infantry_rules_indices.push(idx);
                spy_max_speed = Some(spy_max_speed.map_or(object.speed, |m: i32| m.max(object.speed)));
                if let Some(type_id) = interner.get(&object.id) {
                    let p_idx = by_type.get(type_id.index() as usize).copied().unwrap_or(MISSING_PROFILE);
                    if p_idx != MISSING_PROFILE && profiles[p_idx as usize].spy {
                        spy_infantry_ids.push(type_id);
                    }
                }
            }
        }

        let mut detector_types = Vec::new();
        for category in [ObjectCategory::Infantry, ObjectCategory::Vehicle] {
            for (idx, id) in rules.type_array_ids(category).iter().enumerate() {
                let Some(object) = rules.object_in_category(category, id) else {
                    continue;
                };
                let Some(type_id) = interner.get(&object.id) else {
                    continue;
                };
                let p_idx = by_type.get(type_id.index() as usize).copied().unwrap_or(MISSING_PROFILE);
                if p_idx != MISSING_PROFILE {
                    let p = &profiles[p_idx as usize];
                    if p.detect_disguise
                        && !p.flies
                        && !p.naval
                        && matches!(p.kind, Kind::Infantry | Kind::Vehicle)
                    {
                        detector_types.push((category, idx, type_id));
                    }
                }
            }
        }

        let mut aa_defense_plan_indices = Vec::new();
        let mut econ_multiplier_plan_indices = Vec::new();
        let mut tactical_sw_plan_indices = Vec::new();
        let mut offensive_sw_plan_indices = Vec::new();
        let mut airfield_plan_indices = Vec::new();
        let mut powered_vehicles = Vec::new();
        for id in rules.type_array_ids(ObjectCategory::Building) {
            let Some(building) = rules.object_in_category(ObjectCategory::Building, id) else {
                continue;
            };
            let plan_idx = building.base_plan_type_index;
            if let Some(name) = building.powers_unit.as_deref()
                && let Some(index) = rules.type_array_index(ObjectCategory::Vehicle, name)
            {
                powered_vehicles.push((plan_idx, index));
            }
            if building.is_base_defense && !building.wall && !building.gate
                && let Some(type_id) = interner.get(&building.id)
            {
                let p_idx = by_type.get(type_id.index() as usize).copied().unwrap_or(MISSING_PROFILE);
                if p_idx != MISSING_PROFILE && profiles[p_idx as usize].hits_air() {
                    aa_defense_plan_indices.push(plan_idx);
                }
            }
            if building.ore_purifier || building.factory_plant || building.cloning {
                econ_multiplier_plan_indices.push(plan_idx);
            }
            if let Some(sw) = building
                .super_weapon
                .as_deref()
                .and_then(|name| rules.super_weapon(name))
            {
                match sw.kind {
                    SuperWeaponKind::IronCurtain
                    | SuperWeaponKind::ChronoSphere
                    | SuperWeaponKind::GeneticConverter => tactical_sw_plan_indices.push(plan_idx),
                    SuperWeaponKind::PsychicDominator
                    | SuperWeaponKind::MultiMissile
                    | SuperWeaponKind::LightningStorm => offensive_sw_plan_indices.push(plan_idx),
                    _ => {}
                }
            }
            if building.factory_type() == Some(FactoryType::AircraftType) {
                airfield_plan_indices.push(plan_idx);
            }
        }

        let mut mcv_prereq_plan_indices = Vec::new();
        for name in &rules.general.base_unit_types {
            let Some(mcv) = rules.object_in_category(ObjectCategory::Vehicle, name) else {
                continue;
            };
            for list in mcv.ares_prerequisite_lists() {
                for entry in list {
                    if let crate::rules::prerequisite::Prerequisite::Building(index) = *entry {
                        mcv_prereq_plan_indices.push(index);
                    }
                }
            }
        }

        let mut unit_candidates = Vec::new();
        let mut naval_candidates = Vec::new();
        let mut infantry_candidates = Vec::new();
        let mut aircraft_candidates = Vec::new();
        for category in [
            ObjectCategory::Vehicle,
            ObjectCategory::Infantry,
            ObjectCategory::Aircraft,
        ] {
            for (idx, id) in rules.type_array_ids(category).iter().enumerate() {
                let Some(object) = rules.object_in_category(category, id) else {
                    continue;
                };
                let Some(type_id) = interner.get(&object.id) else {
                    continue;
                };
                let p_idx = by_type
                    .get(type_id.index() as usize)
                    .copied()
                    .unwrap_or(MISSING_PROFILE);
                if p_idx == MISSING_PROFILE {
                    continue;
                }
                match category {
                    ObjectCategory::Vehicle if object.naval => {
                        naval_candidates.push((idx, type_id, p_idx));
                    }
                    ObjectCategory::Vehicle => {
                        unit_candidates.push((idx, type_id, p_idx));
                    }
                    ObjectCategory::Infantry => {
                        infantry_candidates.push((idx, type_id, p_idx));
                    }
                    ObjectCategory::Aircraft => {
                        aircraft_candidates.push((idx, type_id, p_idx));
                    }
                    ObjectCategory::Building => {}
                }
            }
        }

        Self {
            table: Arc::new(ProfilesTable {
                profiles,
                by_type,
                gunners,
                riders,
                hulls,
                air_hulls,
                lifts,
                repair_kit,
                occupant_by_pip,
                spy_infantry_ids,
                spy_infantry_rules_indices,
                spy_max_speed: spy_max_speed.unwrap_or(4),
                detector_types,
                aa_defense_plan_indices,
                econ_multiplier_plan_indices,
                tactical_sw_plan_indices,
                offensive_sw_plan_indices,
                airfield_plan_indices,
                mcv_prereq_plan_indices,
                powered_vehicles,
                unit_candidates,
                naval_candidates,
                infantry_candidates,
                aircraft_candidates,
            }),
            focus_fire: true,
            own_fire: 100,
            enemy_fire: 100,
        }
    }

    /// Cheaply clones the handle with house-specific fire weighing settings.
    #[inline]
    pub(crate) fn with_settings(&self, focus_fire: bool, own_fire: i64, enemy_fire: i64) -> Self {
        Self {
            table: Arc::clone(&self.table),
            focus_fire,
            own_fire,
            enemy_fire,
        }
    }

    #[inline]
    pub(crate) fn get(&self, type_id: InternedId) -> Option<&Profile> {
        let idx = *self.table.by_type.get(type_id.index() as usize)?;
        (idx != MISSING_PROFILE).then(|| &self.table.profiles[idx as usize])
    }

    #[inline]
    pub(crate) fn occupant_for_pip(&self, pip: u32) -> Option<InternedId> {
        self.table
            .occupant_by_pip
            .binary_search_by_key(&pip, |&(p, _)| p)
            .ok()
            .map(|i| self.table.occupant_by_pip[i].1)
    }

    /// The flying transports ([`Kind::Transport`] that flies), by name.
    pub(crate) fn lifts(&self) -> impl Iterator<Item = (InternedId, &Profile)> {
        self.table
            .lifts
            .iter()
            .map(|&(type_id, idx)| (type_id, &self.table.profiles[idx as usize]))
    }

    /// Shared by production, boarding and infantry waiting to deploy.
    pub(crate) fn combat_gunner(&self, carrier: InternedId, unit: InternedId) -> bool {
        let Some(walking) = self.get(unit) else { return false };
        walking.kind == Kind::Infantry
            && !walking.spy
            && self.part(Part::Gunner(carrier, unit)).is_some_and(|loaded| {
                loaded.combat_gunner && !loaded.no_manual_enter
            })
    }

    /// Whether `gunner` aboard the `Gunner=` carrier `carrier` makes it mend
    /// vehicles (an engineer in an IFV).
    #[inline]
    pub(crate) fn repairs_in(&self, carrier: InternedId, gunner: InternedId) -> bool {
        self.gunner_index(carrier, gunner)
            .is_some_and(|idx| {
                let kit = &self.table.profiles[idx as usize];
                !kit.no_manual_enter && kit.repairs()
            })
    }

    /// A `Gunner=` carrier and the gunner that make it mend vehicles (an
    /// IFV with an engineer), and its profile so: the first such pair.
    #[inline]
    pub(crate) fn repair_kit(&self) -> Option<(InternedId, InternedId, &Profile)> {
        let (carrier, gunner, idx) = self.table.repair_kit?;
        Some((carrier, gunner, &self.table.profiles[idx as usize]))
    }

    #[inline]
    fn gunner_index(&self, carrier: InternedId, gunner: InternedId) -> Option<u32> {
        self.table
            .gunners
            .binary_search_by_key(&(carrier, gunner), |&(k, _)| k)
            .ok()
            .map(|i| self.table.gunners[i].1)
    }

    #[inline]
    fn rider_index(&self, carrier: InternedId, rider: InternedId) -> Option<u32> {
        self.table
            .riders
            .binary_search_by_key(&(carrier, rider), |&(k, _)| k)
            .ok()
            .map(|i| self.table.riders[i].1)
    }

    #[inline]
    fn part_index(&self, part: Part) -> Option<u32> {
        match part {
            Part::Plain(type_id) => {
                let idx = *self.table.by_type.get(type_id.index() as usize)?;
                (idx != MISSING_PROFILE).then_some(idx)
            }
            Part::Gunner(carrier, gunner) => self.gunner_index(carrier, gunner),
            Part::Rider(carrier, rider) => self.rider_index(carrier, rider),
            Part::Hull(carrier) => {
                let idx = *self.table.hulls.get(carrier.index() as usize)?;
                (idx != MISSING_PROFILE).then_some(idx)
            }
            Part::AirHull(carrier) => {
                let idx = *self.table.air_hulls.get(carrier.index() as usize)?;
                (idx != MISSING_PROFILE).then_some(idx)
            }
        }
    }

    /// The active gunner replaces the hull weapon. Open-topped passengers
    /// contribute separately. High-altitude range belongs to the platform.
    pub(crate) fn mounted_weapons<'a>(
        &'a self,
        id: InternedId,
        hull: &'a Profile,
        cargo: &'a [InternedId],
    ) -> impl Iterator<Item = (&'a Profile, i32)> + 'a {
        let primary = cargo.first().filter(|_| hull.gunner)
            .and_then(|&gunner| self.part(Part::Gunner(id, gunner)))
            .unwrap_or(hull);
        let passengers = cargo.iter().filter(|_| hull.occupy_fire || hull.open_topped)
            .filter_map(move |&rider| self.part(Part::Rider(id, rider)));
        std::iter::once(primary).chain(passengers).map(|gun| {
            let reach = if gun.air_range > 0 {
                gun.air_range.saturating_add(hull.high_air_bonus).clamp(0, 128)
            } else {
                0
            };
            (gun, reach)
        })
    }

    /// The profile `part` fights with.
    #[inline]
    pub(crate) fn part(&self, part: Part) -> Option<&Profile> {
        let idx = self.part_index(part)?;
        Some(&self.table.profiles[idx as usize])
    }

    #[inline]
    pub(crate) fn spy_infantry_ids(&self) -> &[InternedId] {
        &self.table.spy_infantry_ids
    }

    #[inline]
    pub(crate) fn spy_infantry_rules_indices(&self) -> &[usize] {
        &self.table.spy_infantry_rules_indices
    }

    #[inline]
    pub(crate) fn spy_max_speed(&self) -> i32 {
        self.table.spy_max_speed
    }

    #[inline]
    pub(crate) fn detector_types(&self) -> &[(ObjectCategory, usize, InternedId)] {
        &self.table.detector_types
    }

    #[inline]
    pub(crate) fn aa_defense_plan_indices(&self) -> &[i32] {
        &self.table.aa_defense_plan_indices
    }

    #[inline]
    pub(crate) fn econ_multiplier_plan_indices(&self) -> &[i32] {
        &self.table.econ_multiplier_plan_indices
    }

    #[inline]
    pub(crate) fn tactical_sw_plan_indices(&self) -> &[i32] {
        &self.table.tactical_sw_plan_indices
    }

    #[inline]
    pub(crate) fn offensive_sw_plan_indices(&self) -> &[i32] {
        &self.table.offensive_sw_plan_indices
    }

    #[inline]
    pub(crate) fn airfield_plan_indices(&self) -> &[i32] {
        &self.table.airfield_plan_indices
    }

    #[inline]
    pub(crate) fn mcv_prereq_plan_indices(&self) -> &[i32] {
        &self.table.mcv_prereq_plan_indices
    }

    #[inline]
    pub(crate) fn powered_vehicles(&self) -> &[(i32, i32)] {
        &self.table.powered_vehicles
    }

    #[inline]
    pub(crate) fn production_candidates(
        &self,
        kind: crate::sim::ai_unit_choice::UnitChoiceKind,
    ) -> &[(usize, InternedId, u32)] {
        match kind {
            crate::sim::ai_unit_choice::UnitChoiceKind::Unit => &self.table.unit_candidates,
            crate::sim::ai_unit_choice::UnitChoiceKind::NavalUnit => &self.table.naval_candidates,
            crate::sim::ai_unit_choice::UnitChoiceKind::Infantry => &self.table.infantry_candidates,
            crate::sim::ai_unit_choice::UnitChoiceKind::Aircraft => &self.table.aircraft_candidates,
        }
    }

    #[inline]
    pub(crate) fn profile_at(&self, idx: u32) -> &Profile {
        &self.table.profiles[idx as usize]
    }
}

/// How objects of a type fight in a force.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Part {
    /// On their own.
    Plain(InternedId),
    /// A `Gunner=` carrier with its gunner, by their types: it fires the
    /// weapon the gunner picks ([`Profile::with_gunner`]).
    Gunner(InternedId, InternedId),
    /// Infantry firing out of an `OpenTopped=` carrier, or out of a
    /// building it occupies, by their types ([`Profile::riding`],
    /// [`Profile::occupying`]). It fires all it can until the carrier dies
    /// and dies with it, where the square law has a unit's fire fall with
    /// its health: its health counts as long as the carrier's does, behind
    /// the carrier's armor.
    Rider(InternedId, InternedId),
    /// A `Gunner=` carrier as a hull that fires nothing ([`Profile::hull`]):
    /// where a gunner's place is weighed, the carrier counts for its armor
    /// and health alone (`CrewPlan=`, `crew_plan`).
    Hull(InternedId),
    /// A `Gunner=` anti-aircraft carrier firing only at aircraft
    /// ([`Profile::air_hull`]): kept beside a ground-only gunner so boarding
    /// does not disarm an anti-aircraft carrier when the army needs its
    /// anti-aircraft fire (`CrewPlan=`, `crew_plan`).
    AirHull(InternedId),
}

/// What a force holds of one part: objects in hundredths, their health, and
/// their cost by the health they have left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Share {
    count: i64,
    hp: i64,
    value: i64,
}

/// A set of objects as one side of a fight: count and health by part, stored
/// sorted by `Part` in a compact contiguous buffer.
#[derive(Clone, Debug, Default)]
pub(crate) struct Force {
    parts: Vec<(Part, Share)>,
    /// Their health together.
    pub hp: i64,
    /// Their cost by the health they have left.
    pub value: i64,
}

/// Reusable thread-local scratch buffers for zero-allocation Lanchester solves.
#[derive(Default)]
struct LanchesterScratch {
    a_prof: Vec<u32>,
    b_prof: Vec<u32>,
    a_engaged: Vec<usize>,
    b_engaged: Vec<usize>,
    b_seen: Vec<bool>,
    ab_rates: Vec<i64>,
    ba_rates: Vec<i64>,
    theirs_hp: Vec<i128>,
    theirs_prof: Vec<u32>,
    fire: Vec<i128>,
    total: Vec<i128>,
    left: Vec<i128>,
    aimed: Vec<i128>,
    alive: Vec<usize>,
    all_a: Vec<usize>,
    all_b: Vec<usize>,
}

thread_local! {
    static LANCHESTER_SCRATCH: RefCell<LanchesterScratch> = RefCell::new(LanchesterScratch::default());
}

fn spread_rate_vs_indexed(
    a_parts: &[(Part, Share)],
    a_indices: &[usize],
    b_parts: &[(Part, Share)],
    b_indices: &[usize],
    profiles: &Profiles,
) -> i64 {
    let mut all: i128 = 0;
    for &j in b_indices {
        if profiles.part_index(b_parts[j].0).is_some() {
            all += i128::from(b_parts[j].1.hp);
        }
    }
    if all <= 0 {
        return 0;
    }
    let mut total: i128 = 0;
    for &i in a_indices {
        let (own_part, share) = a_parts[i];
        let Some(own) = profiles.part(own_part) else {
            continue;
        };
        let mut dealt: i128 = 0;
        for &j in b_indices {
            let (their_part, their_share) = b_parts[j];
            let Some(their) = profiles.part(their_part) else {
                continue;
            };
            let rate = outranged_rate(own, their);
            if rate > 0 {
                dealt += i128::from(rate) * i128::from(their_share.hp);
            }
        }
        // `count` is in hundredths of an object.
        total += dealt * i128::from(share.count) / all / 100;
    }
    i64::try_from(total).unwrap_or(i64::MAX)
}

fn focused_rate_vs_indexed(
    a_parts: &[(Part, Share)],
    a_indices: &[usize],
    b_parts: &[(Part, Share)],
    b_indices: &[usize],
    profiles: &Profiles,
    scratch: &mut LanchesterScratch,
) -> i64 {
    scratch.theirs_hp.clear();
    scratch.theirs_prof.clear();
    let mut all: i128 = 0;
    for &j in b_indices {
        let (their_part, share) = b_parts[j];
        if share.hp > 0
            && let Some(p_idx) = profiles.part_index(their_part)
        {
            let hp = i128::from(share.hp);
            all += hp;
            scratch.theirs_hp.push(hp);
            scratch.theirs_prof.push(p_idx);
        }
    }
    if all <= 0 {
        return 0;
    }
    let m = scratch.theirs_hp.len();
    scratch.fire.clear();
    scratch.total.clear();
    scratch.total.resize(m, 0);
    let table = &profiles.table.profiles;
    for &i in a_indices {
        let (own_part, share) = a_parts[i];
        let Some(own_idx) = profiles.part_index(own_part) else {
            continue;
        };
        let own = &table[own_idx as usize];
        let count = i128::from(share.count.max(0));
        let row_start = scratch.fire.len();
        let mut any_pos = false;
        for col in 0..m {
            let their = &table[scratch.theirs_prof[col] as usize];
            let dealt = i128::from(outranged_rate(own, their).max(0)) * count;
            scratch.fire.push(dealt);
            if dealt > 0 {
                any_pos = true;
                scratch.total[col] += dealt;
            }
        }
        if !any_pos {
            scratch.fire.truncate(row_start);
        }
    }
    let n_rows = scratch.fire.len() / m;
    scratch.left.clear();
    scratch.alive.clear();
    let mut reachable: i128 = 0;
    for col in 0..m {
        if scratch.total[col] > 0 {
            let hp = scratch.theirs_hp[col];
            reachable += hp;
            scratch.left.push(hp * 100 * FIRE_SCALE);
            scratch.alive.push(col);
        } else {
            scratch.left.push(0);
        }
    }
    if reachable <= 0 {
        return 0;
    }
    scratch.aimed.clear();
    scratch.aimed.resize(m, 0);
    let mut time: i128 = 0;
    // Each phase destroys at least one part. `total[part]` stays constant for
    // every part that remains alive because `fire` never changes across phases.
    while !scratch.alive.is_empty() {
        for &part in &scratch.alive {
            scratch.aimed[part] = 0;
        }
        for r in 0..n_rows {
            let row = &scratch.fire[r * m..(r + 1) * m];
            let mut best: Option<usize> = None;
            for &part in &scratch.alive {
                let r_part = row[part];
                if r_part <= 0 {
                    continue;
                }
                if best.is_none_or(|chosen| {
                    r_part * scratch.total[chosen] > row[chosen] * scratch.total[part]
                }) {
                    best = Some(part);
                }
            }
            if let Some(part) = best {
                scratch.aimed[part] += row[part];
            }
        }
        let mut min_step: Option<i128> = None;
        for &part in &scratch.alive {
            let aimed = scratch.aimed[part];
            if aimed > 0 {
                let step = (scratch.left[part] + aimed - 1) / aimed;
                min_step = Some(match min_step {
                    Some(cur) => cur.min(step),
                    None => step,
                });
            }
        }
        let Some(step) = min_step else {
            break;
        };
        scratch.alive.retain(|&part| {
            let rem = (scratch.left[part] - scratch.aimed[part] * step).max(0);
            scratch.left[part] = rem;
            rem > 0
        });
        time += step;
    }
    if time <= 0 {
        return 0;
    }
    let rate = (reachable * FIRE_SCALE * reachable + time * all / 2) / (time * all);
    i64::try_from(rate).unwrap_or(i64::MAX)
}

fn rate_vs_indexed(
    a_parts: &[(Part, Share)],
    a_indices: &[usize],
    b_parts: &[(Part, Share)],
    b_indices: &[usize],
    profiles: &Profiles,
    scratch: &mut LanchesterScratch,
) -> i64 {
    if profiles.focus_fire {
        focused_rate_vs_indexed(a_parts, a_indices, b_parts, b_indices, profiles, scratch)
    } else {
        spread_rate_vs_indexed(a_parts, a_indices, b_parts, b_indices, profiles)
    }
}

#[inline]
fn outranged_scale(own: &Profile, their: &Profile, rate: i64) -> i64 {
    if own.kind == Kind::Defense
        && !their.flies
        && their.ground_range >= own.ground_range + OUTRANGE_CELLS
    {
        rate * OUTRANGED_PERCENT / 100
    } else {
        rate
    }
}

fn spread_rate_vs_matrix(
    a_parts: &[(Part, Share)],
    a_indices: &[usize],
    b_parts: &[(Part, Share)],
    b_indices: &[usize],
    rates: &[i64],
    stride: usize,
) -> i64 {
    let mut all: i128 = 0;
    for &j in b_indices {
        all += i128::from(b_parts[j].1.hp);
    }
    if all <= 0 {
        return 0;
    }
    let mut total: i128 = 0;
    for &i in a_indices {
        let share = a_parts[i].1;
        let row = &rates[i * stride..(i + 1) * stride];
        let mut dealt: i128 = 0;
        for &j in b_indices {
            let rate = row[j];
            if rate > 0 {
                dealt += i128::from(rate) * i128::from(b_parts[j].1.hp);
            }
        }
        // `count` is in hundredths of an object.
        total += dealt * i128::from(share.count) / all / 100;
    }
    i64::try_from(total).unwrap_or(i64::MAX)
}

fn focused_rate_vs_matrix(
    a_parts: &[(Part, Share)],
    a_indices: &[usize],
    b_parts: &[(Part, Share)],
    b_indices: &[usize],
    rates: &[i64],
    stride: usize,
    scratch: &mut LanchesterScratch,
) -> i64 {
    scratch.theirs_hp.clear();
    scratch.theirs_prof.clear();
    let mut all: i128 = 0;
    for &j in b_indices {
        let share = b_parts[j].1;
        if share.hp > 0 {
            let hp = i128::from(share.hp);
            all += hp;
            scratch.theirs_hp.push(hp);
            scratch.theirs_prof.push(j as u32);
        }
    }
    if all <= 0 {
        return 0;
    }
    let m = scratch.theirs_hp.len();
    scratch.fire.clear();
    scratch.total.clear();
    scratch.total.resize(m, 0);
    for &i in a_indices {
        let share = a_parts[i].1;
        let count = i128::from(share.count.max(0));
        let row_rates = &rates[i * stride..(i + 1) * stride];
        let row_start = scratch.fire.len();
        let mut any_pos = false;
        for col in 0..m {
            let j = scratch.theirs_prof[col] as usize;
            let dealt = i128::from(row_rates[j].max(0)) * count;
            scratch.fire.push(dealt);
            if dealt > 0 {
                any_pos = true;
                scratch.total[col] += dealt;
            }
        }
        if !any_pos {
            scratch.fire.truncate(row_start);
        }
    }
    let n_rows = scratch.fire.len() / m;
    scratch.left.clear();
    scratch.alive.clear();
    let mut reachable: i128 = 0;
    for col in 0..m {
        if scratch.total[col] > 0 {
            let hp = scratch.theirs_hp[col];
            reachable += hp;
            scratch.left.push(hp * 100 * FIRE_SCALE);
            scratch.alive.push(col);
        } else {
            scratch.left.push(0);
        }
    }
    if reachable <= 0 {
        return 0;
    }
    scratch.aimed.clear();
    scratch.aimed.resize(m, 0);
    let mut time: i128 = 0;
    while !scratch.alive.is_empty() {
        for &part in &scratch.alive {
            scratch.aimed[part] = 0;
        }
        for r in 0..n_rows {
            let row = &scratch.fire[r * m..(r + 1) * m];
            let mut best: Option<usize> = None;
            for &part in &scratch.alive {
                let r_part = row[part];
                if r_part <= 0 {
                    continue;
                }
                if best.is_none_or(|chosen| {
                    r_part * scratch.total[chosen] > row[chosen] * scratch.total[part]
                }) {
                    best = Some(part);
                }
            }
            if let Some(part) = best {
                scratch.aimed[part] += row[part];
            }
        }
        let mut min_step: Option<i128> = None;
        for &part in &scratch.alive {
            let aimed = scratch.aimed[part];
            if aimed > 0 {
                let step = (scratch.left[part] + aimed - 1) / aimed;
                min_step = Some(match min_step {
                    Some(cur) => cur.min(step),
                    None => step,
                });
            }
        }
        let Some(step) = min_step else {
            break;
        };
        scratch.alive.retain(|&part| {
            let rem = (scratch.left[part] - scratch.aimed[part] * step).max(0);
            scratch.left[part] = rem;
            rem > 0
        });
        time += step;
    }
    if time <= 0 {
        return 0;
    }
    let rate = (reachable * FIRE_SCALE * reachable + time * all / 2) / (time * all);
    i64::try_from(rate).unwrap_or(i64::MAX)
}

/// Computes `(a_strength, b_strength, b_engaged_empty)` on the engaged subsets
/// of `a` and `b` without constructing intermediate `Force` collections,
/// computing each pairwise combat rate once instead of twice.
fn engaged_strengths(
    a: &Force,
    b: &Force,
    profiles: &Profiles,
    scratch: &mut LanchesterScratch,
) -> (i128, i128, bool) {
    let na = a.parts.len();
    let nb = b.parts.len();
    if na == 0 || nb == 0 {
        return (0, 0, true);
    }
    scratch.a_prof.clear();
    scratch.a_prof.extend(
        a.parts
            .iter()
            .map(|&(p, _)| profiles.part_index(p).unwrap_or(MISSING_PROFILE)),
    );
    scratch.b_prof.clear();
    scratch.b_prof.extend(
        b.parts
            .iter()
            .map(|&(p, _)| profiles.part_index(p).unwrap_or(MISSING_PROFILE)),
    );
    scratch.a_engaged.clear();
    scratch.b_engaged.clear();
    scratch.b_seen.clear();
    scratch.b_seen.resize(nb, false);
    let cells = na * nb;
    scratch.ab_rates.clear();
    scratch.ab_rates.resize(cells, 0);
    scratch.ba_rates.clear();
    scratch.ba_rates.resize(cells, 0);
    let table = &profiles.table.profiles;
    let mut a_hp: i64 = 0;
    for i in 0..na {
        let a_idx = scratch.a_prof[i];
        if a_idx == MISSING_PROFILE {
            continue;
        }
        let own = &table[a_idx as usize];
        let mut a_fights = false;
        let row_ab = i * nb;
        for j in 0..nb {
            let b_idx = scratch.b_prof[j];
            if b_idx == MISSING_PROFILE {
                continue;
            }
            let their = &table[b_idx as usize];
            let raw_ab = own.rate_vs(their);
            let raw_ba = their.rate_vs(own);
            if raw_ab > 0 || raw_ba > 0 {
                a_fights = true;
                scratch.b_seen[j] = true;
                scratch.ab_rates[row_ab + j] = outranged_scale(own, their, raw_ab);
                scratch.ba_rates[j * na + i] = outranged_scale(their, own, raw_ba);
            }
        }
        if a_fights {
            scratch.a_engaged.push(i);
            a_hp += a.parts[i].1.hp;
        }
    }
    let mut b_hp: i64 = 0;
    for j in 0..nb {
        if scratch.b_seen[j] {
            scratch.b_engaged.push(j);
            b_hp += b.parts[j].1.hp;
        }
    }
    if scratch.a_engaged.is_empty() || scratch.b_engaged.is_empty() {
        return (0, 0, b_hp <= 0);
    }
    let a_eng = std::mem::take(&mut scratch.a_engaged);
    let b_eng = std::mem::take(&mut scratch.b_engaged);
    let ab_rates = std::mem::take(&mut scratch.ab_rates);
    let ba_rates = std::mem::take(&mut scratch.ba_rates);
    let (a_rate, b_rate) = if profiles.focus_fire {
        (
            focused_rate_vs_matrix(&a.parts, &a_eng, &b.parts, &b_eng, &ab_rates, nb, scratch),
            focused_rate_vs_matrix(&b.parts, &b_eng, &a.parts, &a_eng, &ba_rates, na, scratch),
        )
    } else {
        (
            spread_rate_vs_matrix(&a.parts, &a_eng, &b.parts, &b_eng, &ab_rates, nb),
            spread_rate_vs_matrix(&b.parts, &b_eng, &a.parts, &a_eng, &ba_rates, na),
        )
    };
    scratch.a_engaged = a_eng;
    scratch.b_engaged = b_eng;
    scratch.ab_rates = ab_rates;
    scratch.ba_rates = ba_rates;
    (
        i128::from(a_rate) * i128::from(a_hp),
        i128::from(b_rate) * i128::from(b_hp),
        b_hp <= 0,
    )
}

impl Force {
    pub(crate) fn add(&mut self, type_id: InternedId, profile: &Profile, hp: i32) {
        self.add_weighted(type_id, profile, hp, 100);
    }

    /// Adds `percent` of one object of `hp` health.
    pub(crate) fn add_weighted(
        &mut self,
        type_id: InternedId,
        profile: &Profile,
        hp: i32,
        percent: i64,
    ) {
        self.add_part(Part::Plain(type_id), profile, hp, percent);
    }

    /// Adds `percent` of one object of `part`, of `hp` health and fighting
    /// as `profile`.
    pub(crate) fn add_part(&mut self, part: Part, profile: &Profile, hp: i32, percent: i64) {
        let hp = i64::from(hp.clamp(0, profile.hp)) * percent / 100;
        if hp <= 0 {
            return;
        }
        let value = i64::from(profile.cost) * hp / i64::from(profile.hp.max(1));
        self.hp += hp;
        self.value += value;
        self.add_share(
            part,
            Share {
                count: percent,
                hp,
                value,
            },
        );
    }

    fn add_share(&mut self, part: Part, share: Share) {
        match self.parts.binary_search_by_key(&part, |&(p, _)| p) {
            Ok(idx) => {
                let current = &mut self.parts[idx].1;
                current.count += share.count;
                current.hp += share.hp;
                current.value += share.value;
            }
            Err(idx) => self.parts.insert(idx, (part, share)),
        }
    }

    /// Adds a unit of `type_id` with `hp` health and the passengers of
    /// `cargo` it carries, the first aboard first: a `Gunner=` carrier fires
    /// the weapon its gunner picks, and the infantry in an `OpenTopped=` one
    /// fires out of it, each with its health by the carrier's share of its
    /// own.
    pub(crate) fn add_loaded(
        &mut self,
        profiles: &Profiles,
        type_id: InternedId,
        hp: i32,
        cargo: &[InternedId],
    ) {
        let Some(profile) = profiles.get(type_id) else {
            return;
        };
        if profile.gunner
            && let Some(&gunner) = cargo.first()
            && let Some(armed) = profiles.part(Part::Gunner(type_id, gunner))
        {
            self.add_part(
                Part::Gunner(type_id, gunner),
                armed,
                carried_hp(armed, profile, hp),
                100,
            );
            return;
        }
        self.add(type_id, profile, hp);
        if profile.open_topped || profile.occupy_fire {
            for &rider in cargo {
                let part = Part::Rider(type_id, rider);
                if let Some(riding) = profiles.part(part) {
                    self.add_part(part, riding, carried_hp(riding, profile, hp), 100);
                }
            }
        }
    }

    /// Takes out one object of `part` of `hp` health, as far as it holds it.
    pub(crate) fn remove(&mut self, part: Part, profile: &Profile, hp: i32) {
        let Ok(idx) = self.parts.binary_search_by_key(&part, |&(p, _)| p) else {
            return;
        };
        let hp = i64::from(hp.clamp(0, profile.hp));
        let value = i64::from(profile.cost) * hp / i64::from(profile.hp.max(1));
        let share = &mut self.parts[idx].1;
        let taken = Share {
            count: share.count.min(100),
            hp: share.hp.min(hp),
            value: share.value.min(value),
        };
        share.count -= taken.count;
        share.hp -= taken.hp;
        share.value -= taken.value;
        if share.count <= 0 {
            let rest = *share;
            self.parts.remove(idx);
            self.hp -= rest.hp;
            self.value -= rest.value;
        }
        self.hp -= taken.hp;
        self.value -= taken.value;
    }

    pub(crate) fn merge(&mut self, other: &Force) {
        for &(part, share) in &other.parts {
            self.add_share(part, share);
        }
        // Scaling rounds the total separately from each part.
        self.hp += other.hp;
        self.value += other.value;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.hp <= 0
    }

    /// Whether `attacker` deals positive damage to at least one living part
    /// of this force.
    pub(crate) fn hit_by(&self, attacker: &Profile, profiles: &Profiles) -> bool {
        self.parts.iter().any(|&(part, share)| {
            share.count > 0
                && share.hp > 0
                && profiles
                    .part(part)
                    .is_some_and(|their| attacker.rate_vs(their) > 0)
        })
    }

    /// The parts of it that take part in a fight with `other`: those that
    /// hurt some part of `other` or that some part of `other` hurts. A part
    /// that does neither, such as a submerged dolphin against tanks ashore,
    /// deals none of that fight's fire and soaks none of it; counted in, its
    /// health would add to its side's strength and thin the fire the other
    /// side seems to deal.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn engaged(&self, other: &Force, profiles: &Profiles) -> Force {
        let fights = |own: &Profile| {
            other.parts.iter().any(|&(their_part, _)| {
                profiles
                    .part(their_part)
                    .is_some_and(|their| own.rate_vs(their) > 0 || their.rate_vs(own) > 0)
            })
        };
        let mut force = Force::default();
        for &(part, share) in &self.parts {
            if !profiles.part(part).is_some_and(&fights) {
                continue;
            }
            force.parts.push((part, share));
            force.hp += share.hp;
            force.value += share.value;
        }
        force
    }

    /// The damage per 1000 frames it deals `other`, as `profiles` weighs
    /// fire (`FocusFire=`).
    pub(crate) fn rate_vs(&self, other: &Force, profiles: &Profiles) -> i64 {
        if self.parts.is_empty() || other.parts.is_empty() {
            return 0;
        }
        LANCHESTER_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let mut all_a = std::mem::take(&mut scratch.all_a);
            let mut all_b = std::mem::take(&mut scratch.all_b);
            all_a.clear();
            all_a.extend(0..self.parts.len());
            all_b.clear();
            all_b.extend(0..other.parts.len());
            let rate = rate_vs_indexed(&self.parts, &all_a, &other.parts, &all_b, profiles, &mut scratch);
            scratch.all_a = all_a;
            scratch.all_b = all_b;
            rate
        })
    }

    /// Its Lanchester strength against `other`.
    #[cfg_attr(not(test), allow(dead_code))]
    pub(crate) fn strength_vs(&self, other: &Force, profiles: &Profiles) -> i128 {
        i128::from(self.rate_vs(other, profiles)) * i128::from(self.hp)
    }

    /// Its anti-aircraft damage per 1000 frames against `air`.
    pub(crate) fn anti_air_vs(&self, air: &Force, profiles: &Profiles) -> i64 {
        if self.parts.is_empty() || air.parts.is_empty() {
            return 0;
        }
        LANCHESTER_SCRATCH.with(|cell| {
            let mut scratch = cell.borrow_mut();
            let mut all_a = std::mem::take(&mut scratch.all_a);
            let mut air_b = std::mem::take(&mut scratch.all_b);
            all_a.clear();
            all_a.extend(0..self.parts.len());
            air_b.clear();
            for (idx, &(part, _)) in air.parts.iter().enumerate() {
                if profiles.part(part).is_some_and(|profile| profile.flies) {
                    air_b.push(idx);
                }
            }
            let rate = if air_b.is_empty() {
                0
            } else {
                rate_vs_indexed(&self.parts, &all_a, &air.parts, &air_b, profiles, &mut scratch)
            };
            scratch.all_a = all_a;
            scratch.all_b = air_b;
            rate
        })
    }

    /// The same mix of objects, `percent` as many.
    pub(crate) fn scaled(&self, percent: i64) -> Force {
        let percent = percent.max(0);
        Force {
            parts: self
                .parts
                .iter()
                .map(|&(part, share)| {
                    let scale = |amount: i64| amount * percent / 100;
                    (
                        part,
                        Share {
                            count: scale(share.count),
                            hp: scale(share.hp),
                            value: scale(share.value),
                        },
                    )
                })
                .filter(|(_, share)| share.count > 0 && share.hp > 0)
                .collect(),
            hp: self.hp * percent / 100,
            value: self.value * percent / 100,
        }
    }

    /// Its parts: count in hundredths of an object, and health.
    pub(crate) fn parts(&self) -> impl Iterator<Item = (Part, i64, i64)> + '_ {
        self.parts
            .iter()
            .map(|&(part, share)| (part, share.count, share.hp))
    }
}

/// Exact value of one loaded unit (equivalent to `Force::add_loaded().value`),
/// without allocating a temporary `Force`.
#[inline]
pub(crate) fn unit_value(
    profiles: &Profiles,
    type_id: InternedId,
    hp: i32,
    cargo: &[InternedId],
) -> i64 {
    let Some(profile) = profiles.get(type_id) else {
        return 0;
    };
    if profile.gunner
        && let Some(&gunner) = cargo.first()
        && let Some(armed) = profiles.part(Part::Gunner(type_id, gunner))
    {
        return armed.value(carried_hp(armed, profile, hp));
    }
    let mut total = profile.value(hp);
    if profile.open_topped || profile.occupy_fire {
        for &rider in cargo {
            if let Some(riding) = profiles.part(Part::Rider(type_id, rider)) {
                total += riding.value(carried_hp(riding, profile, hp));
            }
        }
    }
    total
}

/// The health of a passenger fighting as `passenger` aboard a carrier of
/// `carrier`'s type with `hp` health: its own by the carrier's share of its
/// health (a gunner's [`Profile::hp`] counts the carrier's too).
pub(crate) fn carried_hp(passenger: &Profile, carrier: &Profile, hp: i32) -> i32 {
    let hp = i64::from(hp.clamp(0, carrier.hp));
    i32::try_from(i64::from(passenger.hp) * hp / i64::from(carrier.hp.max(1))).unwrap_or(0)
}

/// `own`'s damage per 1000 frames to one `their`. A defense hardly answers
/// a unit that outranges it: the unit fires from where the defense cannot
/// reach.
fn outranged_rate(own: &Profile, their: &Profile) -> i64 {
    let rate = own.rate_vs(their);
    if own.kind == Kind::Defense
        && !their.flies
        && their.ground_range >= own.ground_range + OUTRANGE_CELLS
    {
        rate * OUTRANGED_PERCENT / 100
    } else {
        rate
    }
}

/// `a`'s strength over `b`'s, in percent, capped at 10000: `a` its own
/// force, `b` the enemy's, each by its side's fire ([`Profiles::own_fire`]).
pub(crate) fn ratio(a: &Force, b: &Force, profiles: &Profiles) -> i64 {
    // Only the parts that fight each other count ([`Force::engaged`]).
    let (a_str, b_str, b_empty) = LANCHESTER_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        engaged_strengths(a, b, profiles, &mut scratch)
    });
    let ours = a_str * i128::from(profiles.own_fire.max(1));
    let theirs = b_str * i128::from(profiles.enemy_fire.max(1));
    if theirs <= 0 {
        return if ours > 0 || b_empty { 10000 } else { 100 };
    }
    i64::try_from((ours * 100 / theirs).min(10000)).unwrap_or(10000)
}

/// The strength of `army` over `enemy` as a fraction, uncapped:
/// millionths, each by its side's fire ([`Profiles::own_fire`]).
pub(crate) fn edge(army: &Force, enemy: &Force, profiles: &Profiles) -> i128 {
    // Only the parts that fight each other count ([`Force::engaged`]): a
    // unit that neither hurts the enemy nor is hurt by it adds nothing.
    let (a_str, b_str, _) = LANCHESTER_SCRATCH.with(|cell| {
        let mut scratch = cell.borrow_mut();
        engaged_strengths(army, enemy, profiles, &mut scratch)
    });
    let ours = a_str * i128::from(profiles.own_fire.max(1));
    let theirs = b_str.max(1) * i128::from(profiles.enemy_fire.max(1));
    ours * 1_000_000 / theirs
}

/// Whether a BuildingType takes in ore: `Refinery=`, or one of the
/// `BuildRefinery=` buildings the AI builds as its refineries. Yuri's slave
/// miner (YAREFN) is only the latter.
pub(crate) use crate::sim::commander_bridge::is_refinery;
pub(crate) use crate::sim::commander_state::{distance_sq, isqrt};

/// The cell `steps` cells from `from` towards `to` (all of the way when
/// closer).
pub(crate) fn toward(from: (u16, u16), to: (u16, u16), steps: i32) -> (u16, u16) {
    let distance = isqrt(distance_sq(from, to));
    if distance <= steps || distance == 0 {
        return to;
    }
    let dx = i32::from(to.0) - i32::from(from.0);
    let dy = i32::from(to.1) - i32::from(from.1);
    (
        (i32::from(from.0) + dx * steps / distance).clamp(0, i32::from(u16::MAX)) as u16,
        (i32::from(from.1) + dy * steps / distance).clamp(0, i32::from(u16::MAX)) as u16,
    )
}

#[cfg(all(test, tests_sim_commander))]
#[path = "transport_profile_tests.rs"]
mod transport_profile_tests;

#[cfg(all(test, tests_sim_commander))]
mod tests {
    use super::*;

    fn reference_focused_rate_vs(a: &Force, b: &Force, profiles: &Profiles) -> i64 {
        let theirs: Vec<(i128, &Profile)> = b
            .parts()
            .filter(|&(_, _, hp)| hp > 0)
            .filter_map(|(part, _, hp)| Some((i128::from(hp), profiles.part(part)?)))
            .collect();
        let all: i128 = theirs.iter().map(|&(hp, _)| hp).sum();
        if all <= 0 {
            return 0;
        }
        let fire: Vec<Vec<i128>> = a
            .parts()
            .filter_map(|(own_part, count, _)| {
                let own = profiles.part(own_part)?;
                let row: Vec<i128> = theirs
                    .iter()
                    .map(|&(_, their)| {
                        i128::from(outranged_rate(own, their).max(0)) * i128::from(count.max(0))
                    })
                    .collect();
                row.iter().any(|&dealt| dealt > 0).then_some(row)
            })
            .collect();
        let hit: Vec<bool> = (0..theirs.len())
            .map(|part| fire.iter().any(|row| row[part] > 0))
            .collect();
        let reachable: i128 = theirs
            .iter()
            .zip(&hit)
            .filter(|&(_, &h)| h)
            .map(|(&(hp, _), _)| hp)
            .sum();
        if reachable <= 0 {
            return 0;
        }
        let mut left: Vec<i128> = theirs
            .iter()
            .zip(&hit)
            .map(|(&(hp, _), &h)| if h { hp * 100 * FIRE_SCALE } else { 0 })
            .collect();
        let mut time: i128 = 0;
        let mut aimed = vec![0_i128; theirs.len()];
        while left.iter().any(|&health| health > 0) {
            let alive = |part: usize| left[part] > 0;
            let total: Vec<i128> = (0..theirs.len())
                .map(|part| {
                    if alive(part) {
                        fire.iter().map(|row| row[part]).sum()
                    } else {
                        0
                    }
                })
                .collect();
            aimed.fill(0);
            for row in &fire {
                let mut best: Option<usize> = None;
                for part in (0..theirs.len()).filter(|&part| alive(part) && row[part] > 0) {
                    if best
                        .is_none_or(|chosen| row[part] * total[chosen] > row[chosen] * total[part])
                    {
                        best = Some(part);
                    }
                }
                if let Some(part) = best {
                    aimed[part] += row[part];
                }
            }
            let Some(step) = (0..theirs.len())
                .filter(|&part| alive(part) && aimed[part] > 0)
                .map(|part| (left[part] + aimed[part] - 1) / aimed[part])
                .min()
            else {
                break;
            };
            for part in 0..theirs.len() {
                left[part] = (left[part] - aimed[part] * step).max(0);
            }
            time += step;
        }
        if time <= 0 {
            return 0;
        }
        let rate = (reachable * FIRE_SCALE * reachable + time * all / 2) / (time * all);
        i64::try_from(rate).unwrap_or(i64::MAX)
    }

    #[test]
    fn scratch_lanchester_matches_reference_across_mixed_forces() {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[Warheads]\n0=AP\n1=SA\n2=FLAK\n3=TORP\n\
             [AP]\nVerses=30%,30%,30%,100%,100%,100%,80%,80%,80%,100%,100%\n\
             [SA]\nVerses=100%,100%,100%,25%,25%,10%,30%,30%,30%,100%,100%\n\
             [FLAK]\nVerses=80%,80%,80%,60%,60%,40%,40%,40%,40%,100%,100%\n\
             [TORP]\nVerses=0%,0%,0%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [SHELL]\nAG=yes\n\
             [AAONLY]\nAA=yes\nAG=no\n\
             [BOTH]\nAA=yes\nAG=yes\n\
             [Cannon]\nDamage=90\nROF=60\nRange=5\nWarhead=AP\nProjectile=SHELL\n\
             [SiegeGun]\nDamage=160\nROF=80\nRange=11\nWarhead=AP\nProjectile=SHELL\n\
             [Rifle]\nDamage=25\nROF=15\nRange=4\nWarhead=SA\nProjectile=SHELL\n\
             [FlakGun]\nDamage=35\nROF=25\nRange=7\nWarhead=FLAK\nProjectile=BOTH\n\
             [SamMissile]\nDamage=80\nROF=35\nRange=9\nWarhead=FLAK\nProjectile=AAONLY\n\
             [Torpedo]\nDamage=110\nROF=65\nRange=6\nWarhead=TORP\nProjectile=SHELL\n\
             [InfantryTypes]\n0=E1\n1=GGI\n\
             [E1]\nStrength=125\nCost=200\nArmor=none\nSpeed=4\nSize=1\nCrushable=yes\nIFVMode=2\nPrimary=Rifle\n\
             [GGI]\nStrength=130\nCost=400\nArmor=flak\nSpeed=4\nSize=1\nCrushable=yes\nIFVMode=1\nPrimary=FlakGun\n\
             [VehicleTypes]\n0=MTNK\n1=ARTY\n2=FV\n3=BFRT\n4=FLAKT\n5=JET\n6=SUB\n\
             [MTNK]\nStrength=300\nCost=700\nArmor=heavy\nSpeed=6\nCrusher=yes\nPrimary=Cannon\n\
             [ARTY]\nStrength=220\nCost=1200\nArmor=light\nSpeed=5\nPrimary=SiegeGun\n\
             [FV]\nStrength=200\nCost=600\nArmor=light\nSpeed=10\nPassengers=1\nSizeLimit=1\nGunner=yes\nWeaponCount=3\nWeapon1=FlakGun\nWeapon2=FlakGun\nWeapon3=Rifle\n\
             [BFRT]\nStrength=900\nCost=2000\nArmor=heavy\nSpeed=4\nPassengers=5\nSizeLimit=2\nOpenTopped=yes\nCrusher=yes\nPrimary=Cannon\n\
             [FLAKT]\nStrength=180\nCost=500\nArmor=light\nSpeed=8\nPrimary=FlakGun\n\
             [JET]\nStrength=200\nCost=1200\nArmor=light\nSpeed=12\nJumpJet=yes\nPrimary=Cannon\n\
             [SUB]\nStrength=600\nCost=950\nArmor=heavy\nSpeed=5\nNaval=yes\nUnderwater=yes\nLandTargeting=1\nNavalTargeting=2\nPrimary=Torpedo\n\
             [BuildingTypes]\n0=PILL\n1=SAM\n\
             [PILL]\nStrength=400\nCost=500\nArmor=steel\nIsBaseDefense=yes\nPrimary=Rifle\n\
             [SAM]\nStrength=500\nCost=1000\nArmor=steel\nIsBaseDefense=yes\nPrimary=SamMissile\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let mut interner = StringInterner::new();
        let names = [
            "E1", "GGI", "MTNK", "ARTY", "FV", "BFRT", "FLAKT", "JET", "SUB", "PILL", "SAM",
        ];
        let ids: Vec<InternedId> = names.iter().map(|n| interner.intern(n)).collect();
        let base_profiles = Profiles::new(&interner, &rules);

        let mut seed = 0x1234_5678_u64;
        let mut next = || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) as usize
        };

        for focus_fire in [true, false] {
            let profiles = base_profiles.with_settings(focus_fire, 110, 95);
            for _ in 0..40 {
                let mut a = Force::default();
                let mut b = Force::default();
                let a_n = 1 + next() % 12;
                let b_n = 1 + next() % 12;
                for _ in 0..a_n {
                    let tid = ids[next() % ids.len()];
                    if let Some(p) = profiles.get(tid) {
                        let hp = 1 + (next() as i32) % p.hp.max(1);
                        let cargo = if p.gunner {
                            vec![ids[next() % 2]]
                        } else if p.open_topped {
                            vec![ids[0], ids[1]]
                        } else {
                            Vec::new()
                        };
                        let mut single = Force::default();
                        single.add_loaded(&profiles, tid, hp, &cargo);
                        assert_eq!(single.value, unit_value(&profiles, tid, hp, &cargo));
                        a.add_loaded(&profiles, tid, hp, &cargo);
                    }
                }
                for _ in 0..b_n {
                    let tid = ids[next() % ids.len()];
                    if let Some(p) = profiles.get(tid) {
                        let hp = 1 + (next() as i32) % p.hp.max(1);
                        b.add(tid, p, hp);
                    }
                }
                if focus_fire {
                    assert_eq!(
                        a.rate_vs(&b, &profiles),
                        reference_focused_rate_vs(&a, &b, &profiles)
                    );
                    assert_eq!(
                        b.rate_vs(&a, &profiles),
                        reference_focused_rate_vs(&b, &a, &profiles)
                    );
                }
                let ea = a.engaged(&b, &profiles);
                let eb = b.engaged(&a, &profiles);
                let ref_ours =
                    ea.strength_vs(&eb, &profiles) * i128::from(profiles.own_fire.max(1));
                let ref_theirs =
                    eb.strength_vs(&ea, &profiles) * i128::from(profiles.enemy_fire.max(1));
                let ref_ratio = if ref_theirs <= 0 {
                    if ref_ours > 0 || eb.is_empty() {
                        10000
                    } else {
                        100
                    }
                } else {
                    i64::try_from((ref_ours * 100 / ref_theirs).min(10000)).unwrap_or(10000)
                };
                assert_eq!(ratio(&a, &b, &profiles), ref_ratio);
                let ref_edge_theirs = eb.strength_vs(&ea, &profiles).max(1)
                    * i128::from(profiles.enemy_fire.max(1));
                assert_eq!(
                    edge(&a, &b, &profiles),
                    ref_ours * 1_000_000 / ref_edge_theirs
                );
            }
        }
    }
}
