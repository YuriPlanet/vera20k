//! Live CellClass overlay identity/state surface for fresh map finalization.
//!
//! The authored reader mutates this surface synchronously in native fixed-grid
//! lookup order. Only after OverlayData, the shared drain, and the first live
//! Recalc sweep does it move a linear payload into the simulation OverlayGrid.

use std::collections::{BTreeMap, BTreeSet};

use crate::map::bridge_facts::{
    BridgeFlagStamp, BridgeStampFamily, BridgeStampSlot, high_bridge_stamp_for_overlay,
};
use crate::map::map_file::AuthoredOverlayPackReceipt;
use crate::map::overlay::OverlayIdentityPack;
use crate::map::overlay_mark::{
    MarkCrateImages, OverlayCellAnim, OverlayMarkHost, OverlayMarkOutcome, OverlayMarkRequest,
    mark_overlay,
};
use crate::map::resolved_terrain::{
    AutomaticTubeAllocation, AutomaticTubeRequest, LoadCellRecalcEffects, LoadCellRecalcError,
    LoadCellRecalcOutcome, LoadCellRecalcState, ResolvedTerrainGrid, SharedCellDummy,
    TerrainTileAnimation,
};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::overlay_types::{OverlayId, OverlayTypeRegistry};
use crate::rules::rule_policy::AuthoredCratePolicy;
use crate::rules::tiberium_type::TiberiumTypeRegistry;

pub(crate) const NO_OVERLAY_IDENTITY: i32 = -1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FinalizedOverlayCell {
    identity: i32,
    state: u8,
}

impl Default for FinalizedOverlayCell {
    fn default() -> Self {
        Self {
            identity: NO_OVERLAY_IDENTITY,
            state: 0,
        }
    }
}

impl FinalizedOverlayCell {
    pub const fn from_parts(identity: i32, state: u8) -> Self {
        Self { identity, state }
    }

    pub const fn identity(self) -> i32 {
        self.identity
    }

    pub const fn overlay_id(self) -> Option<OverlayId> {
        if self.identity >= 0 && self.identity < u16::MAX as i32 {
            Some(self.identity as OverlayId)
        } else {
            None
        }
    }

    pub const fn state(self) -> u8 {
        self.state
    }
}

/// Consumed-once final identity/state/authored-wall-count authority.
/// Deliberately not `Clone`.
#[derive(Debug)]
pub struct FinalizedOverlayPayload {
    width: u16,
    height: u16,
    cells: Vec<FinalizedOverlayCell>,
    authored_wall_neighbor_counts: Vec<u8>,
}

impl FinalizedOverlayPayload {
    pub fn into_parts(self) -> (u16, u16, Vec<FinalizedOverlayCell>, Vec<u8>) {
        (
            self.width,
            self.height,
            self.cells,
            self.authored_wall_neighbor_counts,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_cells_for_test(
        width: u16,
        height: u16,
        cells: Vec<(i32, u8)>,
        authored_wall_neighbor_counts: Vec<u8>,
    ) -> Self {
        let expected = usize::from(width) * usize::from(height);
        assert_eq!(cells.len(), expected);
        assert_eq!(authored_wall_neighbor_counts.len(), expected);
        Self {
            width,
            height,
            cells: cells
                .into_iter()
                .map(|(identity, state)| FinalizedOverlayCell { identity, state })
                .collect(),
            authored_wall_neighbor_counts,
        }
    }
}

pub use crate::map::cell_index::NativeCellIdentity as NativeOverlayCellTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthoredOverlayCellRef {
    pub target: NativeOverlayCellTarget,
    pub coord: (i16, i16),
}

/// The synchronous effects of the load-time wall cleanup in native execution
/// order. Callers must apply each effect before the cleanup advances.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum AuthoredWallEffect {
    TacticalDirty(AuthoredOverlayCellRef),
    RadarDirty(AuthoredOverlayCellRef),
    CleanupRecalcAndZone(AuthoredOverlayCellRef),
}

/// Raw `[Map] Size` dimensions used by the native radar-diamond predicate.
/// These are deliberately independent of the rectangular storage dimensions
/// of `ResolvedTerrainGrid`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeOverlayMapShape {
    width: i32,
    height: i32,
}

impl NativeOverlayMapShape {
    pub const fn new(width: i32, height: i32) -> Self {
        Self { width, height }
    }

    /// `MapClass::In_Bounds @ 0x00568300` after the caller has narrowed both
    /// coordinate words to signed 16-bit values.
    pub const fn admits(self, x: i16, y: i16) -> bool {
        crate::map::playfield::size_diamond_contains(self.width, self.height, (x, y))
    }

    /// The real cells `Full_Init @ 0x00686B20` visits: the allocated-cell
    /// walk over the cells [`Self::admits`]
    /// ([`SizeDiamond::allocated_cells`](crate::map::playfield::SizeDiamond::allocated_cells)),
    /// which on a Size one cell wide ends after (1, 1). Dimensions must fit
    /// the selected cell grid.
    pub fn recalc_cells(self) -> Vec<(i16, i16)> {
        self.recalc_walk().collect()
    }

