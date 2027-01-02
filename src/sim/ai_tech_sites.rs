//! VERA improvement (docs/en/vera-ai.md, `TechSiting=`, `TechWalls=`): where a
//! house VERA AI's commander plays puts a tech building, and the walls it
//! rings it with.
//!
//! A tech building ([`is_tech_building`]) neither makes units nor defends,
//! nor gathers, nor serves units: radar, battle lab, ore purifier, industrial
//! plant, spy satellite, cloning vats, superweapons, and a power plant that
//! explodes when it dies (the Nuclear Reactor). Losing one costs a tech tree
//! or a multiplier, and a reactor's blast hurts what stands round it, so it
//! goes where it is safest from what the house knows ([`Scene`], [`score`]):
//! - away from the enemy: farther than the base's middle from each enemy
//!   base it has seen (the middle of the buildings it remembers of that
//!   house) and from each start place it has not seen, the way land armies
//!   and fliers come;
//! - out of reach of enemy ships from the water, where enemy ships can come
//!   (its navy reaches the enemy, its army does not, or it has seen an enemy
//!   ship or naval yard): `SHIP_RANGE` cells, or the longest that the enemy
//!   ships it has seen fire on land, at most `SHIP_RANGE_MOST`;
//! - `CORE_GAP` cells clear of its construction yards, factories and
//!   refineries, and half its death weapon's spread clear of them, and of its
//!   other tech buildings, for one that explodes ([`blast_gap`]);
//! - away from the enemy units it saw near its base lately;
//! - near its defenses, and not far from its base's middle.
//!
//! The site is the best of those within `SITE_REACH` cells of the base's
//! middle that [`OpenSiteTest`] admits (a site its player could build on,
//! with a cell free round it); with none, the base's own search places it.
//!
//! Once it stands, [`plan_tech_walls`] rings it with the side's wall: wall
//! nodes right after its own in the base plan, each built at its cell as
//! the original builds any wall node. Its posts ([`ring_posts`]) come first:
//! a wall fills free up to `GuardRange=` cells to another of its own in
//! line, so the posts close the ring and the other nodes are met already; a
//! node a fill missed (a unit stood in the way) is built as before. A wall
//! left over once the ring is closed or its tech building is gone is abandoned
//! ([`planned_tech_wall_site`]).

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::map::entities::EntityCategory;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::ai_base_building::OpenSiteTest;
use crate::sim::ai_base_site::foundation_size;
use crate::sim::base_plan::{BasePlanNode, pack_base_plan_cell, unpack_base_plan_cell};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::{ObjectSubstrate, WorldMap};

/// How far from the base's middle, in cells across and down, a tech
/// building's middle may go with the classic commander.
pub(crate) const SITE_REACH: i32 = 20;
/// Cells kept clear between a tech building and a construction yard,
/// factory or refinery: room for the walls and a way round them.
pub(crate) const CORE_GAP: i32 = 3;
/// What an enemy ship is taken to reach from the water, in cells, before it
/// has seen one that reaches farther (a Destroyer's gun).
pub(crate) const SHIP_RANGE: i32 = 8;
/// The most it keeps away from the water for a ship that reaches farther.
pub(crate) const SHIP_RANGE_MOST: i32 = 14;
/// Credits it keeps beside a wall ring's cost.
pub(crate) const WALL_SPARE: i32 = 2000;
/// A start place this near the middle of an enemy base it knows is that
/// base's.
const START_NEAR: i32 = 20;
/// Enemy units seen within this of the base's middle, within `RAID_FRAMES`,
/// show the way it is raided.
const RAID_NEAR: i32 = 25;
const RAID_FRAMES: u32 = 2700;
/// A site within this of such a unit is marked down, more the nearer.
const RAID_REACH: i32 = 10;
/// A defense within this of a site's middle covers it.
const DEFENSE_NEAR: i32 = 8;

// The weights of [`score`], in points: per cell farther than the base's
// middle from the nearest threat (to `AWAY_MOST` cells either way); per cell
// within a ship's reach; per cell short of a gap; per defense near (at most
// `DEFENSES_MOST`); for room to wall it in; per cell past `SPREAD_FREE` from
// the base's middle; per cell within `RAID_REACH` of a raider (at most
// `RAID_MOST`).
const AWAY_POINTS: i64 = 10;
const AWAY_MOST: i32 = 10;
const SHORE_POINTS: i64 = 60;
const GAP_POINTS: i64 = 60;
const DEFENSE_POINTS: i64 = 20;
const DEFENSES_MOST: usize = 3;
const ROOM_POINTS: i64 = 40;
const SPREAD_POINTS: i64 = 5;
const SPREAD_FREE: i32 = 8;
// A single close raid must outweigh wall room and three nearby towers.
/// Each cell inside the recent raid radius costs this many points.
const RAID_POINTS: i64 = 20;
const RAID_MOST: i64 = 400;

/// Whether `ty` is a tech building: a building that neither makes units
/// (`Factory=`, a construction yard) nor defends (a weapon,
/// `IsBaseDefense=`, a gap or cloak generator), nor gathers (a refinery),
/// nor serves units (repair, reload, grinder, hospital, garrison, bunker),
/// not a wall, gate or naval building, and drains power, or makes it and
/// explodes when it dies (a death weapon), as the Nuclear Reactor does.
pub(crate) fn is_tech_building(ty: &ObjectType) -> bool {
    ty.category == ObjectCategory::Building
        && !ty.wall
        && !ty.gate
        && !ty.insignificant
        && !ty.naval
        && ty.factory_type().is_none()
        && !ty.construction_yard
        && ty.undeploys_into.is_none()
        && !ty.refinery
        && !ty.resource_destination
        && !ty.is_base_defense
        && ty.primary().is_none()
        && ty
            .weapon_at(crate::rules::object_type::WEAPON_SLOT_SECONDARY)
            .is_none()
        && !ty.gap_generator
        && !ty.cloak_generator
        && !ty.unit_repair
        && !ty.unit_reload
        && !ty.grinding
        && !ty.hospital
        && !ty.can_be_occupied
        && !ty.bunker
        && ty.building_upgrade().host().is_none()
        && (ty.power <= 0 || explodes(ty))
}

/// Whether `other` has a unit door, harvester dock, or service pad that walls
/// and adjacent tech buildings must leave clear.
fn has_door_or_dock(other: &ObjectType) -> bool {
    other.construction_yard
        || other.factory_type().is_some()
        || other.refinery
        || other.resource_destination
        || other.cloning
        || other.unit_repair
        || other.grinding
        || other.infantry_absorb
        || other.bunker
}

/// Whether `ty` fires a death weapon when it dies (`Explodes=` with a
/// `DeathWeapon=`).
pub(crate) fn explodes(ty: &ObjectType) -> bool {
    ty.explodes && ty.death_weapon.is_some()
}

/// The cells kept clear round `ty`: half its death weapon's spread, at least
/// `CORE_GAP`, for one that explodes; `CORE_GAP` otherwise.
pub(crate) fn blast_gap(rules: &RuleSet, ty: &ObjectType) -> i32 {
    if !explodes(ty) {
        return CORE_GAP;
    }
    let spread = ty
        .death_weapon
        .as_deref()
        .and_then(|weapon| rules.weapon(weapon))
        .and_then(|weapon| weapon.warhead.as_deref())
        .and_then(|warhead| rules.warhead(warhead))
        .map_or(0.0, |warhead| warhead.cell_spread_f64.clamp(0.0, 30.0));
    ((spread / 2.0).ceil() as i32).max(CORE_GAP)
}

/// A building a site keeps `gap` cells clear of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Keep {
    /// Its top-left cell.
    pub at: (i32, i32),
    pub size: (i32, i32),
    pub gap: i32,
}

/// The steps (eight ways) from each cell of a window to the nearest water
/// enemy ships may sail, and how far those ships reach.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Shore {
    pub origin: (i32, i32),
    pub size: (i32, i32),
    steps: Vec<u16>,
    pub range: i32,
}

impl Shore {
    /// The steps in the window from `origin` of `size` to the nearest cell
    /// `water` holds; cells with no water in the window are far.
    pub(crate) fn read(
        origin: (i32, i32),
        size: (i32, i32),
        range: i32,
        water: impl Fn(i32, i32) -> bool,
    ) -> Self {
        let (width, height) = (size.0.max(0), size.1.max(0));
        let mut steps = vec![u16::MAX; (width * height) as usize];
        let mut queue = VecDeque::new();
        for y in 0..height {
            for x in 0..width {
                if water(origin.0 + x, origin.1 + y) {
                    steps[(y * width + x) as usize] = 0;
                    queue.push_back((x, y));
                }
            }
        }
        while let Some((x, y)) = queue.pop_front() {
            let next = steps[(y * width + x) as usize].saturating_add(1);
            for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
                let (nx, ny) = (x + dx, y + dy);
                if nx < 0 || ny < 0 || nx >= width || ny >= height {
                    continue;
                }
                let cell = &mut steps[(ny * width + nx) as usize];
                if *cell > next {
                    *cell = next;
                    queue.push_back((nx, ny));
                }
            }
        }
        Self {
            origin,
            size: (width, height),
            steps,
            range,
        }
    }

    /// The steps from cell (x, y) to the water; `u16::MAX` outside the
    /// window or with no water in it.
    pub(crate) fn steps(&self, x: i32, y: i32) -> i32 {
        let (x, y) = (x - self.origin.0, y - self.origin.1);
        if x < 0 || y < 0 || x >= self.size.0 || y >= self.size.1 {
            return i32::from(u16::MAX);
        }
        i32::from(self.steps[(y * self.size.0 + x) as usize])
    }
}

