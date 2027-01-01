//! VERA commanders share a survey of the entire battlefield. No player
//! shroud, allied sight, gap or satellite is read or changed. Detection
//! of concealed objects still depends on the observing house.

use std::sync::Arc;
use vera20k_util::util::lookup_hash::{LookupMap, LookupSet};

use super::model::{Force, Kind, Profile, Profiles, TechSite, distance_sq};
use crate::map::entities::EntityCategory;
use crate::rules::mission_data::MissionType;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

pub(crate) use crate::sim::commander_state::{BLOCK, Memory, Remembered};

/// Whether `object` is a building infantry fired out of when last seen.
#[inline]
pub(crate) fn is_garrisoned(object: &Remembered, profile: &Profile) -> bool {
    profile.occupy_fire && !object.cargo.is_empty()
}

/// `Doing` of infantry undeploying (`Infantry522510`'s Undeploy31).
const UNDEPLOY_DOING: i32 = 31;

/// One of the house's own objects.
#[derive(Clone, Debug)]
pub(crate) struct Own {
    pub id: u64,
    pub type_id: InternedId,
    pub kind: Kind,
    pub cell: (u16, u16),
    pub hp: i32,
    pub mission: Option<MissionType>,
    /// A member of a team (a map's own AI team), or with `KeepCaptureFate=`
    /// a captured unit on its way into its own Grinder or Bio Reactor: not
    /// the commander's.
    pub in_team: bool,
    pub category: EntityCategory,
    pub ammo_full: bool,
    /// An aircraft or jumpjet up in the air, not on its pad or the ground.
    pub airborne: bool,
    /// A ground unit on a bridge's deck.
    pub on_bridge: bool,
    /// The passengers it carries.
    pub passengers: u32,
    /// For a carrier its passengers fire out of or whose gunner picks its
    /// weapon: their types, the first aboard (the gunner) first.
    pub cargo: Vec<InternedId>,
    /// A ground unit held by a building: driving out of its factory, or at
    /// a dock. An order would pull it off the factory's exit track and leave
    /// it stuck inside, so it gets none until it is free.
    pub docked: bool,
    /// Infantry or simple deployer deployed to fire its deployed weapon.
    pub deployed: bool,
    /// Simple deployer (`IsSimpleDeployer=`, e.g. Siege Chopper) currently
    /// descending to land or playing its deploy/undeploy animation.
    pub deploy_transitioning: bool,
    /// Disguised as another house (e.g. an Allied Spy wearing an enemy uniform).
    pub disguised_as_enemy: bool,
    /// Currently invulnerable (Iron Curtain or Force Shield).
    pub invulnerable: bool,
}

/// One allied (non-owned) object on the map, used to keep friendly
/// superweapons from killing allied infantry or warping allied armor.
#[derive(Clone, Debug)]
pub(crate) struct AlliedObject {
    pub cell: (u16, u16),
    pub category: EntityCategory,
    pub type_id: InternedId,
}

/// One enemy object the commander sees now.
#[derive(Clone, Debug)]
pub(crate) struct Seen {
    pub id: u64,
    pub owner: InternedId,
    pub type_id: InternedId,
    pub kind: Kind,
    pub cell: (u16, u16),
    pub hp: i32,
    /// On a bridge's deck.
    pub on_bridge: bool,
    /// Who fires out of it, by type: a building occupied (`RateGarrisons=`).
    pub cargo: Vec<InternedId>,
    /// Currently invulnerable (Iron Curtain or Force Shield).
    pub invulnerable: bool,
}

/// Information common to all commanders thinking on this frame. Only
/// objects whose identity needs a sensor check require another store read.
struct Contact {
    seen: Seen,
    check: Option<u32>,
    tech: bool,
    hut: bool,
    neutral: bool,
}

/// The strategic map uses one real objective per local group of like
/// ground troops. Count every member when weighing forces and production.
/// Individual contacts stay available by id to all opposing commanders.
#[derive(Default)]
pub(super) struct Formation {
    pub(super) force: Force,
    pub(super) vehicles: i32,
    members: Arc<Troops>,
}

const SECTOR: u16 = 24;
type Cell = (u16, u16);

