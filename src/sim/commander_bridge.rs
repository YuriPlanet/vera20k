// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Thin bridge in `vera20k-sim` for VERA AI's commander (`vera20k-sim-commander`).
//!
//! Owns the composition-root slots (`CommanderDriverSlot`,
//! `CommanderProfilesSlot`), the commander's tally of enemy losses
//! during the object pass, and the small `player_can_build` / `is_refinery`
//! checks used by `ai_unit_choice`. All commander planning and army logic
//! lives above `vera20k-sim` in `vera20k-sim-commander`.
//!
//! The commander reads the match through public state and the questions
//! below, which keep the engine routines they ask crate-private.

use std::any::Any;

use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::base_plan::BasePlanNode;
use crate::sim::commander_state::{Mode, PROGRESS_CELLS, distance_sq};
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::game_entity::GameEntityRuntime;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::production::{ProductionState, buildable_by_player, find_factory};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::{FrameEffects, Simulation, TypeTechLevels};

/// Local engagement radius shared by explicit orders and automatic
/// relaunches. The engine's unlimited launcher remains legal for players.
pub fn anti_sub_patrol_radius(
    entities: &EntityStore, interner: &StringInterner, rules: &RuleSet, ship: u64,
) -> Option<i32> {
    use crate::sim::combat::{combat_weapon, threat_range_leptons};
    use crate::sim::mission::MissionType;
    let entity = entities.get(ship)?;
    let ty = interner.object_type(entity.type_ref(), rules)?;
    let wing = interner.object_type(interner.get(ty.spawns.as_deref()?)?, rules)?;
    // NavalTargeting=2 is the submerged-only target policy.
    if !ty.naval || wing.naval_targeting != 2 || wing.missile_spawn
        || !ty.weapon_list.iter().flatten().any(|id| rules.weapon(id).is_some_and(|w| w.spawner && !w.never_use))
    {
        return None;
    }
    let slot = |i| combat_weapon::weapon_range(entity, ty, i, entities, rules, interner);
    let weapon = slot(0).max(slot(1));
    let guard = threat_range_leptons(ty, 0, weapon, Some(MissionType::Guard));
    let scan = if guard > 0 { guard } else { weapon };
    let sensors = i32::from(ty.sensors_sight);
    let range = if scan > 0 { scan / 256 } else {
        i32::from(crate::sim::vision::sight_radius(ty.sight, rules.ares()))
    };
    Some(if sensors > 0 { range.min(sensors) } else { range }.clamp(0, 64))
}

/// A move or stop can leave a live target in the spawn manager after
/// the ship has broken contact. Decline a new sortie from that stale lock.
pub(crate) fn out_of_patrol_range(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    ship: u64,
    target: u64,
) -> bool {
    let (Some(parent), Some(enemy)) = (entities.get(ship), entities.get(target)) else {
        return false;
    };
    let Some(radius) = anti_sub_patrol_radius(entities, interner, rules, ship) else {
        return false;
    };
    houses.get(&parent.owner()).is_some_and(|h| h.plays_commander()
        && h.ai_rules(rules).vera_brain_tuning().is_some_and(|t| t.next_gen))
        && interner.object_type(enemy.type_ref(), rules).is_some_and(|ty| ty.underwater)
        && distance_sq((parent.position.rx(), parent.position.ry()),
            (enemy.position.rx(), enemy.position.ry())) > radius * radius
}

/// Faster Adaptive production is limited to the opening battle frames.
pub const OPENING_FRAMES: u32 = 3600;

/// Tick entry point provided by `vera20k-sim-commander`.
pub type CommanderTickFn = fn(&mut Simulation, &RuleSet, &mut FrameEffects<'_>) -> bool;

/// Owner slot holding the attached VERA AI commander driver. Never serialized
/// or hashed; `Clone` preserves the attached driver function pointer.
#[derive(Clone, Copy, Default)]
pub(crate) struct CommanderDriverSlot {
    tick: Option<CommanderTickFn>,
    /// A commander without a driver was reported for this world.
    reported: bool,
    /// A test runs this world's commanders idle on purpose
    /// ([`Simulation::run_commanders_idle_for_test`]).
    #[cfg(any(test, feature = "test-support"))]
    idle_on_purpose: bool,
}

impl CommanderDriverSlot {
    /// Attach the VERA AI commander tick driver.
    pub(crate) fn attach(&mut self, tick: CommanderTickFn) {
        self.tick = Some(tick);
    }

    /// Return the attached tick driver, if any.
    #[inline]
    pub(crate) fn tick_fn(&self) -> Option<CommanderTickFn> {
        self.tick
    }

    /// Whether a missing driver is still to be reported for this world;
    /// true once.
    pub(crate) fn report_missing(&mut self) -> bool {
        !std::mem::replace(&mut self.reported, true)
    }

    /// Whether a test runs this world's commanders idle on purpose.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn idle_on_purpose(&self) -> bool {
        self.idle_on_purpose
    }

    /// Runs this world's commanders idle on purpose
    /// ([`Simulation::run_commanders_idle_for_test`]).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn run_idle_for_test(&mut self) {
        self.idle_on_purpose = true;
    }
}

/// Small part of a commander's analysis that affects future orders. A
/// viewer may jump here before the first commander think in this process.
pub type ReplayTrips = std::collections::BTreeMap<InternedId, MinerTrips>;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct MinerTrips {
    pub trips: std::collections::BTreeMap<u64, (u16, u16)>,
    pub harvesters: std::collections::BTreeMap<u64, TrackedMiner>,
    pub losses: Vec<((u16, u16), u32)>,
}

#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct TrackedMiner {
    pub cell: (u16, u16),
    pub idle_since: Option<u32>,
    pub sent: Option<u32>,
}

/// Opaque owner slot for the commanders' cached `ProfilesCache`, kept between
/// thinks. Never serialized or hashed; a cloned world starts empty so the
/// presentation copy keeps no cache.
#[derive(Default)]
pub struct CommanderProfilesSlot {
    inner: Option<Box<dyn Any + Send + Sync>>,
    // A viewer rewind must preserve decisions affected by earlier trips.
    // Ordinary world clones intentionally keep no profiles.
    replay_copy: Option<fn(&Self) -> ReplayTrips>,
    resume: ReplayTrips,
}

impl Clone for CommanderProfilesSlot {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl CommanderProfilesSlot {
    pub fn set_replay_copy(&mut self, copy: fn(&Self) -> ReplayTrips) {
        self.replay_copy = Some(copy);
    }

    pub(crate) fn copy_for_replay(&self) -> ReplayTrips {
        self.replay_copy
            .map_or_else(|| self.resume.clone(), |copy| copy(self))
    }

    pub(crate) fn restore_replay_trips(&mut self, trips: ReplayTrips) {
        *self = Self {
            resume: trips,
            ..Self::default()
        };
    }

    pub fn take_replay_trips(&mut self) -> ReplayTrips {
        std::mem::take(&mut self.resume)
    }

    /// Borrow the stored cache as `T`, initializing with `init` if empty or of
    /// a different type.
    pub fn get_or_insert_with<T: 'static + Send + Sync>(
        &mut self,
        init: impl FnOnce() -> T,
    ) -> &mut T {
        let needs_init = !self.inner.as_deref().is_some_and(|boxed| boxed.is::<T>());
        if needs_init {
            self.inner = Some(Box::new(init()));
            self.replay_copy = None;
        }
        self.inner
            .as_deref_mut()
            .and_then(|boxed| boxed.downcast_mut::<T>())
            .expect("just initialized CommanderProfilesSlot")
    }

    /// Borrow the stored cache as `T`, if present.
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.inner
            .as_deref()
            .and_then(|boxed| boxed.downcast_ref::<T>())
    }
}

/// Whether `owner`'s VERA AI commander drops its paratroopers itself
/// (`ParaDrops=`): the House AI then leaves them (`superweapon::ai_fire`).
/// Not while a module holds the house's Forces or SuperWeapons.
pub fn commander_drops_paradrops(
    houses: &Houses,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    houses.get(&owner).is_some_and(|house| {
        house.plays_commander()
            && house
                .ai_rules(rules)
                .vera_brain_tuning()
                .is_some_and(|tuning| tuning.para_drops)
    }) && !crate::sim::ext_modules::module_claims(
        houses,
        ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
    ) && !crate::sim::ext_modules::module_claims(
        houses,
        ext_modules,
        owner,
        vera20k_wasm_ext_abi::DOMAIN_SUPER_WEAPONS,
    )
}

/// Whether the commander drops the superweapon `name` itself: a free
/// paradrop launched at the cell it picks. A paid or draining one, or one
/// Ares aims by its own AI targeting, stays the House AI's.
pub fn commander_takes_paradrop(rules: &RuleSet, name: &str) -> bool {
    use crate::rules::superweapon_type::SuperWeaponKind;
    let ext = rules.ares_form() || rules.phobos();
    rules.super_weapon(name).is_some_and(|sw| {
        matches!(
            sw.kind,
            SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop
        ) && !sw.use_charge_drain
            && !(ext && (sw.money_amount != 0 || rules.super_weapon_uses_ai_targeting(name)))
    })
}

/// Non-cash benefits that remain active while the site is ours.
pub fn support_benefit(ty: &ObjectType, rules: &RuleSet) -> bool {
    use crate::rules::superweapon_type::SuperWeaponKind;
    ty.infantry_gain_self_heal > 0
        || ty.units_gain_self_heal > 0
        || ty.hospital
        || ty.unit_repair
        || ty
            .super_weapon
            .iter()
            .chain(&ty.super_weapon2)
            .chain(ty.additional_super_weapons())
            .any(|name| {
                rules.super_weapon(name).is_some_and(|weapon| {
                    matches!(
                        weapon.kind,
                        SuperWeaponKind::ParaDrop | SuperWeaponKind::AmerParaDrop
                    )
                })
            })
}

/// A capture with a continuing benefit can support nearby construction.
/// Use the same site and distance checks for the yard and the army.
pub fn income_site(ty: &ObjectType, rules: &RuleSet) -> bool {
    ty.category == crate::rules::object_type::ObjectCategory::Building
        && ty.needs_engineer
        && ty.base_normal
        && !ty.wall
        && !ty.gate
        && !ty.naval
        && ((ty.produce_cash_amount > 0 && ty.produce_cash_delay > 0)
            || (ty.capturable && support_benefit(ty, rules)))
}

