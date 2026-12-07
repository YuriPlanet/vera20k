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
    sources: Sources,
    satellite: bool,
    hostile_gaps: Vec<crate::sim::vision::GapGeneratorSource>,
}

impl Sight {
    pub(super) fn add_source(&mut self, cell: (u16, u16), radius: i32) {
        self.sources.add(cell, radius);
    }

    pub(super) fn in_hostile_gap(&self, cell: (u16, u16)) -> bool {
        self.hostile_gaps
            .iter()
            .any(|gap| gap.covers(i32::from(cell.0), i32::from(cell.1)))
    }

    pub(super) fn sees(&self, cell: (u16, u16)) -> bool {
        (self.satellite && !self.in_hostile_gap(cell)) || self.sources.reach(cell)
    }
}

/// Cells of the map that see as far as their radius, in buckets of
/// [`Sources::BUCKET`] cells a side. A cell asks only the sources in its
/// own bucket and the eight around it, so a source of a radius up to the
/// bucket's side is never missed.
///
/// An inline 32x32-bucket bitmask (`active_buckets`, covering maps up to
/// 512x512 cells) rejects out-of-sight cells in two instructions without
/// touching the bucket vectors.
struct Sources {
    /// The sources in each bucket, in the order they came: `rows[by][bx]`,
    /// each row as long as its furthest bucket with one.
    rows: Vec<Vec<Vec<((u16, u16), i32)>>>,
    /// Bit `(ny * 32 + nx)` is set whenever a source exists within 1 bucket of
    /// `(nx, ny)` (for `nx < 32 && ny < 32`).
    active_buckets: [u64; 16],
    /// Set if any source landed with `bx >= 31 || by >= 31` (maps larger than
    /// 496x496 cells), disabling the bitmask shortcut.
    mask_overflow: bool,
}

impl Default for Sources {
    fn default() -> Self {
        Self {
            rows: Vec::new(),
            active_buckets: [0; 16],
            mask_overflow: false,
        }
    }
}

impl Sources {
    const BUCKET: u16 = 16;
    const MASK_SIDE: usize = 32;

    fn add(&mut self, cell: (u16, u16), radius: i32) {
        if radius < 0 {
            return;
        }
        let (bx, by) = (
            usize::from(cell.0 / Self::BUCKET),
            usize::from(cell.1 / Self::BUCKET),
        );
        if self.rows.len() <= by {
            self.rows.resize_with(by + 1, Vec::new);
        }
        let row = &mut self.rows[by];
        if row.len() <= bx {
            row.resize_with(bx + 1, Vec::new);
        }
        let bucket = &mut row[bx];
        // Deduplicate sources sharing an exact cell (e.g. stacked units or
        // garrisoned structures), keeping the widest sight radius.
        if let Some(existing) = bucket.iter_mut().find(|(c, _)| *c == cell) {
            if radius > existing.1 {
                existing.1 = radius;
            }
            return;
        }
        bucket.push((cell, radius));
        if bx + 1 >= Self::MASK_SIDE || by + 1 >= Self::MASK_SIDE {
            self.mask_overflow = true;
        } else {
            for ny in by.saturating_sub(1)..=(by + 1) {
                for nx in bx.saturating_sub(1)..=(bx + 1) {
                    let bit = ny * Self::MASK_SIDE + nx;
                    self.active_buckets[bit / 64] |= 1u64 << (bit % 64);
                }
            }
        }
    }