/// A local index for planners that query many positions in the same think.
/// It includes individual formation members as well as strategic sightings.
pub(super) struct ContactGrid<'a> {
    rows: std::collections::BTreeMap<Cell, Vec<&'a Seen>>,
}

impl<'a> ContactGrid<'a> {
    pub(super) fn new(contacts: impl Iterator<Item = &'a Seen>) -> Self {
        let mut rows = std::collections::BTreeMap::<Cell, Vec<&Seen>>::new();
        for unit in contacts {
            rows.entry((unit.cell.0 / SECTOR, unit.cell.1 / SECTOR))
                .or_default().push(unit);
        }
        Self { rows }
    }

    pub(super) fn within(&self, at: Cell, radius: i32) -> impl Iterator<Item = &'a Seen> + '_ {
        let r = u16::try_from(radius.max(0)).unwrap_or(u16::MAX);
        let lo = (at.0.saturating_sub(r) / SECTOR, at.1.saturating_sub(r) / SECTOR);
        let hi = (at.0.saturating_add(r) / SECTOR, at.1.saturating_add(r) / SECTOR);
        self.rows.range(lo..=hi)
            .filter(move |((_, y), _)| (lo.1..=hi.1).contains(y))
            .flat_map(|(_, units)| units.iter().copied())
            .filter(move |unit| distance_sq(unit.cell, at) <= radius.saturating_mul(radius))
    }
}

/// Contacts that share a report still have exact positions. The whole
/// group of commanders uses this index to check raids at buildings,
/// gates and harvesters. The rows stay in encounter order.
#[derive(Clone, Default)]
struct Troops {
    rows: Vec<(u64, Option<Seen>)>,
    sectors: LookupMap<Cell, Vec<u32>>,
}

#[derive(Default)]
struct Side {
    owner: InternedId,
    slots: Vec<u32>,
    support: Force,
    vehicles: i32,
}

#[derive(Default)]
pub(crate) struct FrameWorldIndex {
    sides: Vec<Side>,
    contacts: Vec<Contact>,
    members: Arc<Troops>,
}

impl FrameWorldIndex {
    pub(crate) fn build(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        profiles: &Profiles,
    ) -> Self {
        let mut index = Self::default();
        index.rebuild(sim, rules, profiles, false);
        index
    }