pub struct IncomePosts {
    pub home: (u16, u16),
    pub sites: Vec<(u16, u16)>,
}

impl IncomePosts {
    pub fn read(
        entities: &EntityStore,
        interner: &StringInterner,
        rules: &RuleSet,
        house: &crate::sim::house_state::HouseState,
    ) -> Option<Self> {
        let owner = house.name();
        let mut sites: Vec<_> = house
            .base_projection()
            .buildings()
            .iter()
            .filter_map(|&id| {
                let (e, hot) = entities.get_with_hot(id)?;
                if e.owner() != owner
                    || !hot.status().is_live_on_map(hot.is_alive())
                    || hot.status().is_dying()
                    || hot.status().is_offline()
                    || hot.status().is_warped_out()
                    || e.temporal().is_warped()
                    || e.in_construction_bstate()
                    || e.building_up(hot.mission())
                    || e.building_down(hot.mission())
                    || hot.mission().queued().known()
                        == Some(crate::sim::mission::MissionType::Selling)
                {
                    return None;
                }
                let ty = interner.object_type_in_category(
                    e.type_ref(),
                    crate::rules::object_type::ObjectCategory::Building,
                    rules,
                )?;
                income_site(ty, rules).then_some((e.position.rx(), e.position.ry()))
            })
            .collect();
        if sites.is_empty() {
            return None;
        }
        let home = crate::sim::ai_tower_caps::industrial_center(entities, interner, rules, owner)
            .or_else(|| {
                [house.base_plan_center(), house.base_origin()]
                    .into_iter()
                    .find(|&at| at != (0, 0))
            })
            .or(house.base_center())?;
        sites.retain(|&at| distance_sq(at, home) > 18 * 18);
        (!sites.is_empty()).then_some(Self { home, sites })
    }

    /// Do not treat the first barracks at the main base as a forward post.
    pub fn serves(&self, building: (u16, u16), site: (u16, u16)) -> bool {
        distance_sq(building, self.home) > 12 * 12 && distance_sq(site, building) <= 8 * 8
    }

    pub fn site_near(&self, building: (u16, u16)) -> Option<(u16, u16)> {
        self.sites
            .iter()
            .copied()
            .filter(|&site| self.serves(building, site))
            .min_by_key(|&site| (distance_sq(building, site), site))
    }
}

// A matching zone several cells away could be across a narrow channel.
// Require reachable ground beside the actual footprint.
pub fn factory_exit_reaches(
    ty: &ObjectType,
    origin: (u16, u16),
    map: &crate::sim::pathfinding::zone::ZoneMap,
    component: crate::sim::pathfinding::zone::ZoneId,
) -> bool {
    let shape = &ty.foundation;
    shape.valid()
        && shape.cell_offsets().any(|(x, y)| {
            [(0, 1), (1, 0), (0, -1), (-1, 0)]
                .into_iter()
                .any(|(dx, dy)| {
                    let (Some(a), Some(b)) = (x.checked_add(dx), y.checked_add(dy)) else {
                        return false;
                    };
                    let (Some(rx), Some(ry)) = (
                        origin.0.checked_add_signed(a),
                        origin.1.checked_add_signed(b),
                    ) else {
                        return false;
                    };
                    !shape.contains_cell_offset((a, b))
                        && map.zone_at(
                            rx,
                            ry,
                            crate::sim::movement::locomotor::MovementLayer::Ground,
                        ) == component
                })
        })
}

/// The post must have a way out on the derrick's own side of the shore.
/// Its occupied origin may need the first adjoining infantry cell.
pub fn income_post_access(
    map: &crate::sim::pathfinding::zone::ZoneMap,
    site: (u16, u16),
) -> Option<crate::sim::pathfinding::zone::ZoneId> {
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::pathfinding::zone::ZONE_INVALID;
    [
        (0, 0),
        (-1, -1),
        (0, -1),
        (1, -1),
        (-1, 0),
        (1, 0),
        (-1, 1),
        (0, 1),
        (1, 1),
    ]
    .into_iter()
    .filter_map(|(dx, dy)| {
        Some(map.zone_at(
            site.0.checked_add_signed(dx)?,
            site.1.checked_add_signed(dy)?,
            MovementLayer::Ground,
        ))
    })
    .find(|&id| id != ZONE_INVALID)
}

/// Only a fixed land refinery can wait for a new construction yard.
pub fn stationary_refinery(ty: &ObjectType) -> bool {
    ty.category == crate::rules::object_type::ObjectCategory::Building
        && ty.refinery
        && !ty.naval
        && ty.undeploys_into.is_none()
}

/// Whether `building` counts as a refinery in VERA AI rules.
#[inline]
pub fn is_refinery(rules: &RuleSet, building: &ObjectType) -> bool {
    building.refinery || rules.build_refinery_types.contains(&building.id)
}

/// `house`'s fire in percent of a house whose `Firepower=` and `ROF=` are 1:
/// its damage (`HouseClass+0x188`) over the delay between its shots
/// (`+0x1A8`), as its difficulty and country set them. 100 for a value
/// that cannot scale a shot.
pub fn house_fire_percent(house: &crate::sim::house_state::HouseState) -> i64 {
    let firepower = f64::from_bits(house.firepower_bias().bits());
    let rof = f64::from_bits(house.rof_bias().bits());
    if !(firepower.is_finite() && rof.is_finite() && rof > 0.0 && firepower >= 0.0) {
        return 100;
    }
    ((100.0 * firepower / rof).round() as i64).clamp(1, 10_000)
}

/// Best unserved ore value at an admissible refinery site for `owner`, at
/// least `min_value` (`crate::sim::ai_base_building::refinery_ore_site_and_value`).
pub fn refinery_field_best_value(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    building: &ObjectType,
    min_value: i64,
) -> Option<i64> {
    refinery_field_site(sim, rules, owner, building, min_value, None)
}

/// Only a field inside the refinery planner's actual harvest circle
/// is served. The wider MCV search radius does not extend this circle.
pub fn refinery_serves_ore(centers: &[(u16, u16)], ore: (u16, u16)) -> bool {
    let radius = i64::from(crate::sim::ai_ore_sites::ORE_RADIUS);
    centers.iter().any(|&(x, y)| {
        let dx = i64::from(x) - i64::from(ore.0);
        let dy = i64::from(y) - i64::from(ore.1);
        dx * dx + dy * dy <= radius * radius
    })
}

/// Optionally report legal centers for the ore expansion planner.
pub fn refinery_field_site(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    building: &ObjectType,
    min_value: i64,
    field_centers: Option<&mut Vec<(u16, u16)>>,
) -> Option<i64> {
    refinery_field_near(sim, rules, owner, building, min_value, field_centers, None)
}

/// Use the same search radius and legal placement checks as the reserved product.
pub fn refinery_field_near(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    building: &ObjectType,
    min_value: i64,
    field_centers: Option<&mut Vec<(u16, u16)>>,
    goal: Option<(u16, u16)>,
) -> Option<i64> {
    crate::sim::ai_base_building::refinery_ore_site_and_value(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        goal,
        &sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.house_alliances,
        &sim.houses,
        &sim.map,
        rules,
        owner,
        building,
        min_value,
        field_centers,
    )
    .map(|(_, value)| value)
}

/// The same per-type delay the locomotor uses when choosing a landing.
pub fn warp_frames(unit: &ObjectType, rules: &RuleSet, cells: i32) -> u32 {
    crate::sim::movement::teleport_movement::ChronoDelay::for_object(unit, rules)
        .ticks(cells.saturating_mul(256))
}

/// A fixed aim is worth dodging only while the unit is inside its blast.
pub fn aimed_blast(sim: &Simulation, rules: &RuleSet, unit: u64, at: (u16, u16)) -> i32 {
    use crate::sim::projectile::ProjectileTarget;
    sim.projectiles()
        .iter()
        .filter_map(|(&id, shell)| {
            if shell.target() != ProjectileTarget::Entity(unit)
                || shell.tracks_target()
                || shell.guidance().is_some()
                || sim.projectiles().is_detonating(id)
                || !sim.in_logic_vector(id)
            {
                return None;
            }
            let payload = shell.payload();
            let kind = sim
                .interner()
                .projectile_type(payload.projectile_type()?, rules)?;
            if kind.inviso || payload.area_damage() <= 0 {
                return None;
            }
            let wh = sim.interner().warhead_type(payload.warhead, rules)?;
            let hit = shell.launch_target();
            let dx = i64::from(hit.x) / 256 - i64::from(at.0);
            let dy = i64::from(hit.y) / 256 - i64::from(at.1);
            let radius = (wh.cell_spread_f64.ceil() as i32).clamp(0, 16) + 1;
            (dx * dx + dy * dy <= i64::from(radius).pow(2)).then_some(radius)
        })
        .max()
        .unwrap_or(0)
}

/// Query the actual link and attached charge before issuing an attack.
pub fn can_link(sim: &Simulation, rules: &RuleSet, controller: u64, victim: u64) -> bool {
    crate::sim::capture_manager::can_capture(
        sim.entities(),
        sim.interner(),
        sim.session().binary_frame(),
        controller,
        victim,
        rules,
    )
}

pub fn has_charge(sim: &Simulation, target: u64) -> bool {
    sim.bombs.record(target).is_some()
}

/// Keep the same role check in the plan and in the live factory chooser.
pub fn lab_infantry(rules: &RuleSet, unit: &ObjectType) -> bool {
    unit.category == crate::rules::object_type::ObjectCategory::Infantry
        && (unit.requires_stolen_allied_tech
            || unit.requires_stolen_soviet_tech
            || unit.requires_stolen_third_tech
            || (rules.ares_form()
                && unit.techno_combat().prerequisites().required_stolen_techs() != 0))
}