    /// Whether a source in `cell`'s bucket or one beside it has `cell`
    /// within its radius.
    #[inline]
    fn reach(&self, cell: (u16, u16)) -> bool {
        let (bx, by) = (
            usize::from(cell.0 / Self::BUCKET),
            usize::from(cell.1 / Self::BUCKET),
        );
        if !self.mask_overflow {
            if bx >= Self::MASK_SIDE || by >= Self::MASK_SIDE {
                return false;
            }
            let bit = by * Self::MASK_SIDE + bx;
            if self.active_buckets[bit / 64] & (1u64 << (bit % 64)) == 0 {
                return false;
            }
        }
        self.rows
            .iter()
            .take(by + 2)
            .skip(by.saturating_sub(1))
            .any(|row| {
                row.iter()
                    .take(bx + 2)
                    .skip(bx.saturating_sub(1))
                    .flatten()
                    .any(|&(source, radius)| distance_sq(source, cell) <= radius * radius)
            })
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
        let interner = &sim.interner;
        let houses = &sim.houses;
        let house = houses.get(&owner)?;
        let relations = Relations::new(sim, owner);
        // Heights above the ground, read without touching the map's shared
        // query state.
        let cells = sim
            .map
            .resolved_terrain
            .as_ref()
            .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
        let fog_of_war = sim.session.game_options().fog_of_war;
        let mut sight = Sight {
            satellite: house.spy_sat_active() && !fog_of_war,
            ..Sight::default()
        };
        let mut own = Vec::new();
        let mut allies = Vec::new();
        let civilian_owner = if garrisons {
            crate::sim::world::civilian_side_house(interner, houses, rules).filter(|id| {
                houses
                    .get(id)
                    .is_some_and(|house| house.multiplay_passive())
            })
        } else {
            None
        };
        let entities = &sim.substrate.entities;
        let slot_count = entities.slot_count();
        // Pass 1 (dense slot columns): collect `owner`'s own objects (building
        // `sight`) and non-owner Structure gap generators without loading cold
        // `GameEntity` records for the ~90% of non-owner mobile entities.
        for idx in 0..slot_count {
            let Some((slot, _id)) = entities.live_slot_at(idx) else {
                continue;
            };
            let ent_owner = entities.owner_at(slot);
            if ent_owner != owner {
                if !fog_of_war && entities.category_at(slot) == EntityCategory::Structure {
                    let Some(entity) = entities.get_slot(slot) else {
                        continue;
                    };
                    if !entity.is_alive()
                        || entity.in_limbo()
                        || profiles.get(entity.type_ref()).is_none()
                    {
                        continue;
                    }
                    if let Some(gap) = sim.hostile_gap_for_viewer(entity, owner, rules) {
                        sight.hostile_gaps.push(gap);
                    }
                }
                continue;
            }
            let Some(entity) = entities.get_slot(slot) else {
                continue;
            };
            if !entity.is_alive() || entity.in_limbo() {
                continue;
            }
            let Some(profile) = profiles.get(entity.type_ref()) else {
                continue;
            };
            let cell = (entity.position.rx(), entity.position.ry());
            sight.add_source(cell, profile.sight);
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
                hp: entity.health.current(),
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
                                .filter_map(|&id| entities.get(id))
                                .map(|passenger| passenger.type_ref())
                                .collect()
                        })
                        .unwrap_or_default()
                } else if garrisons && profile.occupy_fire {
                    occupants(entities, entity).collect()
                } else {
                    Vec::new()
                },
                docked: !profile.flies
                    && (entity.seldom.tether.partner().is_some()
                        || entity
                            .seldom
                            .radio_contacts
                            .slot(0)
                            .and_then(|contact| entities.get(contact))
                            .is_some_and(|contact| {
                                contact.category() == EntityCategory::Structure
                            })),
                deployed: entity.infantry_deploy_doing()
                    || entity
                        .mission_leaf
                        .as_infantry()
                        .is_some_and(|leaf| leaf.doing() == UNDEPLOY_DOING)
                    || (simple_deployer && entity.is_fully_deployed()),
                deploy_transitioning: (simple_deployer
                    && (entity.unit_deploying() || entity.landing_for_deploy()))
                    || entity.mission_leaf.as_infantry().is_some_and(|leaf| {
                        leaf.doing() == crate::sim::movement::infantry_action::DO_DEPLOY
                            || leaf.doing() == UNDEPLOY_DOING
                    }),
                disguised_as_enemy: entity.seldom.disguise.as_ref().is_some_and(|d| {
                    d.is_disguised()
                        && d.house()
                            .is_some_and(|house| house != owner && !relations.allied(house))
                }),
                invulnerable: crate::sim::superweapon::invulnerability::is_invulnerable(
                    entity.invulnerability.as_ref(),
                    sim.session.binary_frame(),
                ),
            });
        }
        // Pass 2 (parallel read-only scan in exact ascending slot/stable_id
        // order): filter non-owner entities directly against the built `sight`
        // without allocating an intermediate `others` vector.
        struct OtherHit {
            allied: Option<AlliedObject>,
            tech: Option<(u64, (u16, u16))>,
            hut_candidate: Option<(u64, (u16, u16))>,
            neutral_garrison: Option<(u64, (u16, u16))>,
            seen: Option<Seen>,
        }
        let session = &sim.session;
        let fog = &sim.fog;
        let alliances = &sim.house_alliances;
        let type_tech_levels = &sim.type_tech_levels;
        let binary_frame = session.binary_frame();
        let hits = crate::sim::parallel::filter_map_indices(slot_count, |idx| {
            let (slot, _id) = entities.live_slot_at(idx)?;
            let ent_owner = entities.owner_at(slot);
            if ent_owner == owner {
                return None;
            }
            let entity = entities.get_slot(slot)?;
            if !entity.is_alive() || entity.in_limbo() {
                return None;
            }
            let cell = (entity.position.rx(), entity.position.ry());
            let allied = relations.allied(ent_owner);
            let in_sight = sight.sees(cell);
            let explored_landmark_possible = !fog_of_war
                && memory.is_some_and(|mem| mem.is_explored(cell) || mem.seen_frame(cell) > 0)
                && !sight.in_hostile_gap(cell);
            if !allied && !in_sight && !explored_landmark_possible {
                return None;
            }
            let profile = profiles.get(entity.type_ref())?;
            let allied_obj = allied.then(|| AlliedObject {
                cell,
                category: entity.category(),
                type_id: entity.type_ref(),
            });
            let enemy = relations.enemy(ent_owner);
            let landmark = (profile.capturable_tech && !allied) || profile.bridge_hut;
            let civilian_garrison = profile.occupy_fire && Some(ent_owner) == civilian_owner;
            if !(enemy || landmark || civilian_garrison) {
                return allied_obj.map(|allied| OtherHit {
                    allied: Some(allied),
                    tech: None,
                    hut_candidate: None,
                    neutral_garrison: None,
                    seen: None,
                });
            }
            let known = in_sight || (landmark && explored_landmark_possible);
            if !known
                || !crate::sim::world::object_visible_on_known_cell(
                    interner,
                    session,
                    fog,
                    alliances,
                    entity,
                    rules,
                    owner,
                )
                || entity.is_disguised_to(owner, Some(fog), Some(alliances), interner)
            {
                return allied_obj.map(|allied| OtherHit {
                    allied: Some(allied),
                    tech: None,
                    hut_candidate: None,
                    neutral_garrison: None,
                    seen: None,
                });
            }
            let sid = entity.stable_id();
            let tech = (profile.capturable_tech && !allied).then_some((sid, cell));
            let hut_candidate = profile.bridge_hut.then_some((sid, cell));
            let neutral_garrison = (in_sight
                && civilian_garrison
                && entity.passenger_role().occupants().is_empty()
                && interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|ty| {
                        crate::sim::passenger::uses_civilian_garrison_ownership(
                            type_tech_levels,
                            entity,
                            ty,
                        )
                    }))
            .then_some((sid, cell));
            let seen = (in_sight && enemy).then(|| Seen {
                id: sid,
                owner: ent_owner,
                type_id: entity.type_ref(),
                kind: profile.kind,
                cell,
                hp: entity.health.current(),
                on_bridge: entity.on_bridge(),
                cargo: if profile.occupy_fire
                    && garrisons
                    && interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|ty| {
                            ty.show_occupant_pips
                                && ty.pip_scale != crate::rules::object_type::PipScale::Tiberium
                        })
                {
                    occupants(entities, entity)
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
                    binary_frame,
                ),
            });
            (allied_obj.is_some()
                || tech.is_some()
                || hut_candidate.is_some()
                || neutral_garrison.is_some()
                || seen.is_some())
            .then_some(OtherHit {
                allied: allied_obj,
                tech,
                hut_candidate,
                neutral_garrison,
                seen,
            })
        });
        let mut tech = Vec::new();
        let mut huts = Vec::new();
        let mut neutral_garrisons = Vec::new();
        let mut seen = Vec::new();
        for hit in hits {
            if let Some(a) = hit.allied {
                allies.push(a);
            }
            if let Some(t) = hit.tech {
                tech.push(t);
            }
            if let Some((sid, cell)) = hit.hut_candidate
                && crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(sim, cell)
            {
                huts.push((sid, cell));
            }
            if let Some(g) = hit.neutral_garrison {
                neutral_garrisons.push(g);
            }
            if let Some(s) = hit.seen {
                seen.push(s);
            }
        }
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
            enemies: relations.enemies,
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
        // Each object's sight, looked up once.
        let sights: Vec<Option<i32>> = self
            .own
            .iter()
            .map(|object| profiles.get(object.type_id).map(|p| p.sight))
            .collect();
        for &start in self.starts.iter().skip(1) {
            if !memory.start_seen(start)
                && self.own.iter().zip(&sights).any(|(object, sight)| {
                    let sight = sight.unwrap_or(1) - 1;
                    distance_sq(object.cell, start) <= sight.max(2) * sight.max(2)
                })
            {
                memory.seen_starts.push(start);
            }
        }
        for (object, sight) in self.own.iter().zip(&sights) {
            // What its sight covers, a block at a time.
            let sight = sight.unwrap_or(1);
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
        // What each object has well in sight, at most 5 cells away, which
        // its bucket and those beside it hold; a reach past a bucket's side,
        // which no profile gives, is asked of each such object.
        let mut near = Sources::default();
        let mut far = Vec::new();
        for (object, sight) in self.own.iter().zip(&sights) {
            let reach = sight.unwrap_or(1).min(5);
            if reach.unsigned_abs() <= u32::from(Sources::BUCKET) {
                near.add(object.cell, reach);
            } else {
                far.push((object.cell, reach));
            }
        }
        let frame = self.frame;
        let enemies = &self.enemies;
        let mut forgotten = Vec::new();
        let Memory {
            objects, destroyed, ..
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
            let in_sight = near.reach(object.cell)
                || far
                    .iter()
                    .any(|&(cell, reach)| distance_sq(cell, object.cell) <= reach * reach);
            if object.building {
                if in_sight {
                    forgotten.push((object.type_id, object.cell));
                    // Real witnessed building kills (including `YAREFN`) are
                    // credited and removed by `credit_witnessed_kills`, as
                    // they happen or at the end of the object pass. A
                    // `mobile_refinery` disappearing without a terminal kill
                    // packed up into its mobile miner, so never fake-credit it.
                    let mobile_refinery = profiles
                        .get(object.type_id)
                        .is_some_and(|profile| profile.mobile_refinery);
                    if !mobile_refinery {
                        *destroyed += cost(object.type_id);
                        destroyed_at.push(object.cell);
                    }
                }
                return !in_sight;
            }
            // Real mobile unit deaths are credited by
            // `credit_witnessed_kills` when fairly seen, as they happen or
            // at the end of the object pass; never infer death from
            // `entities.get(id) == None` here (that would leak fogged/gapped
            // deaths or fake-credit morphs like MCV/SMIN deploy). If an enemy
            // unit was captured or mind-controlled into our own/visible-allied
            // force, drop the stale enemy sighting without crediting a
            // permanent kill (temporary mind control can revert).
            if let Some(entity) = sim.substrate.entities.get(id)
                && entity.is_alive()
                && !entity.in_limbo()
                && (entity.owner() == self.owner
                    || (sim
                        .house_alliances
                        .is_allied(&sim.interner, self.owner, entity.owner())
                        && self
                            .sight
                            .sees((entity.position.rx(), entity.position.ry()))))
            {
                return false;
            }
            if in_sight {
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
        for (&id, other) in sim.houses.iter() {
            let allied = sim.house_alliances.is_allied(&sim.interner, owner, id);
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
            alliances: &sim.house_alliances,
            interner: &sim.interner,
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

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;

    /// The buckets answer as a walk of every source does for a radius up
    /// to a bucket's side, about the buckets' edges and the map's top and
    /// left edges too; a source of a longer radius reaches only into the
    /// buckets beside its own, as the commander's sight always has.
    #[test]
    fn sources_answer_as_a_walk_of_every_source() {
        let mut seed = 7_u32;
        let mut next = |limit: u32| {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            (seed >> 16) % limit
        };
        let mut sources = Sources::default();
        let mut all = Vec::new();
        for _ in 0..150 {
            let cell = (next(100) as u16, next(100) as u16);
            let radius = next(u32::from(Sources::BUCKET) + 1) as i32;
            sources.add(cell, radius);
            all.push((cell, radius));
        }
        for x in 0..120 {
            for y in 0..120 {
                let walked = all
                    .iter()
                    .any(|&(source, radius)| distance_sq(source, (x, y)) <= radius * radius);
                assert_eq!(sources.reach((x, y)), walked, "cell ({x}, {y})");
            }
        }
        let mut far = Sources::default();
        far.add((0, 0), 40);
        assert!(far.reach((20, 20)));
        assert!(!far.reach((32, 0)), "two buckets over");
        assert!(!Sources::default().reach((0, 0)));

        // Same-cell dedup keeps the maximum radius even when added in
        // ascending order, and cells beyond the 32x32 bitmask window
        // (cell >= 496) fall back cleanly via `mask_overflow`.
        let mut dedup = Sources::default();
        dedup.add((50, 50), 2);
        dedup.add((50, 50), 6);
        assert!(dedup.reach((56, 50)));
        assert!(!dedup.reach((57, 50)));

        let mut overflow = Sources::default();
        overflow.add((500, 500), 5);
        assert!(overflow.reach((503, 504)));
        assert!(!overflow.reach((506, 500)));
    }
}
