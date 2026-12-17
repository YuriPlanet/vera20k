//! Neighbor counts for synchronous movement and batched path searches.
//!
//! The overlay grid owns live wall and movement counts. The cache keeps
//! terrain and the actor contributions that are absent from that grid.
//! Without overlays the actor contributions include mobile units.

use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::{EntityStore, HotStatus, TouchReader};
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::{BlockerNeighborCounts, BlockerView, PathGrid};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::touch_log::Touched;

/// Derived movement inputs that survive across object turns.
///
/// Terrain edits rebuild the fixed counts. The entity touch log updates
/// building contributions and, in fixtures with no overlays, mobile ones.
/// The overlay grid supplies the live wall and movement counts at query time.
/// No cache data is saved or hashed.
#[derive(Clone, Default)]
pub struct MovementPassCache {
    entry: Option<BlockerPlaneEntry>,
    /// How often the plane was rebuilt from the whole map and every entity.
    #[cfg(any(test, feature = "test-support"))]
    world_rebuilds: usize,
}

#[derive(Clone)]
struct BlockerPlaneEntry {
    key: BlockerPlaneKey,
    plane: BlockerNeighborCounts,
    sources: BTreeMap<u64, BlockerPlaneSource>,
    #[cfg(debug_assertions)]
    checked_frame: Option<u32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct BlockerPlaneKey {
    terrain_epoch: Option<u64>,
    terrain_membership_epoch: u64,
    /// Whether an overlay grid retains the wall/Foot bytes: with one, only
    /// buildings are entity sources.
    retained_foot: bool,
    width: u16,
    height: u16,
    /// A building's foundation size comes from its type: the rules'
    /// [`serial`](RuleSet::serial).
    rules: u64,
}

impl BlockerPlaneEntry {
    fn replace(&mut self, id: u64, now: Option<BlockerPlaneSource>) {
        if self.sources.get(&id) == now.as_ref() {
            return;
        }
        if let Some(old) = self.sources.remove(&id) {
            old.remove_from(&mut self.plane);
        }
        if let Some(now) = now {
            now.add_to(&mut self.plane);
            self.sources.insert(id, now);
        }
    }
}

impl MovementPassCache {
    /// Read the plane after `blocker_plane` brought it current. Splitting the
    /// refresh from this borrow lets the live Foot query read the Simulation
    /// without cloning the plane or owning a second admission cache.
    pub(crate) fn current_blocker_plane<'a>(
        &'a self,
        overlays: Option<&'a OverlayGrid>,
    ) -> BlockerView<'a> {
        let entry = self
            .entry
            .as_ref()
            .expect("blocker plane refreshed before search");
        debug_assert_eq!(overlays.is_some(), entry.key.retained_foot);
        entry.plane.view(overlays.map(|grid| {
            assert_eq!(
                (grid.width(), grid.height()),
                (entry.key.width, entry.key.height)
            );
            grid.retained_neighbor_counts()
        }))
    }

    /// How often the blocker plane was rebuilt from the whole map and every
    /// entity.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn blocker_plane_world_rebuilds(&self) -> usize {
        self.world_rebuilds
    }

    /// The kept plane brought current through the touch log. The synchronous
    /// Foot path request reads it between its Mark(0) and Mark(1), so the
    /// requester's own removal is included without a whole-world rebuild.
    /// The frame groups debug checks only. Isolated probes supply no clock.
    pub(crate) fn blocker_plane<'a>(
        &'a mut self,
        entities: &mut EntityStore,
        _frame: Option<u32>,
        grid: &PathGrid,
        resolved_terrain: Option<&ResolvedTerrainGrid>,
        terrain_objects: &TerrainObjectStore,
        overlay_grid: Option<&'a OverlayGrid>,
        interner: &StringInterner,
        rules: &RuleSet,
    ) -> BlockerView<'a> {
        let key = BlockerPlaneKey {
            terrain_epoch: resolved_terrain.map(ResolvedTerrainGrid::mutation_epoch),
            terrain_membership_epoch: terrain_objects.membership_epoch(),
            retained_foot: overlay_grid.is_some(),
            width: grid.width(),
            height: grid.height(),
            rules: rules.serial(),
        };
        let retained_foot = key.retained_foot;
        let touched = entities.take_touched(TouchReader::BlockerPlane);
        // A change of overlay mode rebuilds the plane before the narrower log is reused.
        entities.narrow_touched(TouchReader::BlockerPlane, retained_foot);
        match (self.entry.as_mut(), touched) {
            (Some(entry), Touched::Ids(ids)) if entry.key == key => {
                for id in ids {
                    // With the retained Foot bytes only a building is a
                    // source (`blocker_plane_source`), and a stored object's
                    // category never changes: a touched object of another
                    // category has none. The category column says so
                    // without loading the entity.
                    if retained_foot
                        && entities
                            .category_of(id)
                            .is_some_and(|category| category != EntityCategory::Structure)
                    {
                        debug_assert!(
                            !entry.sources.contains_key(&id),
                            "object {id} is a blocker plane source but no building"
                        );
                        continue;
                    }
                    let now = entities.get_with_status(id).and_then(|(entity, status)| {
                        blocker_plane_source(
                            entity,
                            status,
                            resolved_terrain,
                            interner,
                            rules,
                            retained_foot,
                        )
                    });
                    entry.replace(id, now);
                }
            }
            _ => {
                let mut plane = blocker_plane_base(
                    grid.width(),
                    grid.height(),
                    resolved_terrain,
                    terrain_objects,
                    None,
                );
                let mut sources = BTreeMap::new();
                for (entity, status) in entities.values_with_status() {
                    if let Some(source) = blocker_plane_source(
                        entity,
                        status,
                        resolved_terrain,
                        interner,
                        rules,
                        retained_foot,
                    ) {
                        source.add_to(&mut plane);
                        sources.insert(entity.stable_id(), source);
                    }
                }
                self.entry = Some(BlockerPlaneEntry {
                    key,
                    plane,
                    sources,
                    #[cfg(debug_assertions)]
                    checked_frame: None,
                });
                #[cfg(any(test, feature = "test-support"))]
                {
                    self.world_rebuilds += 1;
                }
            }
        }
        #[cfg(debug_assertions)]
        if crate::sim::live_read_check_enabled() {
            let entry = self.entry.as_mut().expect("refreshed blocker plane");
            // Serial and parallel orders share a frame clock. Compare a whole
            // world sum at its first search, on rebuild and on isolated calls.
            if _frame.is_none() || entry.checked_frame != _frame {
                entry.checked_frame = _frame;
                debug_assert!(
                    self.current_blocker_plane(overlay_grid).snapshot()
                        == rebuild_counts(
                            entities,
                            grid.width(),
                            grid.height(),
                            resolved_terrain,
                            terrain_objects,
                            overlay_grid,
                            interner,
                            rules,
                        ),
                    "the kept blocker plane diverged from a build of the whole world"
                );
            }
        }
        self.current_blocker_plane(overlay_grid)
    }
}