    pub(crate) fn rebuild(
        &mut self,
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        profiles: &Profiles,
        group: bool,
    ) {
        self.sides.clear();
        self.contacts.clear();
        let members = Arc::make_mut(&mut self.members);
        let frame = sim.session().binary_frame();
        let entities = sim.entities();
        let interner = sim.interner();
        let houses = sim.houses();
        let civilian_owner =
            crate::sim::commander_bridge::civilian_house(sim, rules).filter(|id| {
                houses
                    .get(id)
                    .is_some_and(|house| house.multiplay_passive())
            });
        // A report for one type in one sector depends only on other
        // units of that house. Let each house fill its slots in ID order.
        #[derive(Default)]
        struct Survey<'a> {
            side: Side,
            actors: Vec<(u32, u32, &'a mut Option<Seen>)>,
            reports: Vec<Contact>,
            sectors: LookupMap<Cell, Vec<u32>>,
        }
        let mut work = Vec::new();
        let mut jobs = LookupMap::default();
        members.rows.resize_with(entities.len(), || (0, None));
        let mut rows = members.rows.iter_mut().enumerate();
        for slot in 0..entities.slot_count() {
            let Some(actor) = entities.live_slot(slot) else {
                continue;
            };
            let (index, (id, out)) = rows.next().expect("a row for each live slot");
            *id = actor.id();
            *out = None;
            let owner = actor.owner();
            let job = *jobs.entry(owner).or_insert_with(|| {
                let next = work.len();
                work.push(Survey {
                    side: Side {
                        owner,
                        ..Default::default()
                    },
                    ..Default::default()
                });
                next
            });
            work[job].actors.push((slot as u32, index as u32, out));
        }
        debug_assert!(rows.next().is_none());

        let observe = |idx: usize| {
            let object = entities.live_slot(idx)?;
            if object.status().in_limbo() || !object.hot().is_alive() {
                return None;
            }
            let entity = object.entity()?;
            let profile = profiles.get(entity.type_ref())?;
            let ent_owner = object.owner();
            let cell = (entity.position.rx(), entity.position.ry());
            let neutral = profile.occupy_fire
                && Some(ent_owner) == civilian_owner
                && entity.passenger_role().occupants().is_empty()
                && interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|ty| {
                        crate::sim::commander_bridge::garrison_passes_ownership(sim, entity, ty)
                    });
            let hut = profile.bridge_hut
                && crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(sim, cell);
            let check = crate::sim::commander_bridge::needs_identification(
                entity,
                entities.cloak(entity.stable_id()),
                profile.invisible,
            );
            let seen = Seen {
                id: entity.stable_id(),
                owner: ent_owner,
                type_id: entity.type_ref(),
                kind: profile.kind,
                cell,
                hp: object.hot().health().current(),
                on_bridge: object.status().on_bridge(),
                cargo: if profile.occupy_fire && profile.show_occupant_pips {
                    occupants(entities, entity)
                        .filter_map(|rider| {
                            let pip = interner.object_type(rider, rules)?.occupy_pip();
                            profiles.occupant_for_pip(pip)
                        })
                        .collect()
                } else {
                    Vec::new()
                },
                invulnerable: crate::sim::superweapon::invulnerability::is_invulnerable(
                    object.invulnerability().as_ref(),
                    frame,
                ),
            };
            Some((profile, seen, check, hut, neutral))
        };
        crate::sim::parallel::for_each_mut(&mut work, |job| {
            let side = &mut job.side;
            let _detached = sim
                .resolved_terrain()
                .map(|terrain| terrain.detach_cell_dummy());
            let mut fronts = LookupSet::default();
            for (slot, index, out) in job.actors.drain(..) {
                let Some((profile, seen, check, hut, neutral)) = observe(slot as usize) else {
                    continue;
                };
                side.slots.push(slot);
                let sector = (seen.cell.0 / SECTOR, seen.cell.1 / SECTOR);
                if group
                    && !check
                    && !seen.invulnerable
                    && !profile.flies
                    && !profile.naval
                    && matches!(seen.kind, Kind::Vehicle | Kind::Infantry)
                    && !fronts.insert((seen.type_id, sector))
                {
                    side.support.add(seen.type_id, profile, seen.hp);
                    side.vehicles += i32::from(seen.kind == Kind::Vehicle);
                    job.sectors.entry(sector).or_default().push(index);
                    *out = Some(seen);
                } else {
                    job.reports.push(Contact {
                        seen,
                        check: check.then_some(slot),
                        tech: profile.capturable_tech,
                        hut,
                        neutral,
                    });
                }
            }
        });
        members.sectors.clear();
        for job in work {
            if job.side.slots.is_empty() {
                continue;
            }
            self.sides.push(job.side);
            self.contacts.extend(job.reports);
            for (cell, indices) in job.sectors {
                members.sectors.entry(cell).or_default().extend(indices);
            }
        }
        self.contacts.sort_unstable_by_key(|row| row.seen.id);
        self.sides.sort_unstable_by_key(|side| side.slots[0]);
    }

    #[inline]
    pub(crate) fn owner_slots(&self, owner: InternedId) -> &[u32] {
        self.sides
            .iter()
            .find(|side| side.owner == owner)
            .map_or(&[], |side| side.slots.as_slice())
    }

    #[inline]
    pub(crate) fn owner_entity_count(&self, owner: InternedId) -> usize {
        self.owner_slots(owner).len()
    }
}

/// The house's reading of the match at one think.
pub(crate) struct View {
    pub frame: u32,
    pub owner: InternedId,
    pub enemies: Vec<InternedId>,
    /// Live owner slots in entity ID order.
    pub own: Vec<Own>,
    pub allies: Vec<AlliedObject>,
    /// Individual and formation objectives, in stable id order.
    pub seen: Vec<Seen>,
    pub(super) formation: Formation,
    pub base_center: (u16, u16),
    /// The map's start places, the house's own first.
    pub starts: Vec<(u16, u16)>,
    pub map_size: (u16, u16),
    /// Tech buildings an engineer can take (`Capturable=`,
    /// `NeedsEngineer=`), not the house's nor an ally's, that it has seen.
    pub tech: Vec<(u64, (u16, u16))>,
    /// Bridge repair huts it has seen whose bridge is broken: what an
    /// engineer's cursor offers to mend.
    pub huts: Vec<(u64, (u16, u16))>,
    /// Empty civilian buildings the first occupant can claim, nearest the base first.
    pub neutral_garrisons: Vec<(u64, (u16, u16))>,
}