/// A pair of teleporting raiders per unlocked type. The normal build check
/// still owns prerequisites, national restrictions and any tighter limit.
pub fn raider_room(
    rules: &RuleSet,
    house: &crate::sim::house_state::HouseState,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    unit: &ObjectType,
) -> bool {
    if !lab_infantry(rules, unit)
        || unit.locomotor != crate::rules::locomotor_type::LocomotorKind::Teleport
    {
        return true;
    }
    let Some(id) = interner.get(&unit.id) else {
        return false;
    };
    let held = house.tracking().owned_count(unit.category.into(), id);
    let pending = production.count_total(
        house.name(),
        crate::sim::production::category_for_object(unit),
        id,
    );
    if held >= 2 || pending >= 2 {
        return false;
    }
    // Two cloning vats turn one order into three. The first is still worth
    // it: without it the stolen technology would stay unused.
    if held == 0 && pending == 0 {
        return true;
    }
    // Count expected copies before ordering. Ares may disable cloning or
    // substitute a different product, so only count matching sources.
    let ext = unit.ares_production();
    let same = !rules.ares_form()
        || (ext.cloneable()
            && ext.cloned_as().is_none_or(|t| {
                t.category == unit.category && t.id.eq_ignore_ascii_case(&unit.id)
            }));
    let vats = house.base_projection().buildings().iter().filter(|&&id| {
        let Some(source) = entities
            .get(id)
            .and_then(|e| interner.object_type(e.type_ref(), rules))
        else {
            return false;
        };
        if rules.ares_form() && !ext.cloned_at().is_empty() {
            ext.cloned_at()
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&source.id))
        } else {
            source.cloning
        }
    });
    let batch = 1 + if same { vats.take(2).count() as i32 } else { 0 };
    held + (pending + 1) * batch <= 2
}

/// Ownership includes units aboard transports. A pending order can
/// precede the first tracked unit, including in a parallel factory.
pub fn owns_or_ordered(
    house: &crate::sim::house_state::HouseState,
    production: &ProductionState,
    unit: &ObjectType,
    type_id: InternedId,
) -> bool {
    house.tracking().owned_count(unit.category.into(), type_id) > 0
        || production
            .factories()
            .holders_insertion_ordered()
            .any(|(_, factory)| {
                factory.owner() == house.name()
                    && factory.category().object_category() == unit.category
                    && (factory.object().is_some_and(|u| u.type_id == type_id)
                        || factory.queue().iter().any(|u| u.type_id == type_id))
            })
}

/// Test a recruit's ordinary primary shot against each current contact.
/// Keep individual immunities and capture capacity with the combat rules.
pub fn specialist_target_check<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    owner: InternedId,
    unit: &'a ObjectType,
    weapon: &'a crate::rules::weapon_type::WeaponType,
) -> Option<impl Fn(u64) -> bool + 'a> {
    use crate::sim::capture_manager::{
        CaptureControllerFacts, CaptureVictimFacts, can_capture_facts,
    };
    use crate::sim::combat::damage;
    use crate::sim::ext_modules::modifiers::Immunity;
    let warhead = rules.weapon_warhead(weapon)?;
    let controller = if warhead.mind_control {
        Some(CaptureControllerFacts::new_multi(owner, unit, rules)?)
    } else {
        None
    };
    let frame = sim.session().binary_frame();
    let house = sim.houses().get(&owner)?;
    let shot = damage::attacker::fire_damage(
        weapon.damage,
        weapon.is_sonic || weapon.use_fire_particles,
        &damage::attacker::FireDamageStages {
            house_firepower: house.firepower_bias(),
            unit_firepower: crate::util::native_x87::NativeF64Bits::ONE,
            rank_firepower: None,
            occupied: None,
            bunkered: None,
            open_topped: None,
            open_topped_phobos: None,
            open_topped_phobos_has_transporter: false,
            ae_firepower: 1.0,
        },
    );
    Some(move |id| {
        let Some((target, hot)) = sim.entities().get_with_hot(id) else {
            return false;
        };
        if !hot.status().is_live_on_map(hot.is_alive())
            || hot.status().is_dying()
            || hot.status().is_warped_out()
            || !target.module_targetable()
        {
            return false;
        }
        let Some(ty) = sim.interner().object_type(target.type_ref(), rules) else {
            return false;
        };
        let interaction = warhead.interaction(ty.armor_id());
        if !interaction.can_fire()
            || !interaction.can_passively_acquire()
            || f64::from_bits(interaction.multiplier().bits()) <= 0.0
        {
            return false;
        }
        if let Some(manager) = controller {
            return can_capture_facts(
                manager,
                CaptureVictimFacts::of(
                    target,
                    hot.mission(),
                    ty,
                    frame,
                    rules.ares_form(),
                    sim.entities().invulnerability(id),
                ),
            );
        }
        if ty.immune || target.effect_unkillable() || shot <= 0 {
            return false;
        }
        if warhead.radiation || warhead.poison || warhead.psychic_damage {
            let flags = target.immunity_flags(ty, rules);
            let immune = |kind: Immunity| flags & (1_i64 << (kind as u32)) != 0;
            if (warhead.radiation && immune(Immunity::Radiation))
                || (warhead.poison && immune(Immunity::Poison))
                || (warhead.psychic_damage && immune(Immunity::Psychic))
            {
                return false;
            }
        }
        let divisors = crate::sim::combat::receiver_divisors(
            target,
            Some(ty),
            rules,
            sim.interner(),
            sim.houses(),
            target.phobos_armor_multiplier(),
        );
        let mut damage = damage::receive::defence_divides(shot, &divisors);
        if rules.ares() {
            if let Some(settings) = warhead.ares_rules()
                && !settings.can_affect_house(
                    true,
                    owner == target.owner(),
                    sim.house_alliances()
                        .is_allied(sim.interner(), owner, target.owner()),
                    warhead.affects_allies,
                )
            {
                return false;
            }
            // Only the marksman branch reaches this check. As in combat,
            // relative infantry damage replaces the packet before Verses.
            if let Some(relative) = warhead.ares_combat().and_then(|combat| {
                combat.relative_damage(
                    Some(crate::rules::ares_warhead::RelativeDamageKind::Infantry),
                    hot.health().current(),
                    Some(ty.strength),
                )
            }) {
                damage = relative;
            }
        }
        damage::kernel::apply_warhead_damage(
            damage,
            warhead.cell_spread_f64,
            warhead.percent_at_max_f64,
            interaction.multiplier(),
            0,
            sim.session().no_damage(),
            rules.combat_damage.max_damage,
        ) >= ty.strength
    })
}

/// Only budget a new field after earlier generator orders have left the queue.
pub fn gap_order_pending(
    house: &crate::sim::house_state::HouseState,
    production: &ProductionState,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    building_order_pending(house, production, interner, rules, owner, |ty| {
        ty.gap_generator
    })
}

/// Include both the AI's next purchases and the orders already at the yard.
pub fn building_order_pending(
    house: &crate::sim::house_state::HouseState,
    production: &ProductionState,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    matches: impl Fn(&ObjectType) -> bool,
) -> bool {
    let plan = house.ai_production();
    std::iter::once(plan.building_choice())
        .chain(plan.queued_buildings().iter().copied())
        .any(|index| rules.building_type_at(index).is_some_and(&matches))
        || production
            .factories()
            .holders_insertion_ordered()
            .any(|(_, f)| {
                f.owner() == owner
                    && f.category().object_category()
                        == crate::rules::object_type::ObjectCategory::Building
                    && f.object()
                        .map(|o| o.type_id)
                        .into_iter()
                        .chain(f.queue().iter().map(|q| q.type_id))
                        .any(|id| {
                            interner
                                .object_type_in_category(
                                    id,
                                    crate::rules::object_type::ObjectCategory::Building,
                                    rules,
                                )
                                .is_some_and(&matches)
                        })
            })
}

pub fn gap_budget(
    grid: &crate::sim::power_system::PowerState,
    frame: u32,
    money: i32,
    cost: i32,
    power: i32,
) -> bool {
    let (out, used) = grid.effective_totals();
    !grid.has_drained_power_source()
        && grid.blackout_remaining(frame) <= 0
        && i64::from(money) - i64::from(cost.max(0)) >= 2500
        && i64::from(out) - i64::from(used) + i64::from(power) >= 100
}

impl Simulation {
    /// Planning and placement use the same search against current terrain.
    pub fn gap_site(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        ty: &ObjectType,
    ) -> Option<(i16, i16)> {
        crate::sim::ai_base_building::gap_site(
            &self.open_site_test(rules, owner, ty)?,
            &self.power_states,
            &self.ext_modules,
        )
    }
}

/// Rank only products this lab could unlock at a factory we actually own.
/// Let CanBuild check ownership, scenario bans, limits and prerequisites.
pub fn lab_products<'a>(
    sim: &'a Simulation,
    rules: &'a RuleSet,
    owner: InternedId,
    side: i32,
) -> impl Iterator<Item = &'a ObjectType> {
    let us = sim.houses().get(&owner);
    let roster = PlayerBuildRoster::of(sim, rules, owner);
    rules
        .type_array_ids(crate::rules::object_type::ObjectCategory::Infantry)
        .iter()
        .filter_map(|name| {
            rules.object_in_category(crate::rules::object_type::ObjectCategory::Infantry, name)
        })
        .filter(move |unit| {
            if !us.is_some_and(|h| h.lab_completes_tech(side, unit))
                || roster.can_build(sim, rules, unit)
            {
                return false;
            }
            // All stolen prerequisites would be met. Keep the other gates.
            let mut projected = (*unit).clone();
            projected.requires_stolen_allied_tech = false;
            projected.requires_stolen_soviet_tech = false;
            projected.requires_stolen_third_tech = false;
            roster.can_build(sim, rules, &projected)
        })
}

/// Pre-collected factory roster for one house, reused across repeated
/// [`player_can_build_with_roster`] checks within a commander think.
pub struct PlayerBuildRoster<'a> {
    owner: InternedId,
    player_rules: bool,
    roster: Option<crate::sim::production::FactoryRoster<'a>>,
}

impl<'a> PlayerBuildRoster<'a> {
    pub fn of(sim: &'a Simulation, rules: &'a RuleSet, owner: InternedId) -> Self {
        let player_rules = sim
            .houses()
            .get(&owner)
            .is_some_and(|house| house.commander_uses_player_rules(sim.session().rule_policy()));
        let roster = crate::sim::production::FactoryRoster::of(
            sim.entities(),
            sim.interner(),
            sim.houses(),
            rules,
            owner,
        );
        Self {
            owner,
            player_rules,
            roster,
        }
    }

