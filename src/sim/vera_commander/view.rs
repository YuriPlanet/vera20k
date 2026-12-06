//! What VERA AI's commander sees of a match and remembers (docs/en/vera-ai.md).
//!
//! A computer house keeps no shroud of its own, so the commander keeps its
//! own sight: an enemy object counts as seen while one of the house's
//! objects has it within its `Sight=`. With fog off, a Spy Satellite also
//! reveals ground outside hostile gaps. Cloak and disguise still apply.
//! It remembers each enemy object it has seen: buildings until it sees their
//! cell empty, units until [`BrainTuning::memory_frames`] pass unseen or it
//! sees them die. It knows the map's start places, as every player does.
//!
//! [`BrainTuning::memory_frames`]: crate::rules::vera_ai::BrainTuning

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::model::{Force, Kind, Profile, Profiles, distance_sq};
use crate::map::entities::EntityCategory;
use crate::rules::mission_data::MissionType;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

/// Cells per side of an exploration block.
pub(crate) const BLOCK: u16 = 8;

/// One enemy object the commander remembers.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Remembered {
    pub owner: InternedId,
    pub type_id: InternedId,
    pub cell: (u16, u16),
    pub hp: i32,
    /// The last frame it was seen.
    pub seen: u32,
    pub building: bool,
    /// A unit whose last cell the house has seen since without it: still
    /// counted, but where it is now is not known.
    #[serde(default)]
    pub lost: bool,
    /// Who fired out of it when last seen, by type: a building occupied
    /// (`RateGarrisons=`).
    #[serde(default)]
    pub cargo: Vec<InternedId>,
}

/// What the commander remembers of the match.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct Memory {
    /// Enemy objects by id.
    pub objects: BTreeMap<u64, Remembered>,
    /// The exploration blocks it has seen, one bit each, row by row.
    pub explored: Vec<u64>,
    /// Blocks per row of [`Self::explored`].
    pub explored_width: u16,
    /// The start places one of its objects has had in sight.
    #[serde(default)]
    pub seen_starts: Vec<(u16, u16)>,
    /// What the enemy objects it saw destroyed cost.
    #[serde(default)]
    pub destroyed: i64,
    /// What the enemy units (not buildings) it saw destroyed cost.
    #[serde(default)]
    pub destroyed_units: i64,
    /// The last frame one of its objects had each exploration block in
    /// sight, row by row as [`Self::explored`]; 0: never. Looking again does
    /// not clear it.
    #[serde(default)]
    pub seen_at: Vec<u32>,
}

impl Remembered {
    /// Whether it is a building infantry fired out of when last seen.
    pub(crate) fn garrisoned(&self, profile: &Profile) -> bool {
        profile.occupy_fire && !self.cargo.is_empty()
    }
}

impl Memory {
    fn block_index(&self, cell: (u16, u16)) -> Option<usize> {
        let (bx, by) = (cell.0 / BLOCK, cell.1 / BLOCK);
        (bx < self.explored_width && by < self.explored_width)
            .then(|| usize::from(by) * usize::from(self.explored_width) + usize::from(bx))
    }

    /// Whether one of its objects has had start place `cell` in sight.
    pub(crate) fn start_seen(&self, cell: (u16, u16)) -> bool {
        self.seen_starts.contains(&cell)
    }

    pub(crate) fn is_explored(&self, cell: (u16, u16)) -> bool {
        self.block_index(cell).is_some_and(|index| {
            self.explored
                .get(index / 64)
                .is_some_and(|word| word & (1 << (index % 64)) != 0)
        })
    }

    fn mark_explored(&mut self, cell: (u16, u16), frame: u32) {
        if let Some(index) = self.block_index(cell) {
            if self.explored.len() <= index / 64 {
                self.explored.resize(index / 64 + 1, 0);
            }
            self.explored[index / 64] |= 1 << (index % 64);
            if self.seen_at.len() <= index {
                self.seen_at.resize(index + 1, 0);
            }
            self.seen_at[index] = frame.max(1);
        }
    }