impl View {
    #[cfg(all(test, tests_sim_commander))]
    pub(super) fn add_grouped_contact(&mut self, unit: Seen) {
        let members = Arc::make_mut(&mut self.formation.members);
        let sector = (unit.cell.0 / SECTOR, unit.cell.1 / SECTOR);
        members.sectors.entry(sector).or_default().push(members.rows.len() as u32);
        members.rows.push((unit.id, Some(unit)));
    }

    /// Before any enemy has built a yard, face the nearest rival MCV.
    /// Without a sighting use the closest other start, never slot order.
    pub(super) fn rival_start(&self) -> Option<Cell> {
        let distance = |&cell: &Cell| distance_sq(self.base_center, cell);
        self.seen
            .iter()
            .filter(|enemy| enemy.kind == Kind::Mcv)
            .map(|enemy| enemy.cell)
            .min_by_key(distance)
            .or_else(|| self.starts.iter().skip(1).copied().min_by_key(distance))
    }

    /// Area effects and base defense need actual bodies inside the area.
    /// Strategic orders use the individual objectives in `seen`.
    pub(super) fn contacts(&self) -> impl Iterator<Item = &Seen> {
        self.seen.iter().chain(self.formation_members())
    }

    /// The other members of strategic groups, each at its actual position.
    pub(super) fn formation_members(&self) -> impl Iterator<Item = &Seen> {
        self.formation
            .members
            .rows
            .iter()
            .filter_map(|(_, seen)| seen.as_ref())
            .filter(|unit| self.enemies.contains(&unit.owner))
    }

    /// Same encounter order as `contacts`. Each enemy appears once,
    /// even when the watched circles overlap.
    pub(super) fn intruders(
        &self,
        profiles: &Profiles,
        watched: impl Iterator<Item = (Cell, i32)>,
    ) -> Vec<&Seen> {
        self.nearby(watched, |enemy| {
            enemy.kind.fights() && !profiles.get(enemy.type_id).is_some_and(|p| p.airport_bound)
        })
    }

    pub(super) fn nearby(
        &self,
        watched: impl Iterator<Item = (Cell, i32)>,
        include: impl Fn(&Seen) -> bool,
    ) -> Vec<&Seen> {
        let sites: Vec<_> = watched
            .map(|(cell, r)| (cell, r.saturating_mul(r)))
            .collect();
        if sites.is_empty() {
            return Vec::new();
        }
        let attacks = |enemy: &Seen| {
            include(enemy)
                && sites
                    .iter()
                    .any(|&(cell, sq)| distance_sq(cell, enemy.cell) <= sq)
        };
        let mut found: Vec<_> = self.seen.iter().filter(|e| attacks(e)).collect();
        let reports = found.len();
        let troops = &self.formation.members;
        // The map's iteration order is arbitrary. Only the matching tail
        // is reordered below, by unique object ID, before any decision.
        for (&(x, y), sector) in &troops.sectors {
            let closest = |i: u16, at: u16| {
                let edge = i * SECTOR;
                at.clamp(edge, edge.saturating_add(SECTOR - 1))
            };
            if !sector.is_empty()
                && sites
                    .iter()
                    .any(|&((a, b), sq)| distance_sq((a, b), (closest(x, a), closest(y, b))) <= sq)
            {
                found.extend(
                    sector
                        .iter()
                        .filter_map(|&i| troops.rows[i as usize].1.as_ref())
                        .filter(|e| self.enemies.contains(&e.owner) && attacks(e)),
                );
            }
        }
        found[reports..].sort_unstable_by_key(|e| e.id);
        found
    }