/// Independent whole-world reference for the incremental plane.
#[cfg(any(test, debug_assertions))]
pub(in crate::sim) fn rebuild_counts(
    entities: &EntityStore,
    width: u16,
    height: u16,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    terrain_objects: &TerrainObjectStore,
    overlay_grid: Option<&OverlayGrid>,
    interner: &StringInterner,
    rules: &RuleSet,
) -> BlockerNeighborCounts {
    let mut counts = blocker_plane_base(
        width,
        height,
        resolved_terrain,
        terrain_objects,
        overlay_grid,
    );
    let retained_foot = overlay_grid.is_some();
    for (entity, status) in entities.values_with_status() {
        if let Some(source) = blocker_plane_source(
            entity,
            status,
            resolved_terrain,
            interner,
            rules,
            retained_foot,
        ) {
            source.add_to(&mut counts);
        }
    }
    counts
}

/// Retained wall/Foot bytes plus the existing derived terrain contribution.
/// Foot lifecycle writes are authoritative when an overlay grid is present;
/// only fixtures without one reconstruct mobile position contributions.
fn blocker_plane_base(
    width: u16,
    height: u16,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    terrain_objects: &TerrainObjectStore,
    overlay_grid: Option<&OverlayGrid>,
) -> BlockerNeighborCounts {
    let retained_wall_counts = overlay_grid.map(|grid| {
        assert_eq!(
            (grid.width(), grid.height()),
            (width, height),
            "retained wall-neighbor authority must match pathfinding grid"
        );
        grid.retained_neighbor_counts()
    });
    let mut counts = retained_wall_counts
        .map(|plane| BlockerNeighborCounts::from_retained_wall_plane(width, height, plane))
        .unwrap_or_else(|| BlockerNeighborCounts::new(width, height));

    // TerrainUnlimbo71D000 / Limbo71C930 increment/decrement the eight
    // neighbouring Cell+122 bytes once per instance, including overlaps.
    // This derived plane reads the live owner; raw occupation is independent.
    for object in terrain_objects
        .objects()
        .values()
        .filter(|object| object.is_live())
    {
        if let Some(terrain) = resolved_terrain {
            // Rebuild only real allocated identities, including fixed512
            // aliases. Actual Unlimbo/Limbo already wrote Dummy's retained
            // byte; a derived cache must neither replay nor stamp it.
            for (x, y) in object.neighbor_cells() {
                if let Some(index) = terrain.native_fixed_cell_index(x, y) {
                    let (x, y) = terrain
                        .native_cell_coord(crate::map::cell_index::NativeCellIdentity::Real(index));
                    if x >= 0 && y >= 0 && (x as u16) < width && (y as u16) < height {
                        counts.apply_retained_delta(
                            usize::from(y as u16) * usize::from(width) + usize::from(x as u16),
                            1,
                        );
                    }
                }
            }
        } else {
            let (x, y) = object.cell();
            counts.add_single_cell_neighbor_source(x, y);
        }
    }

    counts
}