/// What a house knows when it sites a tech building.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Scene {
    /// The base's middle.
    pub center: (i32, i32),
    /// The yard near industry when the owner has several.
    industry: Option<(u16, u16)>,
    /// Where the enemy comes from: the middles of the enemy bases it knows
    /// and the start places it has not seen.
    pub threats: Vec<(i32, i32)>,
    /// Enemy units it saw near its base lately.
    pub raids: Vec<(i32, i32)>,
    /// Its buildings to keep clear of.
    pub keep: Vec<Keep>,
    /// The middles of its defenses.
    pub defenses: Vec<(i32, i32)>,
    ground_defenses: Vec<(i32, i32)>,
    /// Where enemy ships can come, the water and their reach.
    pub shore: Option<Shore>,
}

/// The distance in whole cells between `a` and `b`.
fn distance(a: (i32, i32), b: (i32, i32)) -> i32 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    i32::try_from((dx * dx + dy * dy).isqrt()).unwrap_or(i32::MAX)
}

/// The cells free between two foundations, across or down, whichever is
/// more; negative where they overlap.
pub(crate) fn gap_between(at: (i32, i32), size: (i32, i32), other: &Keep) -> i32 {
    let across = (other.at.0 - (at.0 + size.0)).max(at.0 - (other.at.0 + other.size.0));
    let down = (other.at.1 - (at.1 + size.1)).max(at.1 - (other.at.1 + other.size.1));
    across.max(down)
}

/// The worth of a site at top-left `at` for a foundation of `size` in
/// `scene`, the higher the safer; `room`: the two rings round it are free
/// for a wall and a way round it.
pub(crate) fn score(scene: &Scene, at: (i32, i32), size: (i32, i32), room: bool) -> i64 {
    let middle = (at.0 + size.0 / 2, at.1 + size.1 / 2);
    let mut points = 0_i64;
    if let Some(away) = scene
        .threats
        .iter()
        .map(|&threat| distance(middle, threat) - distance(scene.center, threat))
        .min()
    {
        points += AWAY_POINTS * i64::from(away.clamp(-AWAY_MOST, AWAY_MOST));
    }
    if let Some(shore) = &scene.shore {
        let steps = (at.1..at.1 + size.1)
            .flat_map(|y| (at.0..at.0 + size.0).map(move |x| (x, y)))
            .map(|(x, y)| shore.steps(x, y))
            .min()
            .unwrap_or(i32::from(u16::MAX));
        points -= SHORE_POINTS * i64::from((shore.range + 1 - steps).max(0));
    }
    for keep in &scene.keep {
        let short = keep.gap - gap_between(at, size, keep).max(0);
        if short > 0 {
            points -= GAP_POINTS * i64::from(short);
        }
    }
    let covered = scene
        .defenses
        .iter()
        .filter(|&&defense| distance(middle, defense) <= DEFENSE_NEAR)
        .count()
        .min(DEFENSES_MOST);
    points += DEFENSE_POINTS * covered as i64;
    if room {
        points += ROOM_POINTS;
    }
    points -= SPREAD_POINTS * i64::from((distance(middle, scene.center) - SPREAD_FREE).max(0));
    let raided: i64 = scene
        .raids
        .iter()
        .map(|&raid| i64::from((RAID_REACH - distance(middle, raid)).max(0)))
        .sum();
    points - (RAID_POINTS * raided).min(RAID_MOST)
}

// A few extra cells inland should not put a superweapon on the front line.
fn exposure_penalty(scene: &Scene, at: (i32, i32)) -> i64 {
    // Compare the nearest danger at each site. A distant front in the
    // opposite direction must not make the actual rear look exposed.
    let clearance = |cell| scene.threats.iter().chain(&scene.raids)
        .map(|&t| distance(cell, t)).min().unwrap_or(0);
    i64::from((clearance(scene.center) - clearance(at)).max(0)) * 95
}

/// `owner`'s commander tuning, when a commander plays it.
fn tuning<'r>(
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
) -> Option<&'r crate::rules::vera_ai::BrainTuning> {
    let house = houses.get(&owner)?;
    if !house.plays_commander() {
        return None;
    }
    house.ai_rules(rules).vera_brain_tuning()
}

/// Whether `owner` is played by VERA AI's commander with `TechWalls=` on.
pub(crate) fn tech_walls_enabled(houses: &Houses, rules: &RuleSet, owner: InternedId) -> bool {
    tuning(houses, rules, owner).is_some_and(|tuning| tuning.tech_walls)
}

/// Whether a wall node at `packed_cell` still has a live, wallable tech
/// building of `owner` among its eight neighbouring cells.
pub(crate) fn wall_cell_protects_own_building(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &RuleSet,
    owner: InternedId,
    packed_cell: u32,
) -> bool {
    if packed_cell == 0 {
        return false;
    }
    let (x, y) = unpack_base_plan_cell(packed_cell);
    let (x, y) = (i32::from(x), i32::from(y));
    crate::util::direction::DIRECTION_DELTAS
        .iter()
        .any(|&(dx, dy)| {
            let (Ok(nx), Ok(ny)) = (
                u16::try_from(x + i32::from(dx)),
                u16::try_from(y + i32::from(dy)),
            ) else {
                return false;
            };
            occupancy
                .first_building_on_layer(nx, ny, MovementLayer::Ground)
                .and_then(|id| entities.get_with_status(id))
                .is_some_and(|(building, status)| {
                    building.owner() == owner
                        && status.is_object_alive()
                        && !status.in_limbo()
                        && !status.is_dying()
                        && rules
                            .building_type_at(building.seldom.type_facts.base_plan_type_index())
                            .is_some_and(|ty| (is_tech_building(ty) && !ty.cloning) || wallable_yard(ty))
                })
        })
}

fn provides_paradrop(rules: &RuleSet, building: &ObjectType) -> bool {
    building.needs_engineer
        && building.base_normal
        && crate::sim::superweapon::type_super_weapons(building)
            .any(|name| crate::sim::commander_bridge::commander_takes_paradrop(rules, name))
}

/// Intercept along the approach to an exposed building, keeping it in range.
fn missile_cover(
    test: &OpenSiteTest,
    memory: &crate::sim::commander_state::Memory,
) -> Option<(i16, i16)> {
    use crate::sim::ai_tower_caps::{
        Incoming, base_defense, distance_sq, interceptor_reach, naval_launch,
    };
    let ty = test.ty;

    if !base_defense(test.rules, ty)
        || crate::sim::ai_tower_caps::air_reach(test.rules, ty) <= 2
    {
        return None;
    }
    let ships: Vec<_> = memory
        .objects
        .values()
        .filter_map(|e| {
            if e.lost
                || e.hp <= 0
                || e.building
                || test.alliances.is_allied(test.interner, test.owner, e.owner)
            {
                return None;
            }
            let ship = test.interner.object_type_in_category(
                e.type_id,
                ObjectCategory::Vehicle,
                test.rules,
            )?;
            let launch = naval_launch(test.rules, ship)?;
            (launch.shots > 0).then_some((e.cell, i64::from(launch.radius).pow(2), launch))
        })
        .collect();
    if ships.is_empty() {
        return None;
    }
    let mut assets = Vec::new();
    let mut guns = Vec::new();
    for &id in test
        .substrate
        .entities
        .owned_ids(test.owner, EntityCategory::Structure)
    {
        let Some((e, status)) = test.substrate.entities.get_with_status(id) else {
            continue;
        };
        if !status.is_object_alive() || status.in_limbo() || status.is_dying() {
            continue;
        }
        let Some(b) = test.interner.object_type_in_category(
            e.type_ref(),
            ObjectCategory::Building,
            test.rules,
        ) else {
            continue;
        };
        let at = (e.position.rx(), e.position.ry());
        if base_defense(test.rules, b) {
            if crate::sim::ai_tower_caps::air_reach(test.rules, b) > 0
                && crate::sim::ai_tower_caps::gun_online(e, status)
            {
                guns.push((at, b));
            }
        } else if !b.wall && !b.gate {
            assets.push((
                at,
                b.construction_yard || b.refinery || b.factory_type().is_some(),
                b.cost,
            ));
        }
    }
    let mut candidates = Vec::new();
    for (at, important, cost) in assets {
        let mut incoming = Incoming::default();
        for &(cell, range, launch) in &ships {
            let dist = distance_sq(cell, at);
            if dist <= range {
                incoming.add(launch, dist, cell);
            }
        }
        let Some((cover, dist, front, radius)) = incoming
            .uncovered(test.rules, at, &guns)
            .filter_map(|(cover, armor, dist, front)| {
                let radius = (interceptor_reach(test.rules, ty, armor) - 1).min(6);
                (radius >= 2).then_some((cover, dist, front, radius))
            })
            .min()
        else {
            continue;
        };
        let level = test.level(i32::from(at.0), i32::from(at.1));
        for dx in -radius..=radius {
            for dy in -radius..=radius {
                // The radius is limited to six cells. Only the long
                // weapon and map distances need the wider comparison.
                if dx * dx + dy * dy > radius * radius {
                    continue;
                }
                let (Some(x), Some(y)) = (
                    at.0.checked_add_signed(dx as i16),
                    at.1.checked_add_signed(dy as i16),
                ) else {
                    continue;
                };
                let p = (x, y);
                let to_ship = distance_sq(p, front);
                if to_ship >= dist {
                    continue;
                }
                let cluster = guns.iter().any(|&(q, _)| distance_sq(p, q) < 9);
                candidates.push((
                    (
                        cover,
                        !important,
                        std::cmp::Reverse(cost),
                        cluster,
                        to_ship.isqrt() - dist.isqrt(),
                        p,
                    ),
                    level,
                ));
            }
        }
    }
    candidates.sort_unstable_by_key(|c| c.0);
    candidates
        .into_iter()
        .find_map(|((.., (x, y)), level)| test.admits(i32::from(x), i32::from(y), level))
}

