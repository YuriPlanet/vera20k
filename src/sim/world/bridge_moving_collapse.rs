//! Cell487720..487941: post-driver damage to neighboring Foot objects whose
//! active locomotor still targets the selected collapsed deck coordinate.
//! Source: original gamemd, full546B/162instructions. This is separate
//! from487A10: deck then ground, cached Next before damage, no admission7 gate.
//!
//! The native and elevated walks send each victim through the direct
//! damage receiver before reading the next one.

use super::PendingBridgeCell;
use crate::map::cell_index::NativeCellIdentity;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::movement::at_coord::AtCoordQuery;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{CellObjectMember, OccupancyGrid, RawCellKey, RawCellOccupationGrid};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::cell_content::cell_objects;
use crate::sim::world::cell_content::next_cell_object;
use crate::sim::world::{FrameEffects, Simulation};

/// Cell487720's walk around one pending collapse: the selected deck cell's
/// 5x5 neighbours in dx-major order, each real neighbour's deck list and then
/// its ground list. [`Self::next`] answers the next Foot whose locomotor still
/// targets the deck coordinate; the world caller sends it through the direct
/// damage receiver
/// ([`crate::sim::world::Simulation::commit_direct_damage_receiver`]) before
/// asking again, so every later read sees what the earlier receivers did.
#[derive(Debug, Clone, Copy)]
pub(super) struct CollapseVictimWalk {
    selected: NativeCellIdentity,
    /// The deck coordinate a victim's locomotor still targets.
    probe: DriveCoord,
    explicit_deck: bool,
    /// The neighbour offset read next.
    dx: i16,
    dy: i16,
    /// The real neighbour being walked and its list, once read.
    walking: Option<(usize, MovementLayer)>,
    /// The list member read next; its Next is taken before its receiver.
    current: Option<CellObjectMember>,
}

impl CollapseVictimWalk {
    /// The walk's prefix for `collapse`: the selected cell and the deck
    /// coordinate, or `None` (no receiver runs) when the selected cell's deck
    /// byte is empty or its ground height has no supported slope.
    #[must_use = "walk the victims with next(..); each owes the direct damage receiver"]
    pub(super) fn new(
        raw_cell_occupation: &RawCellOccupationGrid,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        collapse: PendingBridgeCell,
    ) -> Option<Self> {
        let terrain = resolved_terrain.expect("bridge damage terrain");
        let cells = NativeCellQuery::canonical(terrain);
        let selected = cells.lookup(collapse.point);
        let key = RawCellKey::from_native(terrain, selected);
        if raw_cell_occupation.bits_at(key, MovementLayer::Bridge) == 0 {
            return None;
        }
        // Original captures centerXY, then Map578080 groundZ+89E7B4 once.
        // Use its existing world lookup, including signed/Dummy restamping;
        // the selected Cell's own ground fields are not a substitute.
        let [x, y] = crate::sim::cell_kernel::native_cell_own_xy(selected, &cells);
        let z = if let Some(level) = collapse.corrected_deck_level {
            i32::from(level) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
        } else {
            let point = DriveCoord { x, y, z: 0 };
            let Ok(ground) = crate::sim::movement::ground_pose::query_ground_height(&cells, point)
            else {
                return None; // Unsupported raw slope, not an invented fallback height.
            };
            ground.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS)
        };
        Some(Self::at(selected, DriveCoord { x, y, z }, false))
    }

    fn at(selected: NativeCellIdentity, probe: DriveCoord, explicit_deck: bool) -> Self {
        Self {
            selected,
            probe,
            explicit_deck,
            dx: -2,
            dy: -2,
            walking: None,
            current: None,
        }
    }

    /// The next Foot the walk damages, read from the world as the earlier
    /// receivers left it; `None` once every neighbour's lists are walked.
    /// The caller runs the victim's receiver before asking again.
    #[must_use = "a victim owes commit_direct_damage_receiver with its damage_event"]
    pub(super) fn next(
        &mut self,
        playfield_bounds: Option<PlayfieldBounds>,
        playfield_size_height: Option<i32>,
        occupancy: &OccupancyGrid,
        entities: &EntityStore,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
    ) -> Option<CollapseVictim> {
        loop {
            let Some((index, layer)) = self.walking else {
                if self.dx > 2 {
                    return None;
                }
                let (dx, dy) = (self.dx, self.dy);
                if dy < 2 {
                    self.dy += 1;
                } else {
                    self.dx += 1;
                    self.dy = -2;
                }
                let neighbor = {
                    let terrain = resolved_terrain.expect("bridge damage terrain");
                    //48778E rereads selectedCell+24 each iteration. A nested
                    //lookup can stamp the same shared Dummy; retain its identity.
                    let p = terrain.native_cell_coord(self.selected);
                    terrain.native_cell_identity((p.0.wrapping_add(dx), p.1.wrapping_add(dy)))
                };
                if neighbor == self.selected {
                    continue;
                }
                let NativeCellIdentity::Real(index) = neighbor else {
                    // Shared Dummy object-list contents are not represented by
                    //OccupancyGrid; no whole raw/Dummy closure is claimed.
                    continue;
                };
                self.walk(
                    index,
                    MovementLayer::Bridge,
                    occupancy,
                    terrain_objects,
                    resolved_terrain,
                );
                continue;
            };
            let Some(member) = self.current else {
                // The deck list, then the ground list, then the next neighbour.
                self.walking = None;
                if layer == MovementLayer::Bridge {
                    self.walk(
                        index,
                        MovementLayer::Ground,
                        occupancy,
                        terrain_objects,
                        resolved_terrain,
                    );
                }
                continue;
            };
            //4877D9/487880 capture Object+30 before any receiver.
            self.current = next_cell_object(
                playfield_bounds,
                playfield_size_height,
                occupancy,
                entities,
                terrain_objects,
                resolved_terrain,
                member,
            );
            if let CellObjectMember::Entity(id) = member
                && let Some((entity, core)) = entities.get_with_core(id)
                && entity.category().is_foot()
                && let Some(query) = AtCoordQuery::from_entity(entity)
            {
                let incoming = if self.explicit_deck {
                    !entity.is_falling_down() && query.matches_deck(self.probe)
                } else {
                    query.matches(self.probe)
                };
                if !incoming {
                    continue;
                }
                return Some(CollapseVictim {
                    id,
                    damage: core.health().current(),
                });
            }
        }
    }

    /// Walk `layer` of the real neighbour `index` from its first member.
    fn walk(
        &mut self,
        index: usize,
        layer: MovementLayer,
        occupancy: &OccupancyGrid,
        terrain_objects: &TerrainObjectStore,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
    ) {
        let p = {
            let cell = &resolved_terrain.unwrap().cells()[index];
            (cell.rx, cell.ry)
        };
        self.walking = Some((index, layer));
        self.current = cell_objects(occupancy, terrain_objects, p, layer).next();
    }
}