/// What one entity adds to the blocker plane.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BlockerPlaneSource {
    Cell(u16, u16),
    /// A building: its foundation expanded by one cell all round.
    Building {
        origin: (u16, u16),
        size: (u16, u16),
    },
}

impl BlockerPlaneSource {
    fn add_to(self, counts: &mut BlockerNeighborCounts) {
        match self {
            Self::Cell(x, y) => counts.add_single_cell_neighbor_source(x, y),
            Self::Building { origin, size } => {
                counts.add_building_expanded_foundation(origin.0, origin.1, size.0, size.1)
            }
        }
    }

    /// The exact inverse of [`Self::add_to`]: the counts wrap.
    fn remove_from(self, counts: &mut BlockerNeighborCounts) {
        match self {
            Self::Cell(x, y) => counts.remove_single_cell_neighbor_source(x, y),
            Self::Building { origin, size } => {
                counts.remove_building_expanded_foundation(origin.0, origin.1, size.0, size.1)
            }
        }
    }
}

/// Buildings contribute their foundation and its surrounding ring.
/// Mobile units contribute neighbors only where no overlay tracks them.
fn blocker_plane_source(
    entity: &GameEntity,
    status: HotStatus,
    terrain: Option<&ResolvedTerrainGrid>,
    interner: &StringInterner,
    rules: &RuleSet,
    retained_foot: bool,
) -> Option<BlockerPlaneSource> {
    if retained_foot && entity.category() != EntityCategory::Structure {
        return None;
    }
    // An object on the SHP death sequence adds nothing. An infantry corpse
    // stays Marked (`+0x74`) until its UnInit's Limbo, as the retained Foot
    // counters follow Mark and Limbo, and keeps blocking.
    if status.is_dying() || !status.cell_marked() {
        return None;
    }
    if entity.passenger_role().is_inside_transport()
        || crate::sim::occupancy::cell_list_layer_for_entity(entity, status, terrain).is_none()
    {
        return None;
    }
    let pos = (entity.position.rx(), entity.position.ry());
    if entity.category() == EntityCategory::Structure {
        let size = interner
            .object_type(entity.type_ref(), rules)
            .map(|obj| obj.foundation.dimensions())
            .unwrap_or((1, 1));
        Some(BlockerPlaneSource::Building { origin: pos, size })
    } else {
        Some(BlockerPlaneSource::Cell(pos.0, pos.1))
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests;