impl crate::sim::world::Simulation {
    pub(crate) fn open_site_test<'a>(
        &'a self,
        rules: &'a RuleSet,
        owner: InternedId,
        ty: &'a ObjectType,
    ) -> Option<OpenSiteTest<'a>> {
        Some(OpenSiteTest {
            bounds: self.playfield_bounds(),
            placement_depth: self.object_placement_scope_depth(),
            substrate: &self.substrate,
            interner: &self.interner,
            terrain_objects: &self.terrain_objects,
            session: &self.session,
            debug_tools: &self.debug_tools,
            alliances: &self.house_alliances,
            houses: &self.houses,
            map: &self.map,
            terrain: self.map.resolved_terrain.as_ref()?,
            rules,
            owner,
            ty,
        })
    }

    /// Use the job's current memory while the commander owns it.
    pub fn income_post_site(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        ty: &ObjectType,
        memory: &crate::sim::commander_state::Memory,
        posts: &crate::sim::commander_bridge::IncomePosts,
    ) -> Option<(i16, i16)> {
        income_post_site(&self.open_site_test(rules, owner, ty)?, memory, posts)
    }

    /// The current survey belongs to the commander job until its orders commit.
    pub fn missile_tower_site(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        ty: &ObjectType,
        memory: &crate::sim::commander_state::Memory,
    ) -> Option<(i16, i16)> {
        missile_cover(&self.open_site_test(rules, owner, ty)?, memory)
    }

    /// Use the placement search before buying the gun, while the current
    /// survey still belongs to the commander job.
    pub fn yard_tower_site(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        ty: &ObjectType,
        raid: &crate::sim::ai_tower_caps::YardRaid,
    ) -> Option<(i16, i16)> {
        yard_tower_site(&self.open_site_test(rules, owner, ty)?, raid)
    }
}