    /// Can missing buildings alone unlock this product? Check the same
    /// tech, ownership, room bans, limits and live producer as a new order.
    pub fn prerequisites_can_unlock(
        &self,
        sim: &Simulation,
        rules: &RuleSet,
        object: &ObjectType,
    ) -> bool {
        use crate::sim::production::{self, CanBuild, RequirementStatus};
        let (Some(roster), Some(house)) = (self.roster.as_ref(), sim.houses().get(&self.owner))
        else {
            return false;
        };
        if production::requirements_met(
            sim.entities(),
            sim.interner(),
            sim.type_tech_levels(),
            sim.session(),
            sim.debug_tools(),
            sim.houses(),
            rules,
            self.owner,
            house,
            object,
        ) != RequirementStatus::Complete
        {
            return false;
        }
        // With the other requirements checked, ask for just the limit
        // and bans. The commander is still planning the prerequisites.
        production::can_build(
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
            self.owner,
            object,
            true,
            false,
        ) == CanBuild::Yes
            && production::find_factory_among(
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
                self.owner,
                roster,
                object,
                false,
                true,
                false,
            )
            .is_some()
    }

    pub fn can_build(&self, sim: &Simulation, rules: &RuleSet, object: &ObjectType) -> bool {
        let Some(roster) = self.roster.as_ref() else {
            return false;
        };
        if self.player_rules {
            return crate::sim::production::player_factory_for_new_order_among(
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
                self.owner,
                roster,
                object,
            )
            .is_some();
        }
        buildable_by_player(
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
            self.owner,
            object,
        ) && crate::sim::production::find_factory_among(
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
            self.owner,
            roster,
            object,
            false,
            false,
            false,
        )
        .is_some()
    }
}

/// VERA improvement (docs/en/vera-ai.md, `RefineriesPerField=`): whether a
/// refinery of type `building` that `owner` builds would go by ore worth at
/// least `min_value` that no refinery of it serves yet
/// ([`crate::sim::ai_base_building::refinery_ore_site`]). `false` for a house
/// without `RefineryAtOre=`.
pub fn refinery_field_open(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    building: &ObjectType,
    min_value: i64,
) -> bool {
    refinery_field_best_value(sim, rules, owner, building, min_value).is_some()
}

/// A player-rules commander needs an online producer and permission to start
/// another copy. Historical commanders keep their recorded prerequisite and
/// factory checks, including the sidebar's treatment of a type at its limit.
#[allow(
    clippy::too_many_arguments,
    reason = "narrow owner inputs matching production::player_factory_for_new_order"
)]
pub fn player_can_build(
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    production: &ProductionState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    triggers: &TriggerRuntime,
    ext_modules: &ExtModules,
    rules: &RuleSet,
    owner: InternedId,
    object: &ObjectType,
) -> bool {
    if houses
        .get(&owner)
        .is_some_and(|house| house.commander_uses_player_rules(session.rule_policy()))
    {
        return crate::sim::production::player_factory_for_new_order(
            entities,
            interner,
            type_tech_levels,
            production,
            session,
            debug_tools,
            houses,
            triggers,
            ext_modules,
            rules,
            owner,
            object,
        )
        .is_some();
    }
    buildable_by_player(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        object,
    ) && find_factory(
        entities,
        interner,
        type_tech_levels,
        production,
        session,
        debug_tools,
        houses,
        triggers,
        ext_modules,
        rules,
        owner,
        object,
        false,
        false,
        false,
    )
    .is_some()
}

/// Whether a legal yard reaches a useful sea without a friendly yard.
pub fn additional_sea(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
) -> Option<bool> {
    let test = sim.open_site_test(rules, owner, ty)?;
    let memory = test.houses.get(&owner)?.vera_commander().map(|c| &c.memory);
    crate::sim::ai_base_building::shore_yard_site(&test, false, memory).map(|(_, useful)| useful)
}

/// Where a Construction Yard of `owner` would place a Naval Yard now
/// (`HouseClass__AI_FindBasePlacement @ 0x005060B0`, naval branch).
pub fn naval_base_placement(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> Option<(u16, u16)> {
    crate::sim::naval_base_placement::find_naval_base_placement(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        rules,
        owner,
    )
}

/// The cell nearest `seed` where a floating object of `width` by `height`
/// cells fits: the engine's plain nearby-cell search (bridges allowed, no
/// occupancy test, no target cell) for `SpeedType::Float` in
/// `MovementZone::Normal`.
pub fn nearby_floating_cell(
    sim: &Simulation,
    seed: (i32, i32),
    width: i32,
    height: i32,
) -> Option<(u16, u16)> {
    crate::sim::find_nearby_cell::nearby_passable_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.zone_grid.as_ref(),
        sim.map.path_grid.as_deref(),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Float,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::new(width, height),
        ),
    )
}

/// `owner`'s building standing on base plan `node`: one of the node's type
/// whose top-left cell is the node's (`BaseClass @ 0x0042E820`).
pub fn base_node_building(sim: &Simulation, owner: InternedId, node: &BasePlanNode) -> Option<u64> {
    crate::sim::ai_base_building::node_building(&sim.substrate, owner, node)
}

impl Simulation {
    /// The commanders' profile cache, kept between thinks.
    pub fn commander_profiles_mut(&mut self) -> &mut CommanderProfilesSlot {
        &mut self.commander_profiles
    }

    /// `owner`'s saved VERA AI commander state, which the commander updates
    /// after a think; `None` for a house that does not play VERA AI.
    pub fn vera_commander_mut(
        &mut self,
        owner: InternedId,
    ) -> Option<&mut crate::sim::commander_state::CommanderState> {
        self.houses.get_mut(&owner)?.vera_commander_mut()
    }

    /// The VERA commander's dice for one think: one draw of the scenario
    /// random stream (`ScenarioClass::Random`), which the AI's choices share
    /// with the triggers. The commander is the only other crate that draws
    /// from it.
    pub fn draw_commander_dice_seed(&mut self) -> u32 {
        self.scenario_rng.next_u32()
    }

    /// VERA AI's commander lets `owner` choose naval buildings again, once
    /// a Construction Yard can place a Naval Yard.
    pub fn allow_naval_production(&mut self, owner: InternedId) {
        if let Some(house) = self.houses.get_mut(&owner) {
            self.computer_inputs.record_naval(owner);
            house.ai_production_mut().allow_naval();
        }
    }

    /// VERA AI's commander gives `owner`'s unbuilt base plan nodes of the
    /// types `wanted` admits whose sites failed `tries` times or more
    /// another try: they start counting again.
    pub fn forgive_failed_base_sites(
        &mut self,
        owner: InternedId,
        tries: i32,
        wanted: impl Fn(i32) -> bool,
    ) {
        if let Some(house) = self.houses.get_mut(&owner) {
            if self.computer_inputs.capturing() {
                let mut types = Vec::new();
                house.base_plan_mut().forgive_failed_sites(tries, |ty| {
                    if wanted(ty) {
                        types.push(ty);
                        true
                    } else {
                        false
                    }
                });
                self.computer_inputs.record_retry(owner, tries, types);
            } else {
                house.base_plan_mut().forgive_failed_sites(tries, wanted);
            }
        }
    }

    /// VERA AI's commander has `owner`'s base plan build BuildingType
    /// `wanted` next: the first node of that type not standing, at or after
    /// the first open node (neither filled nor standing), moves to that open
    /// node's place, or a new node goes there. Nothing changes without an
    /// open node.
    pub fn bring_base_building_forward(&mut self, owner: InternedId, wanted: i32) {
        let view: &Simulation = self;
        let Some(house) = view.houses.get(&owner) else {
            return;
        };
        let stands = |node: &BasePlanNode| base_node_building(view, owner, node).is_some();
        let nodes = house.base_plan().nodes();
        let Some(open) = nodes.iter().position(|node| !node.filled && !stands(node)) else {
            return;
        };
        let at = nodes
            .iter()
            .enumerate()
            .skip(open)
            .find(|(_, node)| node.type_or_control == wanted && !stands(node))
            .map(|(index, _)| index);
        if at == Some(open) {
            return;
        }
        let Some(house) = self.houses.get_mut(&owner) else {
            return;
        };
        self.computer_inputs.record_priority(owner, wanted);
        match at {
            Some(at) => house.base_plan_mut().move_ahead(at, open),
            None => house.base_plan_mut().insert(
                open,
                BasePlanNode {
                    type_or_control: wanted,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                },
            ),
        }
    }
}

/// Whether one of the commander's own structures counts for Short Game.
pub fn sustains_base(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    sim.entities().get(id).is_some_and(|entity| {
        entity.category().is_structure() && entity.tracking_facts().sustains_base(rules.ares_form())
    })
}

/// Whether `entity` deploys where it stands, as a simple deployer.
pub fn deploys_in_place(sim: &Simulation, entity: &GameEntity, rules: &RuleSet) -> bool {
    crate::sim::unit_simple_deploy::is_simple_deployer(&sim.interner, entity, rules)
}

/// An occupied `building`'s weapon reach in cells: half its foundation's
/// shorter side plus `[CombatDamage] OccupyWeaponRange=`, or under Red
/// Alert 2 rules, which have no such key, its Primary weapon's Range.
pub fn occupied_reach_cells(building: &ObjectType, rules: &RuleSet) -> i32 {
    crate::sim::combat::combat_weapon::occupied_reach_cells(building, rules)
}

/// Whether `infantry_id` may enter `building_id` as an occupant
/// (`BuildingClass::CanBeOccupiedBy`).
pub fn occupant_can_enter(
    sim: &Simulation,
    rules: &RuleSet,
    building_id: u64,
    infantry_id: u64,
) -> bool {
    crate::sim::passenger::building_can_be_occupied_by(
        sim.playfield_bounds(),
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.house_alliances,
        &sim.houses,
        sim.map.resolved_terrain.as_ref(),
        rules,
        building_id,
        infantry_id,
    )
}

/// Whether map building `building` of type `object` passes between the
/// civilian house and its first occupant's house.
pub fn garrison_passes_ownership(
    sim: &Simulation,
    building: &GameEntity,
    object: &ObjectType,
) -> bool {
    crate::sim::passenger::uses_civilian_garrison_ownership(&sim.type_tech_levels, building, object)
}