    /// Startup visits cells in order and never needs a second list of their
    /// coordinates. Keep the dimension gates even for malformed map headers.
    pub fn recalc_walk(self) -> impl Iterator<Item = (i16, i16)> {
        let valid = 1..=i32::from(crate::map::cell_index::MAX_CELL_SIDE);
        (valid.contains(&self.width) && valid.contains(&self.height))
            .then(|| crate::map::playfield::SizeDiamond::from_size(self.width, self.height))
            .into_iter()
            .flat_map(|diamond| diamond.allocated_cells())
            .map(|(x, y)| (x as i16, y as i16))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapLoadDirtyKind {
    BaseMarkTactical,
    WallTactical,
    WallRadar,
}

/// Simulation-owned effects requested synchronously by the map-owned authored
/// reader. The map layer retains all cell/geometry/order authority; this host
/// owns only lifecycle, native identity, RNG continuation, animation, dirty,
/// and zone side effects.
pub trait AuthoredOverlayLoadHost {
    type Handle: Copy;
    type Error;
    type CellAnim;

    fn try_construct_overlay(
        &mut self,
        overlay_id: OverlayId,
        cell: (u16, u16),
    ) -> Result<Option<Self::Handle>, Self::Error>;

    fn begin_mark(
        &mut self,
        handle: Self::Handle,
        anchor: AuthoredOverlayCellRef,
    ) -> Result<(), Self::Error>;

    fn next_scenario_raw(&mut self) -> u32;

    fn allocate_automatic_tube(
        &mut self,
        request: AutomaticTubeRequest,
    ) -> Result<AutomaticTubeAllocation, Self::Error>;

    fn publish_dirty(
        &mut self,
        kind: MapLoadDirtyKind,
        cell: AuthoredOverlayCellRef,
    ) -> Result<(), Self::Error>;

    fn construct_terrain_attached_anim(
        &mut self,
        request: &TerrainTileAnimation,
    ) -> Result<(), Self::Error>;

    /// Test/diagnostic observation only. The host receives a copied result and
    /// has no terrain or overlay mutation authority.
    fn observe_recalc(&mut self, _cell: AuthoredOverlayCellRef, _value: FinalizedOverlayCell) {}

    fn merge_wall_zone(&mut self, cell: AuthoredOverlayCellRef) -> Result<(), Self::Error>;

    fn observe_blocker_count_increment(
        &mut self,
        cell: AuthoredOverlayCellRef,
    ) -> Result<(), Self::Error>;

    /// `OverlayClass::Mark @ 0x005FD112..0x005FD1F4`'s CellAnim; `terrain`
    /// is the live load-time CellClass array its ground height reads.
    fn spawn_cell_anim(
        &mut self,
        handle: Self::Handle,
        request: OverlayCellAnim<'_>,
        terrain: &ResolvedTerrainGrid,
    ) -> Result<Self::CellAnim, Self::Error>;

    fn tint_cell_anim(
        &mut self,
        anim: Self::CellAnim,
        tiberium: crate::rules::tiberium_type::TiberiumTypeId,
    );

    fn finish_common(&mut self, handle: Self::Handle) -> Result<(), Self::Error>;

    fn finish_slope_survivor(&mut self, handle: Self::Handle) -> Result<(), Self::Error>;

    fn drain_deferred(&mut self) -> Result<(), Self::Error>;
}

#[derive(Debug)]
pub enum AuthoredOverlayFinalizeError<E> {
    Tiberium(crate::rules::overlay_types::TiberiumImageError),
    InvalidMapShape {
        width: i32,
        height: i32,
    },
    MalformedOverlayType {
        overlay_id: OverlayId,
    },
    ConstructedUnallocatedAnchor {
        overlay_id: OverlayId,
        cell: (u16, u16),
    },
    /// `Is_Clear_To_Build` refused a wall while ScenarioInit was raised.
    WallRefused {
        overlay_id: OverlayId,
        cell: (u16, u16),
    },
    /// Mark reached a callback the load host does not provide; each one is
    /// gated behind a lowered ScenarioInit bracket, which map loading keeps
    /// raised.
    UnhostedMarkCallback {
        callback: &'static str,
    },
    RecalcMalformedOverlayIdentity {
        identity: i32,
    },
    RecalcMissingOverlayType {
        overlay_id: OverlayId,
    },
    RecalcCellIndexOutOfBounds {
        index: usize,
    },
    RecalcResidentInput {
        reason: String,
    },
    Host(E),
}

impl<E: std::fmt::Display> std::fmt::Display for AuthoredOverlayFinalizeError<E> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Tiberium(error) => std::fmt::Display::fmt(error, f),
            Self::InvalidMapShape { width, height } => {
                write!(f, "invalid authored overlay map shape {width}x{height}")
            }
            Self::MalformedOverlayType { overlay_id } => {
                write!(f, "authored overlay type {overlay_id} is unresolved")
            }
            Self::ConstructedUnallocatedAnchor { overlay_id, cell } => write!(
                f,
                "authored overlay {overlay_id} constructed at unallocated cell ({},{})",
                cell.0, cell.1
            ),
            Self::WallRefused { overlay_id, cell } => write!(
                f,
                "authored wall {overlay_id} refused at ({},{}) during ScenarioInit",
                cell.0, cell.1
            ),
            Self::UnhostedMarkCallback { callback } => {
                write!(f, "authored Mark reached unhosted callback {callback}")
            }
            Self::RecalcMalformedOverlayIdentity { identity } => {
                write!(
                    f,
                    "authored Recalc observed malformed overlay identity {identity}"
                )
            }
            Self::RecalcMissingOverlayType { overlay_id } => {
                write!(
                    f,
                    "authored Recalc cannot resolve overlay type {overlay_id}"
                )
            }
            Self::RecalcCellIndexOutOfBounds { index } => {
                write!(f, "authored Recalc cell index {index} is out of bounds")
            }
            Self::RecalcResidentInput { reason } => {
                write!(
                    f,
                    "authored Recalc received invalid resident inputs: {reason}"
                )
            }
            Self::Host(error) => std::fmt::Display::fmt(error, f),
        }
    }
}

impl<E> std::error::Error for AuthoredOverlayFinalizeError<E>
where
    E: std::error::Error + 'static,
{
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Host(error) => Some(error),
            Self::Tiberium(error) => Some(error),
            _ => None,
        }
    }
}

struct TerrainAnimHostAdapter<'a, H>(&'a mut H);

impl<H: AuthoredOverlayLoadHost> LoadCellRecalcEffects for TerrainAnimHostAdapter<'_, H> {
    type Error = H::Error;

    fn allocate_automatic_tube(
        &mut self,
        request: AutomaticTubeRequest,
    ) -> Result<AutomaticTubeAllocation, Self::Error> {
        self.0.allocate_automatic_tube(request)
    }

    fn construct_terrain_attached_anim(
        &mut self,
        request: &TerrainTileAnimation,
    ) -> Result<(), Self::Error> {
        self.0.construct_terrain_attached_anim(request)
    }
}

/// Execute one cell of the final authored `InitCellAttributes(0)` sweep
/// through the same Simulation-owned effect host used by the first sweep.
/// The caller owns anti-diagonal traversal, the immediately preceding latch
/// clear, and committing the returned identity/state into its live grid.
pub fn recalc_final_authored_overlay_cell<H: AuthoredOverlayLoadHost>(
    terrain: &mut ResolvedTerrainGrid,
    recalc: &mut LoadCellRecalcState<'_>,
    index: usize,
    current: FinalizedOverlayCell,
    host: &mut H,
) -> Result<FinalizedOverlayCell, AuthoredOverlayFinalizeError<H::Error>> {
    let outcome = {
        let mut effects = TerrainAnimHostAdapter(host);
        terrain.recalc_authored_load_cell(recalc, index, current, &mut effects)
    }
    .map_err(map_recalc_error)?;
    Ok(outcome.finalized)
}

fn map_recalc_error<E>(error: LoadCellRecalcError<E>) -> AuthoredOverlayFinalizeError<E> {
    match error {
        LoadCellRecalcError::MissingResidentInputs => {
            AuthoredOverlayFinalizeError::RecalcResidentInput {
                reason: "missing resident catalog".into(),
            }
        }
        LoadCellRecalcError::ResidentInput(error) => {
            AuthoredOverlayFinalizeError::RecalcResidentInput {
                reason: error.to_string(),
            }
        }
        LoadCellRecalcError::MalformedOverlayIdentity { identity } => {
            AuthoredOverlayFinalizeError::RecalcMalformedOverlayIdentity { identity }
        }
        LoadCellRecalcError::MissingOverlayType { overlay_id } => {
            AuthoredOverlayFinalizeError::RecalcMissingOverlayType { overlay_id }
        }
        LoadCellRecalcError::CellIndexOutOfBounds { index } => {
            AuthoredOverlayFinalizeError::RecalcCellIndexOutOfBounds { index }
        }
        LoadCellRecalcError::Effect(error) => AuthoredOverlayFinalizeError::Host(error),
    }
}

fn recalc_target<H: AuthoredOverlayLoadHost>(
    terrain: &mut ResolvedTerrainGrid,
    recalc: &mut LoadCellRecalcState<'_>,
    cells: &mut LiveOverlayCells,
    host: &mut H,
    cell: AuthoredOverlayCellRef,
) -> Result<Option<LoadCellRecalcOutcome>, AuthoredOverlayFinalizeError<H::Error>> {
    let NativeOverlayCellTarget::Real(index) = cell.target else {
        return Ok(None);
    };
    let current = cells.read(cell.target);
    let outcome = {
        let mut effects = TerrainAnimHostAdapter(host);
        terrain.recalc_authored_load_cell(recalc, index, current, &mut effects)
    }
    .map_err(map_recalc_error)?;
    cells.slope_loaded[index] = true;
    cells.write(
        cell.target,
        outcome.finalized.identity(),
        outcome.finalized.state(),
    );
    host.observe_recalc(cell, outcome.finalized);
    Ok(Some(outcome))
}