fn yard_tower_site(
    test: &OpenSiteTest,
    raid: &crate::sim::ai_tower_caps::YardRaid,
) -> Option<(i16, i16)> {
    let target = test.interner.object_type(raid.type_id, test.rules)?;
    let range = crate::sim::ai_tower_caps::yard_gun_range(test.rules, test.ty, target)?;
    let (w, h) = foundation_size(test.ty);
    let (x, y) = raid.center;
    let level = test.level(x, y);
    let front = (i32::from(raid.cell.0) - x, i32::from(raid.cell.1) - y);
    let mut candidates = Vec::new();
    for dx in -5..=5 {
        for dy in -5..=5 {
            if dx * dx + dy * dy > 25 || dx * front.0 + dy * front.1 <= 0 {
                continue;
            }
            let point = (x + dx, y + dy);
            let (Ok(a), Ok(b)) = (u16::try_from(point.0), u16::try_from(point.1)) else {
                continue;
            };
            let sq = |p| crate::sim::ai_tower_caps::distance_sq((a, b), p);
            if range.contains(&sq(raid.approach)) {
                candidates.push((sq(raid.cell), point.0 - w / 2, point.1 - h / 2));
            }
        }
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .find_map(|(_, a, b)| test.admits(a, b, level))
}

/// The commander checks this before spending. The yard runs the same
/// search again at completion, after buildings and threats may have moved.
fn income_post_site(
    test: &OpenSiteTest,
    memory: &crate::sim::commander_state::Memory,
    posts: &crate::sim::commander_bridge::IncomePosts,
) -> Option<(i16, i16)> {
    use crate::rules::object_type::FactoryType;
    use crate::sim::commander_state::distance_sq;
    let ty = test.ty;
    let barracks = ty.factory_type() == Some(FactoryType::InfantryType);
    if (!barracks
        && (!ty.is_base_defense
            || ty.cost > 800
            || ty.power < -50
            || (ty.anti_armor_value <= 0 && ty.anti_infantry_value <= 0)))
        || ty.wall
        || ty.gate
        || ty.naval
        || ty.construction_yard
        || ty.refinery
        || ty.invisible_in_game
        || ty.building_upgrade().host().is_some()
        || crate::sim::superweapon::type_super_weapons(ty)
            .next()
            .is_some()
        || !tuning(test.houses, test.rules, test.owner)?.next_gen
    {
        return None;
    }
    let entities = &test.substrate.entities;
    let house = test.houses.get(&test.owner)?;
    let mut fronts = vec![];
    let mut threats = vec![];
    for enemy in memory.objects.values().filter(|e| {
        !e.lost && e.hp > 0 && !test.alliances.is_allied(test.interner, test.owner, e.owner)
    }) {
        if enemy.building {
            fronts.push(enemy.cell);
        } else if test.session.battle_frame().saturating_sub(enemy.seen) <= RAID_FRAMES
        {
            if distance_sq(enemy.cell, posts.home) <= 25 * 25 {
                return None;
            }
            if test.interner.object_type(enemy.type_id,test.rules).is_some_and(|ty|ty.engineer) {
                threats.push((enemy.cell, enemy.type_id));
            }
        }
    }
    if fronts.is_empty() {
        return None;
    }
    let mut infantry = Vec::new();
    let mut cover = Vec::new();
    for &id in house.base_projection().buildings() {
        let Some((unit, hot)) = entities.get_with_hot(id) else {
            continue;
        };
        if unit.owner() != test.owner
            || !hot.status().is_live_on_map(hot.is_alive())
            || hot.status().is_dying()
            || unit.building_down(hot.mission())
            || hot.mission().queued().known() == Some(crate::sim::mission::MissionType::Selling)
        {
            continue;
        }
        let Some(other) = test.interner.object_type_in_category(
            unit.type_ref(),
            ObjectCategory::Building,
            test.rules,
        ) else {
            continue;
        };
        let at = (unit.position.rx(), unit.position.ry());
        if other.factory_type() == Some(FactoryType::InfantryType) && !other.naval {
            let usable = unit.building_online()
                && !unit.in_construction_bstate()
                && !unit.building_up(hot.mission())
                && !hot.status().is_offline()
                && !hot.status().is_warped_out()
                && !unit.temporal().is_warped()
                && unit.emp_remaining() == 0;
            infantry.push((at, usable));
        } else if other.is_base_defense
            && (other.anti_infantry_value > 0 || other.anti_armor_value > 0)
        {
            cover.push((at, other));
        }
    }
    // Never divert the first barracks, or put several at the same post.
    if !infantry
        .iter()
        .any(|&(at, ready)| ready && distance_sq(at, posts.home) <= 12 * 12)
        || (barracks && infantry.len() != 1)
    {
        return None;
    }
    let (w, h) = foundation_size(ty);
    let infantry_map = test
        .map
        .zone_grid
        .as_ref()?
        .map_for(crate::rules::locomotor_type::MovementZone::Infantry)?;
    let mut candidates = vec![];
    for &site in &posts.sites {
        let Some(side) = crate::sim::commander_bridge::income_post_access(infantry_map, site)
        else {
            continue;
        };
        let has_post = infantry
            .iter()
            .any(|&(at, ready)| ready && posts.serves(at, site));
        let threat = threats.iter().copied().filter(|&(at,_)| distance_sq(at,site)<=12*12)
            .min_by_key(|&(at,_)| (distance_sq(at,site),at));
        let intruder = threat.and_then(|(_,id)|test.interner.object_type(id,test.rules));
        let covers = |gun: &ObjectType, at| intruder.is_none_or(|enemy|
            crate::sim::ai_tower_caps::yard_gun_range(test.rules,gun,enemy)
                .is_some_and(|range| range.contains(&i64::from(distance_sq(at,site)))));
        if (barracks && has_post) || (!barracks && !has_post && threat.is_none() && infantry.len()==1)
            || (!barracks && cover.iter().any(|&(at,gun)| distance_sq(at, site) <= 8 * 8 && covers(gun,at)))
        {
            continue;
        }
        let Some(front) = threat.map(|(at,_)|at).or_else(|| fronts.iter().copied()
            .min_by_key(|&cell| (distance_sq(cell, site), cell)))
        else {
            continue;
        };
        let (x, y) = (i32::from(site.0), i32::from(site.1));
        let level = test.level(x, y);
        for dx in -5..=5 {
            for dy in -5..=5 {
                if dx * dx + dy * dy > 25 {
                    continue;
                }
                let (a, b) = (x + dx - w / 2, y + dy - h / 2);
                let (Ok(rx), Ok(ry)) = (u16::try_from(a), u16::try_from(b)) else {
                    continue;
                };
                if !posts.serves((rx, ry), site)
                    || (!barracks && !covers(ty, (rx, ry)))
                    || (barracks
                        && !crate::sim::commander_bridge::factory_exit_reaches(
                            ty,
                            (rx, ry),
                            infantry_map,
                            side,
                        ))
                {
                    continue;
                }
                let toward = distance((x + dx, y + dy), (i32::from(front.0), i32::from(front.1)));
                let facing = dx * (i32::from(front.0) - x) + dy * (i32::from(front.1) - y);
                if (barracks && facing >= 0) || (!barracks && facing <= 0) {
                    continue;
                }
                candidates.push((threat.is_none(), if barracks { -toward } else { toward }, a, b, level));
            }
        }
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .find_map(|(_, _, x, y, level)| test.admits(x, y, level))
}

fn place_at_income_post(test: &OpenSiteTest, production_control: bool) -> Option<(i16, i16)> {
    if !production_control || !tuning(test.houses, test.rules, test.owner)?.next_gen {
        return None;
    }
    let house = test.houses.get(&test.owner)?;
    let posts = crate::sim::commander_bridge::IncomePosts::read(
        &test.substrate.entities,
        test.interner,
        test.rules,
        house,
    )?;
    income_post_site(test, &house.vera_commander()?.memory, &posts)
}

// A construction yard producing buildings has no vehicle exit. Preserve
// all the usual door checks for hybrids and service facilities.
fn wallable_yard(b: &ObjectType) -> bool {
    b.capturable
        && b.construction_yard
        && b.factory_type() == Some(crate::rules::object_type::FactoryType::BuildingType)
        && !(b.refinery
            || b.resource_destination
            || b.cloning
            || b.grinding
            || b.bunker
            || b.unit_repair
            || b.infantry_absorb
            || b.can_be_occupied)
}

// Do not divert the opening build order. Both permanent measures wait
// until the economy, vehicle line and advanced tech are in place.
fn established(test: &OpenSiteTest) -> bool {
    let mut income = false;
    let mut factory = false;
    let mut lab = false;
    for (site, status) in test
        .substrate
        .entities
        .values_of_category_with_status(EntityCategory::Structure)
    {
        if site.owner() != test.owner
            || !status.is_object_alive()
            || status.is_dying()
            || status.in_limbo()
        {
            continue;
        }
        let Some(b) = test.interner.object_type(site.type_ref(), test.rules) else {
            continue;
        };
        income |= b.refinery || b.resource_destination;
        factory |=
            !b.naval && b.factory_type() == Some(crate::rules::object_type::FactoryType::UnitType);
        lab |= test.rules.is_build_tech(&b.id);
    }
    income && factory && lab
}

impl crate::sim::world::Simulation {
    /// Same search at purchase and placement, subject to urgent forward defense.
    pub fn capture_guard_site(
        &self,
        rules: &RuleSet,
        owner: InternedId,
        ty: &ObjectType,
    ) -> Option<(i16, i16)> {
        capture_guard_site(&self.open_site_test(rules, owner, ty)?)
    }
}

fn capture_guard_site(test: &OpenSiteTest) -> Option<(i16, i16)> {
    use crate::sim::ai_tower_caps::yard_gun_range;
    let t = tuning(test.houses, test.rules, test.owner)?;
    if !t.next_gen || !t.guard || test.ty.cost > 800 {
        return None;
    }
    let (intruder, range) = test
        .rules
        .type_array_ids(ObjectCategory::Infantry)
        .iter()
        .filter_map(|name| test.rules.object(name))
        .filter(|unit| unit.engineer || (unit.agent && unit.infiltrate))
        .find_map(|unit| Some((unit, yard_gun_range(test.rules, test.ty, unit)?)))?;
    if !established(test) {
        return None;
    }
    let core = crate::sim::ai_tower_caps::industrial_center(
        &test.substrate.entities,
        test.interner,
        test.rules,
        test.owner,
    );
    let mut assets = Vec::new();
    let mut guns = Vec::new();
    for (site, status) in test
        .substrate
        .entities
        .values_of_category_with_status(EntityCategory::Structure)
    {
        if site.owner() != test.owner
            || !status.is_object_alive()
            || status.in_limbo()
            || status.is_dying()
        {
            continue;
        }
        let Some(b) = test.interner.object_type(site.type_ref(), test.rules) else {
            continue;
        };
        let (w, h) = foundation_size(b);
        let at = (i32::from(site.position.rx()), i32::from(site.position.ry()));
        let center = (at.0 + w / 2, at.1 + h / 2);
        if let Some(r) = yard_gun_range(test.rules, b, intruder) {
            guns.push((center, r));
        }
        if b.capturable
            && core.is_none_or(|home| {
                crate::sim::commander_state::distance_sq(
                    home,
                    (site.position.rx(), site.position.ry()),
                ) <= 16 * 16
            })
            && (b.construction_yard
                || (!b.naval
                    && b.factory_type() == Some(crate::rules::object_type::FactoryType::UnitType)))
        {
            assets.push((b.construction_yard, at, (w, h), center));
        }
    }
    // Limit the expense to two posts and prefer a gun covering both doors.
    let sq =
        |(x, y): (i32, i32), (a, b): (i32, i32)| i64::from(x - a).pow(2) + i64::from(y - b).pow(2);
    if guns
        .iter()
        .filter(|(at, _)| {
            assets
                .iter()
                .any(|&(_, _, _, center)| sq(*at, center) <= 64)
        })
        .count()
        >= 2
    {
        return None;
    }
    assets.retain(|&(_, _, _, center)| !guns.iter().any(|(at, r)| r.contains(&sq(*at, center))));
    let mut candidates = Vec::new();
    let (w, h) = foundation_size(test.ty);
    for &(yard, at, size, center) in &assets {
        for pos in ring_cells(at, size, if yard { 3 } else { 2 }) {
            if !range.contains(&sq(pos, center)) {
                continue;
            }
            let coverage = assets
                .iter()
                .filter(|&&(_, _, _, other)| range.contains(&sq(pos, other)))
                .count();
            let origin = (pos.0 - w / 2, pos.1 - h / 2);
            if ring_cells(origin, (w, h), 1).iter().any(|&(x, y)| {
                let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                    return true;
                };
                test.substrate
                    .occupancy
                    .first_building_on_layer(x, y, MovementLayer::Ground)
                    .and_then(|id| test.substrate.entities.get(id))
                    .and_then(|site| test.interner.object_type(site.type_ref(), test.rules))
                    .is_some_and(has_door_or_dock)
            }) {
                continue;
            }
            candidates.push((
                std::cmp::Reverse(coverage),
                !yard,
                sq(pos, center),
                origin,
                test.level(center.0, center.1),
            ));
        }
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .find_map(|(_, _, _, (x, y), level)| test.admits(x, y, level))
}

/// Defend an attacked outpost first. A captured airport still waits
/// until the main base is guarded and no raider is near it.
fn forward_defense(test: &OpenSiteTest, production_control: bool) -> Option<(i16, i16)> {
    let ty = test.ty;
    if !ty.is_base_defense
        || ty.wall
        || ty.gate
        || ty.naval
        || ty.refinery
        || ty.construction_yard
        || crate::sim::superweapon::type_super_weapons(ty)
            .next()
            .is_some()
        || (ty.anti_armor_value <= 0 && ty.anti_infantry_value <= 0)
        || !tuning(test.houses, test.rules, test.owner)?.next_gen
    {
        return None;
    }
    let scene = read_scene(test)?;
    let guarded = scene
        .ground_defenses
        .iter()
        .any(|&cell| distance(cell, scene.center) <= 12);
    let (w, h) = foundation_size(ty);
    let mut candidates = Vec::new();
    for (id, entity) in test.substrate.entities.iter_sorted() {
        if entity.owner() != test.owner
            || !entity.category().is_structure()
            || !test
                .substrate
                .entities
                .status(id)
                .is_some_and(|s| s.is_object_alive() && !s.in_limbo() && !s.is_dying())
        {
            continue;
        }
        let Some(site) = test.interner.object_type_in_category(
            entity.type_ref(),
            ObjectCategory::Building,
            test.rules,
        ) else {
            continue;
        };
        if !site.construction_yard && (!guarded || !provides_paradrop(test.rules, site)) {
            continue;
        }
        let (aw, ah) = foundation_size(site);
        let at = (
            i32::from(entity.position.rx()) + aw / 2,
            i32::from(entity.position.ry()) + ah / 2,
        );
        if site.construction_yard {
            let Some(core) = scene.industry else { continue };
            let enemies = test
                .houses
                .get(&test.owner)?
                .vera_commander()?
                .memory
                .objects
                .values()
                .filter(|e| {
                    !e.building
                        && !e.lost
                        && e.hp > 0
                        && !test.alliances.is_allied(test.interner, test.owner, e.owner)
                        && test.session.battle_frame().saturating_sub(e.seen) <= RAID_FRAMES
                })
                .map(|e| (e.type_id, e.cell));
            if let Some(position) = crate::sim::ai_tower_caps::yard_raiders(
                &test.substrate.entities,
                test.interner,
                test.rules,
                test.owner,
                core,
                entity,
                enemies,
            )
            .iter()
            .find_map(|raid| yard_tower_site(test, raid))
            {
                return Some(position);
            }
            continue;
        }
        if !scene.raids.is_empty()
            || distance(at, scene.center) <= 14
            || scene.ground_defenses.iter().any(|&d| distance(at, d) <= 7)
        {
            continue;
        }
        let Some(&front) = scene.threats.iter().min_by_key(|&&t| distance(at, t)) else {
            continue;
        };
        if distance(at, front) >= distance(scene.center, front) {
            continue;
        }
        let level = test.level(at.0, at.1);
        for dy in -5..=5 {
            for dx in -5..=5 {
                let cell = (at.0 + dx, at.1 + dy);
                if distance(cell, at) <= 5 && distance(cell, front) < distance(at, front) {
                    candidates.push((distance(cell, front), cell.0 - w / 2, cell.1 - h / 2, level));
                }
            }
        }
    }
    if let Some(site) = place_at_income_post(test, production_control) {
        return Some(site);
    }
    candidates.sort_unstable();
    candidates
        .into_iter()
        .find_map(|(_, x, y, level)| test.admits(x, y, level))
        .or_else(|| capture_guard_site(test))
}

/// The middle of `owner`'s base: its plan centre, else its base origin.
fn base_middle(houses: &Houses, owner: InternedId) -> Option<(i32, i32)> {
    let house = houses.get(&owner)?;
    let center = match house.base_plan_center() {
        (0, 0) => house.base_origin(),
        center => center,
    };
    (center != (0, 0)).then_some((i32::from(center.0), i32::from(center.1)))
}

/// The start places other than `owner`'s that may hold an enemy, as its
/// commander reads them (`vera_commander::view::start_places`), without the
/// one nearest `center` (its own).
fn enemy_starts(
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    interner: &StringInterner,
    owner: InternedId,
    center: (i32, i32),
    coordinated: bool,
) -> Vec<(i32, i32)> {
    let mut starts: Vec<(i32, i32)> = if coordinated && !session.mp_start_waypoints().is_empty() {
        session
            .mp_start_waypoints()
            .iter()
            .filter_map(|(slot, &cell)| {
                let friendly = session.start_slot_houses().get(slot).is_some_and(|&other| {
                    other != owner
                        && alliances.is_allied(interner, owner, other)
                        && alliances.is_allied(interner, other, owner)
                });
                (!friendly && cell.0 != 0 && cell.1 != 0)
                    .then_some((i32::from(cell.0), i32::from(cell.1)))
            })
            .collect()
    } else {
        (0..8)
            .filter_map(|index| session.waypoint_cell(index))
            .filter(|&(x, y)| x > 0 && y > 0)
            .map(|(x, y)| (i32::from(x), i32::from(y)))
            .collect()
    };
    if let Some(own) = (0..starts.len()).min_by_key(|&index| {
        let (x, y) = starts[index];
        (
            i64::from(x - center.0).pow(2) + i64::from(y - center.1).pow(2),
            index,
        )
    }) {
        starts.remove(own);
    }
    starts
}

/// The longest a ship of type `ty` fires on land, in cells; 0 for none.
fn ship_reach(rules: &RuleSet, ty: &ObjectType) -> i32 {
    [
        ty.primary(),
        ty.weapon_at(crate::rules::object_type::WEAPON_SLOT_SECONDARY),
    ]
    .into_iter()
    .flatten()
    .filter_map(|weapon| rules.weapon(weapon))
    .filter(|weapon| {
        weapon
            .projectile
            .as_deref()
            .and_then(|projectile| rules.projectile(projectile))
            .is_none_or(|projectile| projectile.ag)
    })
    .map(|weapon| weapon.range_leptons.max(0) / 256)
    .max()
    .unwrap_or(0)
}

/// What `test.owner` knows when it sites tech building `test.ty`
/// ([`Scene`]); `None` without a base middle.
pub(crate) fn read_scene(test: &OpenSiteTest) -> Option<Scene> {
    let (rules, owner, ty) = (test.rules, test.owner, test.ty);
    let industry = tuning(test.houses, rules, owner)
        .filter(|t| t.next_gen)
        .and_then(|_| {
            crate::sim::ai_tower_caps::industrial_center(
                &test.substrate.entities, test.interner, rules, owner,
            )
        });
    let center = industry
        .map(|(x, y)| (i32::from(x), i32::from(y)))
        .or_else(|| base_middle(test.houses, owner))?;
    let house = test.houses.get(&owner)?;
    let own_gap = blast_gap(rules, ty);
    let explosive = explodes(ty);
    let mut scene = Scene {
        center,
        industry,
        ..Scene::default()
    };
    for (id, entity) in test.substrate.entities.iter_sorted() {
        if entity.owner() != owner || !entity.category().is_structure() {
            continue;
        }
        let Some(status) = test.substrate.entities.status(id) else {
            continue;
        };
        if status.in_limbo() || status.is_dying() {
            continue;
        }
        let Some(other) = test.interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if other.wall {
            continue;
        }
        let at = (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        );
        let size = foundation_size(other);
        let core = has_door_or_dock(other);
        let gap = if core {
            Some(own_gap)
        } else if is_tech_building(other) && explodes(other) {
            Some(blast_gap(rules, other))
        } else if explosive && is_tech_building(other) {
            Some(own_gap)
        } else {
            None
        };
        if let Some(gap) = gap {
            scene.keep.push(Keep { at, size, gap });
        }
        if other.is_base_defense {
            let middle = (at.0 + size.0 / 2, at.1 + size.1 / 2);
            scene.defenses.push(middle);
            if other.anti_armor_value > 0 || other.anti_infantry_value > 0 {
                scene.ground_defenses.push(middle);
            }
        }
    }
    let state = house.vera_commander();
    // The commander's own clock.
    let frame = test.session.battle_frame();
    let mut bases: BTreeMap<InternedId, (i64, i64, i64)> = BTreeMap::new();
    let mut ships = false;
    let mut reach = SHIP_RANGE;
    if let Some(state) = state {
        for remembered in state.memory.objects.values() {
            if test
                .alliances
                .is_allied(test.interner, owner, remembered.owner)
            {
                continue;
            }
            let cell = (i32::from(remembered.cell.0), i32::from(remembered.cell.1));
            let kind = test.interner.object_type(remembered.type_id, rules);
            if kind.is_some_and(|kind| kind.naval) {
                ships = true;
                if !remembered.building
                    && let Some(kind) = kind
                {
                    reach = reach.max(ship_reach(rules, kind));
                }
            }
            if remembered.building {
                let base = bases.entry(remembered.owner).or_default();
                *base = (
                    base.0 + i64::from(cell.0),
                    base.1 + i64::from(cell.1),
                    base.2 + 1,
                );
            } else if !remembered.lost
                && frame.saturating_sub(remembered.seen) <= RAID_FRAMES
                && distance(cell, center) <= RAID_NEAR
            {
                scene.raids.push(cell);
            }
        }
    }
    let known: Vec<(i32, i32)> = bases
        .values()
        .map(|&(x, y, n)| ((x / n) as i32, (y / n) as i32))
        .collect();
    scene.threats.extend(known.iter().copied());
    let coordinated = house
        .ai_rules(rules)
        .vera_brain_tuning()
        .is_some_and(|tuning| tuning.next_gen);
    for start in enemy_starts(
        test.session,
        test.alliances,
        test.interner,
        owner,
        center,
        coordinated,
    ) {
        let seen =
            state.is_some_and(|state| state.memory.start_seen((start.0 as u16, start.1 as u16)));
        if !seen && known.iter().all(|&base| distance(base, start) > START_NEAR) {
            scene.threats.push(start);
        }
    }
    let naval = state.is_some_and(|state| {
        state.army.naval_reach == Some(true) || state.army.land_reach == Some(false)
    }) || ships;
    if naval {
        let terrain = test.terrain;
        let range = reach.min(SHIP_RANGE_MOST);
        // Remote sites need shore distances across the map. Limit the
        // flood fill to the actual terrain even for an off-centre base.
        let (origin, size) = if coordinated {
            ((0, 0), (i32::from(terrain.width()), i32::from(terrain.height())))
        } else {
            let margin = SITE_REACH + 4 + range + 1;
            (
                (center.0 - margin, center.1 - margin),
                (2 * margin + 1, 2 * margin + 1),
            )
        };
        let water = LandType::Water.as_index();
        scene.shore = Some(Shore::read(
            origin,
            size,
            range,
            |x, y| {
                let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                    return false;
                };
                terrain
                    .cell(x, y)
                    .is_some_and(|cell| cell.land_type == water)
            },
        ));
    }
    Some(scene)
}

/// Whether the two rings round the foundation at `at` of `size` hold no
/// building, terrain object, wall overlay or impassable ground: a wall's ring
/// and a way round it.
fn room_round(test: &OpenSiteTest, at: (i32, i32), size: (i32, i32)) -> bool {
    let overlays = test.map.overlay_grid.as_ref();
    let registry = test.rules.overlay_registry();
    (at.1 - 2..at.1 + size.1 + 2).all(|y| {
        (at.0 - 2..at.0 + size.0 + 2).all(|x| {
            let inside = (at.0..at.0 + size.0).contains(&x) && (at.1..at.1 + size.1).contains(&y);
            if inside {
                return true;
            }
            let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
                return false;
            };
            test.substrate
                .occupancy
                .first_building_on_layer(x, y, MovementLayer::Ground)
                .is_none()
                && !test.terrain_objects.cell_index().contains_key(&(x, y))
                && !overlays.is_some_and(|grid| {
                    x < grid.width()
                        && y < grid.height()
                        && grid
                            .cell(x, y)
                            .overlay_id
                            .is_some_and(|id| registry.flags(id).is_some_and(|ov| ov.wall))
                })
                && test
                    .terrain
                    .cell(x, y)
                    .is_some_and(|cell| !cell.outside_playfield && !cell.ground_walk_blocked)
        })
    })
}