/// The match's civilian-side house: the first house, in house order, whose
/// country is of the `Civilian` side.
pub fn civilian_house(sim: &Simulation, rules: &RuleSet) -> Option<InternedId> {
    crate::sim::world::civilian_side_house(&sim.interner, &sim.houses, rules)
}

/// Classify a contact once before distributing the survey or loss report.
/// Only concealed contacts need the individual observer's detection.
pub fn needs_identification(
    entity: &GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    invisible: bool,
) -> bool {
    invisible || cloak.is_some() || entity.active_disguise().is_some()
}

pub fn identified_by(
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    entity: &GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    rules: &RuleSet,
    viewer: InternedId,
) -> bool {
    crate::sim::world::object_visible_on_known_cell(
        interner, session, fog, alliances, entity, cloak, rules, viewer,
    ) && !entity.is_disguised_to(viewer, Some(fog), Some(alliances), interner)
}

/// Whether object `id` belongs to a team (`FootClass+0x5D4`).
pub fn in_team(sim: &Simulation, id: u64) -> bool {
    sim.team_script_vm.team_of(id).is_some()
}

/// Whether infantry `entity` is playing its deploy action (`DO_DEPLOY`).
pub fn infantry_deploying(entity: &GameEntity) -> bool {
    entity
        .mission_leaf
        .as_infantry()
        .is_some_and(|leaf| leaf.doing() == crate::sim::movement::infantry_action::DO_DEPLOY)
}

/// Commanders observe terminal enemy losses across the map. A hidden or
/// disguised unit still needs detection. Sales, conversions and temporary
/// changes of allegiance are not losses.
#[allow(clippy::too_many_arguments)]
pub(crate) fn report_enemy_loss(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    houses: &mut Houses,
    rules: &RuleSet,
    id: u64,
) {
    if !houses.values().any(|house| house.plays_commander()) {
        return;
    }
    let Some((victim, status)) = entities.get_with_status(id) else {
        return;
    };
    let building = victim.category().is_structure();
    if status.in_limbo()
        || victim.tracking_facts().dont_score()
        || (building && victim.building_loss_index() == -1)
        || houses
            .get(&victim.owner())
            .is_none_or(|house| house.multiplay_passive())
    {
        return;
    }
    let Some(ty) = interner.object_type(victim.type_ref(), rules) else {
        return;
    };
    if ty.insignificant || ty.wall || ty.cost <= 0 {
        return;
    }
    let cell = (victim.position.rx(), victim.position.ry());
    let cost = i64::from(ty.cost);
    let check = needs_identification(
        victim,
        entities.cloak(id),
        ty.invisible || (building && ty.invisible_in_game),
    );
    for (&owner, house) in houses.iter_mut() {
        if !house.plays_commander()
            || house.is_defeated()
            || alliances.is_allied(interner, owner, victim.owner())
            || (check
                && !identified_by(
                    interner,
                    session,
                    fog,
                    alliances,
                    victim,
                    entities.cloak(id),
                    rules,
                    owner,
                ))
        {
            continue;
        }
        let Some(commander) = house.vera_commander_mut() else {
            continue;
        };
        commander.memory.objects.remove(&id);
        commander.memory.destroyed += cost;
        if !building {
            commander.memory.destroyed_units += cost;
        }
        let army = &mut commander.army;
        if army.mode != Mode::Advance {
            continue;
        }
        let (mut sx, mut sy, mut count) = (0i64, 0i64, 0i64);
        for &member in &army.wave {
            if let Some((unit, core)) = entities.get_with_core(member)
                && core.is_alive()
                && !core.status().in_limbo()
                && unit.owner() == owner
            {
                sx += i64::from(unit.position.rx());
                sy += i64::from(unit.position.ry());
                count += 1;
            }
        }
        if count > 0 {
            let center = ((sx / count) as u16, (sy / count) as u16);
            if distance_sq(cell, center) <= PROGRESS_CELLS * PROGRESS_CELLS {
                army.progress_frame = session.battle_frame();
                army.progress_destroyed = commander.memory.destroyed;
            }
        }
    }
}

/// Setups and readings the commander's tests use; sim keeps the routines
/// behind them crate-private in other builds.
#[cfg(any(test, feature = "test-support"))]
pub mod fixtures {
    use crate::rules::object_type::ObjectType;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::{KillCallback, KillSource};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::intern::InternedId;
    use crate::sim::superweapon::SuperWeaponInstance;
    use crate::sim::world::{FrameEffects, Simulation, UninitContext};

    /// Infantry's deploy action (`DO_DEPLOY`).
    pub const DO_DEPLOY: i32 = crate::sim::movement::infantry_action::DO_DEPLOY;
    /// Infantry's deployed action (`DO_DEPLOYED`).
    pub const DO_DEPLOYED: i32 = crate::sim::movement::infantry_action::DO_DEPLOYED;

    /// Records `victim`'s kill as the warhead kill path does.
    pub fn record_kill(
        sim: &mut Simulation,
        victim: u64,
        source: KillSource,
        callback: KillCallback,
        lethal_warhead: i32,
        context: UninitContext<'_>,
    ) {
        let callback = match callback {
            KillCallback::Terminal => KillCallback::Settled {
                warhead: lethal_warhead,
            },
            other => other,
        };
        sim.record_the_kill(victim, source, callback, context);
    }

    /// Gives `owner` superweapon `instance` of type `id`.
    pub fn insert_super_weapon(
        sim: &mut Simulation,
        owner: InternedId,
        id: InternedId,
        instance: SuperWeaponInstance,
    ) {
        sim.super_weapons
            .map_mut_for_test()
            .entry(owner)
            .or_default()
            .insert(id, instance);
    }

    /// Runs `owner`'s AI strategy update with no overlay registry.
    pub fn update_strategy(
        sim: &mut Simulation,
        rules: &RuleSet,
        owner: InternedId,
        effects: &mut FrameEffects<'_>,
    ) {
        crate::sim::house_strategy::update_strategy(sim, rules, owner, None, effects);
    }

    /// Where `owner`'s AI would place ordinary building `ty` (`0x00505F80`).
    pub fn base_building_site(
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        ty: &ObjectType,
    ) -> (i16, i16) {
        crate::sim::ai_base_site::find_base_building_site(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.base_reservations,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.map.zone_grid.as_ref(),
            sim.map.path_grid.as_deref(),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            owner,
            ty,
            crate::sim::ai_base_site::SiteKey::Ordinary,
        )
    }

    /// Puts full ore on each of `cells` of a 64-cell arena whose rules carry
    /// [`crate::sim::tiberium::test_support::tiberium_rules_text`], as a
    /// map's ore lies.
    pub fn place_ore(sim: &mut Simulation, cells: impl IntoIterator<Item = (u16, u16)>) {
        for cell in cells {
            crate::sim::tiberium::test_support::place_tiberium_on_map(
                sim,
                cell,
                crate::sim::miner::ResourceType::Ore,
                11,
            );
        }
    }

    /// Sets the house's AI production mode, building choice and naval switch.
    pub fn set_ai_production(
        house: &mut HouseState,
        mode: i32,
        building_choice: i32,
        naval_allowed: bool,
    ) {
        house
            .ai_production_mut()
            .set_for_test(mode, building_choice, naval_allowed);
    }

    pub fn steal_lab(house: &mut HouseState, lab: &ObjectType) {
        house.steal_tech(lab.ai_base_planning_side);
    }

    /// Stops the house choosing naval buildings.
    pub fn forbid_naval(house: &mut HouseState) {
        house.ai_production_mut().forbid_naval();
    }

    /// Sets what the house has spent.
    pub fn set_spent(house: &mut HouseState, spent: i32) {
        house.economy_mut().set_spent_for_test(spent);
    }

    /// Sets the house's base center.
    pub fn set_base_center(house: &mut HouseState, cell: (u16, u16)) {
        house.set_base_center(cell);
    }

    /// Anchors the house's base plan at `cell`.
    pub fn anchor_base_plan(house: &mut HouseState, cell: (u16, u16)) {
        house.anchor_base_plan(cell);
    }

    /// How many of `owner`'s superweapons of type `sw` one House AI
    /// superweapon pass (`AI_TryFireSW`) sends down its tail arm.
    pub fn house_ai_tail_arms(
        sim: &mut Simulation,
        rules: &RuleSet,
        owner: InternedId,
        sw: InternedId,
    ) -> usize {
        use crate::sim::superweapon::ai_fire::{AI_FIRE_LOG, AiFireEvent, try_fire};
        AI_FIRE_LOG.set(Some(Vec::new()));
        try_fire(sim, rules, owner, None, &mut Default::default());
        AI_FIRE_LOG
            .take()
            .unwrap_or_default()
            .into_iter()
            .filter(|event| matches!(event, AiFireEvent::TailArm(_, id) if *id == sw))
            .count()
    }

    /// Puts `node` at `at` in `house`'s base plan.
    pub fn insert_base_plan_node(
        house: &mut HouseState,
        at: usize,
        node: crate::sim::base_plan::BasePlanNode,
    ) {
        house.base_plan_mut().insert(at, node);
    }

    /// Cuts `owner`'s power output for `frames` frames from now, as a Spy
    /// in a power plant does.
    pub fn start_blackout(sim: &mut Simulation, owner: InternedId, frames: i32) {
        let frame = sim.session().binary_frame();
        if let Some(power) = sim.power_states_mut_for_test().get_mut(&owner) {
            power.start_blackout(frame, frames);
        }
    }

    /// Settles whether the house is a passive multiplayer house.
    pub fn resolve_multiplay_passive(
        house: &mut HouseState,
        rules: &RuleSet,
        country: Option<&str>,
    ) {
        house.resolve_multiplay_passive(rules, country);
    }

    /// Keeps the house's team AI on.
    pub fn keep_team_ai(house: &mut HouseState) {
        house.keep_team_ai();
    }

    /// Whether `entity` is in a chrono warp.
    pub fn in_chrono_warp(entity: &GameEntity) -> bool {
        entity.chrono_warp().is_some()
    }

