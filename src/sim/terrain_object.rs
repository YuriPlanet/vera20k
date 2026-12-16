//! Live map terrain object state and lifecycle helpers.
//!
//! This module owns deterministic sim state for `TerrainClass`-style objects
//! loaded from map `[Terrain]`. TIBTRE ore spawners are a derived index of this
//! live state, not the lifecycle owner.

use std::collections::{BTreeMap, BTreeSet};
use std::hash::Hash;

use crate::map::cell_index::CellGrid;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::warhead_type::WarheadType;
use crate::sim::cell_kernel::{WorldCoordinate, cell_center};
use crate::sim::combat::damage;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::occupancy::{RawCellKey, RawCellOccupationGrid};
use crate::sim::terrain_spawn::TerrainAnimationState;
use crate::sim::timer::CdTimer;

#[cfg(all(test, tests_sim_t_z))]
#[path = "terrain_coordinate_tests.rs"]
mod coordinate_tests;

const TERRAIN_LIMBO_CLEAR_BIT: u8 = 0x40;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TerrainObjectLifecycle {
    Live,
    Limbo,
    Destroyed,
}

/// Object Location survives Limbo and UnInit. The null constructor never
/// centers its cell or queries the floor (TerrainCtor71BC34..71BC86,
/// original instructions); ObjectCtor5F3993 retains the zero XYZ instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
enum TerrainLocation {
    Null,
    Centered { cell: (u16, u16), z_leptons: i32 },
}

/// Phobos `HasCrumblingFrames` runtime: native `Start_To_Crumble @ 0x0071C8E0`
/// sets `IsCrumbling (+0xCD)`, `Stage (+0xAC) = 0` and `Animation.Rate
/// (+0xC0) = 2`; the Texture AI tick adds `+0xC4` to Stage whenever that
/// two-frame timer expires (`0x71C7DD..0x71C810`). This retains the same
/// two-frame stage timer and completed-stage counter.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct TerrainCrumblingState {
    current_frame: i32,
    timer: CdTimer,
}

impl TerrainCrumblingState {
    fn started(now: i32) -> Self {
        Self {
            current_frame: 0,
            timer: CdTimer::started(now, 2),
        }
    }

    pub fn current_frame(&self) -> i32 {
        self.current_frame
    }

    /// One `TerrainClass::AI` visit. Returns true when the stage advanced.
    fn tick(&mut self, now: i32) -> bool {
        if !self.timer.expired(now) {
            return false;
        }
        self.current_frame = self.current_frame.wrapping_add(1);
        self.timer.start(now, 2);
        true
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct TerrainObjectState {
    stable_id: u64,
    /// Retained numeric Abstract+10 identity, separate from the stable handle.
    /// TerrainCtor71BC19 assigns it before placement; ObjectUnlimbo5F4EC0
    /// reads it for Logic admission. Native saved Load71CEB6 restores it.
    #[serde(default)]
    native_unique_id: Option<i32>,
    /// LogicClass membership is reconstructed from the serialized mixed order.
    #[serde(skip)]
    in_logic_vector: bool,
    type_ref: InternedId,
    /// Retained placement, independent of the current Alive/InLimbo state.
    location: TerrainLocation,
    /// ONE Object+30 shared by every Cell head containing this instance.
    /// CellAddContent47E91C overwrites it for each footprint recipient.
    /// OccupancyGrid merges this Terrain subsequence with Technos for the
    /// represented Terrain-before-Techno loading boundary; generic mixed
    /// cross-cell Entity successors remain a separate owner boundary.
    next_in_cell: Option<u64>,
    health: i32,
    max_health: i32,
    /// Immutable current-theater type projection. Keep the full dword for
    /// CellClass::RecalcZoneType483C80; Mark/Unmark use only bits1/2/4.
    occupation_bits: i32,
    /// Immutable type projection used to maintain cell admission after unlink.
    spawns_tiberium: bool,
    lifecycle: TerrainObjectLifecycle,
    /// `TerrainClass+0xCC` IsOnFire (constructor false). Only the Ares
    /// terrain fire sets it (`sim::terrain_fire`); stock YR never calls
    /// `Catch_Fire @ 0x0071C5B0`.
    #[serde(default)]
    on_fire: bool,
    /// Phobos/TS veinhole monster runtime. `None` for every ordinary Terrain
    /// object; `Some` only for a `[TerrainType] IsVeinhole=yes` instance the
    /// overlay loader spawned for an `IsVeinholeMonster=` overlay.
    #[serde(default)]
    veinhole: Option<crate::sim::veinhole::VeinholeRuntime>,
    /// Phobos `IsCrumbling` and the Stage/Animation.Rate pair `0x71C8E0`
    /// writes. `None` is the stock state (a lethal hit UnInits at once).
    #[serde(default)]
    crumbling: Option<TerrainCrumblingState>,
    /// Phobos `TerrainTypeExt::IsPassable`: the object keeps its identity and
    /// occupancy list entry but contributes no blocking bit and is skipped by
    /// movement admission (`0x71C110`, `0x73FB71`).
    #[serde(default)]
    passable: bool,
    /// Phobos `TerrainTypeExt::MinimapColor`: this instance's radar color in
    /// place of the stock 200,200,160 terrain-object color. The instance keeps
    /// the type's projection so a saved load needs no rules lookup. Radar is
    /// presentation, so [`std::hash::Hash`] leaves it out of the state hash.
    #[serde(default)]
    minimap_color: Option<[u8; 3]>,
}

impl std::hash::Hash for TerrainObjectState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.stable_id.hash(state);
        self.native_unique_id.hash(state);
        self.type_ref.hash(state);
        self.location.hash(state);
        self.next_in_cell.hash(state);
        self.health.hash(state);
        self.max_health.hash(state);
        self.occupation_bits.hash(state);
        self.spawns_tiberium.hash(state);
        self.lifecycle.hash(state);
        if self.on_fire {
            b"ares-terrain-on-fire-v1".hash(state);
        }
        if let Some(runtime) = &self.veinhole {
            b"phobos-veinhole-monster-v1".hash(state);
            runtime.hash(state);
        }
        if let Some(crumbling) = &self.crumbling {
            b"phobos-terrain-crumbling-v1".hash(state);
            crumbling.hash(state);
        }
        if self.passable {
            b"phobos-terrain-passable-v1".hash(state);
        }
    }
}