    /// The last frame one of its objects had `cell`'s block in sight; 0:
    /// never.
    pub(crate) fn seen_frame(&self, cell: (u16, u16)) -> u32 {
        self.block_index(cell)
            .and_then(|index| self.seen_at.get(index).copied())
            .unwrap_or(0)
    }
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
    /// A member of a team (a map's own AI team): not the commander's.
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

/// Current sight for a computer house, which has no client shroud plane.
#[derive(Default)]
pub(super) struct Sight {
    sources: BTreeMap<(u16, u16), Vec<((u16, u16), i32)>>,
    satellite: bool,
    hostile_gaps: Vec<crate::sim::vision::GapGeneratorSource>,
}

impl Sight {
    pub(super) fn add_source(&mut self, cell: (u16, u16), radius: i32) {
        self.sources
            .entry((cell.0 / 16, cell.1 / 16))
            .or_default()
            .push((cell, radius));
    }

    pub(super) fn in_hostile_gap(&self, cell: (u16, u16)) -> bool {
        self.hostile_gaps
            .iter()
            .any(|gap| gap.covers(i32::from(cell.0), i32::from(cell.1)))
    }

    pub(super) fn sees(&self, cell: (u16, u16)) -> bool {
        if self.satellite && !self.in_hostile_gap(cell) {
            return true;
        }
        let (bx, by) = (i32::from(cell.0 / 16), i32::from(cell.1 / 16));
        for dy in -1..=1 {
            for dx in -1..=1 {
                let (x, y) = (bx + dx, by + dy);
                if x < 0 || y < 0 {
                    continue;
                }
                let Some(list) = self.sources.get(&(x as u16, y as u16)) else {
                    continue;
                };
                if list
                    .iter()
                    .any(|&(source, sight)| distance_sq(source, cell) <= sight * sight)
                {
                    return true;
                }
            }
        }
        false
    }
}

/// The house's reading of the match at one think.
pub(crate) struct View {
    pub(super) sight: Sight,
    pub frame: u32,
    pub owner: InternedId,
    pub enemies: Vec<InternedId>,
    pub own: Vec<Own>,
    pub allies: Vec<AlliedObject>,
    pub seen: Vec<Seen>,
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
    pub(super) fn contact(&self, id: u64) -> Option<&Seen> {
        self.seen.iter().find(|enemy| enemy.id == id)
    }

    /// With `garrisons` (`RateGarrisons=`) it reads who occupies the
    /// buildings infantry fires out of, its own and the enemy's.
    /// With `multi_tactics` (`MultiTactics=`) it classifies own spies as
    /// non-combatants (`Kind::Other`) and tracks simple-deployer state.
    #[cfg(test)]
    pub(crate) fn read(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        profiles: &Profiles,
        owner: InternedId,
        garrisons: bool,
        multi_tactics: bool,
    ) -> Option<Self> {
        Self::read_with_memory(sim, rules, profiles, owner, garrisons, multi_tactics, None)
    }