/// A Foot Cell487720 damages: its id, and its Health as the walk read it.
#[derive(Debug, Clone, Copy)]
pub(super) struct CollapseVictim {
    id: u64,
    damage: i32,
}

impl CollapseVictim {
    /// The direct receiver call Cell487720 makes for the victim: its Health
    /// as damage, the C4 warhead, no attacker, ignoring defenses. The caller
    /// hands it to the direct damage receiver
    /// ([`crate::sim::world::Simulation::commit_direct_damage_receiver`]).
    #[must_use = "the event owes commit_direct_damage_receiver"]
    pub(super) fn damage_event(
        self,
        interner: &mut StringInterner,
        rules: &RuleSet,
    ) -> EntityDamageEvent {
        let warhead = interner.intern(&rules.bridge_warheads.c4_name);
        EntityDamageEvent::direct_receiver(
            self.id,
            self.damage,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        )
    }
}

/// The driver has already removed the section from navigation. Look up
/// reservations by the lost deck's height, never the remaining top deck.
pub(in crate::sim::world) fn apply_elevated(
    sim: &mut Simulation,
    rules: &RuleSet,
    (x, y): (u16, u16),
    level: i16,
    effects: &mut FrameEffects<'_>,
) {
    let key = RawCellKey::Deck(x, y, level);
    if sim
        .substrate
        .raw_cell_occupation
        .bits_at(key, MovementLayer::Bridge)
        == 0
    {
        return;
    }
    let Some(terrain) = sim.map.resolved_terrain.as_ref() else {
        return;
    };
    let selected = terrain.native_cell_identity((x as i16, y as i16));
    let probe = DriveCoord::cell(
        x,
        y,
        i32::from(level) * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
    );
    let walk = CollapseVictimWalk::at(selected, probe, true);
    damage_incoming(walk, sim, rules, Some(rules.overlay_registry()), effects);
}

/// Cell487720 for one pending native collapse.
pub fn apply(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    collapse: PendingBridgeCell,
    effects: &mut FrameEffects<'_>,
) {
    let Some(walk) = CollapseVictimWalk::new(
        &sim.substrate.raw_cell_occupation,
        sim.map.resolved_terrain.as_ref(),
        collapse,
    ) else {
        return;
    };
    damage_incoming(walk, sim, rules, registry, effects);
}

fn damage_incoming(
    mut walk: CollapseVictimWalk,
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    while let Some(victim) = walk.next(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
    ) {
        let event = victim.damage_event(&mut sim.interner, rules);
        sim.commit_direct_damage_receiver(rules, registry, event, effects);
    }
}