impl TerrainObjectState {
    /// The map/RMG constructor `TerrainClass::Constructor @ 0x0071BB90`.
    /// `TerrainClass::Constructor_Default @ 0x0071BDF0` (typeless, no
    /// Health/Create_ID/Unlimbo) has one caller, TClassFactory<TerrainClass>
    /// CreateInstance at 0x006BF3CF, a COM factory reached only through its
    /// vtable (0x007F37BC) to rebuild objects from a native save stream.
    /// VERA restores this state from its own snapshot instead.
    pub fn new(
        stable_id: u64,
        type_ref: InternedId,
        cell: (u16, u16),
        terrain_type: &TerrainObjectType,
        snow_theater: bool,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> Self {
        let (location, lifecycle) = if cell == (0, 0) {
            // TerrainCtor71BC34..71BC86 skips Unlimbo for CellStruct::Empty,
            // but still enrolls the constructed identity at71BCA5..71BDD0.
            // ObjectCtor5F392A/5F3930 starts Alive and InLimbo.
            (TerrainLocation::Null, TerrainObjectLifecycle::Limbo)
        } else {
            let WorldCoordinate { x, y, .. } =
                cell_center((cell.0 as i16, cell.1 as i16).into(), 0);
            // TerrainCtor71BC4A..71BC76 passes centered signed XY and Z0;
            // ObjectUnlimbo5F4F9C dispatches TerrainType71E0D0 before the raw
            // coordinate write5F6940, retaining max(0, ground).
            let z_leptons = crate::sim::movement::ground_pose::ground_surface_z_at(
                [x, y],
                false,
                terrain,
                None,
            )
            .unwrap_or(0)
            .max(0);
            (
                TerrainLocation::Centered { cell, z_leptons },
                TerrainObjectLifecycle::Live,
            )
        };
        Self {
            stable_id,
            native_unique_id: None,
            in_logic_vector: false,
            type_ref,
            location,
            next_in_cell: None,
            health: terrain_type.strength,
            max_health: terrain_type.strength,
            occupation_bits: terrain_type.raw_occupation_bits(snow_theater),
            spawns_tiberium: terrain_type.spawns_tiberium,
            lifecycle,
            on_fire: false,
            veinhole: None,
            crumbling: None,
            passable: false,
            minimap_color: terrain_type.minimap_color,
        }
    }

    /// Terrain VT7F522C+48 inherits Object GetCoords5F65A0. Its XY is
    /// the authored cell center (or retained null XYZ); Z stays at construction.
    pub fn world_coord(&self) -> crate::sim::projectile::ProjectileCoord {
        match self.location {
            TerrainLocation::Null => crate::sim::projectile::ProjectileCoord::new(0, 0, 0),
            TerrainLocation::Centered {
                cell: (rx, ry),
                z_leptons,
            } => {
                let WorldCoordinate { x, y, .. } = cell_center((rx as i16, ry as i16).into(), 0);
                crate::sim::projectile::ProjectileCoord::new(x, y, z_leptons)
            }
        }
    }

    /// Terrain retains Object5F5F40/5F6B90/5F4260. Its live admitted
    /// lifecycle represents Marked; Limbo removes that membership.
    pub(crate) fn height(&self, terrain: Option<&ResolvedTerrainGrid>) -> i32 {
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        self.height_in_query(cells.as_ref())
    }

    pub(crate) fn height_in_query(
        &self,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> i32 {
        let coord = self.world_coord();
        crate::sim::movement::air_movement::object_height_in_query(
            crate::sim::components::DriveCoord {
                x: coord.x,
                y: coord.y,
                z: coord.z,
            },
            false,
            cells,
        )
    }

    pub(crate) fn is_in_air(&self, terrain: Option<&ResolvedTerrainGrid>) -> bool {
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        self.is_high_flying_in_query(cells.as_ref())
    }

    /// Object+50/5F6B60: the Marked guard precedes the live ground query.
    pub(crate) fn is_low_flying_in_query(
        &self,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> bool {
        crate::sim::movement::air_movement::object_flight_predicate(
            self.is_live(),
            || self.height_in_query(cells),
            false,
        )
    }

    /// Object+54/5F6B90, retaining the caller's canonical/isolated policy.
    pub(crate) fn is_high_flying_in_query(
        &self,
        cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> bool {
        crate::sim::movement::air_movement::object_flight_predicate(
            self.is_live(),
            || self.height_in_query(cells),
            true,
        )
    }

    pub(crate) fn display_layer(
        &self,
        terrain: Option<&ResolvedTerrainGrid>,
        rules: &RuleSet,
    ) -> crate::sim::world::display_layers::DisplayLayer {
        crate::sim::world::display_layers::DisplayLayer::for_object(
            self.is_in_air(terrain),
            || self.height(terrain),
            rules.general.display_cruise_height,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn for_test(stable_id: u64, type_ref: InternedId, rx: u16, ry: u16) -> Self {
        Self {
            stable_id,
            native_unique_id: None,
            in_logic_vector: false,
            type_ref,
            location: TerrainLocation::Centered {
                cell: (rx, ry),
                z_leptons: 0,
            },
            next_in_cell: None,
            health: 100,
            max_health: 100,
            occupation_bits: 0,
            spawns_tiberium: false,
            lifecycle: TerrainObjectLifecycle::Live,
            on_fire: false,
            veinhole: None,
            crumbling: None,
            passable: false,
            minimap_color: None,
        }
    }

    #[inline]
    pub fn veinhole(&self) -> Option<&crate::sim::veinhole::VeinholeRuntime> {
        self.veinhole.as_ref()
    }

    /// Client tests reach the runtime through a core built with
    /// `test-support`; production writers stay in `sim::veinhole`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_veinhole_for_test(&mut self, runtime: crate::sim::veinhole::VeinholeRuntime) {
        self.set_veinhole(runtime);
    }

    #[inline]
    pub(crate) fn set_veinhole(&mut self, runtime: crate::sim::veinhole::VeinholeRuntime) {
        self.veinhole = Some(runtime);
    }

    /// Abstract Get_Cell_Packed41BEA0 (Terrain VT+1B8), original instructions:
    /// truncate retained world XY toward zero, independently of the original
    /// constructor words. FFFF,0 constructs at(-128,128) and answers0,0.
    pub fn cell(&self) -> (u16, u16) {
        let coord = self.world_coord();
        (
            crate::util::lepton::lepton_to_cell_packed(coord.x) as u16,
            crate::util::lepton::lepton_to_cell_packed(coord.y) as u16,
        )
    }

    /// MapPlaceDown568432..5684E1 / PickUp568862..568911 add signed WORD
    /// offsets to Get_Cell_Packed, guard actual fixed512 allocations, and
    /// retain that recipient order. A failed slot never becomes a Dummy list.
    pub(crate) fn allocated_footprint_cells(
        &self,
        offsets: &[(i16, i16)],
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> Vec<(u16, u16)> {
        let (x, y) = self.cell();
        offsets
            .iter()
            .filter_map(|&(dx, dy)| {
                let (x, y) = ((x as i16).wrapping_add(dx), (y as i16).wrapping_add(dy));
                if terrain.is_some_and(|grid| grid.native_fixed_cell_index(x, y).is_none()) {
                    return None;
                }
                terrain
                    .map(|grid| grid.cell_grid())
                    .unwrap_or_default()
                    .canonical_coord(i32::from(x), i32::from(y))
            })
            .collect()
    }

    /// Nonbuilding CellAdd/Remove47EA52/47EB62 pass Object.Location to
    /// Terrain Mark/UnmarkOccupation71C110/71C070, independently of recipient.
    pub(crate) fn raw_occupation_cell(&self, terrain: Option<&ResolvedTerrainGrid>) -> RawCellKey {
        let cell = self.cell();
        terrain.map_or(RawCellKey::Real(cell.0, cell.1), |terrain| {
            let coord = self.world_coord();
            let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            RawCellKey::from_native(terrain, query.lookup_world(coord.x, coord.y))
        })
    }

    pub(crate) fn mark_raw_occupation(
        &self,
        raw: &mut RawCellOccupationGrid,
        terrain: Option<&ResolvedTerrainGrid>,
    ) {
        raw.mark_ground_at(
            self.raw_occupation_cell(terrain),
            terrain_raw_occupation_mask(self.occupation_bits),
        );
    }

    /// TerrainUnlimbo71D046..71D097 / Limbo71C963..71C9B8 use one saved
    /// packed source and the eight direction offsets, with word wrapping.
    /// Original startup initializer49F2F0 fills table89F688 in this order.
    pub(crate) fn neighbor_cells(&self) -> impl Iterator<Item = (i16, i16)> {
        let (x, y) = self.cell();
        crate::util::direction::DIRECTION_DELTAS
            .into_iter()
            .map(move |(dx, dy)| {
                (
                    (x as i16).wrapping_add(dx as i16),
                    (y as i16).wrapping_add(dy as i16),
                )
            })
    }

    /// TerrainUnlimbo71D080 / Limbo71C9A1, original instructions, write
    /// every neighbor byte. Rust derives real counts from the live owner.
    /// Missing slots share a retained process byte, so only actual Unlimbo/
    /// Limbo may mutate it; cache rebuilds and saved Load must not replay it.
    pub(crate) fn adjust_dummy_neighbors(&self, terrain: Option<&ResolvedTerrainGrid>, add: bool) {
        let Some(terrain) = terrain else {
            return;
        };
        let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        for cell in self.neighbor_cells() {
            if query.lookup(cell) == crate::map::cell_index::NativeCellIdentity::Dummy {
                query.dummy().adjust_neighbor_count(add);
            }
        }
    }

    /// TerrainLimbo71C937..71C9F8 precedes ObjectLimbo's expiry callback and
    /// Mark(UP). The independent literal0x40 clear uses the retained Location.
    pub(crate) fn limbo_prefix(
        &self,
        raw: &mut RawCellOccupationGrid,
        terrain: Option<&ResolvedTerrainGrid>,
    ) {
        self.adjust_dummy_neighbors(terrain, false);
        let key = self.raw_occupation_cell(terrain);
        raw.clear_ground_at(key, TERRAIN_LIMBO_CLEAR_BIT);
    }

    pub const fn stable_id(&self) -> u64 {
        self.stable_id
    }

    pub const fn native_unique_id(&self) -> Option<i32> {
        self.native_unique_id
    }

    pub const fn in_logic_vector(&self) -> bool {
        self.in_logic_vector
    }

    /// ObjectClass::Unlimbo5F4FEF..5F5040 (original instructions): Terrain
    /// joins Logic only for IsLogic/SpawnsTiberium types. Modes0/5 bypass
    /// the native non-player identity (-2) exclusion; Display is independent.
    /// `ares` is the caller's `RuleSet::ares_form`, and `phobos` is
    /// `RuleSet::phobos`.
    pub(crate) fn joins_logic_on_unlimbo(
        &self,
        terrain_type: &TerrainObjectType,
        policy: crate::rules::rule_policy::RulePolicy,
        ares: bool,
        phobos: bool,
    ) -> bool {
        // Ares 3.0 ObjectClass_Put_IsFlammable (1004F470, hook 0x5F4FF9):
        // an `IsFlammable=` type joins too, so a burning tree can spread.
        // Phobos `IsAnimated=yes` terrain also joins Logic so non-spawner
        // animated trees tick in real matches.
        let needs_update = terrain_type.spawns_tiberium
            || (ares && terrain_type.is_flammable)
            || (phobos && terrain_type.is_animated);
        terrain_type.is_logic()
            && needs_update
            && (policy.allows_ownerless_terrain_logic() || self.native_unique_id != Some(-2))
    }

    /// `TerrainClass::Class_Of @ 0x0071D150` (vtable slot +0x88) returns
    /// Type (+0xC8); its virtual callers read this one immutable reference.
    pub const fn type_ref(&self) -> InternedId {
        self.type_ref
    }

    pub const fn health(&self) -> i32 {
        self.health
    }

    pub const fn max_health(&self) -> i32 {
        self.max_health
    }

    /// The type's full signed occupation value for the theater.
    pub const fn occupation_bits(&self) -> i32 {
        self.occupation_bits
    }

    pub const fn spawns_tiberium(&self) -> bool {
        self.spawns_tiberium
    }

    /// Phobos `TerrainClass+0xCD` `IsCrumbling`.
    pub fn is_crumbling(&self) -> bool {
        self.crumbling.is_some()
    }

    /// `TerrainClass+0xAC` Stage, as the draw hook's `Animation.Value`.
    pub fn crumbling_frame(&self) -> Option<i32> {
        self.crumbling
            .as_ref()
            .map(TerrainCrumblingState::current_frame)
    }

    /// Phobos `TerrainClass_AI_Crumbling` start: keep the live object and its
    /// two-frame stage timer instead of letting the lethal damage call remove
    /// it. A second lethal hit is already ignored by the health guard.
    pub(crate) fn begin_crumbling(&mut self, now: i32) -> bool {
        if self.crumbling.is_some() || self.lifecycle != TerrainObjectLifecycle::Live {
            return false;
        }
        self.health = 0;
        self.crumbling = Some(TerrainCrumblingState::started(now));
        true
    }

    /// Advance the native two-frame Stage timer. `true` means Stage moved;
    /// completion is decided by the caller with the type's frame count.
    pub(crate) fn tick_crumbling(&mut self, now: i32) -> bool {
        self.crumbling
            .as_mut()
            .is_some_and(|crumbling| crumbling.tick(now))
    }

    /// Phobos `IsPassable`: its occupy bit write is skipped, so the cell's raw
    /// terrain occupation and projected value stay clear.
    pub(crate) fn set_passable(&mut self) {
        self.passable = true;
        self.occupation_bits = 0;
    }

    pub const fn is_passable(&self) -> bool {
        self.passable
    }

    pub const fn minimap_color(&self) -> Option<[u8; 3]> {
        self.minimap_color
    }

    pub const fn lifecycle(&self) -> TerrainObjectLifecycle {
        self.lifecycle
    }

    /// Every admitted fresh constructor spends and retains a native ID.
    pub(crate) fn with_native_unique_id(mut self, native_unique_id: Option<i32>) -> Self {
        self.native_unique_id = native_unique_id;
        self
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_health_for_test(&mut self, health: i32) {
        self.health = health;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_max_health_for_test(&mut self, max_health: i32) {
        self.max_health = max_health;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_occupation_bits_for_test(&mut self, occupation_bits: u8) {
        self.occupation_bits = i32::from(occupation_bits);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_lifecycle_for_test(&mut self, lifecycle: TerrainObjectLifecycle) {
        self.lifecycle = lifecycle;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_in_logic_vector_for_test(&mut self, member: bool) {
        self.in_logic_vector = member;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_native_unique_id_for_test(&mut self, native_unique_id: Option<i32>) {
        self.native_unique_id = native_unique_id;
    }

    pub fn is_live(&self) -> bool {
        self.lifecycle == TerrainObjectLifecycle::Live
    }

    /// Object+90 is independent of InLimbo+81. ObjectUnInit5F661F calls
    /// TerrainLimbo before clearing Alive at5F6625. The represented lethal
    /// finalizer makes that final state Destroyed; standalone Limbo retains
    /// Alive, as ObjectCtor5F3930 does before its first Unlimbo.
    pub(crate) fn object_alive(&self) -> bool {
        self.lifecycle != TerrainObjectLifecycle::Destroyed
    }

    /// `TerrainClass+0xCC` IsOnFire.
    pub(crate) const fn on_fire(&self) -> bool {
        self.on_fire
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerrainDamageResult {
    Ignored,
    Damaged { remaining: i32 },
    Destroyed,
}

/// Captured lethal Terrain receiver state needed by the synchronous finalize tail.
///
/// The object remains represented with exact-zero health between receive and
/// finalize so a caller can run the verified nested C4 transaction first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TerrainLethalDamage {
    pub(crate) stable_id: u64,
    /// Retained source anchor for TerrainLimbo's suffix, never the particular
    /// footprint Cell from which AreaDamage captured this receiver.
    pub(crate) cell: (u16, u16),
    pub(crate) spawns_tiberium: bool,
    /// Phobos `HasCrumblingFrames`: this lethal hit starts the collapse
    /// animation instead of the ordinary immediate UnInit tail.
    pub(crate) crumbles: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TerrainAreaReceiveResult {
    Ignored,
    Damaged { remaining: i32 },
    Lethal(TerrainLethalDamage),
}

/// The live `TerrainClass` objects and the indexes derived from them (the
/// snapshot's `TerrainObjectStore` identity registry).
///
/// Besides the objects by stable id it keeps three indexes of live objects:
/// the Terrain head on each cell (the non-Techno half of `Cell+0xE4`), the retained
/// animation of each IsAnimated object (TIBTRE ore spawners among them), and
/// the cells whose first Terrain has `SpawnsTiberium=yes`. Construction,
/// Limbo and disposal keep the indexes in step with the objects; nothing
/// outside this owner writes them.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TerrainObjectStore {
    /// Derived from the loaded map; restored before membership validation.
    #[serde(skip)]
    cell_grid: CellGrid,
    animations: BTreeMap<u64, TerrainAnimationState>,
    /// Synced into the presentation copy (docs/en/sim-thread.md).
    objects: crate::util::synced::Synced<BTreeMap<u64, TerrainObjectState>>,
    cells: BTreeMap<(u16, u16), u64>,
    /// Transient flat O(1) mirror of `cells` for hot A* / occupancy cell lookups.
    /// Never serialized or hashed; rebuilt from `cells` in `configure_cell_grid`
    /// and kept in sync by `add_to_cell` / `unlink`.
    #[serde(skip)]
    cell_fast: crate::sim::cell_map::CellMap<u64>,
    #[serde(skip)]
    cell_fast_ready: bool,
    tiberium_spawning_cells: BTreeSet<(u16, u16)>,
    /// Phobos veinhole cell ownership: every `OVERLAY_VEINS` cell maps to the
    /// stable id of its monster. Derived from each monster runtime's `owned`
    /// set, but kept as a direct O(log n) lookup for area damage and growth.
    #[serde(default)]
    veinhole_cells: BTreeMap<(u16, u16), u64>,
    /// Hole-overlay cell -> monster id. Derived from each runtime's centre and
    /// kept separate from `veinhole_cells`, whose keys are the mature vein
    /// cells the Phobos damage hook does not route.
    #[serde(default)]
    veinhole_centers: BTreeMap<(u16, u16), u64>,
    /// Set by test helpers that mutate `objects` directly without going through
    /// the veinhole index methods, allowing fallback scans only in that case.
    #[serde(skip)]
    veinhole_centers_dirty: bool,
    /// Native `CellClass::IsAnimAttached`: one stored bit per cell, not a
    /// per-monster or per-animation answer. `CellClass::Trigger_Veins` tests
    /// it before it walks the occupier chain and sets it only after a
    /// `VeinAttack` was constructed; `AnimClass::Limbo` clears the flag of its
    /// own cell when the leaving animation is `IsVeins`. Serialized as the set
    /// of raised bits, matching `CellClass`'s saved byte.
    #[serde(default)]
    vein_anim_attached: BTreeSet<(u16, u16)>,
    #[serde(skip)]
    touched: crate::sim::touch_log::TouchLogs<1>,
    /// Derived movement-cache invalidation; membership changes count even
    /// when a surviving cell head has the same occupation mask.
    #[serde(skip)]
    membership_epoch: u64,
}

impl Default for TerrainObjectStore {
    fn default() -> Self {
        Self {
            cell_grid: CellGrid::default(),
            animations: BTreeMap::new(),
            objects: crate::util::synced::Synced::default(),
            cells: BTreeMap::new(),
            cell_fast: crate::sim::cell_map::CellMap::default(),
            cell_fast_ready: true,
            tiberium_spawning_cells: BTreeSet::new(),
            veinhole_cells: BTreeMap::new(),
            veinhole_centers: BTreeMap::new(),
            veinhole_centers_dirty: false,
            vein_anim_attached: BTreeSet::new(),
            touched: crate::sim::touch_log::TouchLogs::default(),
            membership_epoch: 0,
        }
    }
}

impl TerrainObjectStore {
    pub(crate) fn configure_cell_grid(&mut self, grid: CellGrid) {
        self.cell_grid = grid;
        self.cell_fast = crate::sim::cell_map::CellMap::new();
        for (&cell, &id) in &self.cells {
            self.cell_fast.insert(cell, id);
        }
        self.cell_fast_ready = true;
        for (&id, object) in self.objects.iter() {
            if let Some(runtime) = object.veinhole() {
                self.veinhole_centers.entry(runtime.center()).or_insert(id);
            }
        }
        self.veinhole_centers_dirty = false;
    }
    /// Every represented object by stable id.
    pub fn objects(&self) -> &BTreeMap<u64, TerrainObjectState> {
        &self.objects
    }

    pub fn get(&self, stable_id: u64) -> Option<&TerrainObjectState> {
        self.objects.get(&stable_id)
    }

    /// Phobos `Start_To_Crumble @ 0x0071C8E0` through the store: the instance
    /// keeps its cell and list entry and only its Stage pair changes. Returns
    /// the type and position the caller needs for the collapse sound.
    pub(crate) fn begin_crumbling(
        &mut self,
        stable_id: u64,
        now: i32,
    ) -> Option<(InternedId, crate::sim::projectile::ProjectileCoord)> {
        let terrain = self.objects.get_mut(&stable_id)?;
        terrain
            .begin_crumbling(now)
            .then(|| (terrain.type_ref(), terrain.world_coord()))
    }

    /// One `TerrainClass::AI` visit's Stage step for a collapsing instance.
    pub(crate) fn tick_crumbling(&mut self, stable_id: u64, now: i32) -> bool {
        self.objects
            .get_mut(&stable_id)
            .is_some_and(|terrain| terrain.tick_crumbling(now))
    }

    /// Phobos `IsPassable`, applied after construction for an instance whose
    /// type key only became readable later.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_passable(&mut self, stable_id: u64) -> bool {
        self.objects.get_mut(&stable_id).is_some_and(|terrain| {
            terrain.set_passable();
            true
        })
    }

    #[inline]
    pub fn veinhole_at(&self, cell: (u16, u16)) -> Option<u64> {
        self.veinhole_cells.get(&cell).copied()
    }

    /// `CellClass::IsAnimAttached` for one cell.
    #[inline]
    pub(crate) fn vein_anim_attached(&self, cell: (u16, u16)) -> bool {
        self.vein_anim_attached.contains(&cell)
    }

    /// Set native `IsAnimAttached` after `Trigger_Veins` constructed at least
    /// one `VeinAttack` on the cell.
    #[inline]
    pub(crate) fn attach_vein_anim(&mut self, cell: (u16, u16)) {
        self.vein_anim_attached.insert(cell);
    }

    /// `AnimClass::Limbo`'s `Map[PositionCoord].IsAnimAttached = false`.
    #[inline]
    pub(crate) fn detach_vein_anim(&mut self, cell: (u16, u16)) {
        self.vein_anim_attached.remove(&cell);
    }

    /// The monster whose hole overlay sits on `cell`. Area damage routes to the
    /// monster only when the hit cell carries a veinhole-monster overlay, not
    /// for every mature vein cell the monster owns.
    #[inline]
    pub(crate) fn veinhole_monster_at(&self, cell: (u16, u16)) -> Option<u64> {
        if !self.veinhole_centers_dirty {
            return if self.veinhole_centers.is_empty() {
                None
            } else {
                self.veinhole_centers.get(&cell).copied()
            };
        }
        self.veinhole_centers.get(&cell).copied().or_else(|| {
            self.objects.values().find_map(|object| {
                object
                    .veinhole()
                    .filter(|runtime| runtime.center() == cell)
                    .map(|_| object.stable_id)
            })
        })
    }

    /// Admit one monster Terrain instance and index every cell its runtime
    /// already owns. The instance is intentionally not added to `cells`: a
    /// veinhole monster is not a cell occupier; its cells are found through
    /// the overlay index.
    pub(crate) fn register_veinhole(
        &mut self,
        stable_id: u64,
        runtime: &crate::sim::veinhole::VeinholeRuntime,
    ) {
        for cell in runtime.owned() {
            self.veinhole_cells.insert(cell, stable_id);
        }
        self.veinhole_centers.insert(runtime.center(), stable_id);
        self.membership_epoch = self.membership_epoch.wrapping_add(1);
    }

    pub fn veinhole_ids(&self) -> Vec<u64> {
        if !self.veinhole_centers_dirty {
            if self.veinhole_centers.is_empty() {
                return Vec::new();
            }
            let mut ids: Vec<u64> = self
                .veinhole_centers
                .values()
                .copied()
                .filter(|id| {
                    self.objects
                        .get(id)
                        .is_some_and(|object| object.veinhole.is_some())
                })
                .collect();
            ids.sort_unstable();
            ids.dedup();
            return ids;
        }
        self.objects
            .iter()
            .filter_map(|(&id, object)| object.veinhole.is_some().then_some(id))
            .collect()
    }

    pub(crate) fn take_veinhole_runtime(
        &mut self,
        stable_id: u64,
    ) -> Option<crate::sim::veinhole::VeinholeRuntime> {
        self.objects.get_mut(&stable_id)?.veinhole.take()
    }

    pub(crate) fn put_veinhole_runtime(
        &mut self,
        stable_id: u64,
        runtime: crate::sim::veinhole::VeinholeRuntime,
    ) {
        if let Some(object) = self.objects.get_mut(&stable_id) {
            self.veinhole_centers.insert(runtime.center(), stable_id);
            object.veinhole = Some(runtime);
        }
    }

    /// Drop a finished monster and every cell it still claimed.
    pub(crate) fn remove_veinhole(&mut self, stable_id: u64) {
        // The tick loop takes the runtime out before it decides to finish, so
        // the object's own `veinhole` is already `None` here. Fall back to the
        // centre index; otherwise the stale centre would keep forwarding
        // damage to the removed object.
        let center = self
            .objects
            .get(&stable_id)
            .and_then(crate::sim::terrain_object::TerrainObjectState::veinhole)
            .map(crate::sim::veinhole::VeinholeRuntime::center)
            .or_else(|| {
                self.veinhole_centers
                    .iter()
                    .find_map(|(&cell, &owner)| (owner == stable_id).then_some(cell))
            });
        // A pre-veinhole save may have attached the runtime to an existing
        // `VEINTREE` Terrain that is still a Cell member. Unlink it before
        // dropping the object so `cells` never points at a missing id.
        if let Some(center) = center
            && self.objects.contains_key(&stable_id)
        {
            self.unlink(stable_id, center);
            self.animations.remove(&stable_id);
        }
        if self.objects.remove(&stable_id).is_none() {
            return;
        }
        if let Some(center) = center
            && self.veinhole_centers.get(&center) == Some(&stable_id)
        {
            self.veinhole_centers.remove(&center);
        }
        self.veinhole_cells.retain(|_, owner| *owner != stable_id);
        if let Some(center) = center {
            self.refresh_spawning_cell(center);
        }
        self.membership_epoch = self.membership_epoch.wrapping_add(1);
        self.touched.note(stable_id, self.objects.len());
    }

    /// Move one mature vein cell to another monster after growth. Global
    /// claims follow the first hole that reaches a cell, matching the TS
    /// GrowthState ownership pass.
    pub(crate) fn claim_veinhole_cell(&mut self, cell: (u16, u16), stable_id: u64) -> bool {
        match self.veinhole_cells.get(&cell) {
            Some(&owner) if owner != stable_id => false,
            _ => {
                self.veinhole_cells.insert(cell, stable_id);
                true
            }
        }
    }

    pub(crate) fn release_veinhole_cell(&mut self, cell: (u16, u16), stable_id: u64) {
        if self.veinhole_cells.get(&cell) == Some(&stable_id) {
            self.veinhole_cells.remove(&cell);
        }
    }

    /// First Terrain on each cell, as GetTerrain47C550 selects it.
    pub fn cell_index(&self) -> &BTreeMap<(u16, u16), u64> {
        &self.cells
    }

    #[inline]
    pub fn id_at(&self, cell: (u16, u16)) -> Option<u64> {
        if self.cells.is_empty() {
            return None;
        }
        let key = self
            .cell_grid
            .canonical_coord(i32::from(cell.0), i32::from(cell.1))?;
        if self.cell_fast_ready {
            self.cell_fast.get(&key).copied()
        } else {
            self.cells.get(&key).copied()
        }
    }

    /// O(1) lookup of the first Terrain on an already-canonical real map cell
    /// `(rx, ry)` (skips `canonical_coord` and avoids `BTreeMap` traversal).
    #[inline]
    pub(crate) fn id_at_canonical(&self, rx: u16, ry: u16) -> Option<u64> {
        if self.cells.is_empty() {
            return None;
        }
        if self.cell_fast_ready {
            self.cell_fast.get(&(rx, ry)).copied()
        } else {
            self.cells.get(&(rx, ry)).copied()
        }
    }

    /// CellAddContent47E8A0 / RemoveContent47EA90 retain every Terrain in
    /// latest-first cell order, independently of constructor/Logic order.
    pub fn members_at(&self, cell: (u16, u16)) -> impl Iterator<Item = u64> + '_ {
        let mut next = self.id_at(cell);
        std::iter::from_fn(move || {
            let id = next?;
            let object = self.objects.get(&id)?;
            next = object.next_in_cell;
            Some(id)
        })
    }

    pub(crate) fn next_in_cell(&self, id: u64) -> Option<u64> {
        self.objects.get(&id)?.next_in_cell
    }

    pub(crate) fn take_touched(&mut self) -> crate::sim::touch_log::Touched {
        self.touched.take(0)
    }

    pub(crate) fn membership_epoch(&self) -> u64 {
        self.membership_epoch
    }

    /// TerrainPointerExpired71CFD0 delegates ObjectPointerExpired5F5230.
    /// The inherited removed=true callback bypasses an expired successor
    /// before its later Limbo, retaining that successor's own Next for now.
    pub(crate) fn pointer_expired(&mut self, listener: u64, expired: u64, removed: bool) -> bool {
        if !removed || self.next_in_cell(listener) != Some(expired) {
            return false;
        }
        let next = self.next_in_cell(expired);
        self.objects.get_mut(&listener).unwrap().next_in_cell = next;
        self.touched.note(listener, self.objects.len());
        self.membership_epoch = self.membership_epoch.wrapping_add(1);
        true
    }

    /// Validate serialized links before any iterator can follow them. Native
    /// ObjectLoad5F5E80 swizzles the saved Next; it does not reconstruct order.
    pub(crate) fn validate_membership(&self) -> Result<(), String> {
        for (&cell, &head) in &self.cells {
            if self
                .cell_grid
                .canonical_coord(i32::from(cell.0), i32::from(cell.1))
                != Some(cell)
            {
                return Err(format!(
                    "Terrain cell {cell:?} is not a canonical real slot"
                ));
            }
            // PlaceDown5683C0 inserts the SAME Object into every footprint
            // cell. Its one Next47E91C can expose a cross-anchor successor;
            // saved CellLoad483B9F heads must not be rebuilt from geometry.
            let mut seen = BTreeSet::new();
            let mut next = Some(head);
            while let Some(id) = next {
                let Some(object) = self.objects.get(&id) else {
                    return Err(format!("Terrain cell {cell:?} links missing object {id}"));
                };
                if !object.is_live() || !seen.insert(id) {
                    return Err(format!(
                        "Terrain cell {cell:?} has invalid or repeated member {id}"
                    ));
                }
                next = object.next_in_cell;
            }
        }
        for (&id, object) in self.objects.iter() {
            // TerrainTypeCtor71DA80 at71DAF1 leaves Occupy_List null;
            // TerrainTypeOccupyList71DE40 returns a sentinel-only list while
            // ObjectUnlimbo5F4EC0 still succeeds. CellLoad483B9F restores its own head;
            // later TypeLoad binding must not invent missing membership.
            let mut links = BTreeSet::new();
            let mut next = object.next_in_cell;
            while let Some(link) = next {
                let Some(successor) = self.objects.get(&link) else {
                    return Err(format!("Terrain {id} links missing successor {link}"));
                };
                if !successor.is_live() || link == id || !links.insert(link) {
                    return Err(format!("Terrain {id} has invalid successor {link}"));
                }
                next = successor.next_in_cell;
            }
        }
        for (&id, animation) in &self.animations {
            if !self
                .objects
                .get(&id)
                .is_some_and(|object| object.is_live() && object.type_ref == animation.type_ref())
            {
                return Err(format!("Terrain animation {id} has no matching live owner"));
            }
        }
        let spawning: BTreeSet<_> = self
            .cells
            .iter()
            .filter(|(_, id)| self.objects[id].spawns_tiberium)
            .map(|(&cell, _)| cell)
            .collect();
        if spawning != self.tiberium_spawning_cells {
            return Err("Terrain spawner-cell index differs from live types".into());
        }
        Ok(())
    }

    /// The retained animation of each IsAnimated live object. TerrainAI71C730
    /// and Save71CF30 address Stage/rate/timer on the instance, never its cell.
    pub fn animations(&self) -> &BTreeMap<u64, TerrainAnimationState> {
        &self.animations
    }

    /// Write `TerrainClass+0xCC` IsOnFire, the Ares terrain fire's one
    /// writer (`sim::terrain_fire`). False for an object not stored.
    pub(crate) fn set_on_fire(&mut self, stable_id: u64, on_fire: bool) -> bool {
        let Some(terrain) = self.objects.get_mut(&stable_id) else {
            return false;
        };
        terrain.on_fire = on_fire;
        true
    }

    /// Cells whose first Terrain has `SpawnsTiberium=yes`. This is a
    /// different gate from [`Self::animations`]: a non-animated spawner
    /// rejects new ore, while an animated non-spawner still draws RNG.
    pub fn spawning_cells(&self) -> &BTreeSet<(u16, u16)> {
        &self.tiberium_spawning_cells
    }

    /// The world hash's terrain fold, in its established order.
    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        for (&stable_id, spawner) in &self.animations {
            stable_id.hash(hasher);
            spawner.hash(hasher);
        }
        for (&stable_id, terrain) in self.objects.iter() {
            stable_id.hash(hasher);
            terrain.hash(hasher);
        }
        for (&(rx, ry), &stable_id) in &self.cells {
            rx.hash(hasher);
            ry.hash(hasher);
            stable_id.hash(hasher);
        }
        for &(rx, ry) in &self.tiberium_spawning_cells {
            rx.hash(hasher);
            ry.hash(hasher);
        }
    }

    /// `[Terrain]` construction starts from an empty store.
    pub(crate) fn clear(&mut self) {
        let next_epoch = self.membership_epoch.wrapping_add(1);
        let grid = self.cell_grid;
        *self = Self::default();
        self.cell_grid = grid;
        self.membership_epoch = next_epoch;
    }

    /// Retain constructor identity independently of later MapPlaceDown cells.
    /// A live ctor-only type visits no Cell (71DAF1/568432), while a bound
    /// footprint may put this same Object in several Cell heads.
    pub(crate) fn insert_constructed(
        &mut self,
        mut terrain: TerrainObjectState,
        spawns_tiberium: bool,
    ) {
        terrain.spawns_tiberium = spawns_tiberium;
        let live = terrain.is_live();
        if live {
            // The same epoch invalidates the all-live Terrain neighbor halo,
            // including live instances whose empty footprint adds no head.
            self.membership_epoch = self.membership_epoch.wrapping_add(1);
        }
        if let Some(runtime) = terrain.veinhole() {
            self.veinhole_centers
                .insert(runtime.center(), terrain.stable_id);
        }
        self.touched.note(terrain.stable_id, self.objects.len());
        self.objects.insert(terrain.stable_id, terrain);
    }

    /// `TerrainClass::Mark @ 0x0071BFB0` places through
    /// CellAddContent47E913..47E91F, original instructions: prepend to
    /// this recipient unless its head.Next already equals the object. Every
    /// recipient overwrites the same Object+30, never a per-cell successor.
    pub(crate) fn add_to_cell(&mut self, stable_id: u64, cell: (u16, u16)) {
        let head = self.id_at(cell);
        if head.is_none_or(|head| self.next_in_cell(head) != Some(stable_id)) {
            self.objects
                .get_mut(&stable_id)
                .expect("constructed Terrain Cell member")
                .next_in_cell = head;
            self.cells.insert(cell, stable_id);
            if self.cell_fast_ready {
                self.cell_fast.insert(cell, stable_id);
            }
            self.touched.note(stable_id, self.objects.len());
            self.membership_epoch = self.membership_epoch.wrapping_add(1);
        }
        self.refresh_spawning_cell(cell);
    }

    /// RecalcZone483C80 reads the actual recipient's first Terrain, which
    /// can be anchored elsewhere after shared-Next writes or a saved load.
    pub(crate) fn project_cell_occupation(&self, grid: &mut ResolvedTerrainGrid, cell: (u16, u16)) {
        let first = self.id_at(cell).map(|id| &self.objects[&id]);
        let occupation = first.map(|terrain| terrain.occupation_bits);
        let minimap_color = first.and_then(|terrain| terrain.minimap_color);
        grid.set_terrain_object_occupation(cell, occupation);
        grid.set_terrain_object_minimap_color(cell, minimap_color);
    }

    /// The animation index is reseeded from the live objects once the
    /// overlay registry is installed.
    pub(crate) fn clear_animations(&mut self) {
        self.animations.clear();
    }

    pub(crate) fn seed_animation(&mut self, stable_id: u64, animation: TerrainAnimationState) {
        self.animations.insert(stable_id, animation);
    }

    /// The TerrainClass AI leaf's view: the instance's animation to advance, beside
    /// the spawner cells and the cell index its ore placement reads.
    pub(crate) fn animation_with_indexes_mut(
        &mut self,
        stable_id: u64,
    ) -> Option<(
        &mut TerrainAnimationState,
        &BTreeSet<(u16, u16)>,
        &BTreeMap<(u16, u16), u64>,
    )> {
        let animation = self.animations.get_mut(&stable_id)?;
        Some((animation, &self.tiberium_spawning_cells, &self.cells))
    }

    /// LogicClass membership of a represented object; false when the store
    /// holds no such object.
    pub(crate) fn set_logic_membership(&mut self, stable_id: u64, member: bool) -> bool {
        let Some(terrain) = self.objects.get_mut(&stable_id) else {
            return false;
        };
        terrain.in_logic_vector = member;
        true
    }

    /// Every object leaves LogicClass before the membership is rebuilt from
    /// the retained order.
    pub(crate) fn clear_logic_memberships(&mut self) {
        for terrain in self.objects.values_mut() {
            terrain.in_logic_vector = false;
        }
    }

    /// RemoveContent47EA90 replaces only this member's head/predecessor link.
    fn unlink(&mut self, stable_id: u64, cell: (u16, u16)) {
        let Some(object) = self.objects.get(&stable_id) else {
            return;
        };
        let successor = object.next_in_cell;
        let predecessor = self
            .members_at(cell)
            .find(|&id| self.next_in_cell(id) == Some(stable_id));
        let found = if self.id_at(cell) == Some(stable_id) {
            if let Some(successor) = successor {
                self.cells.insert(cell, successor);
                if self.cell_fast_ready {
                    self.cell_fast.insert(cell, successor);
                }
            } else {
                self.cells.remove(&cell);
                if self.cell_fast_ready {
                    self.cell_fast.remove(&cell);
                }
            }
            true
        } else if let Some(predecessor) = predecessor {
            self.objects.get_mut(&predecessor).unwrap().next_in_cell = successor;
            self.touched.note(predecessor, self.objects.len());
            true
        } else {
            false
        };
        // RemoveContent47EAF0 clears Next only on a found member. A prior
        // removed=true expiry may already have bypassed a non-head object;
        // its retained Next still participates in later expiry while deferred.
        if found {
            self.objects.get_mut(&stable_id).unwrap().next_in_cell = None;
            self.touched.note(stable_id, self.objects.len());
            self.membership_epoch = self.membership_epoch.wrapping_add(1);
        }
        self.refresh_spawning_cell(cell);
    }

    /// Remove one Cell-head membership without retiring the object. A
    /// pre-veinhole save may hold the old `VEINTREE` Terrain in the Cell list;
    /// the TS veinhole monster is an `ObjectClass`, not a Terrain footprint,
    /// so attaching the runtime must take it out of that list.
    pub(crate) fn detach_from_cell(&mut self, stable_id: u64, cell: (u16, u16)) {
        self.unlink(stable_id, cell);
    }

    /// Storage disposal cannot erase the successor's animation or membership.
    pub(crate) fn remove(&mut self, stable_id: u64) -> Option<TerrainObjectState> {
        // TerrainDtor71B7B0 delegates active Limbo before ObjectDtor5F3B80;
        // storage disposal does not scan or repair foreign Cell heads. Native
        // dangling pointers outside the current footprint are unsupported.
        self.animations.remove(&stable_id);
        let terrain = self.objects.remove(&stable_id)?;
        if let Some(runtime) = terrain.veinhole()
            && self.veinhole_centers.get(&runtime.center()) == Some(&stable_id)
        {
            self.veinhole_centers.remove(&runtime.center());
        }
        self.refresh_spawning_cell(terrain.cell());
        self.membership_epoch = self.membership_epoch.wrapping_add(1);
        self.touched.note(stable_id, self.objects.len());
        Some(terrain)
    }

    fn refresh_spawning_cell(&mut self, cell: (u16, u16)) {
        let Some(cell) = self
            .cell_grid
            .canonical_coord(i32::from(cell.0), i32::from(cell.1))
        else {
            return;
        };
        // CanPlaceTiberium483969..48399A stops at the first Terrain and
        // reads only that type's Spawns flag. Older spawners do not veto it.
        if self
            .id_at(cell)
            .is_some_and(|id| self.objects[&id].spawns_tiberium)
        {
            self.tiberium_spawning_cells.insert(cell);
        } else {
            self.tiberium_spawning_cells.remove(&cell);
        }
    }

    /// TerrainLimbo71C930 / Unmark71C070 remove the requested instance.
    /// Raw bits are literally AND-cleared even with another Terrain present;
    /// RecalcZone483C80 instead reads the first surviving Terrain's full mask.
    pub(crate) fn begin_limbo(
        &mut self,
        stable_id: u64,
        raw_occupation: &mut RawCellOccupationGrid,
        mut resolved_terrain: Option<&mut ResolvedTerrainGrid>,
        occupied_offsets: &[(i16, i16)],
    ) -> Option<Vec<(u16, u16)>> {
        let Some(snapshot) = self.objects.get(&stable_id).cloned() else {
            return None;
        };
        if !snapshot.is_live() {
            return None;
        }

        // MapPickUp56884C uses the CURRENT type list. A saved ctor-only
        // TypeLoad71E22D binds1x1 without changing its saved Cell membership;
        // RemoveContent47EAF7 still unmarks after failing to find that member.
        // PickUp5688A1..5688BE skips absent slots before RemoveContent;
        // generic Map lookup must not manufacture a Dummy Cell-list member.
        let cells =
            snapshot.allocated_footprint_cells(occupied_offsets, resolved_terrain.as_deref());
        for &cell in &cells {
            self.unlink(stable_id, cell);
            // RemoveContent47EAF7 invokes Unmark even when expiry already
            // bypassed this object, and always at its retained source Location.
            let source = snapshot.raw_occupation_cell(resolved_terrain.as_deref());
            raw_occupation.clear_ground_at(
                source,
                terrain_raw_occupation_mask(snapshot.occupation_bits),
            );
            if let Some(grid) = resolved_terrain.as_deref_mut() {
                self.project_cell_occupation(grid, cell);
            }
        }
        Some(cells)
    }

    /// ObjectLimbo5F4E9E writes InLimbo after sound/Logic removal. Keeping
    /// this separate from Mark(UP) lets the world visit those shared owners
    /// while the retained Location and live object remain readable.
    pub(crate) fn finish_limbo(&mut self, stable_id: u64) {
        let terrain = self
            .objects
            .get_mut(&stable_id)
            .expect("admitted Terrain Limbo");
        let source_cell = terrain.cell();
        terrain.lifecycle = TerrainObjectLifecycle::Limbo;
        self.membership_epoch = self.membership_epoch.wrapping_add(1);
        self.animations.remove(&stable_id);
        // The cell admission index represents the first Terrain type, not animation state.
        // Immutable type projection on every instance keeps its invalidation
        // local to this owner even for non-animated SpawnsTiberium types.
        self.refresh_spawning_cell(source_cell);
    }

    #[cfg(any(test, feature = "test-support"))]
    fn limbo(
        &mut self,
        stable_id: u64,
        raw_occupation: &mut RawCellOccupationGrid,
        resolved_terrain: Option<&mut ResolvedTerrainGrid>,
        occupied_offsets: &[(i16, i16)],
    ) -> bool {
        if let Some(object) = self
            .objects
            .get(&stable_id)
            .filter(|object| object.is_live())
        {
            object.limbo_prefix(raw_occupation, resolved_terrain.as_deref());
        }
        if self
            .begin_limbo(
                stable_id,
                raw_occupation,
                resolved_terrain,
                occupied_offsets,
            )
            .is_none()
        {
            return false;
        }
        self.finish_limbo(stable_id);
        true
    }

    /// ObjectUnInit5F6625 clears Alive only after the complete Limbo returns.
    pub(crate) fn finish_uninit(&mut self, stable_id: u64) -> bool {
        let Some(terrain) = self
            .objects
            .get_mut(&stable_id)
            .filter(|t| t.object_alive())
        else {
            return false;
        };
        debug_assert!(
            !terrain.is_live(),
            "Terrain must complete Limbo before UnInit"
        );
        terrain.lifecycle = TerrainObjectLifecycle::Destroyed;
        true
    }

    /// ObjectUnInit5F661F..5F6625 delegates Limbo and clears Alive even when
    /// the caller is not a lethal damage receiver.
    #[cfg(any(test, feature = "test-support"))]
    fn uninit(
        &mut self,
        stable_id: u64,
        raw_occupation: &mut RawCellOccupationGrid,
        resolved_terrain: Option<&mut ResolvedTerrainGrid>,
        occupied_offsets: &[(i16, i16)],
    ) -> bool {
        if !self
            .objects
            .get(&stable_id)
            .is_some_and(TerrainObjectState::object_alive)
        {
            return false;
        }
        self.limbo(
            stable_id,
            raw_occupation,
            resolved_terrain,
            occupied_offsets,
        );
        self.finish_uninit(stable_id)
    }

    /// Receive against the live objects. The recursion guard belongs to the
    /// outer damage operation; no persisted state leaves the store.
    pub(crate) fn receive_damage(
        &mut self,
        finalizing_terrain: &mut BTreeSet<u64>,
        stable_id: u64,
        _cell: (u16, u16),
        raw_damage: &mut i32,
        distance_leptons: i32,
        warhead: &WarheadType,
        rules: &RuleSet,
        interner: &StringInterner,
        scenario_no_damage: bool,
        ignore_defenses: bool,
    ) -> TerrainAreaReceiveResult {
        if finalizing_terrain.contains(&stable_id) {
            return TerrainAreaReceiveResult::Ignored;
        }

        let Some(snapshot) = self.objects.get(&stable_id) else {
            return TerrainAreaReceiveResult::Ignored;
        };
        // ObjectClass::ReceiveDamage 005F53A1..005F53B7 rejects these before
        // either ordinary armor calculation or the forced direct-damage path.
        let source = snapshot.cell();
        // TerrainTakeDamage71B920 has no Cell parameter. AreaDamage489280
        // can capture this ID from any footprint cell (or several of them),
        // so admission must not compare that caller's Cell to the source.
        if !snapshot.is_live() || snapshot.health <= 0 || *raw_damage == 0 {
            return TerrainAreaReceiveResult::Ignored;
        }
        let Some(terrain_type) =
            rules.terrain_object_type_case_insensitive(interner.resolve(snapshot.type_ref))
        else {
            return TerrainAreaReceiveResult::Ignored;
        };
        let is_veinhole_monster = snapshot.veinhole().is_some();
        if is_veinhole_monster {
            // Phobos `Hooks.VeinholeMonster.cpp` at `0x00489671`: only a
            // warhead with `Veinhole=yes` reaches the monster. It is not the
            // stock Terrain Wood/Immune gate.
            if !warhead.veinhole {
                return TerrainAreaReceiveResult::Ignored;
            }
        } else if !warhead.wood || terrain_type.immune {
            return TerrainAreaReceiveResult::Ignored;
        }

        // Ares ObjectClass_ReceiveDamage_Relative (10053A80, hook 0x5F53E5)
        // runs for TerrainClass too: RelativeDamage.Terrain of the type's
        // Strength or the current Health, with the packet's sign.
        if rules.ares_form()
            && let Some(relative) = warhead.ares_combat().and_then(|combat| {
                combat.relative_damage(
                    Some(crate::rules::ares_warhead::RelativeDamageKind::Terrain),
                    snapshot.health,
                    Some(snapshot.max_health),
                )
            })
        {
            *raw_damage = if *raw_damage < 0 {
                relative.wrapping_neg()
            } else {
                relative
            };
        }
        // TerrainClass 0071B920 always checks Wood/Immune above, then forwards
        // ignore_defenses to ObjectClass 005F5390. BlowUpBridge 0047DD70 passes
        // true: current Health bypasses verses, falloff, NoDamage and MaxDamage.
        let resolved_damage = if ignore_defenses {
            *raw_damage
        } else {
            damage::kernel::apply_warhead_damage(
                *raw_damage,
                warhead.cell_spread_f64,
                warhead.percent_at_max_f64,
                warhead.interaction(terrain_type.armor_id()).multiplier(),
                distance_leptons,
                scenario_no_damage,
                rules.combat_damage.max_damage,
            )
        };
        *raw_damage = resolved_damage;
        if resolved_damage == 0 {
            return TerrainAreaReceiveResult::Ignored;
        }

        let terrain = self
            .objects
            .get_mut(&stable_id)
            .expect("captured Terrain receiver remains represented");
        if resolved_damage < 0 {
            terrain.health = terrain
                .health
                .wrapping_sub(resolved_damage)
                .min(terrain.max_health);
            return TerrainAreaReceiveResult::Damaged {
                remaining: terrain.health,
            };
        }

        // Object5F54A4 caps the actual pointed packet before lethal callbacks.
        *raw_damage = resolved_damage.min(terrain.health);
        let remaining = terrain.health.wrapping_sub(*raw_damage);
        if remaining > 0 {
            terrain.health = remaining;
            if is_veinhole_monster && let Some(runtime) = terrain.veinhole.as_mut() {
                // `VeinholeMonsterClass::Take_Damage`'s surviving arm:
                // `DesiredState = ATTACKING; LogicTimer = 8 * TICKS_PER_SECOND`.
                runtime
                    .wake_from_damage(crate::util::fixed_math::RA2_LOGIC_FRAMES_PER_SECOND as i32);
            }
            return TerrainAreaReceiveResult::Damaged { remaining };
        }
        if is_veinhole_monster {
            // TS `VeinholeMonsterClass::ReceiveDamage` marks the monster
            // dead and lets its own AI shrink the body; it does not UnInit in
            // the damage call.
            terrain.health = 0;
            if let Some(runtime) = terrain.veinhole.as_mut() {
                runtime.begin_death();
            }
            return TerrainAreaReceiveResult::Damaged { remaining: 0 };
        }

        // Take_Damage71B920's ordinary lethal arm (71BAEF..71BB22) sets
        // IsCrumbling and restarts Stage at rate2/value0, the body of the
        // unreferenced `TerrainClass::Start_To_Crumble @ 0x0071C8E0`, then
        // UnInits in the same call (71BB2C..71BB73). Phobos hook 0x71BB2C
        // keeps the object when `IsCrumbling` and `HasCrumblingFrames`, plays
        // the collapse stage in Logic, then plays destroy effects and removes
        // it at `Frames / 2`. Stock therefore retains no crumble state.
        terrain.health = 0;
        finalizing_terrain.insert(stable_id);
        let crumbles = rules.phobos() && terrain_type.has_crumbling_frames;
        TerrainAreaReceiveResult::Lethal(TerrainLethalDamage {
            stable_id,
            cell: source,
            spawns_tiberium: terrain_type.spawns_tiberium,
            crumbles,
        })
    }

    /// Finalize only after nested C4 receivers return, against the same live
    /// objects.
    #[cfg(any(test, feature = "test-support"))]
    fn finalize_lethal(
        &mut self,
        raw_occupation: &mut RawCellOccupationGrid,
        finalizing_terrain: &mut BTreeSet<u64>,
        navigation_changed_cells: &mut Vec<(u16, u16)>,
        lethal: TerrainLethalDamage,
        resolved_terrain: Option<&mut ResolvedTerrainGrid>,
        occupied_offsets: &[(i16, i16)],
    ) -> bool {
        if !finalizing_terrain.contains(&lethal.stable_id) {
            return false;
        }
        let finalized = self.uninit(
            lethal.stable_id,
            raw_occupation,
            resolved_terrain,
            occupied_offsets,
        );
        if finalized {
            if !navigation_changed_cells.contains(&lethal.cell) {
                navigation_changed_cells.push(lethal.cell);
            }
        }
        finalizing_terrain.remove(&lethal.stable_id);
        finalized
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn objects_mut_for_test(&mut self) -> &mut BTreeMap<u64, TerrainObjectState> {
        self.veinhole_centers_dirty = true;
        self.touched.note_all();
        self.membership_epoch = self.membership_epoch.wrapping_add(1);
        &mut *self.objects
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn cell_index_mut_for_test(&mut self) -> &mut BTreeMap<(u16, u16), u64> {
        self.cell_fast_ready = false;
        self.membership_epoch = self.membership_epoch.wrapping_add(1);
        &mut self.cells
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn animations_mut_for_test(&mut self) -> &mut BTreeMap<u64, TerrainAnimationState> {
        &mut self.animations
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn spawning_cells_mut_for_test(&mut self) -> &mut BTreeSet<(u16, u16)> {
        &mut self.tiberium_spawning_cells
    }
}

/// Inputs and outputs for phase-level Terrain receiver fixtures.
/// The adapter lends the store to a private world that runs the production
/// receiver. Production Terrain authority stays resident in Simulation; this
/// container and its transfers exist only in tests.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Default, Clone)]
pub struct TerrainAreaState {
    store: TerrainObjectStore,
    raw_occupation: RawCellOccupationGrid,
    navigation_changed_cells: Vec<(u16, u16)>,
    finalizing_terrain: BTreeSet<u64>,
}

#[cfg(any(test, feature = "test-support"))]
impl TerrainAreaState {
    pub(crate) fn take_fixture_progress(&mut self) -> (Vec<(u16, u16)>, BTreeSet<u64>) {
        (
            std::mem::take(&mut self.navigation_changed_cells),
            std::mem::take(&mut self.finalizing_terrain),
        )
    }
    pub(crate) fn restore_fixture_progress(
        &mut self,
        cells: Vec<(u16, u16)>,
        finalizing: BTreeSet<u64>,
    ) {
        self.navigation_changed_cells = cells;
        self.finalizing_terrain = finalizing;
    }

    pub(crate) fn take_from(
        store: &mut TerrainObjectStore,
        raw_occupation: &mut RawCellOccupationGrid,
    ) -> Self {
        Self {
            store: std::mem::take(store),
            raw_occupation: std::mem::take(raw_occupation),
            navigation_changed_cells: Vec::new(),
            finalizing_terrain: BTreeSet::new(),
        }
    }

    /// Lend fixture fields to the adapter world, then reclaim its mutations.
    pub(crate) fn swap_authority(
        &mut self,
        store: &mut TerrainObjectStore,
        raw_occupation: &mut RawCellOccupationGrid,
    ) {
        std::mem::swap(&mut self.store, store);
        std::mem::swap(&mut self.raw_occupation, raw_occupation);
    }

    /// Return fixture fields and the receiver's ordered navigation receipts.
    pub(crate) fn restore_into(
        mut self,
        store: &mut TerrainObjectStore,
        raw_occupation: &mut RawCellOccupationGrid,
    ) -> Vec<(u16, u16)> {
        debug_assert!(
            self.finalizing_terrain.is_empty(),
            "every lethal Terrain receiver must finalize before authority restoration"
        );
        self.swap_authority(store, raw_occupation);
        self.navigation_changed_cells
    }

    pub(crate) fn navigation_changed_cells(&self) -> &[(u16, u16)] {
        &self.navigation_changed_cells
    }

    pub(crate) fn is_finalizing(&self, stable_id: u64) -> bool {
        self.finalizing_terrain.contains(&stable_id)
    }

    /// Enter the shared Object damage kernel for one captured Terrain receiver.
    pub(crate) fn receive_area_damage(
        &mut self,
        stable_id: u64,
        cell: (u16, u16),
        mut raw_damage: i32,
        distance_leptons: i32,
        warhead: &WarheadType,
        rules: &RuleSet,
        interner: &StringInterner,
    ) -> TerrainAreaReceiveResult {
        self.store.receive_damage(
            &mut self.finalizing_terrain,
            stable_id,
            cell,
            &mut raw_damage,
            distance_leptons,
            warhead,
            rules,
            interner,
            false,
            false,
        )
    }

    /// Complete a lethal receiver after any nested C4 transaction has returned.
    pub(crate) fn finalize_lethal(
        &mut self,
        lethal: TerrainLethalDamage,
        resolved_terrain: Option<&mut ResolvedTerrainGrid>,
        occupied_offsets: &[(i16, i16)],
    ) -> bool {
        self.store.finalize_lethal(
            &mut self.raw_occupation,
            &mut self.finalizing_terrain,
            &mut self.navigation_changed_cells,
            lethal,
            resolved_terrain,
            occupied_offsets,
        )
    }
}

/// TerrainClass::Mark_Occupation71C110 / Unmark_Occupation71C070,
/// original instructions: TEST BL,1/2/4 maps only those bits from the raw
/// signed INI dword into Cell+124 (`0x04|0x08|0x10`), without clamping.
pub(crate) use crate::sim::sim_geo::terrain_raw_occupation_mask;

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn mark_terrain_raw_occupation(
    raw_occupation: &mut RawCellOccupationGrid,
    cell: (u16, u16),
    source_mask: i32,
) {
    raw_occupation.mark_ground(cell.0, cell.1, terrain_raw_occupation_mask(source_mask));
}

/// Explicit source-cell projection for synthetic test setup. Live construction,
/// PickUp and saved restore project the actual Cell heads through the store.
#[cfg(any(test, feature = "test-support"))]
pub fn mark_terrain_occupation(
    terrain: &TerrainObjectState,
    resolved_terrain: Option<&mut ResolvedTerrainGrid>,
) {
    if let Some(grid) = resolved_terrain {
        grid.set_terrain_object_occupation(terrain.cell(), Some(terrain.occupation_bits));
        grid.set_terrain_object_minimap_color(terrain.cell(), terrain.minimap_color);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn unmark_terrain_occupation(
    terrain: &TerrainObjectState,
    resolved_terrain: Option<&mut ResolvedTerrainGrid>,
) {
    if let Some(grid) = resolved_terrain {
        grid.set_terrain_object_occupation(terrain.cell(), None);
        grid.set_terrain_object_minimap_color(terrain.cell(), None);
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn damage_terrain_object_at_cell(
    store: &mut TerrainObjectStore,
    raw_occupation: &mut RawCellOccupationGrid,
    rules: &RuleSet,
    interner: &StringInterner,
    cell: (u16, u16),
    base_damage: i32,
    warhead: &WarheadType,
    resolved_terrain: Option<&mut ResolvedTerrainGrid>,
) -> TerrainDamageResult {
    let mut area_state = TerrainAreaState::take_from(store, raw_occupation);
    let receive_result =
        area_state
            .store
            .id_at(cell)
            .map_or(TerrainAreaReceiveResult::Ignored, |stable_id| {
                area_state.receive_area_damage(
                    stable_id,
                    cell,
                    base_damage,
                    0,
                    warhead,
                    rules,
                    interner,
                )
            });
    let result = match receive_result {
        TerrainAreaReceiveResult::Ignored => TerrainDamageResult::Ignored,
        TerrainAreaReceiveResult::Damaged { remaining } => {
            TerrainDamageResult::Damaged { remaining }
        }
        TerrainAreaReceiveResult::Lethal(lethal) => {
            let terrain = area_state.store.get(lethal.stable_id).unwrap();
            let occupied_offsets = rules
                .terrain_object_type_case_insensitive(interner.resolve(terrain.type_ref()))
                .unwrap()
                .occupied_cell_offsets()
                .expect("admitted Terrain footprint");
            if area_state.finalize_lethal(lethal, resolved_terrain, &occupied_offsets) {
                TerrainDamageResult::Destroyed
            } else {
                TerrainDamageResult::Ignored
            }
        }
    };
    let _ = area_state.restore_into(store, raw_occupation);
    result
}

impl TerrainObjectStore {
    /// Bring `mirror`, the presentation copy of the world's terrain objects,
    /// up to this store (docs/en/sim-thread.md).
    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            cell_grid,
            animations,
            objects,
            cells,
            cell_fast,
            cell_fast_ready,
            tiberium_spawning_cells,
            veinhole_cells,
            veinhole_centers,
            veinhole_centers_dirty,
            vein_anim_attached,
            touched,
            membership_epoch,
        } = self;
        mirror.cell_grid.clone_from(cell_grid);
        mirror.animations.clone_from(animations);
        objects.sync_into(&mut mirror.objects);
        mirror.cells.clone_from(cells);
        cell_fast.sync_into(&mut mirror.cell_fast);
        mirror.cell_fast_ready = *cell_fast_ready;
        mirror
            .tiberium_spawning_cells
            .clone_from(tiberium_spawning_cells);
        mirror.veinhole_cells.clone_from(veinhole_cells);
        mirror.veinhole_centers.clone_from(veinhole_centers);
        mirror.veinhole_centers_dirty = *veinhole_centers_dirty;
        mirror.vein_anim_attached.clone_from(vein_anim_attached);
        mirror.touched = touched.clone();
        mirror.membership_epoch = *membership_epoch;
    }
}

#[cfg(all(test, tests_sim_t_z))]
mod tests {
    use super::*;
    use crate::map::overlay::TerrainObject;
    use crate::map::resolved_terrain::{ResolvedTerrainCell, zone_class};
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::rules::terrain_rules::LandType;
    use crate::sim::terrain_spawn::seed_terrain_animations;
    use crate::sim::world::Simulation;

    fn terrain_rules(type_name: &str, wood: bool, type_section: &str) -> RuleSet {
        let wood = if wood { "yes" } else { "no" };
        let ini = IniFile::from_str(&format!(
            "[General]\nTreeStrength=10\n\
              [InfantryTypes]\n\
              [VehicleTypes]\n0=DUMMY\n\
              [AircraftTypes]\n\
              [BuildingTypes]\n\
              [TerrainTypes]\n0={}\n\
              [DUMMY]\nPrimary=Gun\nStrength=100\nArmor=heavy\n\
              [Gun]\nDamage=10\nWarhead=WH\n\
              [WH]\nWood={}\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n\
              [{}]\nFixtureOnly=1\n{}",
            type_name, wood, type_name, type_section
        ));
        RuleSet::from_ini(&ini).expect("rules")
    }

    #[test]
    fn phobos_terrain_type_keys_open_switch_and_project() {
        let rules = terrain_rules(
            "TREE01",
            true,
            "IsPassable=yes\nCanBeBuiltOn=yes\nHasDamagedFrames=yes\n\
             HasCrumblingFrames=yes\nAnimationLength=6\n",
        );
        assert!(rules.phobos());
        let ty = rules
            .terrain_object_type_case_insensitive("TREE01")
            .expect("type");
        assert_eq!(ty.is_passable, Some(true));
        assert_eq!(ty.can_be_built_on, Some(true));
        assert!(ty.has_damaged_frames());
        assert!(ty.has_crumbling_frames);
        assert_eq!(ty.animation_length(), Some(6));
        // Missing type keys take the per-SpawnsTiberium global default; a
        // SpawnsTiberium type selects the Tibtree pair, ordinary the Terrain.
        let ordinary = terrain_rules("TREE01", true, "");
        let ty = ordinary
            .terrain_object_type_case_insensitive("TREE01")
            .expect("type");
        assert!(ty.is_passable(false, true));
        assert!(!ty.is_passable(true, false));
        assert!(ty.can_be_built_on(false, true));
        assert!(!ty.can_be_built_on(true, false));
    }

    #[test]
    fn phobos_passable_terrain_keeps_identity_with_no_blocking_bit() {
        let rules = terrain_rules("TREE01", true, "IsPassable=yes\n");
        let ty = rules
            .terrain_object_type_case_insensitive("TREE01")
            .expect("type");
        let mut state = TerrainObjectState::new(
            77,
            crate::sim::intern::InternedId::from_index(1),
            (10, 10),
            ty,
            false,
            None,
        );
        // TemperatureOccupationBits defaults to 7 in the fixture.
        assert_eq!(state.occupation_bits(), 7);
        state.set_passable();
        assert_eq!(state.occupation_bits(), 0);
        assert!(state.is_passable());
    }

    #[test]
    fn phobos_crumbling_advances_on_the_native_two_frame_timer() {
        let mut state =
            TerrainObjectState::for_test(77, crate::sim::intern::InternedId::from_index(1), 10, 10);
        assert!(state.begin_crumbling(100));
        // Start_To_Crumble's two-frame timer is not expired on the start
        // frame or the next one; `0x71C7DD..0x71C810` advances Stage at 102.
        assert!(!state.tick_crumbling(101));
        assert!(state.tick_crumbling(102));
        assert_eq!(state.crumbling_frame(), Some(1));
        assert_eq!(state.health(), 0);
    }

    #[test]
    fn phobos_passable_terrain_is_not_a_movement_blocker() {
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::movement::{BlockingObject, find_blocking_object};

        let cell = (10u16, 10u16);
        let mut store = TerrainObjectStore::default();
        let state = TerrainObjectState::for_test(
            78,
            crate::sim::intern::InternedId::from_index(1),
            cell.0,
            cell.1,
        );
        store.insert_constructed(state, false);
        store.add_to_cell(78, cell);
        let occupancy = crate::sim::occupancy::OccupancyGrid::default();
        let entities = crate::sim::entity_store::EntityStore::default();
        assert!(matches!(
            find_blocking_object(&occupancy, &entities, &store, cell, MovementLayer::Ground),
            Some(BlockingObject::Terrain(_))
        ));
        store.set_passable(78);
        assert!(
            find_blocking_object(&occupancy, &entities, &store, cell, MovementLayer::Ground)
                .is_none()
        );
    }

    #[test]
    fn phobos_crumbling_lethal_keeps_the_object_in_its_cell_until_the_animation() {
        let rules = rules("HasCrumblingFrames=yes\n");
        let mut sim = Simulation::new();
        seed_one_at(&mut sim, &rules, "TIBTRE01", (1, 1));
        let stable_id = sim.terrain_objects.cell_index()[&(1, 1)];
        let warhead_ref = sim.interner.intern("WH");
        let mut run = crate::sim::combat::world_receiver::ReceiverRun::default();
        let mut pings = Vec::new();
        crate::sim::combat::world_receiver::commit_terrain(
            &mut sim,
            &mut run,
            crate::sim::combat::TerrainDamageEvent {
                stable_id,
                rx: 1,
                ry: 1,
                damage: 1000,
                distance_leptons: 0,
                warhead_ref,
                near_center_ic_isolation_eligible: true,
                damage_writeback: None,
            },
            false,
            &rules,
            None,
            &mut pings,
        );

        let terrain = sim
            .terrain_objects
            .get(stable_id)
            .expect("terrain retained");
        assert!(terrain.is_crumbling());
        assert!(terrain.is_live());
        assert_eq!(terrain.health(), 0);
        assert_eq!(
            sim.terrain_objects.cell_index().get(&(1, 1)),
            Some(&stable_id)
        );
    }

    fn terrain_kernel_rules(warhead_section: &str, max_damage: i32) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\nTreeStrength=100\n\
              [CombatDamage]\nMaxDamage={}\n\
              [InfantryTypes]\n\
              [VehicleTypes]\n0=DUMMY\n\
              [AircraftTypes]\n\
              [BuildingTypes]\n\
              [TerrainTypes]\n0=TREE01\n\
              [DUMMY]\nPrimary=Gun\nStrength=100\nArmor=heavy\n\
              [Gun]\nDamage=10\nWarhead=WH\n\
              [WH]\nWood=yes\n{}\n\
              [TREE01]\nStrength=100\nArmor=wood\nTemperateOccupationBits=7\n",
            max_damage, warhead_section
        ));
        RuleSet::from_ini(&ini).expect("kernel rules")
    }

    fn rules(tib_section: &str) -> RuleSet {
        let mut rules = terrain_rules(
            "TIBTRE01",
            true,
            &format!(
                "SpawnsTiberium=yes\nIsAnimated=yes\nAnimationRate=3\nAnimationProbability=1\n{}",
                tib_section
            ),
        );
        rules.set_terrain_spawner_frame_count_for_test("TIBTRE01", 22);
        rules
    }

    fn seed_one_at(sim: &mut Simulation, rules: &RuleSet, type_name: &str, cell: (u16, u16)) {
        seed_terrain_animations(
            sim,
            &[TerrainObject {
                rx: cell.0,
                ry: cell.1,
                name: type_name.to_string(),
            }],
            rules,
            false,
        );
    }

    #[test]
    fn phobos_minimap_color_projects_to_the_cell_and_clears_with_the_object() {
        let rules = terrain_rules("TREE01", true, "MinimapColor=12,34,56\n");
        let mut sim = Simulation::new();
        seed_one_at(&mut sim, &rules, "TREE01", (1, 1));
        let stable_id = sim.terrain_objects.cell_index()[&(1, 1)];
        let terrain = sim.terrain_objects.objects()[&stable_id].clone();
        assert_eq!(terrain.minimap_color(), Some([12, 34, 56]));

        let mut grid = resolved_clear_grid();
        mark_terrain_occupation(&terrain, Some(&mut grid));
        assert_eq!(
            grid.cell(1, 1).unwrap().terrain_object_minimap_color,
            Some([12, 34, 56])
        );
        unmark_terrain_occupation(&terrain, Some(&mut grid));
        assert_eq!(
            grid.cell(1, 1).unwrap().terrain_object_minimap_color,
            None,
            "a cleared cell drops the custom radar color with the object"
        );
    }

    #[test]
    fn ownerless_terrain_logic_honors_an_independent_policy_override() {
        use crate::sim::scenario_session::ScenarioGameMode;

        let rules = terrain_rules("TREE01", true, "SpawnsTiberium=yes\nIsAnimated=yes\n");
        let terrain_type = rules
            .terrain_object_type_case_insensitive("TREE01")
            .unwrap();
        let mut sim = Simulation::new();
        seed_one_at(&mut sim, &rules, "TREE01", (1, 1));
        let id = sim.terrain_objects.cell_index()[&(1, 1)];
        let terrain = sim.terrain_objects.objects()[&id]
            .clone()
            .with_native_unique_id(Some(-2));
        let campaign = ScenarioGameMode::Campaign.stock_rule_policy(None);
        let skirmish = ScenarioGameMode::Skirmish.stock_rule_policy(None);

        assert!(terrain.joins_logic_on_unlimbo(terrain_type, campaign, false, false));
        assert!(terrain.joins_logic_on_unlimbo(terrain_type, skirmish, false, false));
        assert!(!terrain.joins_logic_on_unlimbo(
            terrain_type,
            skirmish.with_allows_ownerless_terrain_logic(false),
            false,
            false,
        ));
    }

    fn resolved_clear_grid() -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(2, 2, ResolvedTerrainCell::clear_for_test)
    }

    #[test]
    fn ares_custom_armor_terrain_receiver_uses_the_same_effective_record() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[ArmorTypes]\npaper=steel\n[General]\nTreeStrength=100\n\
             [TerrainTypes]\n0=TREE01\n[TREE01]\nStrength=100\nArmor=paper\n\
             [Warheads]\n0=WH\n[WH]\nWood=yes\nCellSpread=0\nVersus.paper=25%\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        seed_one_at(&mut sim, &rules, "TREE01", (1, 1));
        let stable_id = sim.terrain_objects.cell_index()[&(1, 1)];
        assert!(
            rules
                .terrain_object_type_case_insensitive("TREE01")
                .unwrap()
                .armor_id()
                .index()
                >= 11
        );
        let mut area = TerrainAreaState::take_from(
            &mut sim.terrain_objects,
            &mut sim.substrate.raw_cell_occupation,
        );
        // The executed custom-armor native kernel control101 *25% =25.
        assert_eq!(
            area.receive_area_damage(
                stable_id,
                (1, 1),
                101,
                0,
                rules.warhead("WH").unwrap(),
                &rules,
                &sim.interner,
            ),
            TerrainAreaReceiveResult::Damaged { remaining: 75 },
        );
        let _ = area.restore_into(
            &mut sim.terrain_objects,
            &mut sim.substrate.raw_cell_occupation,
        );
    }

    #[test]
    fn gsi_04_10_terrain_area_receive_uses_shared_fractional_kernel_and_max_damage() {
        let fractional_rules = terrain_kernel_rules(
            "CellSpread=1\n\
             PercentAtMax=0.5\n\
             Verses=100%,100%,100%,100%,100%,100%,50.5%,100%,100%,0%,0%",
            10_000,
        );
        let mut fractional = Simulation::new();
        seed_one_at(&mut fractional, &fractional_rules, "TREE01", (1, 1));
        let stable_id = fractional.terrain_objects.cell_index()[&(1, 1)];
        let warhead = fractional_rules.warhead("WH").expect("warhead");
        let mut area = TerrainAreaState::take_from(
            &mut fractional.terrain_objects,
            &mut fractional.substrate.raw_cell_occupation,
        );
        assert_eq!(
            area.receive_area_damage(
                stable_id,
                (1, 1),
                99,
                128,
                warhead,
                &fractional_rules,
                &fractional.interner,
            ),
            TerrainAreaReceiveResult::Damaged { remaining: 63 }
        );
        let _ = area.restore_into(
            &mut fractional.terrain_objects,
            &mut fractional.substrate.raw_cell_occupation,
        );

        let capped_rules = terrain_kernel_rules(
            "CellSpread=0\n\
             PercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,200%,100%,100%,0%,0%",
            25,
        );
        let mut capped = Simulation::new();
        seed_one_at(&mut capped, &capped_rules, "TREE01", (1, 1));
        let stable_id = capped.terrain_objects.cell_index()[&(1, 1)];
        let warhead = capped_rules.warhead("WH").expect("warhead");
        let mut area = TerrainAreaState::take_from(
            &mut capped.terrain_objects,
            &mut capped.substrate.raw_cell_occupation,
        );
        assert_eq!(
            area.receive_area_damage(
                stable_id,
                (1, 1),
                8_000,
                0,
                warhead,
                &capped_rules,
                &capped.interner,
            ),
            TerrainAreaReceiveResult::Damaged { remaining: 75 }
        );
        let _ = area.restore_into(
            &mut capped.terrain_objects,
            &mut capped.substrate.raw_cell_occupation,
        );
    }

    #[test]
    fn gsi_04_10_terrain_area_receive_heals_near_and_clamps_to_max() {
        let rules = terrain_rules("TREE01", true, "TemperateOccupationBits=7\n");
        let mut sim = Simulation::new();
        seed_one_at(&mut sim, &rules, "TREE01", (1, 1));
        let stable_id = sim.terrain_objects.cell_index()[&(1, 1)];
        let warhead = rules.warhead("WH").expect("warhead");
        let mut area = TerrainAreaState::take_from(
            &mut sim.terrain_objects,
            &mut sim.substrate.raw_cell_occupation,
        );
        area.store
            .objects_mut_for_test()
            .get_mut(&stable_id)
            .unwrap()
            .health = 4;

        assert_eq!(
            area.receive_area_damage(stable_id, (1, 1), -50, 7, warhead, &rules, &sim.interner,),
            TerrainAreaReceiveResult::Damaged { remaining: 10 }
        );
        area.store
            .objects_mut_for_test()
            .get_mut(&stable_id)
            .unwrap()
            .health = 4;
        assert_eq!(
            area.receive_area_damage(stable_id, (1, 1), -50, 8, warhead, &rules, &sim.interner,),
            TerrainAreaReceiveResult::Ignored
        );
        assert_eq!(area.store.objects()[&stable_id].health, 4);
        let _ = area.restore_into(
            &mut sim.terrain_objects,
            &mut sim.substrate.raw_cell_occupation,
        );
    }

    #[test]
    fn gsi_04_10_terrain_area_lethal_is_exact_zero_guarded_then_finalized_once() {
        let rules = rules("Immune=no\nTemperateOccupationBits=7\n");
        let mut sim = Simulation::new();
        seed_one_at(&mut sim, &rules, "TIBTRE01", (1, 1));
        let stable_id = sim.terrain_objects.cell_index()[&(1, 1)];
        let terrain = sim.terrain_objects.objects()[&stable_id].clone();
        let mut grid = resolved_clear_grid();
        mark_terrain_occupation(&terrain, Some(&mut grid));
        let warhead = rules.warhead("WH").expect("warhead");
        let mut area = TerrainAreaState::take_from(
            &mut sim.terrain_objects,
            &mut sim.substrate.raw_cell_occupation,
        );

        let TerrainAreaReceiveResult::Lethal(lethal) =
            area.receive_area_damage(stable_id, (1, 1), 100, 0, warhead, &rules, &sim.interner)
        else {
            panic!("expected lethal Terrain receiver");
        };
        assert!(lethal.spawns_tiberium);
        assert_eq!(area.store.objects()[&stable_id].health, 0);
        assert_eq!(
            area.store.objects()[&stable_id].lifecycle,
            TerrainObjectLifecycle::Live
        );
        assert!(area.is_finalizing(stable_id));
        assert_eq!(
            area.receive_area_damage(stable_id, (1, 1), 100, 0, warhead, &rules, &sim.interner,),
            TerrainAreaReceiveResult::Ignored,
            "nested Wood=yes C4 reentry must not receive or finalize twice"
        );

        assert!(area.finalize_lethal(lethal, Some(&mut grid), &[(0, 0)]));
        assert!(!area.finalize_lethal(lethal, Some(&mut grid), &[(0, 0)]));
        assert!(!area.is_finalizing(stable_id));
        assert_eq!(area.navigation_changed_cells(), &[(1, 1)]);
        assert_eq!(
            area.store.objects()[&stable_id].lifecycle,
            TerrainObjectLifecycle::Destroyed
        );
        assert_eq!(area.raw_occupation.ground_bits(1, 1), 0);
        assert!(!area.store.cell_index().contains_key(&(1, 1)));
        assert!(!area.store.animations().contains_key(&stable_id));
        assert!(!area.store.spawning_cells().contains(&(1, 1)));
        let cell = grid.cell(1, 1).unwrap();
        assert_eq!(cell.terrain_object_occupation, None);
        assert!(!cell.terrain_object_blocks);

        let changed = area.restore_into(
            &mut sim.terrain_objects,
            &mut sim.substrate.raw_cell_occupation,
        );
        assert_eq!(changed, vec![(1, 1)]);
        assert_eq!(
            sim.terrain_objects.objects()[&stable_id].lifecycle,
            TerrainObjectLifecycle::Destroyed
        );
    }

    #[test]
    fn gsi_04_04_runtime_terrain_occupation_uses_shared_zone_writer() {
        let rules = rules("TemperateOccupationBits=7\n");
        let terrain_type = rules
            .terrain_object_type_case_insensitive("TIBTRE01")
            .expect("terrain type");
        let mut interner = StringInterner::default();
        let type_ref = interner.intern("TIBTRE01");
        let mut terrain = TerrainObjectState::new(1, type_ref, (1, 1), terrain_type, false, None);
        let mut grid = resolved_clear_grid();

        mark_terrain_occupation(&terrain, Some(&mut grid));
        let cell = grid.cell(1, 1).unwrap();
        assert_eq!(cell.terrain_object_occupation, Some(7));
        assert!(cell.terrain_object_blocks);
        assert_eq!(cell.zone_type, zone_class::WALL);

        unmark_terrain_occupation(&terrain, Some(&mut grid));
        let cell = grid.cell(1, 1).unwrap();
        assert_eq!(cell.terrain_object_occupation, None);
        assert!(!cell.terrain_object_blocks);
        assert_eq!(cell.zone_type, zone_class::GROUND);
        assert_eq!(cell.land_type, LandType::Clear.as_index());

        terrain.occupation_bits = 4;
        mark_terrain_occupation(&terrain, Some(&mut grid));
        assert_eq!(grid.cell(1, 1).unwrap().zone_type, zone_class::BUILDING);
        unmark_terrain_occupation(&terrain, Some(&mut grid));

        terrain.occupation_bits = 0;
        mark_terrain_occupation(&terrain, Some(&mut grid));
        let cell = grid.cell(1, 1).unwrap();
        assert_eq!(cell.terrain_object_occupation, Some(0));
        assert!(!cell.terrain_object_blocks);
        assert_eq!(cell.zone_type, zone_class::BUILDING);

        let cell = grid.cell_mut_for_test(1, 1).unwrap();
        cell.overlay_zone_type = Some(zone_class::GROUND);
        terrain.occupation_bits = 7;
        mark_terrain_occupation(&terrain, Some(&mut grid));
        assert_eq!(
            grid.cell(1, 1).unwrap().zone_type,
            zone_class::GROUND,
            "terminal rubble result outranks terrain occupation"
        );
    }

    #[test]
    fn gsi_04_10_lethal_ordinary_tree_uninits_and_clears_spatial_authority_same_call() {
        let rules = terrain_rules("TREE01", true, "");
        let mut sim = Simulation::new();
        seed_one_at(&mut sim, &rules, "TREE01", (1, 1));
        let stable_id = sim.terrain_objects.cell_index()[&(1, 1)];
        let terrain = sim.terrain_objects.objects()[&stable_id].clone();
        let mut grid = resolved_clear_grid();
        mark_terrain_occupation(&terrain, Some(&mut grid));
        assert!(grid.cell(1, 1).unwrap().terrain_object_blocks);
        let warhead = rules.warhead("WH").expect("warhead");

        let result = damage_terrain_object_at_cell(
            &mut sim.terrain_objects,
            &mut sim.substrate.raw_cell_occupation,
            &rules,
            &sim.interner,
            (1, 1),
            10,
            warhead,
            Some(&mut grid),
        );

        assert_eq!(result, TerrainDamageResult::Destroyed);
        assert!(!sim.terrain_objects.cell_index().contains_key(&(1, 1)));
        assert!(!sim.terrain_objects.animations().contains_key(&stable_id));
        assert!(!sim.terrain_objects.spawning_cells().contains(&(1, 1)));
        assert_eq!(
            sim.terrain_objects.objects()[&stable_id].lifecycle,
            TerrainObjectLifecycle::Destroyed
        );
        let cell = grid.cell(1, 1).unwrap();
        assert_eq!(cell.terrain_object_occupation, None);
        assert!(!cell.terrain_object_blocks);
        assert!(!cell.ground_walk_blocked);
        assert_eq!(cell.zone_type, zone_class::GROUND);
    }

    #[test]
    fn cell_fast_falls_back_after_serde_and_test_index_mutation() {
        let mut store = TerrainObjectStore::default();
        store.cell_index_mut_for_test().insert((3, 4), 42);
        assert_eq!(store.id_at((3, 4)), Some(42));
        assert_eq!(store.id_at_canonical(3, 4), Some(42));

        store.configure_cell_grid(crate::map::cell_index::CellGrid::for_extent(16, 16));
        assert_eq!(store.id_at((3, 4)), Some(42));
        assert_eq!(store.id_at_canonical(3, 4), Some(42));

        let bytes = crate::util::save_codec::serialize(&store).expect("serialize terrain store");
        let mut restored: TerrainObjectStore =
            crate::util::save_codec::deserialize(&bytes).expect("deserialize terrain store");
        // Before configure_cell_grid, transient cell_fast_ready is false and
        // lookups must fall back cleanly to `self.cells`.
        assert_eq!(restored.id_at((3, 4)), Some(42));
        assert_eq!(restored.id_at_canonical(3, 4), Some(42));
        restored.configure_cell_grid(crate::map::cell_index::CellGrid::for_extent(16, 16));
        assert_eq!(restored.id_at((3, 4)), Some(42));
        assert_eq!(restored.id_at_canonical(3, 4), Some(42));
    }

    #[test]
    fn phobos_non_spawner_animated_terrain_joins_logic_and_ticks_only_when_phobos_is_on() {
        let ini_for = |phobos: bool| {
            let switch = if phobos { "Phobos=yes" } else { "Phobos=no" };
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{switch}\nTreeStrength=100\n\
                 [TerrainTypes]\n0=ANIMTREE\n\
                 [ANIMTREE]\nStrength=100\nSpawnsTiberium=no\nIsAnimated=yes\nAnimationRate=1\nAnimationProbability=1.0\nAnimationLength=8\n"
            )))
            .expect("animated terrain rules")
        };

        // Phobos ON: non-spawner animated terrain joins LogicVector on unlimbo
        // and animates during real Simulation::advance_tick.
        let rules_on = ini_for(true);
        assert!(rules_on.phobos());
        let mut sim_on = Simulation::new();
        sim_on.session.set_map_width_for_test(10);
        sim_on.session.set_map_height_for_test(10);
        let terrain_type = rules_on
            .terrain_object_type_case_insensitive("ANIMTREE")
            .expect("ANIMTREE");
        seed_one_at(&mut sim_on, &rules_on, "ANIMTREE", (2, 2));
        let id = sim_on.terrain_objects.cell_index()[&(2, 2)];
        assert!(
            sim_on.terrain_objects.objects()[&id].in_logic_vector(),
            "Phobos IsAnimated=yes non-spawner terrain must join LogicVector on unlimbo"
        );
        assert!(sim_on.substrate.logic.contains(id));
        assert!(sim_on.terrain_objects.objects()[&id].joins_logic_on_unlimbo(
            terrain_type,
            sim_on.session.rule_policy(),
            false,
            true,
        ));
        let before_frame = sim_on
            .terrain_objects
            .animations()
            .get(&id)
            .map(|a| a.current_frame());
        for _ in 0..4 {
            let _ = sim_on.advance_tick(&[], Some(&rules_on), None, None, 67);
        }
        let after_frame = sim_on
            .terrain_objects
            .animations()
            .get(&id)
            .map(|a| a.current_frame());
        assert_ne!(
            before_frame, after_frame,
            "animated non-spawner terrain must advance frames during real advance_tick"
        );

        // Phobos OFF: stock YR does NOT admit IsAnimated=yes non-spawner terrain to LogicVector.
        let rules_off = ini_for(false);
        assert!(!rules_off.phobos());
        let mut sim_off = Simulation::new();
        seed_one_at(&mut sim_off, &rules_off, "ANIMTREE", (2, 2));
        let id_off = sim_off.terrain_objects.cell_index()[&(2, 2)];
        assert!(
            !sim_off.terrain_objects.objects()[&id_off].in_logic_vector(),
            "stock YR must keep non-spawner terrain out of LogicVector"
        );
        assert!(!sim_off.substrate.logic.contains(id_off));
    }

    #[test]
    fn object_entry_allows_vehicles_onto_phobos_passable_terrain_and_blocks_stock() {
        let make_rules = |extra: &str| {
            RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&format!(
                "[General]\nTreeStrength=100\n\
                 [Sides]\nGDI=Americans\nNod=Russians\n\
                 [Countries]\n0=Americans\n1=Russians\n\
                 [Americans]\nSide=GDI\n[Russians]\nSide=Nod\n\
                 [TerrainTypes]\n0=TREE01\n\
                 [TREE01]\nStrength=100\n{extra}\
                 [VehicleTypes]\n0=MTNK\n\
                 [MTNK]\nStrength=200\nSpeed=6\nSpeedType=Track\nMovementZone=Normal\n\
                 Locomotor={{4A582741-9839-11D1-B709-00A024DDAFD1}}\n"
            )))
            .expect("entry rules")
        };

        for (extra, expect_passable) in [
            ("IsPassable=yes\n", true),
            ("IsPassable=no\n", false),
            ("", false),
        ] {
            let rules = make_rules(extra);
            let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x18);
            crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
            sim.resolve_type_handles(&rules);
            seed_one_at(&mut sim, &rules, "TREE01", (14, 14));
            let tank = sim
                .spawn_object("MTNK", "Americans", 13, 14, 0, &rules)
                .expect("spawn tank");
            let cell = sim
                .map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .native_cell_identity((14, 14));
            let res = sim
                .classify_entry_for_test(
                    crate::sim::occupancy::CellObjectMember::Entity(tank),
                    cell,
                    crate::sim::movement::infantry_entry::InfantryEntryArgs {
                        direction: 0,
                        height: 0,
                        previous_cell: None,
                    },
                    &rules,
                    false,
                )
                .expect("classify_entry");
            if expect_passable {
                assert_eq!(
                    res, 0,
                    "vehicle must be allowed to enter Phobos IsPassable=yes terrain cell (extra={extra:?})"
                );
            } else {
                assert_eq!(
                    res, 7,
                    "vehicle must still be blocked by non-passable terrain cell (extra={extra:?})"
                );
            }
        }
    }
}