    /// Reads the house's view; when `memory` is provided under standard shroud
    /// (`!fog_of_war`), explored tech buildings and bridge repair huts stay
    /// visible after a passing scout moves on, unless covered by a hostile gap.
    pub(crate) fn read_with_memory(
        sim: &Simulation,
        rules: &crate::rules::ruleset::RuleSet,
        profiles: &Profiles,
        owner: InternedId,
        garrisons: bool,
        multi_tactics: bool,
        memory: Option<&Memory>,
    ) -> Option<Self> {
        let interner = &*sim.interner;
        let houses = &*sim.houses;
        let house = houses.get(&owner)?;
        let enemies: Vec<InternedId> = houses
            .iter()
            .filter(|(id, other)| {
                **id != owner
                    && !other.multiplay_passive()
                    && !other.is_defeated()
                    && !sim.house_alliances.is_allied(interner, owner, **id)
            })
            .map(|(id, _)| *id)
            .collect();
        // Heights above the ground, read without touching the map's shared
        // query state.
        let cells = sim
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        let fog_of_war = sim.session.game_options().fog_of_war;
        let satellite = house.spy_sat_active() && !fog_of_war;
        let mut hostile_gaps = Vec::new();
        let mut own = Vec::new();
        let mut allies = Vec::new();
        let mut enemy_objects = Vec::new();
        let mut tech = Vec::new();
        let mut huts = Vec::new();
        let mut neutral_garrisons = Vec::new();
        let civilian_owner = if garrisons {
            crate::sim::world::civilian_side_house(interner, houses, rules).filter(|id| {
                houses
                    .get(id)
                    .is_some_and(|house| house.multiplay_passive())
            })
        } else {
            None
        };
        for entity in sim.substrate.entities.values() {
            if !entity.is_alive() || entity.in_limbo() {
                continue;
            }
            let Some(profile) = profiles.get(entity.type_ref()) else {
                continue;
            };
            let cell = (entity.position.rx(), entity.position.ry());
            let hp = entity.health.current();
            // Who fires out of a building it occupies, by type.
            let occupants = || -> Vec<InternedId> {
                if !garrisons || !profile.occupy_fire {
                    return Vec::new();
                }
                entity
                    .passenger_role()
                    .occupants()
                    .ids()
                    .iter()
                    .filter_map(|&id| sim.substrate.entities.get(id))
                    .map(|occupant| occupant.type_ref())
                    .collect()
            };
            if entity.owner() == owner {
                let simple_deployer = multi_tactics
                    && crate::sim::unit_simple_deploy::is_simple_deployer(interner, entity, rules);
                own.push(Own {
                    id: entity.stable_id(),
                    type_id: entity.type_ref(),
                    kind: if entity.is_harvester() {
                        Kind::Harvester
                    } else if multi_tactics && profile.spy {
                        Kind::Other
                    } else {
                        profile.kind
                    },
                    cell,
                    hp,
                    mission: entity.mission.effective().known(),
                    in_team: sim.team_script_vm.team_of(entity.stable_id()).is_some(),
                    category: entity.category(),
                    ammo_full: entity
                        .ammo()
                        .is_none_or(|ammo| ammo.max() <= 0 || ammo.current() >= ammo.max()),
                    airborne: profile.flies
                        && cells.as_ref().is_some_and(|cells| {
                            crate::sim::movement::air_movement::is_high_flying_in_query(
                                entity, cells, None,
                            )
                        }),
                    on_bridge: entity.on_bridge(),
                    passengers: entity.passenger_role().passenger_count(),
                    cargo: if profile.open_topped || profile.gunner {
                        // The hold lists the last aboard first.
                        entity
                            .passenger_role()
                            .cargo()
                            .map(|cargo| {
                                cargo
                                    .passengers()
                                    .iter()
                                    .rev()
                                    .filter_map(|&id| sim.substrate.entities.get(id))
                                    .map(|passenger| passenger.type_ref())
                                    .collect()
                            })
                            .unwrap_or_default()
                    } else {
                        occupants()
                    },
                    docked: !profile.flies
                        && (entity.seldom.tether.partner().is_some()
                            || entity
                                .seldom
                                .radio_contacts
                                .slot(0)
                                .and_then(|contact| sim.substrate.entities.get(contact))
                                .is_some_and(|contact| {
                                    contact.category() == EntityCategory::Structure
                                })),
                    deployed: entity.infantry_deploy_doing()
                        || entity
                            .mission_leaf
                            .as_infantry()
                            .is_some_and(|leaf| leaf.doing() == UNDEPLOY_DOING)
                        || (simple_deployer && entity.is_fully_deployed()),
                    deploy_transitioning: simple_deployer
                        && (entity.unit_deploying() || entity.landing_for_deploy()),
                    disguised_as_enemy: entity.seldom.disguise.as_ref().is_some_and(|d| {
                        d.is_disguised()
                            && d.house().is_some_and(|house| {
                                house != owner
                                    && !sim.house_alliances.is_allied(interner, owner, house)
                            })
                    }),
                    invulnerable: crate::sim::superweapon::invulnerability::is_invulnerable(
                        entity.invulnerability.as_ref(),
                        sim.session.binary_frame(),
                    ),
                });
            } else {
                if sim
                    .house_alliances
                    .is_allied(interner, owner, entity.owner())
                {
                    allies.push(AlliedObject {
                        cell,
                        category: entity.category(),
                        type_id: entity.type_ref(),
                    });
                }
                if !fog_of_war
                    && entity.category() == EntityCategory::Structure
                    && let Some(gap) = sim.hostile_gap_for_viewer(entity, owner, rules)
                {
                    hostile_gaps.push(gap);
                }
                if !crate::sim::world::object_visible_on_known_cell(
                    interner,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    entity,
                    rules,
                    owner,
                ) || entity.is_disguised_to(
                    owner,
                    Some(&sim.fog),
                    Some(&sim.house_alliances),
                    interner,
                ) {
                    continue;
                }
                if profile.capturable_tech
                    && !sim
                        .house_alliances
                        .is_allied(interner, owner, entity.owner())
                {
                    tech.push((entity.stable_id(), cell));
                }
                if profile.bridge_hut
                    && crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(sim, cell)
                {
                    huts.push((entity.stable_id(), cell));
                }
                if Some(entity.owner()) == civilian_owner
                    && profile.occupy_fire
                    && entity.passenger_role().occupants().is_empty()
                    && interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|ty| {
                            crate::sim::passenger::uses_civilian_garrison_ownership(
                                &sim.type_tech_levels,
                                entity,
                                ty,
                            )
                        })
                {
                    neutral_garrisons.push((entity.stable_id(), cell));
                }
                if enemies.contains(&entity.owner()) {
                    enemy_objects.push(Seen {
                        id: entity.stable_id(),
                        owner: entity.owner(),
                        type_id: entity.type_ref(),
                        kind: profile.kind,
                        cell,
                        hp,
                        on_bridge: entity.on_bridge(),
                        cargo: if profile.occupy_fire
                            && garrisons
                            && interner
                                .object_type(entity.type_ref(), rules)
                                .is_some_and(|ty| {
                                    ty.show_occupant_pips
                                        && ty.pip_scale
                                            != crate::rules::object_type::PipScale::Tiberium
                                })
                        {
                            occupants()
                                .into_iter()
                                .filter_map(|rider| {
                                    let pip = interner.object_type(rider, rules)?.occupy_pip();
                                    profiles.occupant_by_pip.get(&pip).copied()
                                })
                                .collect()
                        } else {
                            Vec::new()
                        },
                        invulnerable: crate::sim::superweapon::invulnerability::is_invulnerable(
                            entity.invulnerability.as_ref(),
                            sim.session.binary_frame(),
                        ),
                    });
                }
            }
        }
        let mut sight = Sight {
            satellite,
            hostile_gaps,
            ..Sight::default()
        };
        for object in &own {
            sight.add_source(
                object.cell,
                profiles.get(object.type_id).map_or(0, |p| p.sight),
            );
        }
        let seen: Vec<Seen> = enemy_objects
            .into_iter()
            .filter(|object| sight.sees(object.cell))
            .collect();
        let known_landmark = |cell: (u16, u16)| {
            sight.sees(cell)
                || (!fog_of_war
                    && memory.is_some_and(|mem| mem.is_explored(cell) || mem.seen_frame(cell) > 0)
                    && !sight.in_hostile_gap(cell))
        };
        tech.retain(|&(_, cell)| known_landmark(cell));
        huts.retain(|&(_, cell)| known_landmark(cell));
        let starts = start_places(sim);
        // RA2 Mode keeps cell (0,0) as a house's centre when no passable
        // cell lies near its buildings, as game.exe does; the commander
        // reads that as no centre, as Yuri's Revenge's projection gives.
        let base_center = house
            .base_center()
            .filter(|&cell| !rules.ra2() || cell != (0, 0))
            .or_else(|| {
                own.iter()
                    .find(|object| object.category == EntityCategory::Structure)
                    .map(|object| object.cell)
            })
            .or_else(|| own.first().map(|object| object.cell))?;
        neutral_garrisons.retain(|&(_, cell)| sight.sees(cell));
        neutral_garrisons.sort_by_key(|&(id, cell)| (distance_sq(cell, base_center), id));
        let mut starts = starts;
        // The house's own start place first.
        if let Some(index) =
            (0..starts.len()).min_by_key(|&index| distance_sq(starts[index], base_center))
        {
            let mine = starts.remove(index);
            starts.insert(0, mine);
        }
        let map_size = (sim.fog.width(), sim.fog.height());
        Some(Self {
            sight,
            frame: sim.session.binary_frame(),
            owner,
            enemies,
            own,
            allies,
            seen,
            base_center,
            starts,
            map_size,
            tech,
            huts,
            neutral_garrisons,
        })
    }