    pub(super) fn unit(&self, id: u64) -> Option<&Own> {
        self.own
            .binary_search_by_key(&id, |unit| unit.id)
            .ok()
            .map(|i| &self.own[i])
    }

    pub(super) fn contact(&self, id: u64) -> Option<&Seen> {
        self.seen.iter().find(|enemy| enemy.id == id).or_else(|| {
            let all = &self.formation.members.rows;
            let unit = all[all.binary_search_by_key(&id, |row| row.0).ok()?]
                .1
                .as_ref()?;
            self.enemies.contains(&unit.owner).then_some(unit)
        })
    }

    /// With `garrisons` (`RateGarrisons=`) it reads who occupies the
    /// buildings infantry fires out of, its own and the enemy's.
    /// With `multi_tactics` (`MultiTactics=`) it classifies own spies as
    /// non-combatants (`Kind::Other`) and tracks simple-deployer state.
    pub(crate) fn read(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        profiles: &Profiles,
        owner: InternedId,
        garrisons: bool,
        multi_tactics: bool,
    ) -> Option<Self> {
        let index = FrameWorldIndex::build(sim, rules, profiles);
        Self::read_with_index(
            sim,
            rules,
            profiles,
            owner,
            garrisons,
            multi_tactics,
            &index,
        )
    }

