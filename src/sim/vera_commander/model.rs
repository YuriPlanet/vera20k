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

use std::collections::BTreeMap;

use crate::rules::armor::armor_index;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::object_type::{FactoryType, ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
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
    /// The widest splash of its weapons that hit the ground, in cells,
    /// rounded up (`CellSpread=`).
    pub splash: i32,
    /// Damage per 1000 frames against a ground (or naval) object of each
    /// armor.
    pub vs_ground: [i32; ARMORS],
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
    /// Its weapon latches onto a vehicle and keeps hurting it from inside
    /// (a terror drone, `Parasite=`), out of reach of the victim's friends.
    pub parasite: bool,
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
    pub size: i32,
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
    pub zone: MovementZone,
    /// The factory that builds it, for a building that is one.
    pub factory: Option<FactoryType>,
    /// The kind of a building: a naval yard.
    pub naval_factory: bool,
    pub capturable_tech: bool,
    /// A building that takes in ore ([`is_refinery`]).
    pub refinery: bool,
    /// A mobile/undeploying refinery (Yuri's Slave Miner, `YAREFN`).
    pub mobile_refinery: bool,
    /// What a building makes (positive) or draws (negative) of power
    /// (`Power=`), and whether it stops while its owner draws more than it
    /// makes (`Powered=`): a prism tower, a tesla coil, a psychic tower.
    pub power: i32,
    pub powered: bool,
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
    /// psychic wave hurt the house's own infantry too; those deploy as the
    /// original AI has them deploy.
    pub deploys: bool,
    /// For infantry that deploys: its deployed weapon's damage per 1000
    /// frames against a ground object and an aircraft of each armor, and
    /// that weapon's reach in cells; and the same of the weapon it fires on
    /// the move.
    pub deployed_vs: [i32; ARMORS],
    pub deployed_vs_air: [i32; ARMORS],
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
    /// A building that C4 can destroy (`CanC4=`).
    pub can_c4: bool,
    /// A building a spy can infiltrate (`Spyable=`).
    pub spyable: bool,
    /// Spots disguised spies (`DetectDisguise=`: Attack Dog, Psychic Sensor).
    pub detect_disguise: bool,
    /// Building that a `DrainWeapon=yes` unit (Floating Disc) can drain (`Drainable=`).
    pub drainable: bool,
    /// Organic unit (`Organic=yes`), killed by Iron Curtain / Chronosphere.
    pub organic: bool,
    /// Longest standoff range against ground/building targets (including
    /// deployed artillery range).
    pub siege_range: i32,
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

impl Profile {
    /// `object`'s profile. A `Gunner=` carrier without its gunner fires the
    /// first weapon of its list.
    pub(crate) fn of(object: &ObjectType, rules: &RuleSet) -> Self {
        Self::arming(object, rules, object.gunner.then_some(0))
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
        profile.kind = Self::of(carrier, rules).kind;
        profile.cost += gunner.cost.max(0);
        profile.hp += gunner.strength.max(1);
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
        }
        profile.crushable = false;
        profile.deploys = false;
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
        }
        profile.speed = 0;
        profile.crushable = false;
        profile.deploys = false;
        Some(profile)
    }

    /// `object`'s profile, armed with its weapons or only the one in `only`
    /// of its weapon list.
    fn arming(object: &ObjectType, rules: &RuleSet, only: Option<usize>) -> Self {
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
            splash: 0,
            vs_ground: [0; ARMORS],
            vs_plain: [0; ARMORS],
            immune_psionics: object.immune_to_psionics
                || object.category == ObjectCategory::Building,
            vs_air: [0; ARMORS],
            sortie: [0; ARMORS],
            parasite: false,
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
            size: (object.size.round() as i32).max(1),
            open_topped: object.open_topped && object.passengers > 0,
            gunner: object.gunner && object.passengers > 0,
            occupy_fire: object.category == ObjectCategory::Building
                && object.can_be_occupied
                && object.occupants_fire()
                && object.max_number_occupants > 0
                && (!rules.ra2() || Self::ra2_garrison_gun_usable(object, rules)),
            occupants_most: i32::try_from(object.max_number_occupants).unwrap_or(0),
            zone: object.movement_zone,
            factory: object.factory_type(),
            naval_factory: object.category == ObjectCategory::Building && object.naval,
            capturable_tech: object.category == ObjectCategory::Building
                && object.capturable
                && object.needs_engineer,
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
            deploys: object.category == ObjectCategory::Infantry
                && object.deployer
                && object.deploy_fire
                && object.undeploy_delay < 0
                && !object.immune_to_radiation,
            deployed_vs: [0; ARMORS],
            deployed_vs_air: [0; ARMORS],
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
            c4: object.category == ObjectCategory::Infantry && object.c4,
            can_c4: object.category == ObjectCategory::Building && object.can_c4,
            spyable: object.category == ObjectCategory::Building && object.spyable,
            detect_disguise: object.detect_disguise,
            drainable: object.category == ObjectCategory::Building && object.drainable,
            organic: object.organic,
            siege_range: 0,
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
            let Some(weapon) = weapon.as_ref().and_then(|weapon| rules.weapon(weapon)) else {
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
                    profile.vs_ground[armor] = profile.vs_ground[armor].max(ground);
                    if !warhead.mind_control {
                        profile.vs_plain[armor] = profile.vs_plain[armor].max(ground);
                    }
                    if profile.airport_bound {
                        let sortie = (load * percent / 100).max(0) * splash / 100;
                        profile.sortie[armor] =
                            profile.sortie[armor].max(i32::try_from(sortie).unwrap_or(i32::MAX));
                    }
                }
                if aa {
                    profile.vs_air[armor] = profile.vs_air[armor].max(air);
                }
                if profile.deploys || profile.simple_deployer {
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
        profile.siege_range = profile.ground_range.max(profile.deployed_range);
        let armed = profile.hits_ground() || profile.hits_air();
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
            _ if !armed && object.passengers > 0 => Kind::Transport,
            // A carrier that fires only where it is told to, neither on its
            // way (`PreventAttackMove=`) nor at what comes near
            // (`CanPassiveAquire=no`): a Nighthawk does nothing in the fights
            // the army moves through, and carries.
            _ if object.passengers > 0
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
        hull.parasite = false;
        hull.drains_buildings = false;
        hull
    }

    /// The same unit firing only at aircraft: its armor, health, cost, speed,
    /// and anti-aircraft fire alone (`CrewPlan=`, `crew_plan`).
    pub(crate) fn air_hull(&self) -> Self {
        let mut hull = self.hull();
        hull.vs_air = self.vs_air;
        hull.air_range = self.air_range;
        hull.range = self.air_range;
        hull
    }

    pub(crate) fn hits_ground(&self) -> bool {
        self.vs_ground.iter().any(|&value| value > 0)
    }

    /// Whether it mends anything.
    pub(crate) fn repairs(&self) -> bool {
        self.repair.iter().any(|&value| value > 0)
    }

    pub(crate) fn hits_air(&self) -> bool {
        self.vs_air.iter().any(|&value| value > 0)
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
    pub(crate) fn rate_vs_buildings(&self) -> i64 {
        i64::from(self.vs_plain[8].max(self.vs_plain[7]))
    }
}

/// Every type's profile, by its interned name.
pub(crate) struct Profiles {
    by_type: BTreeMap<InternedId, Profile>,
    /// Each `Gunner=` carrier's profile with each infantry type as its
    /// gunner ([`Profile::with_gunner`]), and each infantry type's as it
    /// fires out of each `OpenTopped=` carrier ([`Profile::riding`]).
    gunners: BTreeMap<(InternedId, InternedId), Profile>,
    riders: BTreeMap<(InternedId, InternedId), Profile>,
    /// Each `Gunner=` carrier's profile as a hull that fires nothing
    /// ([`Part::Hull`]), and for one that hits aircraft, firing only at
    /// aircraft ([`Part::AirHull`]).
    hulls: BTreeMap<InternedId, Profile>,
    air_hulls: BTreeMap<InternedId, Profile>,
    // Estimate enemy occupants from the pip a player sees. Types with the
    // same pip are indistinguishable, so use one representative for each.
    pub(crate) occupant_by_pip: BTreeMap<u32, InternedId>,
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

impl Profiles {
    pub(crate) fn new(interner: &StringInterner, rules: &RuleSet) -> Self {
        let objects: Vec<(InternedId, &ObjectType)> = rules
            .all_objects()
            .filter_map(|object| Some((interner.get(&object.id)?, object)))
            .collect();
        let by_type = objects
            .iter()
            .map(|&(type_id, object)| (type_id, Profile::of(object, rules)))
            .collect();
        let infantry: Vec<(InternedId, &ObjectType)> = objects
            .iter()
            .copied()
            .filter(|(_, object)| object.category == ObjectCategory::Infantry)
            .collect();
        let mut gunners = BTreeMap::new();
        let mut riders = BTreeMap::new();
        let mut hulls = BTreeMap::new();
        let mut air_hulls = BTreeMap::new();
        for &(carrier_id, carrier) in objects.iter().filter(|(_, object)| object.passengers > 0) {
            if carrier.gunner {
                let profile = Profile::of(carrier, rules);
                if profile.hits_air() {
                    air_hulls.insert(carrier_id, profile.air_hull());
                }
                hulls.insert(carrier_id, profile.hull());
            }
            for &(member_id, member) in &infantry {
                if carrier.gunner
                    && let Some(profile) = Profile::with_gunner(carrier, member, rules)
                {
                    gunners.insert((carrier_id, member_id), profile);
                } else if carrier.open_topped
                    && !carrier.gunner
                    && let Some(profile) = Profile::riding(member, carrier, rules)
                {
                    riders.insert((carrier_id, member_id), profile);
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
                    riders.insert((shell_id, member_id), profile);
                }
            }
        }
        let mut occupant_by_pip = BTreeMap::new();
        for (id, object) in infantry {
            if object.occupier {
                let representative = occupant_by_pip.entry(object.occupy_pip()).or_insert(id);
                *representative = id.min(*representative);
            }
        }
        Self {
            by_type,
            gunners,
            riders,
            hulls,
            air_hulls,
            occupant_by_pip,
            focus_fire: true,
            own_fire: 100,
            enemy_fire: 100,
        }
    }

    pub(crate) fn get(&self, type_id: InternedId) -> Option<&Profile> {
        self.by_type.get(&type_id)
    }

    /// The flying transports ([`Kind::Transport`] that flies), by name.
    pub(crate) fn lifts(&self) -> impl Iterator<Item = (InternedId, &Profile)> {
        self.by_type
            .iter()
            .filter(|(_, profile)| {
                profile.kind == Kind::Transport && profile.flies && profile.passengers > 0
            })
            .map(|(&type_id, profile)| (type_id, profile))
    }

    /// Whether `gunner` aboard the `Gunner=` carrier `carrier` makes it mend
    /// vehicles (an engineer in an IFV).
    pub(crate) fn repairs_in(&self, carrier: InternedId, gunner: InternedId) -> bool {
        self.gunners
            .get(&(carrier, gunner))
            .is_some_and(|profile| profile.repairs())
    }

    /// A `Gunner=` carrier and the gunner that make it mend vehicles (an
    /// IFV with an engineer), and its profile so: the first such pair.
    pub(crate) fn repair_kit(&self) -> Option<(InternedId, InternedId, &Profile)> {
        self.gunners
            .iter()
            .find(|(_, profile)| profile.repairs())
            .map(|(&(carrier, gunner), profile)| (carrier, gunner, profile))
    }

    /// The profile `part` fights with.
    pub(crate) fn part(&self, part: Part) -> Option<&Profile> {
        match part {
            Part::Plain(type_id) => self.by_type.get(&type_id),
            Part::Gunner(carrier, gunner) => self.gunners.get(&(carrier, gunner)),
            Part::Rider(carrier, rider) => self.riders.get(&(carrier, rider)),
            Part::Hull(carrier) => self.hulls.get(&carrier),
            Part::AirHull(carrier) => self.air_hulls.get(&carrier),
        }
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

/// A set of objects as one side of a fight: count and health by part.
#[derive(Clone, Debug, Default)]
pub(crate) struct Force {
    parts: BTreeMap<Part, Share>,
    /// Their health together.
    pub hp: i64,
    /// Their cost by the health they have left.
    pub value: i64,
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
        let share = self.parts.entry(part).or_default();
        share.count += percent;
        share.hp += hp;
        share.value += value;
        self.hp += hp;
        self.value += value;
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
        let Some(share) = self.parts.get_mut(&part) else {
            return;
        };
        let hp = i64::from(hp.clamp(0, profile.hp));
        let value = i64::from(profile.cost) * hp / i64::from(profile.hp.max(1));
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
            self.parts.remove(&part);
            self.hp -= rest.hp;
            self.value -= rest.value;
        }
        self.hp -= taken.hp;
        self.value -= taken.value;
    }

    pub(crate) fn merge(&mut self, other: &Force) {
        for (&part, share) in &other.parts {
            let own = self.parts.entry(part).or_default();
            own.count += share.count;
            own.hp += share.hp;
            own.value += share.value;
        }
        self.hp += other.hp;
        self.value += other.value;
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.hp <= 0
    }

    /// Whether `attacker` deals positive damage to at least one living part
    /// of this force.
    pub(crate) fn hit_by(&self, attacker: &Profile, profiles: &Profiles) -> bool {
        self.parts.iter().any(|(&part, share)| {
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
    pub(crate) fn engaged(&self, other: &Force, profiles: &Profiles) -> Force {
        let fights = |own: &Profile| {
            other.parts.keys().any(|&their_part| {
                profiles
                    .part(their_part)
                    .is_some_and(|their| own.rate_vs(their) > 0 || their.rate_vs(own) > 0)
            })
        };
        let mut force = Force::default();
        for (&part, &share) in &self.parts {
            if !profiles.part(part).is_some_and(&fights) {
                continue;
            }
            force.parts.insert(part, share);
            force.hp += share.hp;
            force.value += share.value;
        }
        force
    }

    /// The damage per 1000 frames it deals `other`, as `profiles` weighs
    /// fire (`FocusFire=`).
    pub(crate) fn rate_vs(&self, other: &Force, profiles: &Profiles) -> i64 {
        if profiles.focus_fire {
            self.focused_rate_vs(other, profiles)
        } else {
            self.spread_rate_vs(other, profiles)
        }
    }

    /// Its damage per 1000 frames with each of its types spreading its fire
    /// over `other` by health.
    fn spread_rate_vs(&self, other: &Force, profiles: &Profiles) -> i64 {
        let all: i128 = other
            .parts
            .iter()
            .filter(|(their_part, _)| profiles.part(**their_part).is_some())
            .map(|(_, share)| i128::from(share.hp))
            .sum();
        if all <= 0 {
            return 0;
        }
        let mut total: i128 = 0;
        for (&own_part, share) in &self.parts {
            let Some(own) = profiles.part(own_part) else {
                continue;
            };
            let dealt: i128 = other
                .parts
                .iter()
                .filter_map(|(&their_part, their_share)| {
                    let rate = outranged_rate(own, profiles.part(their_part)?);
                    (rate > 0).then(|| i128::from(rate) * i128::from(their_share.hp))
                })
                .sum();
            // `count` is in hundredths of an object.
            total += dealt * i128::from(share.count) / all / 100;
        }
        i64::try_from(total).unwrap_or(i64::MAX)
    }

    /// The damage per 1000 frames it deals `other`, over the time it takes to
    /// destroy all of `other` it can hit. Each of its types fires at the part
    /// of `other` where it does most next to the rest of the force (a flak
    /// track at infantry while tanks take the tanks) and turns to what is
    /// left once that part is destroyed, so a force that hardly hurts one
    /// part of `other` is held up by it. It loses the share of `other` it
    /// cannot hit at all, which fights on.
    fn focused_rate_vs(&self, other: &Force, profiles: &Profiles) -> i64 {
        let theirs: Vec<(i128, &Profile)> = other
            .parts
            .iter()
            .filter(|(_, share)| share.hp > 0)
            .filter_map(|(&their_part, share)| {
                Some((i128::from(share.hp), profiles.part(their_part)?))
            })
            .collect();
        let all: i128 = theirs.iter().map(|&(hp, _)| hp).sum();
        if all <= 0 {
            return 0;
        }
        // What each of its types deals each part of `other`, in hundredths
        // of health per 1000 frames: `count` is in hundredths of an object.
        let fire: Vec<Vec<i128>> = self
            .parts
            .iter()
            .filter_map(|(&own_part, share)| {
                let own = profiles.part(own_part)?;
                let row: Vec<i128> = theirs
                    .iter()
                    .map(|&(_, their)| {
                        i128::from(outranged_rate(own, their).max(0))
                            * i128::from(share.count.max(0))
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
            .filter(|&(_, &hit)| hit)
            .map(|(&(hp, _), _)| hp)
            .sum();
        if reachable <= 0 {
            return 0;
        }
        // Health left, in hundredths, times `FIRE_SCALE`: a phase's time is
        // counted in 1000 / `FIRE_SCALE` frames, so its damage stays whole.
        let mut left: Vec<i128> = theirs
            .iter()
            .zip(&hit)
            .map(|(&(hp, _), &hit)| if hit { hp * 100 * FIRE_SCALE } else { 0 })
            .collect();
        let mut time: i128 = 0;
        let mut aimed = vec![0_i128; theirs.len()];
        // Each phase destroys at least one part.
        while left.iter().any(|&health| health > 0) {
            let alive = |part: usize| left[part] > 0;
            // All of its fire on each part left.
            let total: Vec<i128> = (0..theirs.len())
                .map(|part| {
                    if alive(part) {
                        fire.iter().map(|row| row[part]).sum()
                    } else {
                        0
                    }
                })
                .collect();
            aimed.iter_mut().for_each(|dealt| *dealt = 0);
            for row in &fire {
                // The part where this type's share of the fire is largest.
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
        // Health destroyed over the time, rounded, by the share it can hit.
        let rate = (reachable * FIRE_SCALE * reachable + time * all / 2) / (time * all);
        i64::try_from(rate).unwrap_or(i64::MAX)
    }

    /// Its Lanchester strength against `other`.
    pub(crate) fn strength_vs(&self, other: &Force, profiles: &Profiles) -> i128 {
        i128::from(self.rate_vs(other, profiles)) * i128::from(self.hp)
    }

    /// Its anti-aircraft damage per 1000 frames against `air`.
    pub(crate) fn anti_air_vs(&self, air: &Force, profiles: &Profiles) -> i64 {
        let only_air = Force {
            parts: air
                .parts
                .iter()
                .filter(|(part, _)| profiles.part(**part).is_some_and(|profile| profile.flies))
                .map(|(&part, &share)| (part, share))
                .collect(),
            hp: 0,
            value: 0,
        };
        self.rate_vs(&only_air, profiles)
    }

    /// The same mix of objects, `percent` as many.
    pub(crate) fn scaled(&self, percent: i64) -> Force {
        let percent = percent.max(0);
        Force {
            parts: self
                .parts
                .iter()
                .map(|(&part, share)| {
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
            .map(|(&part, share)| (part, share.count, share.hp))
    }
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
    let (a, b) = (&a.engaged(b, profiles), &b.engaged(a, profiles));
    let ours = a.strength_vs(b, profiles) * i128::from(profiles.own_fire.max(1));
    let theirs = b.strength_vs(a, profiles) * i128::from(profiles.enemy_fire.max(1));
    if theirs <= 0 {
        return if ours > 0 || b.is_empty() { 10000 } else { 100 };
    }
    i64::try_from((ours * 100 / theirs).min(10000)).unwrap_or(10000)
}

/// The strength of `army` over `enemy` as a fraction, uncapped:
/// millionths, each by its side's fire ([`Profiles::own_fire`]).
pub(crate) fn edge(army: &Force, enemy: &Force, profiles: &Profiles) -> i128 {
    // Only the parts that fight each other count ([`Force::engaged`]): a
    // unit that neither hurts the enemy nor is hurt by it adds nothing.
    let (army, enemy) = (
        &army.engaged(enemy, profiles),
        &enemy.engaged(army, profiles),
    );
    let ours = army.strength_vs(enemy, profiles) * i128::from(profiles.own_fire.max(1));
    let theirs = enemy.strength_vs(army, profiles).max(1) * i128::from(profiles.enemy_fire.max(1));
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