    /// Updates `memory` with what the house sees now. Returns the enemy
    /// buildings it forgot: their type and cell; `destroyed` gets the cells
    /// where enemy objects it saw were destroyed.
    pub(crate) fn remember(
        &self,
        sim: &Simulation,
        profiles: &Profiles,
        memory: &mut Memory,
        memory_frames: i32,
        destroyed_at: &mut Vec<(u16, u16)>,
    ) -> Vec<(InternedId, (u16, u16))> {
        let width = self.map_size.0.max(self.map_size.1) / BLOCK + 1;
        if memory.explored_width != width {
            memory.explored_width = width;
            memory.explored.clear();
            memory.seen_at.clear();
        }
        for &start in self.starts.iter().skip(1) {
            if !memory.start_seen(start)
                && self.own.iter().any(|object| {
                    let sight = profiles.get(object.type_id).map_or(1, |p| p.sight) - 1;
                    distance_sq(object.cell, start) <= sight.max(2) * sight.max(2)
                })
            {
                memory.seen_starts.push(start);
            }
        }
        for object in &self.own {
            // What its sight covers, a block at a time.
            let sight = profiles.get(object.type_id).map_or(1, |p| p.sight);
            let reach = sight * 7 / 10;
            for (dx, dy) in [
                (0, 0),
                (sight, 0),
                (-sight, 0),
                (0, sight),
                (0, -sight),
                (reach, reach),
                (reach, -reach),
                (-reach, reach),
                (-reach, -reach),
            ] {
                let x = i32::from(object.cell.0) + dx;
                let y = i32::from(object.cell.1) + dy;
                if x >= 0 && y >= 0 {
                    memory.mark_explored((x as u16, y as u16), self.frame);
                }
            }
        }
        for &(_, cell) in self.tech.iter().chain(self.huts.iter()) {
            if self.sight.sees(cell) {
                memory.mark_explored(cell, self.frame);
            }
        }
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
        let frame = self.frame;
        let enemies = &self.enemies;
        let own = &self.own;
        let mut forgotten = Vec::new();
        let Memory {
            objects,
            destroyed,
            destroyed_units,
            ..
        } = memory;
        let cost = |type_id: InternedId| i64::from(profiles.get(type_id).map_or(0, |p| p.cost));
        objects.retain(|&id, object| {
            if !enemies.contains(&object.owner) {
                if object.building {
                    forgotten.push((object.type_id, object.cell));
                }
                return false;
            }
            if object.seen == frame {
                return true;
            }
            // Its cell well in sight and it not seen there: a building is
            // gone. Keep a missing mobile unit as a last sighting unless we
            // witnessed its death or captured it.
            let in_sight = own.iter().any(|source| {
                let reach = profiles.get(source.type_id).map_or(1, |p| p.sight).min(5);
                distance_sq(source.cell, object.cell) <= reach * reach
            });
            if object.building {
                if in_sight {
                    forgotten.push((object.type_id, object.cell));
                    let packed_up_miner = profiles
                        .get(object.type_id)
                        .is_some_and(|profile| profile.mobile_refinery)
                        && self.seen.iter().any(|seen| {
                            seen.kind == Kind::Harvester && distance_sq(seen.cell, object.cell) <= 36
                        });
                    if !packed_up_miner {
                        *destroyed += cost(object.type_id);
                        destroyed_at.push(object.cell);
                    }
                }
                return !in_sight;
            }
            let sees_cell = self.sight.sees(object.cell);
            let witnessed_removal = match sim.substrate.entities.get(id) {
                Some(entity) => {
                    if !entity.is_alive() && !entity.in_limbo() {
                        let death_cell = (entity.position.rx(), entity.position.ry());
                        self.sight.sees(death_cell)
                    } else if entity.is_alive()
                        && (entity.owner() == self.owner
                            || (sim
                                .house_alliances
                                .is_allied(&sim.interner, self.owner, entity.owner())
                                && self
                                    .sight
                                    .sees((entity.position.rx(), entity.position.ry()))))
                    {
                        // Mind-controlled or captured into our own/allied force:
                        // no longer an enemy unit.
                        true
                    } else {
                        false
                    }
                }
                // Dead entities are removed from `substrate.entities` on uninit
                // between 30-frame commander thinks. Only credit the kill when
                // we saw the unit recently and still have active un-gapped sight
                // of its last cell (never peeking at deaths in the fog).
                None => !object.lost && frame.saturating_sub(object.seen) <= 90 && sees_cell,
            };
            if witnessed_removal {
                let deployed_miner = profiles
                    .get(object.type_id)
                    .is_some_and(|profile| profile.kind == Kind::Harvester)
                    && self.seen.iter().any(|seen| {
                        profiles
                            .get(seen.type_id)
                            .is_some_and(|profile| profile.mobile_refinery)
                            && distance_sq(seen.cell, object.cell) <= 36
                    });
                if !deployed_miner {
                    *destroyed += cost(object.type_id);
                    *destroyed_units += cost(object.type_id);
                    destroyed_at.push(object.cell);
                }
                return false;
            }
            if sees_cell {
                object.lost = true;
            }
            frame.saturating_sub(object.seen) <= memory_frames.max(0) as u32
        });
        forgotten
    }