    /// Reads the house's view using a shared per-frame [`FrameWorldIndex`],
    /// avoiding repeated full-world slot scans when multiple houses think on
    /// the same frame and keeping every output list in exact slot order.
    pub(crate) fn read_with_index(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        profiles: &Profiles,
        owner: InternedId,
        garrisons: bool,
        multi_tactics: bool,
        index: &FrameWorldIndex,
    ) -> Option<Self> {
        let interner = sim.interner();
        let houses = sim.houses();
        let house = houses.get(&owner)?;
        let relations = Relations::new(sim, owner);
        // Heights above the ground, read without touching the map's shared
        // query state.
        let cells = sim
            .resolved_terrain()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        let entities = sim.entities();
        let session = sim.session();
        let fog = sim.fog();
        let alliances = sim.house_alliances();
        let binary_frame = session.binary_frame();

        // Only the owner needs detailed orders and transport state.
        let own_slots = index.owner_slots(owner);
        let mut own = Vec::with_capacity(own_slots.len());
        for &slot_idx in own_slots {
            let Some(object) = entities.live_slot(slot_idx as usize) else {
                continue;
            };
            let status = object.status();
            let hot = object.hot();
            let Some(entity) = object.entity() else {
                continue;
            };
            let Some(profile) = profiles.get(entity.type_ref()) else {
                continue;
            };
            let cell = (entity.position.rx(), entity.position.ry());
            let simple_deployer =
                multi_tactics && crate::sim::commander_bridge::deploys_in_place(sim, entity, rules);
            let cargo: Vec<_> = if profile.open_topped || profile.gunner {
                // The hold lists the last aboard first.
                entity
                    .passenger_role()
                    .cargo()
                    .map(|cargo| {
                        cargo
                            .passengers()
                            .iter()
                            .rev()
                            .filter_map(|&id| entities.get(id))
                            .map(|passenger| passenger.type_ref())
                            .collect()
                    })
                    .unwrap_or_default()
            } else if garrisons && profile.occupy_fire {
                occupants(entities, entity).collect()
            } else {
                Vec::new()
            };
            own.push(Own {
                id: entity.stable_id(),
                type_id: entity.type_ref(),
                kind: if entity.is_harvester(sim.miner(entity.stable_id())) {
                    Kind::Harvester
                } else if multi_tactics && profile.spy {
                    Kind::Other
                } else {
                    profile.field_kind(profiles, entity.type_ref(), &cargo)
                },
                cell,
                hp: hot.health().current(),
                mission: hot.mission().effective().known(),
                in_team: crate::sim::commander_bridge::in_team(sim, entity.stable_id()),
                category: entity.category(),
                ammo_full: entity
                    .ammo()
                    .is_none_or(|ammo| ammo.max() <= 0 || ammo.current() >= ammo.max()),
                airborne: profile.flies
                    && cells.as_ref().is_some_and(|cells| {
                        crate::sim::movement::air_movement::is_high_flying_in_query(
                            entity, status, cells, None,
                        )
                    }),
                on_bridge: status.on_bridge(),
                passengers: entity.passenger_role().passenger_count(),
                cargo,
                // A flying vehicle can still be attached to the war
                // factory. Keep ordinary aircraft at their pads eligible.
                docked: if profile.flies {
                    entity.seldom.tether.partner()
                        .or_else(|| entity.seldom.radio_contacts.slot(0))
                        .and_then(|id| entities.get(id))
                        .filter(|b| b.owner() == owner && b.category().is_structure())
                        .and_then(|b| profiles.get(b.type_ref()))
                        .is_some_and(|b| super::supply::producer_matches(b, entity.category()))
                } else {
                    entity.seldom.tether.partner().is_some()
                        || entity.seldom.radio_contacts.slot(0)
                            .and_then(|contact| entities.get(contact))
                            .is_some_and(|contact| !relations.enemy(contact.owner()) && contact.category().is_structure())
                },
                deployed: entity.infantry_deploy_doing()
                    || entity
                        .mission_leaf
                        .as_infantry()
                        .is_some_and(|leaf| leaf.doing() == UNDEPLOY_DOING)
                    || (simple_deployer && entity.is_fully_deployed()),
                deploy_transitioning: (simple_deployer
                    && (entity.unit_deploying() || entity.landing_for_deploy()))
                    || crate::sim::commander_bridge::infantry_deploying(entity)
                    || entity
                        .mission_leaf
                        .as_infantry()
                        .is_some_and(|leaf| leaf.doing() == UNDEPLOY_DOING),
                disguised_as_enemy: entity
                    .active_disguise()
                    .and_then(|d| d.house())
                    .is_some_and(|house| house != owner && !relations.allied(house)),
                invulnerable: crate::sim::superweapon::invulnerability::is_invulnerable(
                    object.invulnerability().as_ref(),
                    binary_frame,
                ),
            });
        }

        debug_assert!(own.is_sorted_by_key(|unit| unit.id));
        let mut tech = Vec::new();
        let mut huts = Vec::new();
        let mut neutral_garrisons = Vec::new();
        let mut formation = Formation {
            members: Arc::clone(&index.members),
            ..Formation::default()
        };
        let mut allies = Vec::new();
        for side in &index.sides {
            let other = side.owner;
            if other == owner {
                continue;
            }
            if relations.enemy(other) {
                formation.force.merge(&side.support);
                formation.vehicles += side.vehicles;
            } else if relations.allied(other) {
                // Check friendly fire against every ally, including units
                // inside a formation.
                for &slot in &side.slots {
                    let unit = entities.live_slot(slot as usize)?.entity()?;
                    allies.push(AlliedObject {
                        cell: (unit.position.rx(), unit.position.ry()),
                        category: unit.category(),
                        type_id: unit.type_ref(),
                    });
                }
            }
        }
        let mut seen = Vec::with_capacity(index.contacts.len());
        for row in &index.contacts {
            let contact = &row.seen;
            if contact.owner == owner {
                continue;
            }
            if let Some(slot) = row.check {
                let entity = entities.live_slot(slot as usize)?.entity()?;
                if !crate::sim::commander_bridge::identified_by(
                    interner,
                    session,
                    fog,
                    alliances,
                    entity,
                    entities.cloak(entity.stable_id()),
                    rules,
                    owner,
                ) {
                    continue;
                }
            }
            let site = (contact.id, contact.cell);
            if row.tech && !relations.allied(contact.owner)
                && !(relations.enemy(contact.owner)
                    && profiles.get(contact.type_id).is_some_and(|p| p.tech_site == Some(TechSite::Outpost))
                    && house.ai_rules(rules).vera_brain_tuning().is_some_and(|t| t.next_gen))
            {
                tech.push(site);
            }
            if row.hut {
                huts.push(site);
            }
            if row.neutral && garrisons {
                neutral_garrisons.push(site);
            }
            if relations.enemy(contact.owner) {
                let mut enemy = contact.clone();
                if !garrisons {
                    enemy.cargo.clear();
                }
                seen.push(enemy);
            }
        }

        let coordinated = house
            .ai_rules(rules)
            .vera_brain_tuning()
            .is_some_and(|t| t.next_gen);
        let starts = start_places(sim, owner, coordinated);
        // RA2 Mode keeps cell (0,0) as a house's centre when no passable
        // cell lies near its buildings, as game.exe does; the commander
        // reads that as no centre, as Yuri's Revenge's projection gives.
        let base_center = house
            .base_center()
            .filter(|&cell| !rules.ra2() || cell != (0, 0))
            .or_else(|| {
                own.iter()
                    .find(|object| object.category.is_structure())
                    .map(|object| object.cell)
            })
            .or_else(|| own.first().map(|object| object.cell))?;
        neutral_garrisons.sort_by_key(|&(id, cell)| (distance_sq(cell, base_center), id));
        let mut starts = starts;
        // The house's own start place first.
        if let Some(index) =
            (0..starts.len()).min_by_key(|&index| distance_sq(starts[index], base_center))
        {
            let mine = starts.remove(index);
            starts.insert(0, mine);
        }
        let map_size = (sim.fog().width(), sim.fog().height());
        Some(Self {
            frame: sim.session().battle_frame(),
            owner,
            enemies: relations.enemies,
            own,
            allies,
            seen,
            formation,
            base_center,
            starts,
            map_size,
            tech,
            huts,
            neutral_garrisons,
        })
    }