/// Conservative candidate top-left bounding boxes for `ty` admitted by live
/// build-area providers of `owner` (matching `production::is_within_build_area`).
pub(crate) fn build_area_provider_boxes(test: &OpenSiteTest, size: (i32, i32)) -> Vec<(i32, i32, i32, i32)> {
    let adjacent = test.ty.adjacent;
    if adjacent < 0 {
        return Vec::new();
    }
    let expansion = adjacent.saturating_add(1);
    let pad_min_x = size.0.saturating_sub(1).saturating_add(expansion);
    let pad_min_y = size.1.saturating_sub(1).saturating_add(expansion);
    let has_mobile = test.rules.has_mobile_base_normal();
    let mut boxes = Vec::new();
    for category in [
        EntityCategory::Structure,
        EntityCategory::Unit,
        EntityCategory::Infantry,
    ] {
        if !category.is_structure() && !has_mobile {
            continue;
        }
        for (entity, status) in test
            .substrate
            .entities
            .values_of_category_with_status(category)
        {
            let Some(existing) =
                crate::sim::world::entity_object_type(test.interner, entity, test.rules)
            else {
                continue;
            };
            if !crate::sim::production::entity_provides_build_area_for_owner(
                entity,
                status,
                existing,
                test.interner,
                test.session,
                &test.alliances,
                test.rules,
                test.owner,
            ) {
                continue;
            }
            let mut pmin_x = i32::MAX;
            let mut pmax_x = i32::MIN;
            let mut pmin_y = i32::MAX;
            let mut pmax_y = i32::MIN;
            if !category.is_structure() {
                let (cx, cy) = (
                    i32::from(entity.position.rx()),
                    i32::from(entity.position.ry()),
                );
                pmin_x = cx;
                pmax_x = cx;
                pmin_y = cy;
                pmax_y = cy;
            } else {
                for (cx, cy) in crate::sim::occupancy::entity_occupancy_cells(entity) {
                    let (cx, cy) = (i32::from(cx), i32::from(cy));
                    pmin_x = pmin_x.min(cx);
                    pmax_x = pmax_x.max(cx);
                    pmin_y = pmin_y.min(cy);
                    pmax_y = pmax_y.max(cy);
                }
            }
            if pmin_x <= pmax_x && pmin_y <= pmax_y {
                boxes.push((
                    pmin_x.saturating_sub(pad_min_x),
                    pmax_x.saturating_add(expansion),
                    pmin_y.saturating_sub(pad_min_y),
                    pmax_y.saturating_add(expansion),
                ));
            }
        }
    }
    boxes
}