/// One consuming authored-reader transaction. It owns the exact packed y/x
/// traversal, Mark dispatch, independent data pass, reader drain, and first
/// anti-diagonal Recalc boundary.
enum LoadRecalcOwner<'load, 'resources> {
    Borrowed(&'load mut LoadCellRecalcState<'resources>),
    #[cfg(any(test, feature = "test-support"))]
    Synthetic(Box<LoadCellRecalcState<'resources>>),
}

impl<'load, 'resources> LoadRecalcOwner<'load, 'resources> {
    fn as_mut(&mut self) -> &mut LoadCellRecalcState<'resources> {
        match self {
            Self::Borrowed(recalc) => recalc,
            #[cfg(any(test, feature = "test-support"))]
            Self::Synthetic(recalc) => recalc,
        }
    }
}

pub struct AuthoredOverlayFinalizer<'load, 'resources, H> {
    terrain: &'load mut ResolvedTerrainGrid,
    recalc: LoadRecalcOwner<'load, 'resources>,
    cells: LiveOverlayCells,
    shape: NativeOverlayMapShape,
    overlay_types: &'resources OverlayTypeRegistry,
    tiberium_types: &'resources TiberiumTypeRegistry,
    overlay_shp_ids: &'resources BTreeSet<OverlayId>,
    signed_new_ini_format: i32,
    authored_crate_policy: AuthoredCratePolicy,
    host: &'load mut H,
}