    /// Keep the saved memory layout. Older saves can have partial exploration
    /// and stale contacts. The first think replaces those observations. A
    /// disappearance alone never counts as a kill, since units can cloak,
    /// deploy or change ownership.
    pub(crate) fn remember(&self, memory: &mut Memory) {
        let width = self.map_size.0.max(self.map_size.1) / BLOCK + 1;
        memory.explored_width = width;
        let words = usize::from(width).pow(2).div_ceil(64);
        memory.explored.resize(words, u64::MAX);
        memory.explored.fill(u64::MAX);
        memory.seen_at.clear();
        memory.seen_starts.clone_from(&self.starts);
        memory.objects.clear();
        for object in &self.seen {
            memory.objects.insert(
                object.id,
                Remembered {
                    owner: object.owner,
                    type_id: object.type_id,
                    cell: object.cell,
                    hp: object.hp,
                    seen: self.frame,
                    building: object.kind.building(),
                    lost: false,
                    cargo: object.cargo.clone(),
                },
            );
        }
    }

    /// The house's units the army leads: armed, out of teams.
    pub(crate) fn army(&self) -> impl Iterator<Item = &Own> {
        self.own
            .iter()
            .filter(|object| object.kind.fights() && !object.in_team)
    }

    /// The enemy forces the commander knows of: units and defenses.
    pub(crate) fn known_enemy(&self, memory: &Memory, profiles: &Profiles) -> (Force, Force) {
        let mut units = self.formation.force.clone();
        let mut defenses = Force::default();
        for object in memory.objects.values() {
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
            match profile.kind {
                Kind::Defense => defenses.add(object.type_id, profile, object.hp),
                kind if kind.fights() => units.add(object.type_id, profile, object.hp),
                // A building infantry fires out of defends.
                _ if is_garrisoned(object, profile) => {
                    defenses.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
                }
                _ => {}
            }
        }
        (units, defenses)
    }
}

/// Use the public map markers, including extended maps. A mutual teammate
/// can announce its own start. Never narrow the search to occupied enemy slots.
fn start_places(sim: &Simulation, owner: InternedId, coordinated: bool) -> Vec<(u16, u16)> {
    let session = sim.session();
    if coordinated && !session.mp_start_waypoints().is_empty() {
        return session
            .mp_start_waypoints()
            .iter()
            .filter_map(|(slot, &cell)| {
                let friendly = session.start_slot_houses().get(slot).is_some_and(|&other| {
                    other != owner
                        && sim
                            .house_alliances()
                            .is_allied(sim.interner(), owner, other)
                        && sim
                            .house_alliances()
                            .is_allied(sim.interner(), other, owner)
                });
                (!friendly && cell.0 != 0 && cell.1 != 0).then_some(cell)
            })
            .collect();
    }
    (0..8)
        .filter_map(|index| sim.session().waypoint_cell(index))
        .filter(|&(x, y)| x > 0 && y > 0)
        .map(|(x, y)| (x as u16, y as u16))
        .collect()
}