    /// Puts `entity` at world `xy`.
    pub fn put_world_xy(entity: &mut GameEntity, xy: [i32; 2]) {
        entity.position.put_world_xy(xy);
    }

    /// Sells building `entity` without a sale loss.
    pub fn suppress_building_sale_loss(entity: &mut GameEntity) {
        entity.suppress_building_sale_loss();
    }

    /// Asks aircraft `entity` to land for its deploy.
    pub fn request_landing_for_deploy(entity: &mut GameEntity) {
        entity.request_landing_for_deploy();
    }

    /// Clears aircraft `entity`'s landing for a deploy.
    pub fn clear_landing_for_deploy(entity: &mut GameEntity) {
        entity.clear_landing_for_deploy();
    }

    /// Sets unit `entity`'s raw deployed state.
    pub fn set_unit_deployed(entity: &mut GameEntity, raw: u8) {
        entity.mission_leaf.set_unit_deployed(raw);
    }

    /// Puts `entity` inside transport `transport_id`.
    pub fn set_inside_transport(entity: &mut GameEntity, transport_id: u64, open_topped: bool) {
        entity
            .passenger_role_mut()
            .set_inside_transport(transport_id, open_topped);
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;

    #[test]
    fn extended_sight_still_limits_the_players_map() {
        use crate::sim::arena_fixture::{OPEN_PLAYFIELD, clear_ground_ini, rival_arena_with_size};

        let mut rules = RuleSet::from_ini(&clear_ground_ini(
            "[VehicleTypes]\n0=SCOUT\n[SCOUT]\nStrength=100\nSight=30\nSpeed=7\nOwner=Americans\n",
        ))
        .unwrap();
        rules.set_ares_for_test(true);
        let mut sim = rival_arena_with_size(&rules, 7, 128);
        sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 64,
            ..OPEN_PLAYFIELD
        }));
        sim.set_playfield_size_height_for_test(Some(64));
        sim.fog = crate::sim::vision::FogState::new(128, 128);
        let owner = sim.interner.get("Americans").unwrap();
        sim.session.set_current_house_for_test(Some(owner));
        let id = sim
            .spawn_object("SCOUT", "Americans", 63, 63, 0, &rules)
            .unwrap();
        let coverage = &sim.fog.sight_admissions_for_test()[&(id, owner)];
        assert_eq!(coverage.radius, 30);
        assert_eq!(coverage.cells.len(), 2521);
        let cells = [
            ((93, 63), true),
            ((93, 64), true),
            ((94, 63), false),
            ((85, 83), false),
        ];
        for (cell, visible) in cells {
            assert_eq!(coverage.cells.contains(&cell), visible);
            assert_eq!(sim.fog.is_cell_visible(owner, cell.0, cell.1), visible);
        }
    }

    #[test]
    fn vera_and_adaptive_see_remote_losses_through_gaps_but_exclude_allies() {
        use crate::rules::vera_ai::AiProfile;
        use crate::sim::arena_fixture::{clear_ground_ini, rival_arena_with_size};
        use crate::sim::combat::{KillCallback, KillSource};
        use crate::sim::house_state::{HouseDifficulty, HouseState};
        use crate::sim::world::UninitContext;

        let rules = RuleSet::from_ini(&clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n2=Confederation\n3=Africans\n\
         [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
         [Confederation]\nSide=Nod\n[Africans]\nSide=Nod\n\
         [VehicleTypes]\n0=MTNK\n\
         [MTNK]\nStrength=300\nCost=700\nSpeed=7\nSight=8\n\
         Owner=Americans,Russians,Confederation,Africans\n\
         [BuildingTypes]\n0=GAGAP\n\
         [GAGAP]\nStrength=600\nCost=1000\nSight=5\nPower=-100\nOwner=Americans\n\
         GapGenerator=yes\nGapRadiusInCells=8\n",
        ))
        .unwrap();
        let mut sim = rival_arena_with_size(&rules, 73, 64);
        sim.fog = crate::sim::vision::FogState::new(64, 64);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        for name in ["Confederation", "Africans"] {
            let id = sim.interner.intern(name);
            sim.houses
                .register(HouseState::new(id, 1, None, false, 0, 10));
        }
        let [sighted, satellite, blind] =
            ["Russians", "Confederation", "Africans"].map(|name| sim.interner.get(name).unwrap());
        for owner in [sighted, satellite, blind] {
            let house = sim.houses.get_mut(&owner).unwrap();
            house.set_difficulty_for_test(HouseDifficulty::Hard);
            let profile = if owner == blind {
                AiProfile::Adaptive
            } else {
                AiProfile::Vera
            };
            house.play_ai_profile(profile, &rules, 0, 0);
            assert!(house.plays_commander());
        }
        sim.houses
            .get_mut(&satellite)
            .unwrap()
            .set_spy_sat_active_for_test(true);
        // The Russians' tank sees (52, 50) at its Sight='s edge, inside the
        // Americans' gap; (10, 55) is far from it and from the gap.
        let _watcher = sim
            .spawn_object("MTNK", "Russians", 52, 42, 0, &rules)
            .unwrap();
        let _ = sim
            .spawn_object("GAGAP", "Americans", 50, 50, 0, &rules)
            .unwrap();
        let destroyed = |sim: &Simulation| {
            [sighted, satellite, blind].map(|owner| {
                sim.houses[&owner]
                    .vera_commander()
                    .unwrap()
                    .memory
                    .destroyed
            })
        };
        let kill = |sim: &mut Simulation, cell: (u16, u16), frame: u32, cloaked: bool| {
            let tank = sim
                .spawn_object("MTNK", "Americans", cell.0, cell.1, 0, &rules)
                .unwrap();
            if cloaked {
                let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(frame as i32);
                cloak.set_state_for_test(2);
                sim.entities_mut_for_test()
                    .install_cloak_record(tank, cloak);
            }
            sim.session.set_binary_frame_for_test(frame);
            sim.record_the_kill(
                tank,
                KillSource::Techno(None),
                KillCallback::Settled { warhead: -1 },
                UninitContext::new(&rules),
            );
            sim.substrate.entities.remove(tank);
        };

        kill(&mut sim, (52, 50), 100, false);
        assert_eq!(destroyed(&sim), [700; 3]);
        sim.session.game_options_mut_for_test().fog_of_war = true;
        kill(&mut sim, (10, 55), 110, false);
        assert_eq!(destroyed(&sim), [1400; 3]);
        sim.install_house_alliances(
            crate::sim::house_diplomacy::HouseAllianceAdmission::Admitted(
                crate::map::houses::HouseAllianceMap::from([(
                    "AFRICANS".to_string(),
                    ["AMERICANS".to_string()].into(),
                )]),
            ),
            &rules,
        );
        assert!(sim.house_alliances.is_allied(
            &sim.interner,
            blind,
            sim.interner.get("Americans").unwrap()
        ));
        kill(&mut sim, (51, 49), 120, false);
        assert_eq!(destroyed(&sim), [2100, 2100, 1400]);
        // A satellite cannot identify a cloaked unit on its own.
        sim.fog.sensors_add_at(sighted, (17, 53), 3);
        assert!(sim.fog.has_sensor_for_house(sighted, 17, 53));
        assert!(!sim.fog.has_sensor_for_house(satellite, 17, 53));
        kill(&mut sim, (17, 53), 130, true);
        assert_eq!(destroyed(&sim), [2800, 2100, 1400]);
    }
}

/// A normal strike cannot hit a vehicle inside its contacted factory.
/// Ares excludes naval yards from this shield.
pub fn strike_sheltered(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    crate::sim::production::unit_war_factory_contact(
        sim.occupancy(),
        sim.entities(),
        sim.interner(),
        id,
        rules,
    )
    .is_some_and(|factory| {
        !rules.ares()
            || !sim
                .entities()
                .get(factory)
                .and_then(|e| sim.interner().object_type(e.type_ref(), rules))
                .is_some_and(|ty| ty.naval)
    })
}

/// Expected income for an eligible neutral after the controller takes ownership.
pub fn neutral_salvage(
    sim: &Simulation,
    rules: &RuleSet,
    controller: u64,
    target: u64,
    building: u64,
) -> Option<i32> {
    let owner = sim.entities().get(controller)?.owner();
    let house = sim.houses().get(&owner)?;
    let b = sim.entities().get(building)?;
    let plant = sim.interner().object_type(b.type_ref(), rules)?;
    let unit = sim.entities().get(target)?;
    let ty = sim.interner().object_type(unit.type_ref(), rules)?;
    let infantry = unit.category() == crate::map::entities::EntityCategory::Infantry;
    if b.owner() != owner
        || !crate::sim::capture_manager::can_capture(
            sim.entities(),
            sim.interner(),
            sim.session().binary_frame(),
            controller,
            target,
            rules,
        )
    {
        return None;
    }
    if plant.grinding {
        if !crate::sim::building_entry::accepts_grind_type(plant, ty, infantry, true, rules) {
            return None;
        }
    } else if !rules.ra2() || !plant.cloning || !infantry {
        return None;
    }
    let refund = crate::sim::production::type_refund(
        rules,
        ty,
        house,
        &house.cost_factors_for(ty),
        sim.session().rule_policy(),
        false,
    );
    (refund > 0).then_some(refund)
}

/// A positive limit frees distant victims when Phobos is active.
pub fn control_limit(rules: &RuleSet, ty: &ObjectType) -> i32 {
    if rules.phobos() {
        ty.mind_control_range_limit
    } else {
        0
    }
}

pub fn can_pay_for_repair(
    sim: &Simulation,
    rules: &RuleSet,
    unit: u64,
    bay: &crate::rules::object_type::ObjectType,
) -> bool {
    let Some(entity) = sim.entities().get(unit) else {
        return false;
    };
    let Some(ty) = sim.interner().object_type(entity.type_ref(), rules) else {
        return false;
    };
    crate::sim::radio::receive::vehicle_repair_cost(rules, bay, ty).is_some_and(|cost| {
        crate::sim::credit_income::available_money(sim.houses(), entity.owner()) >= cost
    })
}

pub struct FriendlyShot<'a> {
    pub sonic: bool,
    pub raw: i32,
    pub spread_sq: i32,
    warhead: &'a crate::rules::warhead_type::WarheadType,
    pub min_range: i32,
    pub range: i32,
}