/// VERA improvement (`TechSiting=`): the site of tech building `test.ty` a
/// house VERA AI's commander plays builds ([`read_scene`], [`score`]), the
/// best legal site across all build areas for next-gen commanders; `None`
/// for any other building or house, or with no such site.
pub(crate) fn tech_site(test: &OpenSiteTest<'_>, production_control: bool) -> Option<(i16, i16)> {
    let (ty, houses, rules, owner) = (test.ty, test.houses, test.rules, test.owner);
    // Some rules mark strategic silos as base defenses or give them a
    // weapon. They must not fall through to the default front-line search.
    let strategic = tuning(houses, rules, owner).is_some_and(|t|t.next_gen)
        && !ty.wall && !ty.gate && !ty.naval && !ty.construction_yard
        && !ty.refinery && ty.factory_type().is_none() && ty.building_upgrade().host().is_none()
        && crate::sim::superweapon::type_super_weapons(ty)
            .any(|name| !crate::sim::commander_bridge::commander_takes_paradrop(rules,name));
    if !is_tech_building(ty) && !strategic {
        if tuning(houses, rules, owner).is_some_and(|t| t.next_gen)
            && let Some(brain) = houses.get(&owner).and_then(|h| h.vera_commander())
            && let Some(site) = missile_cover(test, &brain.memory)
        {
            return Some(site);
        }
        if ty.factory_type() == Some(crate::rules::object_type::FactoryType::InfantryType) {
            return place_at_income_post(test, production_control);
        }
        return forward_defense(test, production_control);
    }
    let tuning = tuning(test.houses, test.rules, test.owner)?;
    if !tuning.tech_siting {
        return None;
    }
    let walls = tuning.tech_walls && !ty.cloning;
    let scene = read_scene(test)?;
    let size = foundation_size(ty);
    let build_anywhere =
        crate::sim::cheats::debug_flags_for(test.session, test.debug_tools, test.houses, owner)
            .build_anywhere;
    let center = scene.center;
    let center_level = test.level(center.0, center.1);
    // Adjacent= can expand a provider box to the integer limit. Intersect
    // it with the map and the classic commander's reach before walking it.
    let bounds = |extent: u16, midpoint: i32, length: i32| {
        let last = i32::from(extent) - 1;
        if tuning.next_gen {
            (0, last)
        } else {
            let origin = midpoint - length / 2;
            ((origin - SITE_REACH).max(0), (origin + SITE_REACH).min(last))
        }
    };
    let (x0, x1) = bounds(test.terrain.width(), center.0, size.0);
    let (y0, y1) = bounds(test.terrain.height(), center.1, size.1);
    let boxes = if build_anywhere {
        vec![(x0, x1, y0, y1)]
    } else {
        build_area_provider_boxes(test, size)
    };
    let mut candidates = BTreeSet::new();
    for (left, right, top, bottom) in boxes {
        for y in top.max(y0)..=bottom.min(y1) {
            for x in left.max(x0)..=right.min(x1) {
                if test.terrain.index(x as u16, y as u16).is_some() {
                    candidates.insert((x, y));
                }
            }
        }
        if left <= x0 && right >= x1 && top <= y0 && bottom >= y1 {
            break;
        }
    }
    let mut sites = Vec::new();
    for at in candidates {
        let middle = (at.0 + size.0 / 2, at.1 + size.1 / 2);
        let (dx, dy) = (middle.0 - center.0, middle.1 - center.1);
        let order = (dx.abs().max(dy.abs()), dy, dx);
        let room = walls && room_round(test, at, size);
        let mut points = score(&scene, at, size, room);
        if tuning.next_gen {
            points -= exposure_penalty(&scene, middle);
            // Reward real separation even beyond the old search radius.
            points += 45 * i64::from(scene.threats.iter().chain(&scene.raids)
                .map(|&t| distance(middle, t)).min().unwrap_or(0));
        }
        sites.push((points, order, at));
    }
    sites.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    // Every site in reach is tried, best first: the best ones often lie
    // past the build area, behind the base, and a cut-off list would leave
    // the building to the base's own search, beside the core.
    let found = sites
        .iter()
        .enumerate()
        .find_map(|(rank, &(points, _, at))| {
            let level = if tuning.next_gen { test.level(at.0, at.1) } else { center_level };
            test.admits(at.0, at.1, level)
                .map(|site| (rank, points, site))
        });
    match found {
        Some((rank, points, site)) => {
            log::debug!(
                "{} sites {} at ({}, {}): {points} points, best open of {} sites ({rank} better ones refused)",
                test.houses.display_name(test.owner, test.interner),
                ty.id,
                site.0,
                site.1,
                sites.len()
            );
            Some(site)
        }
        None => {
            log::debug!(
                "{} finds no open site for {}",
                test.houses.display_name(test.owner, test.interner),
                ty.id
            );
            None
        }
    }
}

/// The cells round the foundation at `at` of `size`, `ring` cells out.
pub(crate) fn ring_cells(at: (i32, i32), size: (i32, i32), ring: i32) -> Vec<(i32, i32)> {
    let (left, top, right, bottom) = (
        at.0 - ring,
        at.1 - ring,
        at.0 + size.0 - 1 + ring,
        at.1 + size.1 - 1 + ring,
    );
    let mut cells = Vec::new();
    for x in left..=right {
        cells.push((x, top));
        cells.push((x, bottom));
    }
    for y in top + 1..bottom {
        cells.push((left, y));
        cells.push((right, y));
    }
    cells
}

/// VERA improvement (`TechWalls=`): for a house VERA AI's commander plays
/// with `TechWalls=` on, whether a cell holds a wall of its own. The
/// open-site test ([`OpenSiteTest::admits`]) keeps such walls out of the
/// ring round a site as it keeps buildings, so no door or dock it places
/// later opens onto a tech building's walls. `None` for any other house.
pub(crate) fn ring_walls<'a>(test: &OpenSiteTest<'a>) -> Option<impl Fn(u16, u16) -> bool + 'a> {
    if !tuning(test.houses, test.rules, test.owner)?.tech_walls {
        return None;
    }
    let grid = test.map.overlay_grid.as_ref()?;
    let owner = test.owner;
    Some(move |x, y| {
        let cell = grid.cell(x, y);
        cell.overlay_id.is_some() && cell.wall_owner == Some(owner)
    })
}