/// The types of the infantry in `entity` that fire out of it, in its
/// occupant order.
fn occupants<'a>(
    entities: &'a crate::sim::entity_store::EntityStore,
    entity: &'a crate::sim::game_entity::GameEntity,
) -> impl Iterator<Item = InternedId> + 'a {
    entity
        .passenger_role()
        .occupants()
        .ids()
        .iter()
        .filter_map(|&id| entities.get(id))
        .map(|occupant| occupant.type_ref())
}

/// How a house stands to every house, asked once a think rather than of
/// every object's owner.
struct Relations<'a> {
    alliances: &'a crate::sim::house_diplomacy::HouseAlliances,
    interner: &'a crate::sim::intern::StringInterner,
    owner: InternedId,
    /// The houses it fights, in house order ([`View::enemies`]).
    enemies: Vec<InternedId>,
    /// By house id ([`InternedId::index`]): [`Self::KNOWN`] for a house,
    /// with [`Self::ALLIED`] and [`Self::ENEMY`] as they hold.
    by_house: Vec<u8>,
}

impl<'a> Relations<'a> {
    const KNOWN: u8 = 1;
    const ALLIED: u8 = 2;
    const ENEMY: u8 = 4;

    fn new(sim: &'a Simulation, owner: InternedId) -> Self {
        let mut enemies = Vec::new();
        let mut by_house = Vec::new();
        for (&id, other) in sim.houses().iter() {
            let allied = sim.house_alliances().is_allied(sim.interner(), owner, id);
            let enemy =
                id != owner && !other.multiplay_passive() && !other.is_defeated() && !allied;
            if enemy {
                enemies.push(id);
            }
            let index = id.index() as usize;
            if by_house.len() <= index {
                by_house.resize(index + 1, 0);
            }
            by_house[index] = Self::KNOWN
                | if allied { Self::ALLIED } else { 0 }
                | if enemy { Self::ENEMY } else { 0 };
        }
        Self {
            alliances: sim.house_alliances(),
            interner: sim.interner(),
            owner,
            enemies,
            by_house,
        }
    }

    /// What is known of `house`, if it is one.
    fn known(&self, house: InternedId) -> Option<u8> {
        self.by_house
            .get(house.index() as usize)
            .copied()
            .filter(|bits| bits & Self::KNOWN != 0)
    }

    /// Whether the house counts `house` its ally (`HouseClass::IsAlliedWith`).
    fn allied(&self, house: InternedId) -> bool {
        self.known(house).map_or_else(
            || self.alliances.is_allied(self.interner, self.owner, house),
            |bits| bits & Self::ALLIED != 0,
        )
    }

    /// Whether `house` is one the house fights.
    fn enemy(&self, house: InternedId) -> bool {
        self.known(house).map_or_else(
            || self.enemies.contains(&house),
            |bits| bits & Self::ENEMY != 0,
        )
    }
}

#[cfg(all(test, tests_sim_commander))]
#[test]
fn a_foreign_radio_reservation_does_not_dock_a_ship() {
    let Some(data) = crate::rules::retail_ini_fixture::retail_battle_rules() else { return };
    let rules = &data.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(rules, 7, 64);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    crate::sim::arena_fixture::flood(&mut sim, rules, 64,
        (20..53).flat_map(|x| (20..53).map(move |y| (x,y))));
    let owner = sim.interner().get("Americans").unwrap();
    let profiles = Profiles::new(sim.interner(), rules);
    for (x, house, expected) in [(29, "Americans", true), (39, "Russians", false)] {
        let ship = sim.spawn_object("SUB", "Americans", x, 27, 0, rules).unwrap();
        let yard = sim.spawn_object("NAYARD", house, x, 38, 0, rules).unwrap();
        sim.entity_mut_for_test(ship).unwrap().seldom.radio_contacts.insert(yard);
        let v = View::read(&sim, rules, &profiles, owner, true, true).unwrap();
        assert_eq!(v.unit(ship).unwrap().docked, expected);
    }
}