    /// The house's units the army leads: armed, out of teams.
    pub(crate) fn army(&self) -> impl Iterator<Item = &Own> {
        self.own
            .iter()
            .filter(|object| object.kind.fights() && !object.in_team)
    }

    /// The enemy forces the commander knows of: units and defenses.
    pub(crate) fn known_enemy(&self, memory: &Memory, profiles: &Profiles) -> (Force, Force) {
        let mut units = Force::default();
        let mut defenses = Force::default();
        for object in memory.objects.values() {
            let Some(profile) = profiles.get(object.type_id) else {
                continue;
            };
            match profile.kind {
                Kind::Defense => defenses.add(object.type_id, profile, object.hp),
                kind if kind.fights() => units.add(object.type_id, profile, object.hp),
                // A building infantry fires out of defends.
                _ if object.garrisoned(profile) => {
                    defenses.add_loaded(profiles, object.type_id, object.hp, &object.cargo);
                }
                _ => {}
            }
        }
        (units, defenses)
    }
}

/// The map's start places: waypoints 0 to 7 that are set.
fn start_places(sim: &Simulation) -> Vec<(u16, u16)> {
    (0..8)
        .filter_map(|index| sim.session.waypoint_cell(index))
        .filter(|&(x, y)| x > 0 && y > 0)
        .map(|(x, y)| (x as u16, y as u16))
        .collect()
}