impl FriendlyShot<'_> {
    /// Forced fire aims at the cell, not the object. Use the same impact
    /// coordinates and distance cutoff as the ground damage receiver.
    pub fn ground_damage(
        &self,
        sim: &Simulation,
        rules: &RuleSet,
        source: u64,
        id: u64,
    ) -> Option<i32> {
        let (unit, status) = sim.entities().get_with_status(id)?;
        let terrain = sim.map.resolved_terrain.as_ref();
        let aim = crate::sim::projectile::cell_target_coord(
            terrain,
            unit.position.rx(),
            unit.position.ry(),
        );
        let at =
            crate::sim::movement::ground_pose::object_location(unit, status.on_bridge(), terrain);
        let distance =
            crate::util::native_x87::distance_3d_leptons([aim.x, aim.y, aim.z], [at.x, at.y, at.z]);
        let wh = self.warhead;
        let target = sim.interner().object_type(unit.type_ref(), rules)?;
        let shooter = sim.entities().get(source)?;
        if target.immune
            || unit.effect_unkillable()
            || (target.type_immune
                && unit.owner() == shooter.owner()
                && unit.type_ref() == shooter.type_ref())
            || i64::from(distance)
                > crate::sim::combat::cell_spread::splash_threshold_leptons(wh.cell_spread_f64)
        {
            return None;
        }
        // A never-fired weapon need not have an interned warhead yet.
        let amount = crate::sim::combat::damage::kernel::apply_warhead_damage(
            self.raw,
            wh.cell_spread_f64,
            wh.percent_at_max_f64,
            wh.interaction(target.armor_id()).multiplier(),
            distance,
            sim.session().no_damage(),
            rules.combat_damage.max_damage,
        );
        (amount > 0).then_some(amount)
    }
}

/// Use the actual weapon selected for the ground cell. A secondary
/// weapon that can damage the captive might not fire on a cell order.
pub fn friendly_shot<'a>(
    sim: &Simulation,
    rules: &'a RuleSet,
    id: u64,
    cell: (u16, u16),
    armor: usize,
) -> Option<FriendlyShot<'a>> {
    use crate::sim::combat::{TargetKind, combat_weapon};
    let entities = sim.entities();
    let Some(actor) = entities.get(id) else {
        return None;
    };
    let Some(ty) = sim.interner().object_type(actor.type_ref(), rules) else {
        return None;
    };
    let stage = if ty.is_gattling {
        entities.gattling(id).stage()
    } else {
        0
    };
    let facts = combat_weapon::attacker_facts_with_gattling_stage(
        actor,
        entities.mission(id).unwrap_or_default(),
        ty,
        stage,
    );
    let Some((_, Some(selected))) = combat_weapon::select_weapon_against(
        rules,
        actor,
        ty,
        &facts,
        Some(&TargetKind::Cell(cell.0, cell.1)),
        entities,
        &sim.terrain_objects,
        sim.map.overlay_grid.as_ref(),
        sim.session().binary_frame(),
        sim.interner(),
        sim.map.resolved_terrain.as_ref(),
        Some(&sim.house_alliances),
    ) else {
        return None;
    };
    let wh = selected.warhead;
    let w = selected.weapon;
    (w.damage > 0
        && !w.suicide
        && !wh.parasite
        && (ty.ammo <= 0 || actor.ammo_current() > 0)
        && !wh.mind_control
        && wh.affects_owner.unwrap_or(wh.affects_allies)
        && wh.verses_f64.get(armor).is_some_and(|&v| v > 0.0)
        && w.projectile
            .as_deref()
            .and_then(|id| rules.projectile(id))
            .is_none_or(|shot| shot.ag))
    .then(|| FriendlyShot {
        sonic: wh.sonic,
        raw: w.damage,
        warhead: wh,
        spread_sq: {
            let radius = wh.cell_spread_f64.max(0.0);
            (radius * radius).floor() as i32
        },
        min_range: w.minimum_range_leptons,
        range: w.range_leptons,
    })
}

/// Approximate remaining life in frames after a parasite attaches. Use the
/// same elite weapon slot as the bite, excluding naval grapples.
pub fn bite_budget(
    sim: &Simulation,
    rules: &RuleSet,
    host: u64,
    hp: i32,
    armor: usize,
) -> Option<(i32, i32)> {
    let id = sim.entities().parasite(host).eater()?;
    let eater = sim.entities().get(id)?;
    let ty = sim.interner().object_type(eater.type_ref(), rules)?;
    if crate::sim::combat::parasite::owner_uses_grapple(ty) {
        return None;
    }
    let gun = crate::sim::combat::combat_weapon::weapon_for_index(ty, eater.veterancy.rank(), 0)?
        .weapon(rules)?;
    let wh = rules.weapon_warhead(gun)?;
    let bite = (f64::from(gun.damage) * wh.verses_f64.get(armor)?).round() as i32;
    let next = sim
        .entities()
        .parasite(id)
        .class()?
        .frames_until_bite(sim.session().binary_frame());
    (wh.parasite && bite > 0).then(|| {
        (
            next.saturating_add(((hp - 1).max(0) / bite).saturating_mul(gun.rof.max(1))),
            ty.suppression_threshold,
        )
    })
}

/// The engine's preferred adjacent exit before a ground transport turns.
pub fn passenger_exit(sim: &Simulation, id: u64) -> Option<(u16, u16)> {
    crate::sim::transport_unload::pick_exit_octant(
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        sim.entities(),
        sim.interner(),
        &sim.house_alliances,
        sim.map.resolved_terrain.as_ref(),
        sim.session().binary_frame(),
        sim.entities().get(id)?,
    )
    .map(|(exit, _)| exit)
}

pub fn safe_shore_power(rules: &RuleSet, ty: &ObjectType) -> bool {
    !crate::sim::ai_tech_sites::explodes(ty)
        && rules
            .general
            .building_types
            .nod_advanced_power
            .as_deref()
            .is_none_or(|id| !ty.id.eq_ignore_ascii_case(id))
}

/// A safe site with reachable targets. Prefer opening another sea.
pub fn planned_sea(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    capacity: bool,
    memory: &crate::sim::commander_state::Memory,
) -> Option<bool> {
    planned_sea_site(sim, rules, owner, ty, capacity, memory).map(|(_, useful)| useful)
}

/// Keep the chosen coast so the commander can assess that same body of water.
pub fn planned_sea_site(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    capacity: bool,
    memory: &crate::sim::commander_state::Memory,
) -> Option<((i16, i16), bool)> {
    // A running commander job owns the observations until it commits.
    let test = sim.open_site_test(rules, owner, ty)?;
    crate::sim::ai_base_building::shore_yard_site(&test, capacity, Some(memory))
}

/// Classify the live delivery, including a secondary weapon or a modded
/// replacement. The launcher may no longer exist at this point.
#[derive(Clone, Copy)]
pub enum ImpactProfile {
    Nuclear,
    Rocket { frames: i32 },
    Falling { frames: i32 },
    Shell { frames: i32, snap: i32 },
}

impl ImpactProfile {
    fn flight(rules: &RuleSet, bullet: &crate::sim::projectile::Projectile) -> Option<Self> {
        let c = bullet.collision();
        if bullet.tracks_target()
            || bullet.guidance().is_some()
            || c.airburst
            || c.flak_scatter
            || c.inaccurate
            || c.anti_air
            || bullet.awaiting_anim()
        {
            return None;
        }
        let from = bullet.position();
        let to = bullet.launch_target();
        let v = bullet.velocity();
        if matches!(
            bullet.trajectory(),
            crate::sim::projectile::ProjectileTrajectory::Vertical { .. }
        ) {
            return bullet
                .vertical_descent(to.z)
                .map(|frames| Self::Falling { frames });
        }
        if c.dropping {
            let fall = -f64::from_bits(v.z.bits());
            if !(fall > 0.0) || from.z <= to.z {
                return None;
            }
            // The accelerating bomb arrives no later than this estimate.
            let g = crate::sim::projectile::projectile_gravity(
                rules.general.gravity,
                c.gravity(),
                c.floater,
            );
            let gravity = f64::from_bits(g.bits()).max(0.0);
            let height = f64::from(from.z) - f64::from(to.z);
            let frames =
                (2.0 * height / (fall + (fall * fall + 2.0 * gravity * height).sqrt())) as i32;
            return Some(Self::Falling { frames });
        }
        if !c.arcing
            && !matches!(
                bullet.trajectory(),
                crate::sim::projectile::ProjectileTrajectory::Ballistic
            )
        {
            return None;
        }
        let (vx, vy) = (f64::from_bits(v.x.bits()), f64::from_bits(v.y.bits()));
        let dx = f64::from(to.x) - f64::from(from.x);
        let dy = f64::from(to.y) - f64::from(from.y);
        let frames = ((dx * vx + dy * vy) / (vx * vx + vy * vy)) as i32;
        // A proximity fuse can snap unconditionally to the live target.
        // Near-target rounds also snap within three times the base radius.
        let snap = if bullet.target().object_id().is_some() {
            if bullet.ranged_fuse() {
                return None;
            }
            (crate::sim::projectile::projectile_velocity_magnitude(v) * 6.0)
                .max(384.0)
                .ceil() as i32
        } else {
            0
        };
        (frames > 0).then_some(Self::Shell { frames, snap })
    }
}

/// A committed impact. A queued superweapon can still be cancelled.
pub struct IncomingImpact<'r> {
    pub cell: (u16, u16),
    pub radius: i32,
    /// A nuclear payload on its way down. Only this one leaves time to sell
    /// a building: a sale outlasts the last moments of a rocket or a bomb,
    /// and before those a base defense can still stop it.
    pub descending: bool,
    pub profile: ImpactProfile,
    warhead: &'r crate::rules::warhead_type::WarheadType,
    damage: i32,
    source: u64,
    house: Option<crate::sim::intern::InternedId>,
}