/// VERA improvement (`TechWalls=`): whether placing building `ty` (with a door
/// or dock) at `site` would touch one of `owner`'s own walls on its ring.
pub(crate) fn door_touches_tech_wall(
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    site: (i16, i16),
) -> bool {
    if site == (0, 0)
        || ty.naval
        || !has_door_or_dock(ty)
        || !tech_walls_enabled(houses, rules, owner)
    {
        return false;
    }
    let Some(grid) = map.overlay_grid.as_ref() else {
        return false;
    };
    ring_cells(
        (i32::from(site.0), i32::from(site.1)),
        foundation_size(ty),
        1,
    )
    .into_iter()
    .any(|(x, y)| {
        let (Ok(ux), Ok(uy)) = (u16::try_from(x), u16::try_from(y)) else {
            return false;
        };
        if ux >= grid.width() || uy >= grid.height() {
            return false;
        }
        let cell = grid.cell(ux, uy);
        cell.overlay_id.is_some() && cell.wall_owner == Some(owner)
    })
}

/// VERA improvement (`TechWalls=`): whether wall `ty` that a house VERA AI's
/// commander plays with `TechWalls=` on would go up at `site` beside one of
/// its construction yards, factories or refineries: one that took a cell of
/// a tech building's ring, or came beside it, before the ring's walls went
/// up, so the wall would stand at its door or dock. The yard drops such a
/// wall and its node.
pub(crate) fn wall_by_door(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    site: (i16, i16),
) -> bool {
    if !ty.wall || !tuning(houses, rules, owner).is_some_and(|tuning| tuning.tech_walls) {
        return false;
    }
    by_door(
        substrate,
        interner,
        rules,
        owner,
        tuning(houses, rules, owner).is_some_and(|t| t.next_gen && t.guard),
        (i32::from(site.0), i32::from(site.1)),
    )
}

/// VERA improvement (`TechWalls=`): whether wall `ty` that a house VERA AI's
/// commander plays with `TechWalls=` on, going up at `site`, would fill a
/// cell beside one of its construction yards, factories or refineries
/// ([`wall_by_door`]): the free fill to another wall of its own in line
/// (`GuardRange=`) would close the door it leaves open. The yard drops such
/// a wall and its node.
#[allow(clippy::too_many_arguments)]
pub(crate) fn fill_by_door(
    bounds: Option<PlayfieldBounds>,
    placement_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    owner: InternedId,
    ty: &ObjectType,
    site: (i16, i16),
) -> bool {
    if !ty.wall || !tuning(houses, rules, owner).is_some_and(|tuning| tuning.tech_walls) {
        return false;
    }
    let (Some(registry), Ok(x), Ok(y)) = (registry, u16::try_from(site.0), u16::try_from(site.1))
    else {
        return false;
    };
    crate::sim::production::wall_autofill_preview(
        bounds,
        placement_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        houses,
        map,
        rules,
        registry,
        ty,
        (x, y),
        owner,
    )
    .into_iter()
    .any(|(x, y)| {
        by_door(
            substrate,
            interner,
            rules,
            owner,
            tuning(houses, rules, owner).is_some_and(|t| t.next_gen && t.guard),
            (i32::from(x), i32::from(y)),
        )
    })
}

/// Whether one of `owner`'s construction yards, factories or refineries
/// stands on a cell of the eight round `cell` or on it.
fn by_door(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    rules: &RuleSet,
    owner: InternedId,
    protect_yard: bool,
    cell: (i32, i32),
) -> bool {
    (-1..=1).any(|dy| {
        (-1..=1).any(|dx| {
            let (Ok(x), Ok(y)) = (u16::try_from(cell.0 + dx), u16::try_from(cell.1 + dy)) else {
                return false;
            };
            substrate
                .occupancy
                .first_building_on_layer(x, y, MovementLayer::Ground)
                .and_then(|id| substrate.entities.get(id))
                .filter(|entity| entity.owner() == owner)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                .is_some_and(|b| has_door_or_dock(b) && !(protect_yard && wallable_yard(b)))
        })
    })
}

/// The posts of the wall ring round a building of `size` at `at` (the cells
/// of [`ring_cells`] one out), for a wall that fills free up to `reach`
/// cells to another of its own in line (`GuardRange=`,
/// [`crate::sim::production::autofill_walls`]): the corners and, along each
/// side, a cell every `reach` cells from its first corner, so every post
/// has the next within `reach`. With `reach` 1 or less, every cell.
pub(crate) fn ring_posts(at: (i32, i32), size: (i32, i32), reach: i32) -> BTreeSet<(i32, i32)> {
    let (left, top, right, bottom) = (at.0 - 1, at.1 - 1, at.0 + size.0, at.1 + size.1);
    let step = reach.max(1);
    let along = |from: i32, to: i32| {
        let mut cells: Vec<i32> = (0..)
            .map(|i| from + i * step)
            .take_while(|&v| v < to)
            .collect();
        cells.push(to);
        cells
    };
    let mut posts = BTreeSet::new();
    for x in along(left, right) {
        posts.insert((x, top));
        posts.insert((x, bottom));
    }
    for y in along(top, bottom) {
        posts.insert((left, y));
        posts.insert((right, y));
    }
    posts
}

/// VERA improvement (`TechWalls=`): for a house VERA AI's commander plays with
/// `TechWalls=` on exiting a wall, locks placement strictly to `node`'s planned
/// cell when that cell still borders a live non-wall building of `owner`.
/// Returns `Some(Ok(site))` to use that planned cell, `Some(Err(()))` to
/// abandon the wall without running the base search, or `None` when `ty` is
/// not a wall or `TechWalls=` is off.
pub(crate) fn planned_tech_wall_site(
    substrate: &ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    node: Option<usize>,
) -> Option<Result<(i16, i16), ()>> {
    if !ty.wall || !tech_walls_enabled(houses, rules, owner) {
        return None;
    }
    let index = match node {
        Some(index) => index,
        None => return Some(Err(())),
    };
    let packed_cell = houses
        .get(&owner)
        .and_then(|house| house.base_plan().nodes().get(index))
        .map_or(0, |node| node.packed_cell);
    if packed_cell == 0
        || !wall_cell_protects_own_building(
            &substrate.occupancy,
            &substrate.entities,
            rules,
            owner,
            packed_cell,
        )
    {
        return Some(Err(()));
    }
    Some(Ok(unpack_base_plan_cell(packed_cell)))
}

/// VERA improvement (`TechWalls=`): rings tech building `ty`, just placed at
/// `site` by `owner`, with the side's wall (`[AI] ConcreteWalls=`): wall
/// nodes right after its node `node` in the base plan (at the end without
/// one), as the original's `AI_BuildWalls` puts them after the building it
/// walls, for each cell round it that holds none yet ([`wall_ring`]). Only
/// for a building no unit comes out of (not a Cloning Vats), only
/// where every such cell takes a wall, the next ring holds no
/// building (a way round), no construction yard, factory or refinery lies
/// within `CORE_GAP` cells (their doors and docks), no wall of its own lies
/// in line within the wall's fill reach (`GuardRange=`, which would join
/// it), and it has its posts' cost and `WALL_SPARE` to spare. The posts'
/// nodes come first ([`ring_posts`]): their fills put up the rest for
/// nothing. The walls it planned, as a count.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_tech_walls(
    bounds: Option<PlayfieldBounds>,
    placement_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    map: &WorldMap,
    rules: &RuleSet,
    owner: InternedId,
    ty: &ObjectType,
    site: (i16, i16),
    node: Option<usize>,
    registry: Option<&OverlayTypeRegistry>,
) -> usize {
    if ty.wall || !tuning(houses, rules, owner).is_some_and(|tuning| tuning.tech_walls) {
        return 0;
    }
    let Some(terrain) = map.resolved_terrain.as_ref() else {
        return 0;
    };
    let test = OpenSiteTest {
        bounds,
        placement_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        alliances,
        houses,
        map,
        terrain,
        rules,
        owner,
        ty,
    };
    // Deployed yards never pass through the construction queue. Revisit them
    // after another building completes, without duplicating pending wall nodes.
    let ring = if is_tech_building(ty) {
        wall_ring(&test, site, registry)
    } else {
        let Some(house) = houses.get(&owner) else {
            return 0;
        };
        if !tuning(houses, rules, owner).is_some_and(|t| t.next_gen && t.guard)
            || house.economy().available_money() < 5000
            || house.base_plan().nodes().iter().any(|n| {
                rules.building_type_at(n.type_or_control).is_some_and(|b| b.wall)
                    && !crate::sim::ai_base_building::node_satisfied(
                        substrate, map.overlay_grid.as_ref(), rules, owner, n,
                        registry.or(Some(rules.overlay_registry())),
                    )
            })
            || !established(&test)
        {
            return 0;
        }
        let core = crate::sim::ai_tower_caps::industrial_center(
            &substrate.entities, interner, rules, owner,
        );
        let Some(ring) = substrate.entities.iter_sorted().find_map(|(id, b)| {
            if core.is_some_and(|home| crate::sim::commander_state::distance_sq(
                home, (b.position.rx(), b.position.ry())) > 16*16) {
                return None;
            }
            if b.owner() != owner
                || !b.category().is_structure()
                || !substrate
                    .entities
                    .status(id)
                    .is_some_and(|s| s.is_object_alive() && !s.is_dying() && !s.in_limbo())
            {
                return None;
            }
            let yard = interner
                .object_type(b.type_ref(), rules)
                .filter(|b| wallable_yard(b))?;
            let pos = (
                i16::try_from(b.position.rx()).ok()?,
                i16::try_from(b.position.ry()).ok()?,
            );
            wall_ring(&OpenSiteTest { ty: yard, ..test }, pos, registry).ok()
        }) else {
            return 0;
        };
        Ok(ring)
    };
    let (wall, needed, posts) = match ring {
        Ok(ring) => ring,
        Err(reason) => {
            log::debug!(
                "{} leaves {} at ({}, {}) unwalled: {reason}",
                houses.display_name(owner, interner),
                ty.id,
                site.0,
                site.1
            );
            return 0;
        }
    };
    let Some(house) = houses.get_mut(&owner) else {
        return 0;
    };
    let plan = house.base_plan_mut();
    let at = node.filter(|&index| index < plan.nodes().len());
    for (i, &(x, y)) in needed.iter().enumerate() {
        let wall_node = BasePlanNode {
            type_or_control: wall,
            packed_cell: pack_base_plan_cell(x, y),
            filled: false,
            retry_count: 0,
        };
        match at {
            Some(index) => plan.insert_after(index + i, wall_node),
            None => {
                let end = plan.nodes().len();
                plan.insert(end, wall_node);
            }
        }
    }
    log::info!(
        "{} walls in {} at ({}, {}): {} walls, {} posts",
        houses.display_name(owner, interner),
        ty.id,
        site.0,
        site.1,
        needed.len(),
        posts
    );
    needed.len()
}