impl<'load, 'resources, H: AuthoredOverlayLoadHost> AuthoredOverlayFinalizer<'load, 'resources, H> {
    pub fn with_recalc(
        terrain: &'load mut ResolvedTerrainGrid,
        recalc: &'load mut LoadCellRecalcState<'resources>,
        shape: NativeOverlayMapShape,
        overlay_types: &'resources OverlayTypeRegistry,
        tiberium_types: &'resources TiberiumTypeRegistry,
        overlay_shp_ids: &'resources BTreeSet<OverlayId>,
        signed_new_ini_format: i32,
        authored_crate_policy: AuthoredCratePolicy,
        host: &'load mut H,
    ) -> Self {
        let cells = LiveOverlayCells::empty_for_terrain(terrain);
        Self {
            terrain,
            recalc: LoadRecalcOwner::Borrowed(recalc),
            cells,
            shape,
            overlay_types,
            tiberium_types,
            overlay_shp_ids,
            signed_new_ini_format,
            authored_crate_policy,
            host,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn new(
        terrain: &'load mut ResolvedTerrainGrid,
        shape: NativeOverlayMapShape,
        overlay_types: &'resources OverlayTypeRegistry,
        tiberium_types: &'resources TiberiumTypeRegistry,
        overlay_shp_ids: &'resources BTreeSet<OverlayId>,
        signed_new_ini_format: i32,
        authored_crate_policy: AuthoredCratePolicy,
        host: &'load mut H,
    ) -> Self {
        let cells = LiveOverlayCells::empty_for_terrain(terrain);
        let recalc = LoadCellRecalcState::synthetic(overlay_types, terrain.cells().len());
        Self {
            terrain,
            recalc: LoadRecalcOwner::Synthetic(Box::new(recalc)),
            cells,
            shape,
            overlay_types,
            tiberium_types,
            overlay_shp_ids,
            signed_new_ini_format,
            authored_crate_policy,
            host,
        }
    }

    pub fn run(
        mut self,
        packs: AuthoredOverlayPackReceipt,
    ) -> Result<FinalizedOverlayPayload, AuthoredOverlayFinalizeError<H::Error>> {
        // gamemd-derived: ReadMapOverlayPacks @ 0x005FD2E0, followed by the
        // Full_Init first Recalc boundary @ 0x00687A3E..0x00687A6B.
        if !(1..=crate::map::cell_index::MAX_CELL_SIDE as i32).contains(&self.shape.width)
            || !(1..=crate::map::cell_index::MAX_CELL_SIDE as i32).contains(&self.shape.height)
        {
            return Err(AuthoredOverlayFinalizeError::InvalidMapShape {
                width: self.shape.width,
                height: self.shape.height,
            });
        }
        let (identity, data) = packs.into_parts();
        if self.signed_new_ini_format > 1 && identity.has_positive_length() {
            let side =
                crate::map::cell_index::CellGrid::for_map_size(self.shape.width, self.shape.height)
                    .side();
            let bridge_decks = self.authored_high_bridge_decks(&identity, side);
            let no_overlay = identity.no_overlay_id();
            for y in 0..side {
                for x in 0..side {
                    let Some(overlay_id) = identity.read_id(x, y) else {
                        continue;
                    };
                    if overlay_id == no_overlay {
                        continue;
                    }
                    self.run_identity_row(x, y, overlay_id, bridge_decks.get(&(x, y)).copied())?;
                }
            }
        }

        if self.signed_new_ini_format > 1 && data.is_present() {
            for y in 0..crate::map::cell_index::CellGrid::for_map_size(
                self.shape.width,
                self.shape.height,
            )
            .side()
            {
                for x in 0..crate::map::cell_index::CellGrid::for_map_size(
                    self.shape.width,
                    self.shape.height,
                )
                .side()
                {
                    let cell = (x as i16, y as i16);
                    if !self.shape.admits(cell.0, cell.1) {
                        continue;
                    }
                    let value = data.read_byte(x, y).unwrap_or(0);
                    let target = self.cells.target(cell.0, cell.1);
                    if let NativeOverlayCellTarget::Real(_) = target {
                        self.cells.write_state(target, value);
                    }
                }
            }
        }

        self.host
            .drain_deferred()
            .map_err(AuthoredOverlayFinalizeError::Host)?;
        for coord in self.shape.recalc_walk() {
            let cell = self.cells.cell_ref(coord.0, coord.1);
            self.recalc_cell(cell)?;
        }
        self.terrain.refresh_bridge_spans();
        Ok(self.cells.finish())
    }

    fn authored_high_bridge_decks(
        &self,
        identity: &OverlayIdentityPack,
        side: u16,
    ) -> BTreeMap<(u16, u16), i16> {
        let anchors = (0..side)
            .flat_map(|y| (0..side).map(move |x| (x, y)))
            .filter_map(|(x, y)| {
                let id = identity.read_id(x, y)?;
                let stamp = high_bridge_stamp_for_overlay(id)?;
                let flags = self.overlay_types.flags(id)?;
                (self.overlay_shp_ids.contains(&id) || flags.cell_anim.is_some())
                    .then_some(((x, y), stamp))
            });
        self.terrain
            .recover_authored_high_bridge_decks(anchors, |(x, y)| {
                x < side && y < side && self.shape.admits(x as i16, y as i16)
            })
    }

    fn run_identity_row(
        &mut self,
        x: u16,
        y: u16,
        overlay_id: OverlayId,
        span_deck: Option<i16>,
    ) -> Result<(), AuthoredOverlayFinalizeError<H::Error>> {
        // gamemd-derived: ReadMapOverlayPacks row corridor @
        // 0x005FD36D..0x005FD55D -> OverlayClass::Mark @ 0x005FC570.
        let overlay_types = self.overlay_types;
        let flags = overlay_types
            .flags(overlay_id)
            .ok_or(AuthoredOverlayFinalizeError::MalformedOverlayType { overlay_id })?;
        if !self.overlay_shp_ids.contains(&overlay_id) && flags.cell_anim.is_none() {
            return Ok(());
        }
        // ReadMapOverlayPacks 0x005FD469..0x005FD47C skips a crate
        // before construction in nonzero GameMode.
        if flags.crate_type && self.authored_crate_policy == AuthoredCratePolicy::Skip {
            return Ok(());
        }
        let packed = (x as i16, y as i16);
        if !self.shape.admits(packed.0, packed.1) {
            return Ok(());
        }

        let anchor = self.cells.cell_ref(packed.0, packed.1);
        // 0x005FD4A4/0x005FD502: the reader saves the anchor's data byte
        // around a high-bridge Mark and restores it afterwards.
        let saved_high_state = high_bridge_stamp_for_overlay(overlay_id)
            .map(|_| self.cells.read(anchor.target).state());
        let Some(handle) = self
            .host
            .try_construct_overlay(overlay_id, (x, y))
            .map_err(AuthoredOverlayFinalizeError::Host)?
        else {
            self.restore_high_anchor_state(packed, saved_high_state);
            return Ok(());
        };
        let NativeOverlayCellTarget::Real(_) = anchor.target else {
            return Err(AuthoredOverlayFinalizeError::ConstructedUnallocatedAnchor {
                overlay_id,
                cell: (x, y),
            });
        };

        self.host
            .begin_mark(handle, anchor)
            .map_err(AuthoredOverlayFinalizeError::Host)?;
        self.host
            .publish_dirty(MapLoadDirtyKind::BaseMarkTactical, anchor)
            .map_err(AuthoredOverlayFinalizeError::Host)?;
        // The constructor (0x005FC380) centres Location on the cell with Z 0.
        // ScenarioInit admits before the crate-image comparisons.
        let request = OverlayMarkRequest {
            overlay_id,
            flags,
            cell: packed,
            location: [
                i32::from(x).wrapping_mul(256).wrapping_add(128),
                i32::from(y).wrapping_mul(256).wrapping_add(128),
                0,
            ],
            registry: overlay_types,
            tiberium_types: Some(self.tiberium_types),
            crate_images: MarkCrateImages::default(),
        };
        let mut mark = FinalizerMarkHost {
            terrain: &mut *self.terrain,
            recalc: self.recalc.as_mut(),
            cells: &mut self.cells,
            shape: self.shape,
            overlay_types,
            host: &mut *self.host,
            handle,
            span_deck,
        };
        match mark_overlay(&mut mark, &request)? {
            OverlayMarkOutcome::SlopeRefused => self
                .host
                .finish_slope_survivor(handle)
                .map_err(AuthoredOverlayFinalizeError::Host)?,
            OverlayMarkOutcome::WallRefused => {
                return Err(AuthoredOverlayFinalizeError::WallRefused {
                    overlay_id,
                    cell: (x, y),
                });
            }
            OverlayMarkOutcome::Marked => self
                .host
                .finish_common(handle)
                .map_err(AuthoredOverlayFinalizeError::Host)?,
        }
        self.restore_high_anchor_state(packed, saved_high_state);
        Ok(())
    }

    fn restore_high_anchor_state(&mut self, packed: (i16, i16), state: Option<u8>) {
        let Some(state) = state else {
            return;
        };
        let target = self.cells.target(packed.0, packed.1);
        self.cells.write_state(target, state);
    }

    fn recalc_cell(
        &mut self,
        cell: AuthoredOverlayCellRef,
    ) -> Result<(), AuthoredOverlayFinalizeError<H::Error>> {
        recalc_target(
            self.terrain,
            self.recalc.as_mut(),
            &mut self.cells,
            self.host,
            cell,
        )
        .map(|_| ())
    }
}

/// The load-local CellClass surface as the host of `OverlayClass::Mark`. The
/// map reader keeps ScenarioInit raised, so the passability, Overrides and
/// zone-merge branches never run here. Identity and data stores go to the
/// load's live cells as they happen; Recalc is the load Recalc.
struct FinalizerMarkHost<'a, 'resources, H: AuthoredOverlayLoadHost> {
    terrain: &'a mut ResolvedTerrainGrid,
    recalc: &'a mut LoadCellRecalcState<'resources>,
    cells: &'a mut LiveOverlayCells,
    shape: NativeOverlayMapShape,
    overlay_types: &'resources OverlayTypeRegistry,
    host: &'a mut H,
    handle: H::Handle,
    span_deck: Option<i16>,
}

impl<H: AuthoredOverlayLoadHost> OverlayMarkHost for FinalizerMarkHost<'_, '_, H> {
    type Error = AuthoredOverlayFinalizeError<H::Error>;
    type CellAnim = H::CellAnim;

    fn tiberium_error(error: crate::rules::overlay_types::TiberiumImageError) -> Self::Error {
        AuthoredOverlayFinalizeError::Tiberium(error)
    }

    fn cell(&mut self, coord: (i16, i16)) -> NativeOverlayCellTarget {
        self.cells.target(coord.0, coord.1)
    }

    fn coord(&self, cell: NativeOverlayCellTarget) -> (i16, i16) {
        self.cells.coord_of(cell)
    }

    fn in_bounds(&mut self, coord: (i16, i16)) -> Result<bool, Self::Error> {
        Ok(self.shape.admits(coord.0, coord.1))
    }

    fn slope(&self, cell: NativeOverlayCellTarget) -> u8 {
        if self.cells.slope_is_unloaded(cell) {
            return 0;
        }
        self.terrain.native_cell_ground_fields(cell).1
    }

    fn admits_authored_bridge_grade(&self, _anchor: NativeOverlayCellTarget) -> bool {
        self.span_deck.is_some()
    }

    fn identity(&self, cell: NativeOverlayCellTarget) -> i32 {
        self.cells.read(cell).identity()
    }

    fn data(&self, cell: NativeOverlayCellTarget) -> u8 {
        self.cells.read(cell).state()
    }

    fn write_identity(
        &mut self,
        cell: NativeOverlayCellTarget,
        overlay_id: OverlayId,
    ) -> Result<(), Self::Error> {
        self.cells.write_identity(cell, i32::from(overlay_id));
        Ok(())
    }

    fn write_data(&mut self, cell: NativeOverlayCellTarget, data: u8) -> Result<(), Self::Error> {
        self.cells.write_state(cell, data);
        Ok(())
    }

    fn scenario_init(&self) -> bool {
        true
    }

    fn next_scenario_raw(&mut self) -> u32 {
        self.host.next_scenario_raw()
    }

    fn passable(
        &mut self,
        _cell: NativeOverlayCellTarget,
        _speed: SpeedType,
        _ignore_occupants: bool,
    ) -> Result<bool, Self::Error> {
        Err(AuthoredOverlayFinalizeError::UnhostedMarkCallback {
            callback: "CellClass::CheckCellPassability",
        })
    }

    fn set_bridge_direction(
        &mut self,
        anchor: NativeOverlayCellTarget,
        family: BridgeStampFamily,
        direction: u8,
    ) -> Result<(), Self::Error> {
        // gamemd-derived: CellClass::SetBridgeDirection_NESW @ 0x0047E040 and
        // SetBridgeDirection_NWSE @ 0x0047E470 with (direction, 1).
        if let Some(deck) = self.span_deck {
            self.terrain.set_authored_high_bridge_deck(anchor, deck);
        }
        let coord = self.cells.coord_of(anchor);
        let stamp = BridgeFlagStamp::new((coord.0 as u16, coord.1 as u16), direction, true);
        let Some(slots) = stamp.slots() else {
            return Ok(());
        };
        for (slot, requested) in slots {
            let target = self
                .terrain
                .apply_authored_bridge_flag_slot(anchor, stamp, family, slot, requested)
                .map_or(
                    NativeOverlayCellTarget::Dummy,
                    NativeOverlayCellTarget::Real,
                );
            if matches!(
                slot,
                BridgeStampSlot::Anchor
                    | BridgeStampSlot::Forward1
                    | BridgeStampSlot::Forward2
                    | BridgeStampSlot::Opposite
            ) {
                self.write_data(
                    target,
                    crate::map::bridge_facts::bridge_setter_state(direction),
                )?;
            }
        }
        Ok(())
    }

    fn wall_clear_to_build(
        &mut self,
        _anchor: NativeOverlayCellTarget,
    ) -> Result<bool, Self::Error> {
        // CellClass::Is_Clear_To_Build @ 0x0047C632 returns true while the
        // ScenarioInit bracket is raised.
        Ok(true)
    }

    fn wall_cleanup(&mut self, anchor: NativeOverlayCellTarget) -> Result<(), Self::Error> {
        let anchor = self.cells.coord_of(anchor);
        let (terrain, recalc, host) = (&mut *self.terrain, &mut *self.recalc, &mut *self.host);
        self.cells
            .post_wall_cleanup(self.overlay_types, anchor, |cells, effect| match effect {
                AuthoredWallEffect::TacticalDirty(cell) => host
                    .publish_dirty(MapLoadDirtyKind::WallTactical, cell)
                    .map_err(AuthoredOverlayFinalizeError::Host),
                AuthoredWallEffect::RadarDirty(cell) => host
                    .publish_dirty(MapLoadDirtyKind::WallRadar, cell)
                    .map_err(AuthoredOverlayFinalizeError::Host),
                AuthoredWallEffect::CleanupRecalcAndZone(cell) => {
                    let outcome = recalc_target(terrain, recalc, cells, host, cell)?;
                    if outcome.is_some_and(|outcome| outcome.zone_before != outcome.zone_after) {
                        host.merge_wall_zone(cell)
                            .map_err(AuthoredOverlayFinalizeError::Host)?;
                    }
                    Ok(())
                }
            })
    }

    fn merge_wall_zones(&mut self, _anchor: NativeOverlayCellTarget) -> Result<(), Self::Error> {
        Err(AuthoredOverlayFinalizeError::UnhostedMarkCallback {
            callback: "MapClass::MergeAdjacentCellZone",
        })
    }

    fn increment_wall_neighbor_count(
        &mut self,
        cell: NativeOverlayCellTarget,
    ) -> Result<(), Self::Error> {
        self.cells.increment_authored_wall_count(cell);
        let cell = self.cells.cell_ref_of(cell);
        self.host
            .observe_blocker_count_increment(cell)
            .map_err(AuthoredOverlayFinalizeError::Host)
    }

    fn spawn_cell_anim(
        &mut self,
        request: OverlayCellAnim<'_>,
    ) -> Result<Self::CellAnim, Self::Error> {
        self.host
            .spawn_cell_anim(self.handle, request, self.terrain)
            .map_err(AuthoredOverlayFinalizeError::Host)
    }

    fn tint_cell_anim(
        &mut self,
        anim: Self::CellAnim,
        tiberium: crate::rules::tiberium_type::TiberiumTypeId,
    ) {
        self.host.tint_cell_anim(anim, tiberium);
    }

    fn recalc(&mut self, cell: NativeOverlayCellTarget) -> Result<(), Self::Error> {
        let cell = self.cells.cell_ref_of(cell);
        recalc_target(self.terrain, self.recalc, self.cells, self.host, cell).map(|_| ())
    }
}

/// Mutable, load-local native overlay cell surface. It cannot escape except by
/// moving its real-cell values into `FinalizedOverlayPayload`.
#[derive(Debug)]
pub struct LiveOverlayCells {
    width: u16,
    height: u16,
    native_allocated: Option<Vec<bool>>,
    cells: Vec<FinalizedOverlayCell>,
    /// Exact real-cell `CellClass+0x122` contribution made by authored walls.
    /// True-dummy increments are output-inert and deliberately not exported.
    authored_wall_neighbor_counts: Vec<u8>,
    /// The real cells this load has recalculated. The IsoMapPack5 reader
    /// stores a cell's tile, sub-tile and level (`0x0056BAC0`) but not its
    /// slope: `CellClass+0x11C` keeps the constructor's 0 (`0x0047BD10`)
    /// until the cell's first `RecalcAttributes @ 0x0047D2B0`, while
    /// `terrain` already holds the tile's slope.
    slope_loaded: Vec<bool>,
    shared_dummy: SharedCellDummy,
}

impl LiveOverlayCells {
    pub(crate) fn empty_for_terrain(terrain: &ResolvedTerrainGrid) -> Self {
        let width = terrain.width();
        let height = terrain.height();
        Self {
            width,
            height,
            native_allocated: terrain.native_allocation_mask().map(<[bool]>::to_vec),
            cells: vec![FinalizedOverlayCell::default(); usize::from(width) * usize::from(height)],
            authored_wall_neighbor_counts: vec![0; usize::from(width) * usize::from(height)],
            slope_loaded: vec![false; usize::from(width) * usize::from(height)],
            shared_dummy: terrain.shared_cell_dummy(),
        }
    }

    /// `MapClass::Get_CellClass` narrows both operands to signed words before
    /// sign-extending `y * 512 + x`. A true miss stamps only dummy coordinates.
    pub fn target(&self, x: i16, y: i16) -> NativeOverlayCellTarget {
        let grid = crate::map::cell_index::CellGrid::for_extent(self.width, self.height);
        let real = grid
            .canonical_coord(i32::from(x), i32::from(y))
            .and_then(|(rx, ry)| {
                let (rx, ry) = (usize::from(rx), usize::from(ry));
                if rx >= usize::from(self.width) || ry >= usize::from(self.height) {
                    return None;
                }
                let index = ry * usize::from(self.width) + rx;
                (index < self.cells.len()
                    && self
                        .native_allocated
                        .as_deref()
                        .is_none_or(|mask| mask.get(index).copied().unwrap_or(false)))
                .then_some(index)
            });
        if let Some(index) = real {
            return NativeOverlayCellTarget::Real(index);
        }
        self.shared_dummy.stamp_coord(i32::from(x), i32::from(y));
        NativeOverlayCellTarget::Dummy
    }

    pub fn read(&self, target: NativeOverlayCellTarget) -> FinalizedOverlayCell {
        match target {
            NativeOverlayCellTarget::Real(index) => self.cells[index],
            NativeOverlayCellTarget::Dummy => {
                let (identity, state) = self.shared_dummy.overlay_identity_state();
                FinalizedOverlayCell { identity, state }
            }
        }
    }

    fn slope_is_unloaded(&self, target: NativeOverlayCellTarget) -> bool {
        matches!(target, NativeOverlayCellTarget::Real(index) if !self.slope_loaded[index])
    }

    pub fn write_identity(&mut self, target: NativeOverlayCellTarget, identity: i32) {
        match target {
            NativeOverlayCellTarget::Real(index) => self.cells[index].identity = identity,
            NativeOverlayCellTarget::Dummy => {
                self.shared_dummy.write_overlay_identity(identity);
            }
        }
    }

    pub fn write_state(&mut self, target: NativeOverlayCellTarget, state: u8) {
        match target {
            NativeOverlayCellTarget::Real(index) => self.cells[index].state = state,
            NativeOverlayCellTarget::Dummy => self.shared_dummy.write_overlay_state(state),
        }
    }

    pub fn write(&mut self, target: NativeOverlayCellTarget, identity: i32, state: u8) {
        match target {
            NativeOverlayCellTarget::Real(index) => {
                self.cells[index] = FinalizedOverlayCell { identity, state };
            }
            NativeOverlayCellTarget::Dummy => {
                self.shared_dummy
                    .write_overlay_identity_state(identity, state);
            }
        }
    }

    fn cell_ref(&self, x: i16, y: i16) -> AuthoredOverlayCellRef {
        let target = self.target(x, y);
        let coord = self.coord_for_target(target, (x, y));
        AuthoredOverlayCellRef { target, coord }
    }

    fn coord_for_target(
        &self,
        target: NativeOverlayCellTarget,
        dummy_fallback: (i16, i16),
    ) -> (i16, i16) {
        match target {
            NativeOverlayCellTarget::Real(index) => (
                (index % usize::from(self.width)) as i16,
                (index / usize::from(self.width)) as i16,
            ),
            NativeOverlayCellTarget::Dummy => {
                let coord = self.shared_dummy.snapshot().coord;
                if coord == (i32::from(dummy_fallback.0), i32::from(dummy_fallback.1)) {
                    dummy_fallback
                } else {
                    (coord.0 as i16, coord.1 as i16)
                }
            }
        }
    }

    /// `CellClass+0x24` of a CellClass target: a real cell's own coordinate,
    /// or the shared dummy's latest stamp.
    fn coord_of(&self, target: NativeOverlayCellTarget) -> (i16, i16) {
        match target {
            NativeOverlayCellTarget::Real(index) => (
                (index % usize::from(self.width)) as i16,
                (index / usize::from(self.width)) as i16,
            ),
            NativeOverlayCellTarget::Dummy => {
                let coord = self.shared_dummy.snapshot().coord;
                (coord.0 as i16, coord.1 as i16)
            }
        }
    }

    fn cell_ref_of(&self, target: NativeOverlayCellTarget) -> AuthoredOverlayCellRef {
        AuthoredOverlayCellRef {
            target,
            coord: self.coord_of(target),
        }
    }

    /// One wrapping `INC byte [CellClass+0x122]` from the wall arm
    /// (`0x005FC762..0x005FC773`). True-dummy increments stay on the dummy.
    fn increment_authored_wall_count(&mut self, target: NativeOverlayCellTarget) {
        if let NativeOverlayCellTarget::Real(index) = target {
            self.authored_wall_neighbor_counts[index] =
                self.authored_wall_neighbor_counts[index].wrapping_add(1);
        } else {
            self.shared_dummy.adjust_neighbor_count(true);
        }
    }

    /// `CellClass::PostDestructionWallCleanup @ 0x00480630` with argument 1,
    /// as the wall arm of `OverlayClass::Mark` calls it while the map reader
    /// keeps ScenarioInit raised: the north, east, south, west and self visits
    /// publish their dirty cells, and every wall among them recomputes its
    /// connectivity nibble and recalculates. Every callback completes before
    /// the cleanup advances to the next effect.
    pub(crate) fn post_wall_cleanup<E>(
        &mut self,
        registry: &OverlayTypeRegistry,
        anchor: (i16, i16),
        mut apply_effect: impl FnMut(&mut LiveOverlayCells, AuthoredWallEffect) -> Result<(), E>,
    ) -> Result<(), E> {
        const CARDINAL: [(i16, i16); 4] = [(0, -1), (1, 0), (0, 1), (-1, 0)];
        const CLEANUP_CROSS: [(i16, i16); 5] = [(0, -1), (1, 0), (0, 1), (-1, 0), (0, 0)];

        for (dx, dy) in CLEANUP_CROSS {
            let visit = self.cell_ref(anchor.0.wrapping_add(dx), anchor.1.wrapping_add(dy));
            apply_effect(self, AuthoredWallEffect::TacticalDirty(visit))?;
            apply_effect(self, AuthoredWallEffect::RadarDirty(visit))?;

            let current = self.read(visit.target);
            let Some(current_id) = current.overlay_id() else {
                continue;
            };
            if !registry.flags(current_id).is_some_and(|flags| flags.wall) {
                continue;
            }

            let mut connectivity = 0u8;
            for (bit, (neighbor_dx, neighbor_dy)) in CARDINAL.into_iter().enumerate() {
                // A real CellClass keeps its own packed coordinate. The shared
                // dummy does not: every miss restamps that same object's +0x24,
                // so re-read its coordinate before each native Adjacent_Cell.
                let base = self.coord_for_target(visit.target, visit.coord);
                let neighbor = self.cell_ref(
                    base.0.wrapping_add(neighbor_dx),
                    base.1.wrapping_add(neighbor_dy),
                );
                if current.identity != NO_OVERLAY_IDENTITY
                    && self.read(neighbor.target).identity == current.identity
                {
                    connectivity |= 1 << bit;
                }
            }
            self.write_state(visit.target, (current.state & 0xF0) | connectivity);
            let recalc = AuthoredOverlayCellRef {
                target: visit.target,
                coord: self.coord_for_target(visit.target, visit.coord),
            };
            apply_effect(self, AuthoredWallEffect::CleanupRecalcAndZone(recalc))?;
        }
        Ok(())
    }

    pub fn finish(self) -> FinalizedOverlayPayload {
        FinalizedOverlayPayload {
            width: self.width,
            height: self.height,
            cells: self.cells,
            authored_wall_neighbor_counts: self.authored_wall_neighbor_counts,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn real_cell(&self, index: usize) -> FinalizedOverlayCell {
        self.cells[index]
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::SharedCellDummy;
    use crate::rules::ini_parser::IniFile;
    use std::convert::Infallible;

    fn flat_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(
            width,
            height,
            crate::map::resolved_terrain::test_loader_clear_cell,
        )
    }

    fn wall_registry() -> OverlayTypeRegistry {
        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=WALLA\n1=OTHER\n2=WALLB\n\
             [WALLA]\nWall=yes\n\
             [OTHER]\nIsARock=yes\n\
             [WALLB]\nWall=yes\n",
        );
        OverlayTypeRegistry::from_ini(&ini, None)
    }

    fn registry_with_count(count: usize) -> OverlayTypeRegistry {
        let mut text = String::from("[OverlayTypes]\n");
        for index in 0..count {
            text.push_str(&format!("{index}=TYPE{index}\n"));
        }
        OverlayTypeRegistry::from_ini(&IniFile::from_str(&text), None)
    }

    fn raw_packs(
        identity_rows: &[(u16, u16, u8)],
        data_rows: &[(u16, u16, u8)],
    ) -> AuthoredOverlayPackReceipt {
        let identity_len = identity_rows
            .iter()
            .map(|&(x, y, _)| usize::from(y) * 512 + usize::from(x) + 1)
            .max()
            .unwrap_or(0);
        let data_len = data_rows
            .iter()
            .map(|&(x, y, _)| usize::from(y) * 512 + usize::from(x) + 1)
            .max()
            .unwrap_or(0);
        let mut identity = vec![u8::MAX; identity_len];
        for &(x, y, value) in identity_rows {
            identity[usize::from(y) * 512 + usize::from(x)] = value;
        }
        let mut data = vec![0; data_len];
        for &(x, y, value) in data_rows {
            data[usize::from(y) * 512 + usize::from(x)] = value;
        }
        AuthoredOverlayPackReceipt::from_parts_for_test(
            crate::map::overlay::OverlayIdentityPack::from_decoded(
                identity,
                crate::map::cell_index::CellGrid::Retail,
            ),
            crate::map::overlay::OverlayDataPack::from_decoded(
                data,
                crate::map::cell_index::CellGrid::Retail,
            ),
        )
    }

    /// The one Mark port on load-local cells through the production load
    /// host, outside a reader row (handle 0, synthetic Recalc inputs).
    fn mark_live(
        terrain: &mut ResolvedTerrainGrid,
        cells: &mut LiveOverlayCells,
        shape: NativeOverlayMapShape,
        overlay_types: &OverlayTypeRegistry,
        tiberium_types: &TiberiumTypeRegistry,
        host: &mut LoadHost,
        coord: (i16, i16),
        overlay_id: OverlayId,
    ) -> Result<OverlayMarkOutcome, AuthoredOverlayFinalizeError<Infallible>> {
        let mut recalc = LoadCellRecalcState::synthetic(overlay_types, terrain.cells().len());
        let request = OverlayMarkRequest {
            overlay_id,
            flags: overlay_types.flags(overlay_id).expect("registered type"),
            cell: coord,
            location: [
                i32::from(coord.0) * 256 + 128,
                i32::from(coord.1) * 256 + 128,
                0,
            ],
            registry: overlay_types,
            tiberium_types: Some(tiberium_types),
            crate_images: MarkCrateImages::default(),
        };
        mark_overlay(
            &mut FinalizerMarkHost {
                terrain,
                recalc: &mut recalc,
                cells,
                shape,
                overlay_types,
                host,
                handle: 0,
                span_deck: None,
            },
            &request,
        )
    }

    #[derive(Debug, Clone, PartialEq, Eq)]
    enum LoadEvent {
        Construct(OverlayId, (u16, u16), u32),
        Begin(u32, AuthoredOverlayCellRef),
        Dirty(MapLoadDirtyKind, AuthoredOverlayCellRef),
        Scenario(u32),
        Recalc(AuthoredOverlayCellRef, FinalizedOverlayCell),
        WallZone(AuthoredOverlayCellRef),
        BlockerIncrement(AuthoredOverlayCellRef),
        CellAnim(u32, String, NativeOverlayCellTarget, [i32; 2]),
        CellAnimTint(u32, u8),
        FinishCommon(u32),
        FinishSlope(u32),
        Drain,
    }

    #[derive(Default)]
    struct LoadHost {
        next_handle: u32,
        raw: Vec<u32>,
        next_raw: usize,
        null_allocations: BTreeSet<(u16, u16)>,
        drained: bool,
        events: Vec<LoadEvent>,
    }

    impl AuthoredOverlayLoadHost for LoadHost {
        type Handle = u32;
        type Error = Infallible;
        type CellAnim = u32;

        fn try_construct_overlay(
            &mut self,
            overlay_id: OverlayId,
            cell: (u16, u16),
        ) -> Result<Option<Self::Handle>, Self::Error> {
            if self.null_allocations.contains(&cell) {
                return Ok(None);
            }
            self.next_handle += 1;
            let handle = self.next_handle;
            self.events
                .push(LoadEvent::Construct(overlay_id, cell, handle));
            Ok(Some(handle))
        }

        fn begin_mark(
            &mut self,
            handle: Self::Handle,
            anchor: AuthoredOverlayCellRef,
        ) -> Result<(), Self::Error> {
            self.events.push(LoadEvent::Begin(handle, anchor));
            Ok(())
        }

        fn next_scenario_raw(&mut self) -> u32 {
            let raw = self.raw.get(self.next_raw).copied().unwrap_or(0);
            self.next_raw += 1;
            self.events.push(LoadEvent::Scenario(raw));
            raw
        }

        fn allocate_automatic_tube(
            &mut self,
            _request: AutomaticTubeRequest,
        ) -> Result<AutomaticTubeAllocation, Self::Error> {
            Ok(AutomaticTubeAllocation::AllocationNull)
        }

        fn publish_dirty(
            &mut self,
            kind: MapLoadDirtyKind,
            cell: AuthoredOverlayCellRef,
        ) -> Result<(), Self::Error> {
            self.events.push(LoadEvent::Dirty(kind, cell));
            Ok(())
        }

        fn construct_terrain_attached_anim(
            &mut self,
            _request: &TerrainTileAnimation,
        ) -> Result<(), Self::Error> {
            Ok(())
        }

        fn observe_recalc(&mut self, cell: AuthoredOverlayCellRef, value: FinalizedOverlayCell) {
            self.events.push(LoadEvent::Recalc(cell, value));
        }

        fn merge_wall_zone(&mut self, cell: AuthoredOverlayCellRef) -> Result<(), Self::Error> {
            self.events.push(LoadEvent::WallZone(cell));
            Ok(())
        }

        fn observe_blocker_count_increment(
            &mut self,
            cell: AuthoredOverlayCellRef,
        ) -> Result<(), Self::Error> {
            self.events.push(LoadEvent::BlockerIncrement(cell));
            Ok(())
        }

        fn spawn_cell_anim(
            &mut self,
            handle: Self::Handle,
            request: OverlayCellAnim<'_>,
            _terrain: &ResolvedTerrainGrid,
        ) -> Result<Self::CellAnim, Self::Error> {
            self.events.push(LoadEvent::CellAnim(
                handle,
                request.anim.to_string(),
                request.cell,
                request.anim_xy,
            ));
            Ok(handle)
        }

        fn tint_cell_anim(
            &mut self,
            anim: Self::CellAnim,
            tiberium: crate::rules::tiberium_type::TiberiumTypeId,
        ) {
            self.events.push(LoadEvent::CellAnimTint(anim, tiberium.0));
        }

        fn finish_common(&mut self, handle: Self::Handle) -> Result<(), Self::Error> {
            self.events.push(LoadEvent::FinishCommon(handle));
            Ok(())
        }

        fn finish_slope_survivor(&mut self, handle: Self::Handle) -> Result<(), Self::Error> {
            self.events.push(LoadEvent::FinishSlope(handle));
            Ok(())
        }

        fn drain_deferred(&mut self) -> Result<(), Self::Error> {
            self.drained = true;
            self.events.push(LoadEvent::Drain);
            Ok(())
        }
    }

    #[test]
    fn shared_dummy_overlay_pair_persists_across_coordinate_misses_and_resets_on_resize() {
        let dummy = SharedCellDummy::fresh();
        let retained = dummy.clone();
        dummy.write_overlay_identity_state(0x5c, 2);
        dummy.stamp_coord(-510, 2);

        assert!(dummy.same_identity(&retained));
        assert_eq!(retained.overlay_identity_state(), (0x5c, 2));
        assert_eq!(retained.snapshot().coord, (-510, 2));

        dummy.reconstruct_for_map_resize();
        assert_eq!(retained.overlay_identity_state(), (NO_OVERLAY_IDENTITY, 0));
        assert_eq!(retained.snapshot().coord, (0, 0));
    }

    #[test]
    fn native_overlay_shape_keeps_all_four_strict_radar_boundaries() {
        let shape = NativeOverlayMapShape::new(10, 6);
        assert!(!shape.admits(5, 5), "W < x+y is strict");
        assert!(!shape.admits(10, 0), "x-y < W is strict");
        assert!(!shape.admits(0, 10), "y-x < W is strict");
        assert!(shape.admits(11, 11), "upper sum equality is admitted");
        assert!(!shape.admits(12, 11), "upper sum overflow is rejected");
    }

    #[test]
    fn native_overlay_shape_emits_exact_first_sweep_order_and_count() {
        let shape = NativeOverlayMapShape::new(2, 2);
        assert_eq!(
            shape.recalc_cells(),
            vec![(1, 2), (2, 1), (2, 2), (2, 3), (3, 2), (3, 3)]
        );
    }

    #[test]
    fn a_one_cell_wide_walk_ends_at_its_first_null() {
        // The walk steps from (1, 1) to (2, 1), outside a one-wide Size, where
        // Next @ 0x00578290 returns null before the diagonal's (2, 2).
        assert_eq!(
            NativeOverlayMapShape::new(1, 3).recalc_cells(),
            vec![(1, 1)]
        );
    }

    #[test]
    fn high_mark_recalcs_with_temporary_state_then_restores_the_saved_anchor_byte() {
        let shape = NativeOverlayMapShape::new(6, 6);
        let registry = registry_with_count(0xEF);
        let tiberium_types = TiberiumTypeRegistry::default();
        let shp_ids = BTreeSet::from([
            OverlayId::from(0x18u8),
            OverlayId::from(0x19u8),
            OverlayId::from(0xEDu8),
            OverlayId::from(0xEEu8),
        ]);

        for (earlier_dir6, later_dir0, y) in [(0x19u8, 0x18u8, 5u16), (0xEEu8, 0xEDu8, 6u16)] {
            let mut terrain = flat_terrain(16, 16);
            let packs = raw_packs(&[(6, y, earlier_dir6), (7, y, later_dir0)], &[]);
            let mut host = LoadHost::default();

            let payload = AuthoredOverlayFinalizer::new(
                &mut terrain,
                shape,
                &registry,
                &tiberium_types,
                &shp_ids,
                4,
                AuthoredCratePolicy::Keep,
                &mut host,
            )
            .run(packs)
            .expect("high bridge rows");

            let drain = host
                .events
                .iter()
                .position(|event| *event == LoadEvent::Drain)
                .expect("reader drain");
            let later_anchor_mark = host.events[..drain]
                .iter()
                .find_map(|event| match event {
                    LoadEvent::Recalc(cell, value)
                        if cell.coord == (7, y as i16)
                            && value.overlay_id() == Some(OverlayId::from(later_dir0)) =>
                    {
                        Some(*value)
                    }
                    _ => None,
                })
                .expect("later direction-0 high common Recalc");
            assert_eq!(later_anchor_mark.state(), 0);

            let (_, _, cells, _) = payload.into_parts();
            let anchor_index = usize::from(y) * 16 + 7;
            assert_eq!(
                cells[anchor_index].overlay_id(),
                Some(OverlayId::from(later_dir0))
            );
            assert_eq!(cells[anchor_index].state(), 9);
        }
    }

    #[test]
    fn live_overlay_lookup_preserves_signed_fixed_stride_real_alias() {
        let terrain = flat_terrain(512, 2);
        let live = LiveOverlayCells::empty_for_terrain(&terrain);
        assert_eq!(live.target(-510, 2), NativeOverlayCellTarget::Real(514));
    }

    #[test]
    fn mark_reads_slope_zero_until_the_load_recalculates_the_cell() {
        let mut terrain = flat_terrain(3, 3);
        terrain.cell_mut_for_test(1, 1).expect("anchor").slope_type = 5;
        let registry = wall_registry();
        let tiberium_types = TiberiumTypeRegistry::default();
        let shape = NativeOverlayMapShape::new(3, 3);
        let mut live = LiveOverlayCells::empty_for_terrain(&terrain);
        let mut host = LoadHost::default();
        let mut mark = |live: &mut LiveOverlayCells, host: &mut LoadHost, id| {
            mark_live(
                &mut terrain,
                live,
                shape,
                &registry,
                &tiberium_types,
                host,
                (1, 1),
                id,
            )
            .expect("Mark")
        };

        // 0x005FC5CD reads the constructor's 0; the common tail's Recalc then
        // stores the tile's slope 5.
        assert_eq!(mark(&mut live, &mut host, 1), OverlayMarkOutcome::Marked);
        assert_eq!(live.real_cell(4).overlay_id(), Some(1));

        // A second Mark on the recalculated cell reads that 5 and writes nothing.
        host.events.clear();
        assert_eq!(
            mark(&mut live, &mut host, 0),
            OverlayMarkOutcome::SlopeRefused
        );
        assert!(host.events.is_empty());
        assert_eq!(live.real_cell(4).overlay_id(), Some(1));
        assert!(
            live.authored_wall_neighbor_counts
                .iter()
                .all(|&count| count == 0)
        );
    }

    #[test]
    fn a_map_keeps_steep_rocks_and_walls_and_drops_steep_ore() {
        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=ROCK\n1=WALL\n2=ORE\n\
             [ROCK]\nIsARock=yes\nLand=Rock\nNoUseTileLandType=yes\n\
             [WALL]\nWall=yes\nLand=Wall\n\
             [ORE]\nTiberium=yes\nLand=Tiberium\n",
        );
        let registry = OverlayTypeRegistry::from_ini(&ini, None);
        let tiberium_types = TiberiumTypeRegistry::default();
        let shp_ids = BTreeSet::from([0, 1, 2]);
        let mut terrain = flat_terrain(9, 9);
        for (x, slope) in [(3, 8), (4, 11), (5, 5)] {
            let cell = terrain.cell_mut_for_test(x, 4).expect("steep cell");
            cell.slope_type = slope;
            cell.land_type = 0;
        }
        let mut host = LoadHost::default();

        let payload = AuthoredOverlayFinalizer::new(
            &mut terrain,
            NativeOverlayMapShape::new(4, 4),
            &registry,
            &tiberium_types,
            &shp_ids,
            4,
            AuthoredCratePolicy::Keep,
            &mut host,
        )
        .run(raw_packs(&[(3, 4, 0), (4, 4, 1), (5, 4, 2)], &[]))
        .expect("steep overlay rows");

        let (_, _, cells, wall_counts) = payload.into_parts();
        assert_eq!(cells[4 * 9 + 3].overlay_id(), Some(0));
        assert_eq!(cells[4 * 9 + 4].overlay_id(), Some(1));
        assert_eq!(
            cells[4 * 9 + 5].overlay_id(),
            None,
            "Recalc 0x0047D82A removes ore above slope 4"
        );
        assert_eq!(wall_counts[4 * 9 + 3], 1);
        for (x, slope) in [(3, 8), (4, 11), (5, 5)] {
            assert_eq!(terrain.cell(x, 4).unwrap().slope_type, slope);
        }
    }
}