pub fn incoming_impacts<'r>(sim: &Simulation, rules: &'r RuleSet) -> Vec<IncomingImpact<'r>> {
    use crate::sim::combat::world_receiver::NUKE_PAYLOAD_WEAPON;
    use crate::sim::projectile::ProjectileTarget;
    let stock = rules.weapon(NUKE_PAYLOAD_WEAPON);
    let i = sim.interner();
    let air = |x: i32,
               y: i32,
               profile,
               warhead: &'r crate::rules::warhead_type::WarheadType,
               damage: i32,
               source,
               house| {
        let spread = warhead.cell_spread_f64;
        if damage <= 0 || !spread.is_finite() || spread < 0.0 {
            return None;
        }
        Some(IncomingImpact {
            cell: (u16::try_from(x >> 8).ok()?, u16::try_from(y >> 8).ok()?),
            radius: spread.ceil().min(128.0) as i32,
            profile,
            descending: false,
            warhead,
            damage,
            source,
            house,
        })
    };
    let rockets = sim.entities().values().filter_map(|e| {
        let flight = e.locomotor.as_ref()?.rocket_runtime()?;
        if !flight.is_moving_now() || !sim.in_logic_vector(e.stable_id()) {
            return None;
        }
        let name = i.resolve(e.type_ref());
        let elite = flight.spawner_is_elite();
        let (wh, damage) = if let Some(w) = rules.rocket_type_ext(name).weapon(elite) {
            let weapon = rules.weapon(w)?;
            (rules.weapon_warhead(weapon)?, weapon.damage)
        } else {
            let (block, _) = rules.rocket_block(name);
            (
                rules.warhead(block.warhead_for(elite))?,
                block.damage_for(elite),
            )
        };
        let to = flight.destination();
        let from = crate::sim::movement::ground_pose::position_world_coord(&e.position);
        air(
            to.x,
            to.y,
            ImpactProfile::Rocket {
                frames: flight.frames_to_impact(from),
            },
            wh,
            damage,
            e.stable_id(),
            Some(e.owner()),
        )
    });
    sim.projectiles()
        .iter()
        .filter_map(|(&id, bullet)| {
            let payload = bullet.payload();
            let wh = i.warhead_type(payload.warhead, rules)?;
            if !sim.in_logic_vector(id) || sim.projectiles().is_detonating(id) {
                return None;
            }
            let custom = bullet
                .ares_nuke_sw()
                .and_then(|id| rules.super_weapon(i.resolve(id)))
                .and_then(|sw| crate::sim::superweapon::nuke::ares_payload_hit(rules, sw));
            let installed = payload.installed_weapon();
            let nuke = custom.map(|v| v.0).or(stock);
            if !wh.nuke_maker
                && !installed.is_some_and(|id| nuke.is_some_and(|w| i.get(&w.id) == Some(id)))
            {
                let profile = ImpactProfile::flight(rules, bullet)?;
                let to = bullet.launch_target();
                let at = if matches!(
                    bullet.trajectory(),
                    crate::sim::projectile::ProjectileTrajectory::Vertical { .. }
                ) {
                    bullet.position()
                } else {
                    to
                };
                return air(
                    at.x,
                    at.y,
                    profile,
                    wh,
                    payload.area_damage(),
                    bullet.source_id(),
                    sim.entities()
                        .get(bullet.source_id())
                        .map(|e| e.owner())
                        .or(bullet.firer_house()),
                );
            }
            let ProjectileTarget::Cell { rx, ry } = bullet.target() else {
                return None;
            };
            let (warhead, damage) = if wh.nuke_maker {
                if let Some((_, w, d)) = custom {
                    (w?, d)
                } else {
                    let w = stock?;
                    (rules.weapon_warhead(w)?, w.damage)
                }
            } else {
                if !bullet.awaiting_anim() && !(f64::from_bits(bullet.velocity().z.bits()) < 0.0) {
                    return None;
                }
                (wh, payload.area_damage())
            };
            let spread = warhead.cell_spread_f64;
            if damage <= 0 || !spread.is_finite() || spread < 0.0 {
                return None;
            }
            Some(IncomingImpact {
                cell: (rx, ry),
                radius: spread.ceil().clamp(0.0, 128.0) as i32,
                descending: !wh.nuke_maker,
                profile: ImpactProfile::Nuclear,
                warhead,
                damage,
                source: bullet.source_id(),
                house: sim
                    .entities()
                    .get(bullet.source_id())
                    .map(|s| s.owner())
                    .or(bullet.firer_house()),
            })
        })
        .chain(rockets)
        .chain(crate::sim::superweapon::lightning_storm::pending_bolts(sim, rules)
            .into_iter().filter_map(|([x, y, _], frames, house)| {
                let warhead = rules.warhead(&rules.general.lightning_warhead)?;
                let spread = warhead.cell_spread_f64;
                let damage = rules.general.lightning_damage;
                if damage <= 0 || !spread.is_finite() || spread < 0.0 {
                    return None;
                }
                Some(IncomingImpact {
                    cell: (u16::try_from(x >> 8).ok()?, u16::try_from(y >> 8).ok()?),
                    radius: spread.ceil().min(128.0) as i32,
                    descending: true,
                    profile: ImpactProfile::Falling { frames },
                    warhead, damage, source: crate::sim::combat::RAD_NO_ATTACKER, house,
                })
            }))
        .collect()
}

impl IncomingImpact<'_> {
    pub fn threatens(&self, sim: &Simulation, owner: crate::sim::intern::InternedId) -> bool {
        matches!(self.profile, ImpactProfile::Nuclear)
            || self.house.is_some_and(|h| {
                h != owner && !sim.house_alliances().is_allied(sim.interner(), h, owner)
            })
    }

    /// Direct damage across occupied foundation cells, without speculative fires, radiation or
    /// secondary explosions. Skip shielded objects for irreversible sales.
    pub fn forecast(&self, sim: &Simulation, rules: &RuleSet, id: u64) -> Option<i32> {
        use crate::sim::combat::{EntityDamageEvent, forecast_packet};
        let e = sim.entities().get(id)?;
        let ty = sim.interner().object_type(e.type_ref(), rules)?;
        if ty.immune
            || ty.laser_fence
            || id == self.source
            || e.shield().is_some()
            || sim.session().no_damage()
            || (!self.warhead.affects_allies
                && sim.entities().get(self.source).is_some_and(|s| {
                    s.owner() == e.owner()
                        || sim
                            .house_alliances()
                            .is_allied(sim.interner(), s.owner(), e.owner())
                }))
        {
            return None;
        }
        let center = crate::sim::projectile::cell_ground_coord(
            sim.resolved_terrain(),
            self.cell.0,
            self.cell.1,
        );
        let distance = |x, y| {
            let point = crate::sim::projectile::cell_ground_coord(sim.resolved_terrain(), x, y);
            let sq = |x: i32, y: i32| (i64::from(x) - i64::from(y)).saturating_pow(2);
            sq(center.x, point.x)
                .saturating_add(sq(center.y, point.y))
                .saturating_add(sq(center.z, point.z))
                .isqrt()
        };
        use crate::sim::combat::cell_spread::{area_damage_cells, splash_threshold_leptons};
        use crate::sim::movement::locomotor::MovementLayer;
        let spread = self.warhead.cell_spread_f64;
        let mut hits = Vec::new();
        if e.category() == crate::map::entities::EntityCategory::Structure {
            for (dx, dy) in area_damage_cells(spread, rules.ares()) {
                let (Some(x), Some(y)) = (
                    self.cell.0.checked_add_signed(dx),
                    self.cell.1.checked_add_signed(dy),
                ) else {
                    continue;
                };
                if sim.occupancy().get(x, y).is_some_and(|occ| {
                    occ.iter_layer(MovementLayer::Ground)
                        .any(|o| o.entity_id == id)
                }) {
                    hits.push(distance(x, y));
                }
            }
            if rules.ares()
                && let Some(cap) = self
                    .warhead
                    .ares_combat()
                    .map(|c| c.cell_spread_max_affect())
                    .filter(|&n| n >= 0)
            {
                hits.sort_unstable();
                hits.truncate(cap as usize);
            }
        } else {
            hits.push(distance(e.position.rx(), e.position.ry()));
        }
        // The first rocket can be airborne before the detonation code
        // interns its warhead. Never change the simulated string table.
        let mut names = std::borrow::Cow::Borrowed(sim.interner());
        let wh = names
            .get(&self.warhead.id)
            .unwrap_or_else(|| names.to_mut().intern(&self.warhead.id));
        hits.into_iter()
            .filter(|&d| d <= splash_threshold_leptons(spread))
            .try_fold(0i32, |total, d| {
                let event =
                    EntityDamageEvent::area(id, self.damage, d as i32, self.source, self.house, wh);
                Some(total.saturating_add(forecast_packet(
                    &event,
                    sim.entities(),
                    rules,
                    &names,
                    sim.houses(),
                    sim.house_alliances(),
                    sim.session().no_damage(),
                    sim.session().tick(),
                    sim.resolved_terrain(),
                )?))
            })
    }
}

/// The same owner and type checks used by the Eaten mission.
pub fn accepts_salvage(sim: &Simulation, rules: &RuleSet, building: u64, unit: u64) -> bool {
    sim.can_grind_techno(building, unit, rules)
}

/// Resolve a radiation pulse with the normal receiver, including its minimum
/// damage and alliance checks. Planning must not intern names in the world.
pub struct RadiationForecast<'a> {
    sim: &'a Simulation,
    rules: &'a RuleSet,
    names: std::borrow::Cow<'a, StringInterner>,
}

impl<'a> RadiationForecast<'a> {
    pub fn new(sim: &'a Simulation, rules: &'a RuleSet) -> Self {
        Self {
            sim,
            rules,
            names: crate::sim::combat::world_receiver::radiation_names(
                sim.interner(),
                sim.radiation(),
                rules,
            ),
        }
    }

    pub fn hurts(&self, id: u64, cell: (u16, u16)) -> bool {
        let sim = self.sim;
        crate::sim::combat::world_receiver::radiation_hazard(
            sim.radiation(),
            self.rules,
            &self.names,
            sim.entities(),
            sim.resolved_terrain(),
            id,
            cell,
            |hit| {
                crate::sim::combat::forecast_packet(
                    hit,
                    sim.entities(),
                    self.rules,
                    &self.names,
                    sim.houses(),
                    sim.house_alliances(),
                    sim.session().no_damage(),
                    sim.session().tick(),
                    sim.resolved_terrain(),
                )
                .is_some_and(|d| d > 0)
            },
        )
    }
}