/// The side's wall type of `test.owner`, the cells round tech building
/// `test.ty` at `site` that take a wall of it, its posts first
/// ([`ring_posts`]), and how many are posts ([`plan_tech_walls`]), or why
/// none go up.
fn wall_ring(
    test: &OpenSiteTest,
    site: (i16, i16),
    registry: Option<&OverlayTypeRegistry>,
) -> Result<(i32, Vec<(i32, i32)>, usize), &'static str> {
    let (rules, owner, ty) = (test.rules, test.owner, test.ty);
    // Cloned infantry walk out of a Cloning Vats: a ring would shut them in.
    if ty.cloning {
        return Err("units come out of it");
    }
    let Some(house) = test.houses.get(&owner) else {
        return Err("no house");
    };
    let wall = crate::sim::ai_base_building::wall_type(rules, house.side_index());
    let Some(wall_ty) = rules.building_type_at(wall) else {
        return Err("no wall for its side");
    };
    if !wall_ty.wall {
        return Err("side wall type is not a wall");
    }
    if rules.phobos() && rules.general.ai_clean_wall_node && !ty.protect_with_wall {
        return Err("cleaned by phobos AICleanWallNode");
    }
    if wall_ty.tech_level < 0 || wall_ty.tech_level > house.tech_level() {
        return Err("wall tech level unavailable");
    }
    let country = crate::sim::ai_buildable::CountryBuildMasks::for_country(
        rules,
        test.interner.resolve(house.house_type_id()),
    );
    if !crate::sim::ai_buildable::candidate_allowed(
        wall_ty,
        country,
        house.side_index(),
        test.session.game_options().super_weapons,
        rules,
    ) {
        return Err("wall not allowed for country");
    }
    if !crate::sim::production::owns_prerequisites(
        &test.substrate.entities,
        test.interner,
        rules,
        house,
        wall_ty,
    ) {
        return Err("missing wall prerequisites");
    }
    let registry = registry.unwrap_or(rules.overlay_registry());
    let Some(overlay) = crate::sim::production::linked_wall_overlay_id(wall_ty, registry) else {
        return Err("no wall overlay");
    };
    let at = (i32::from(site.0), i32::from(site.1));
    let size = foundation_size(ty);
    let ring = ring_cells(at, size, 1);
    let overlays = test.map.overlay_grid.as_ref();
    let walled = |x: i32, y: i32| {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return false;
        };
        overlays.is_some_and(|grid| {
            x < grid.width() && y < grid.height() && {
                let cell = grid.cell(x, y);
                cell.overlay_id == Some(overlay) && cell.wall_owner == Some(owner)
            }
        })
    };
    let building = |x: i32, y: i32| {
        let (Ok(x), Ok(y)) = (u16::try_from(x), u16::try_from(y)) else {
            return None;
        };
        test.substrate
            .occupancy
            .first_building_on_layer(x, y, MovementLayer::Ground)
    };
    // A wall fills free to another of its own in line up to its
    // `GuardRange=` (`autofill_walls`): only the posts are bought.
    let fill = wall_ty.guard_range.map_or(0, |range| range.to_num::<i32>());
    let posts = ring_posts(at, size, fill);
    let (mut needed, rest): (Vec<(i32, i32)>, Vec<(i32, i32)>) = ring
        .iter()
        .copied()
        .filter(|&(x, y)| !walled(x, y))
        .partition(|cell| posts.contains(cell));
    let post_count = needed.len();
    needed.extend(rest);
    if needed.is_empty() {
        return Err("walled in already");
    }
    let cost = wall_ty.cost.max(0).saturating_mul(post_count as i32);
    if house.economy().available_money() < cost.saturating_add(if wallable_yard(ty) {4000} else {WALL_SPARE}) {
        return Err("short of money");
    }
    // A way round the walls: ring 2 must be walkable ground free of buildings,
    // terrain objects and existing walls.
    let ring2_blocked = |(x, y): (i32, i32)| {
        let (Ok(ux), Ok(uy)) = (u16::try_from(x), u16::try_from(y)) else {
            return true;
        };
        if building(x, y).is_some()
            || test.terrain_objects.cell_index().contains_key(&(ux, uy))
            || overlays.is_some_and(|grid| {
                ux < grid.width()
                    && uy < grid.height()
                    && grid
                        .cell(ux, uy)
                        .overlay_id
                        .is_some_and(|id| registry.flags(id).is_some_and(|ov| ov.wall))
            })
        {
            return true;
        }
        test.terrain
            .cell(ux, uy)
            .is_none_or(|cell| cell.outside_playfield || cell.ground_walk_blocked)
    };
    if ring_cells(at, size, 2).into_iter().any(ring2_blocked) {
        return Err("no way round");
    }
    // No building with a door, dock or service pad that the walls would crowd.
    let crowds = (3..=CORE_GAP)
        .flat_map(|ring| ring_cells(at, size, ring))
        .any(|(x, y)| {
            building(x, y)
                .and_then(|id| test.substrate.entities.get(id))
                .and_then(|entity| test.interner.object_type(entity.type_ref(), rules))
                .is_some_and(has_door_or_dock)
        });
    if crowds && !wallable_yard(ty) {
        return Err("a factory or refinery door near");
    }
    let player_rules = house.commander_uses_player_rules(test.session.rule_policy());
    let owner_name = test.interner.resolve(owner);
    let takes_wall = |(x, y): (i32, i32)| {
        let (Ok(sx), Ok(sy), Ok(ux), Ok(uy)) = (
            i16::try_from(x),
            i16::try_from(y),
            u16::try_from(x),
            u16::try_from(y),
        ) else {
            return false;
        };
        crate::sim::build_site::can_place_building_at(
            test.bounds,
            test.placement_depth,
            &test.substrate.occupancy,
            &test.substrate.raw_cell_occupation,
            &test.substrate.entities,
            test.interner,
            test.terrain_objects,
            test.session,
            test.debug_tools,
            test.houses,
            Some(test.terrain),
            overlays,
            rules,
            Some(registry),
            wall_ty,
            (sx, sy),
            Some(owner),
            None,
            None,
        ) && (!player_rules
            || crate::sim::production::is_within_build_area(
                &test.substrate.occupancy,
                &test.substrate.entities,
                test.interner,
                test.session,
                test.debug_tools,
                test.alliances,
                test.houses,
                rules,
                owner_name,
                wall_ty,
                ux,
                uy,
            ))
    };
    if !needed.iter().copied().all(takes_wall) {
        return Err("a cell takes no wall");
    }
    // A wall of its own in line within the fill reach would join the ring
    // to it across the base; so would an active wall node it still plans.
    let planned: BTreeSet<(i32, i32)> = house
        .base_plan()
        .nodes()
        .iter()
        .filter(|node| node.type_or_control == wall && node.packed_cell != 0)
        .map(|node| {
            let (x, y) = unpack_base_plan_cell(node.packed_cell);
            (i32::from(x), i32::from(y))
        })
        .collect();
    let ring_set: BTreeSet<(i32, i32)> = ring.iter().copied().collect();
    let reach = wall_ty
        .guard_range
        .map_or(0, |range| range.to_num::<i32>())
        .max(0)
        + 1;
    let joins = needed.iter().any(|&(x, y)| {
        [(0, -1), (1, 0), (0, 1), (-1, 0)]
            .into_iter()
            .any(|(dx, dy)| {
                for step in 1..=reach {
                    let cell = (x + dx * step, y + dy * step);
                    if ring_set.contains(&cell) || building(cell.0, cell.1).is_some() {
                        return false;
                    }
                    if walled(cell.0, cell.1) || planned.contains(&cell) {
                        return true;
                    }
                }
                false
            })
    });
    if joins {
        return Err("a wall in line would join it");
    }
    Ok((wall, needed, post_count))
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_tech_sites_tests.rs"]
mod tests;
