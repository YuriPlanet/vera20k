//! Simulation snapshot serialization for mid-match save/load.
//!
//! Serializes the full `Simulation` state into a compact binary blob via
//! `util::save_codec`, which writes bincode 1's layout. Caches and event
//! queues are `#[serde(skip)]`'d on `Simulation` and must be rebuilt through
//! the validated cache and map-authority restore sequence before the
//! simulation is exposed again.
//!
//! ## Dependency rules
//! - Part of sim/ — depends only on sim/world (Simulation).
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

mod early_columns;
pub mod migration;
pub mod player_restore;
pub mod repository;
pub mod saved_laser_trails;
pub use saved_ids::SavedIdError;
pub use saved_laser_trails::SavedLaserTrails;
pub use vera20k_sim_world::sim::snapshot::retired_driver;
use vera20k_sim_world::sim::snapshot::saved_ids;
pub use vera20k_sim_world::sim::snapshot::static_sound;
// The local view's saved records and the sidebar's cameo identity, compiled in
// `vera20k-sim-base` so the client's interface reads them without depending on
// this crate.
pub use vera20k_sim_base::sim::saved_local_view;
pub use vera20k_sim_base::sim::saved_local_view::SavedCameoId;
#[path = "snapshot/scenario_resources.rs"]
pub mod scenario_resources;
pub mod storage;

use saved_local_view::SavedLocalView;
use scenario_resources::{SavedScenarioResources, SavedScenarioResourcesRef};

use crate::rules::compatibility::RulesCompatibility;
use crate::sim::intern::InternedId;
use crate::sim::pathfinding::zone_hierarchy::{ZONE_PRECHECK_LEVELS, ZoneLevelGraph};
#[cfg(any(test, feature = "test-support"))]
pub use crate::sim::snapshot_restore::adopt_manager_caches_for_test;
use crate::sim::snapshot_restore::{
    AdmittedSnapshotCheckError, ManagerStores, ManagerStoresRef, SnapshotContinuation,
};
pub use crate::sim::snapshot_restore::{
    PlayerSaveCells, SnapshotMapRestoreOutput, SnapshotRestoreError,
    SnapshotTerrainAssetPreparation, retains_snapshot_continuation, validate_ares_state_for_load,
};
use crate::sim::world::Simulation;
use crate::util::save_codec;

/// The layout this build writes and accepts: a digest of the
/// [`save_codec::layout`] description of [`GameSnapshot`], traced once per
/// process. It changes whenever a saved type, field or enum variant does, so
/// nothing bumps it by hand and two branches cannot share one id for different
/// layouts. A change in what an unchanged field means renames that field. The
/// top bit is always set; the hand-kept counter used before stayed far below
/// it, so those saves read as another layout.
///
/// The browser build takes the same id from the build instead
/// (`VERA20K_SNAPSHOT_LAYOUT`, which tools/wasm/build.py sets from
/// `src/bin/snapshot-layout.rs`), so the tracing code stays out of the
/// package every player downloads.
pub(crate) fn snapshot_layout() -> u32 {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        env!("VERA20K_SNAPSHOT_LAYOUT")
            .parse()
            .expect("VERA20K_SNAPSHOT_LAYOUT is a snapshot layout id")
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        static LAYOUT: OnceLock<u32> = OnceLock::new();
        *LAYOUT.get_or_init(traced_on_a_game_stack)
    }
}

/// [`traced_snapshot_layout`] on a thread of its own with the 8 MiB stack of
/// the game's own threads. The trace runs under whichever caller first saves
/// or loads, and it decodes a made-up snapshot through every saved type:
/// unoptimized, its frames hold about 1.9 MiB of whole snapshots and worlds,
/// more than a 2 MiB thread has left. A caller whose thread did not start or
/// did not finish traces itself.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn traced_on_a_game_stack() -> u32 {
    std::thread::Builder::new()
        .name("snapshot layout".into())
        .stack_size(crate::util::GAME_STACK_BYTES)
        .spawn(traced_snapshot_layout)
        .ok()
        .and_then(|trace| trace.join().ok())
        .unwrap_or_else(traced_snapshot_layout)
}

/// [`snapshot_layout`], traced from the saved types.
pub fn traced_snapshot_layout() -> u32 {
    let description = save_codec::layout::describe::<GameSnapshot>()
        .unwrap_or_else(|error| panic!("cannot describe the snapshot layout: {error}"));
    layout_id(&description)
}

/// The id of the layout that `description` describes.
fn layout_id(description: &str) -> u32 {
    let digest = crate::util::sha256::sha256_bytes(description.as_bytes());
    u32::from_le_bytes([digest[0], digest[1], digest[2], digest[3]]) | 0x8000_0000
}

const SNAPSHOT_PRODUCT_MAGIC: [u8; 8] = *b"VERA20K\0";
const SNAPSHOT_ENVELOPE_VERSION: u32 = 2;

/// Identity/order survive save/load; comparison keys are projections of
/// the restored simulation, canonical rules and current process string table.
/// Strip indices are building, defense, infantry and vehicle, respectively.
///
/// SidebarClass Save 6AC5E0 / Load 6AC5D0 only forward to RadarClass; Mouse
/// Save5BE6D0 writes the whole 0x556C object at5BE715..5BE71C, including
/// four strips at +1544, stride F94, and ActiveTab at +539C. Load5BDF70 reads
/// it at5BE089..5BE092; no-init5BE9B0->6A4F20 resets progress6AC7C0,
/// preserving count/type/order and the open tab.
/// Each strip's saved TopRow is absent: Load_Game_From_File calls TabClass Init
/// 6D03A0 at 67E68F, whose SidebarClass Init 6A5310 hides and shows the shown
/// sidebar, and ToggleSidebar 6A7D70 zeroes every strip's TopRow on the show.
/// Residual: each strip's PendingScroll, saved inside the same object, is not
/// carried, so a scroll still rolling at the save does not finish after the
/// load. Trigger: saving within the few frames after an arrow or wheel
/// scroll; a player cannot see it.
/// This neutral transport does not introduce a sim dependency on a UI owner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedSidebarOrder {
    owner: InternedId,
    strips: [Vec<SavedCameoId>; 4],
    /// Each strip's record flash deadlines (+0x88): one per entry, then the
    /// empty records up to the last one a cameo flash lit (at most 75 records).
    flash_deadlines: [Vec<i32>; 4],
    redraw_until: i32,
    request_states: [Vec<u8>; 4],
    factory_links: [Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4],
    prediction_categories: Vec<crate::sim::production::ProductionCategory>,
    /// The open strip's index (Sidebar `ActiveTab`, `+0x539C`), part of the
    /// same 0x556C object Mouse Save/Load write and read.
    active_tab: u8,
    /// Phobos `ScenarioExt::SWSidebar_Enable`, false while the left sidebar is
    /// collapsed. Companion state to this local presentation envelope.
    sw_sidebar_expanded: bool,
}

impl SavedSidebarOrder {
    pub fn new(owner: InternedId, strips: [Vec<SavedCameoId>; 4]) -> Self {
        let flash_deadlines = std::array::from_fn(|index| vec![0; strips[index].len()]);
        let request_states = std::array::from_fn(|index| vec![0; strips[index].len()]);
        let factory_links = std::array::from_fn(|index| vec![None; strips[index].len()]);
        Self {
            owner,
            strips,
            flash_deadlines,
            redraw_until: 0,
            request_states,
            factory_links,
            prediction_categories: Vec::new(),
            active_tab: 0,
            // `ScenarioExt::SWSidebar_Enable { true }` in Phobos's constructor.
            sw_sidebar_expanded: true,
        }
    }

    /// Phobos stores `SWSidebar_Enable` in the scenario extension, outside the
    /// strips; this envelope carries it beside them for the same save.
    pub fn sw_sidebar_expanded(&self) -> bool {
        self.sw_sidebar_expanded
    }

    pub fn with_sw_sidebar_expanded(mut self, expanded: bool) -> Self {
        self.sw_sidebar_expanded = expanded;
        self
    }

    pub fn with_flash(mut self, deadlines: [Vec<i32>; 4], redraw_until: i32) -> Self {
        self.flash_deadlines = deadlines;
        self.redraw_until = redraw_until;
        self
    }

    pub fn with_requests(mut self, states: [Vec<u8>; 4]) -> Self {
        self.request_states = states;
        self
    }

    pub fn requests(&self) -> &[Vec<u8>; 4] {
        &self.request_states
    }

    /// Mouse Save5BE6D0 retains each entry's Factory pointer (+64), including
    /// associations to a Factory whose current product differs from the cameo.
    /// VERA saves that foreign identity; the app validates it against the loaded
    /// registry before installing the retained strips.
    pub fn with_factory_links(
        mut self,
        links: [Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4],
    ) -> Self {
        self.factory_links = links;
        self
    }

    pub fn factory_links(
        &self,
    ) -> &[Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4] {
        &self.factory_links
    }

    /// HouseSave504080/Load503040 retain the independent category gates;
    /// post-load NoInit4F5190 does not initialize them again. The client
    /// owns these local prediction decisions along with its cameo requests.
    pub fn with_prediction_categories(
        mut self,
        categories: Vec<crate::sim::production::ProductionCategory>,
    ) -> Self {
        self.prediction_categories = categories;
        self
    }

    pub fn prediction_categories(&self) -> &[crate::sim::production::ProductionCategory] {
        &self.prediction_categories
    }

    pub fn with_active_tab(mut self, index: u8) -> Self {
        self.active_tab = index;
        self
    }

    pub fn active_tab(&self) -> u8 {
        self.active_tab
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn owner(&self) -> InternedId {
        self.owner
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn strips(&self) -> &[Vec<SavedCameoId>; 4] {
        &self.strips
    }

    /// Hands the loader every part by value, so it validates and installs the
    /// strips without copying them.
    pub fn into_parts(self) -> SavedSidebarOrderParts {
        SavedSidebarOrderParts {
            owner: self.owner,
            strips: self.strips,
            flash_deadlines: self.flash_deadlines,
            redraw_until: self.redraw_until,
            request_states: self.request_states,
            factory_links: self.factory_links,
            prediction_categories: self.prediction_categories,
            active_tab: self.active_tab,
            sw_sidebar_expanded: self.sw_sidebar_expanded,
        }
    }
}

/// [`SavedSidebarOrder`] taken apart by [`SavedSidebarOrder::into_parts`].
pub struct SavedSidebarOrderParts {
    pub owner: InternedId,
    pub strips: [Vec<SavedCameoId>; 4],
    pub flash_deadlines: [Vec<i32>; 4],
    pub redraw_until: i32,
    pub request_states: [Vec<u8>; 4],
    pub factory_links: [Vec<Option<crate::sim::production::ProductionFactoryVisit>>; 4],
    pub prediction_categories: Vec<crate::sim::production::ProductionCategory>,
    pub active_tab: u8,
    pub sw_sidebar_expanded: bool,
}

/// TacticalSave6DBE00 writes the raw Tactical object; Load6DBD20 retains its
/// focus fields and LastAIFrame through NoInit6D1E30. Load re-applies the
/// clamped view and overwrites RequestedViewPosition with that view, so pending
/// scroll is deliberately absent from this neutral presentation transport.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTacticalView {
    /// Committed tactical center in VERA world pixels, including its existing
    /// projection bias. UpdateViewport6D8B30 derives the viewport from it and
    /// the current viewport size at load, so the window size is not saved.
    pub view_center_world_pixels: [f32; 2],
    pub zoom: f32,
    pub focus_start: [i32; 2],
    pub focus_target: [i32; 2],
    pub focus_rate_bits: u32,
    pub focus_progress_bits: u32,
    pub last_ai_frame: u32,
}

/// Declares the snapshot envelope structs from a single ordered field list so
/// [`GameSnapshotPreamble`], [`GameSnapshotHeader`], [`GameSnapshot`], and
/// [`GameSnapshotRef`] cannot drift in wire field order or type.
macro_rules! define_snapshot_envelopes {
    (
        preamble: [
            $(
                $(#[doc = $p_doc:expr])*
                $p_vis:vis $p_name:ident : $p_ty:ty
            ),* $(,)?
        ],
        header_tail: [
            $(
                $(#[doc = $h_doc:expr])*
                $h_vis:vis $h_name:ident : $h_ty:ty
            ),* $(,)?
        ],
        body: [
            $(
                $(#[doc = $b_doc:expr])*
                $b_vis:vis $b_name:ident : $b_owned:ty => $b_ref:ty
            ),* $(,)?
        ],
        tail: [
            $(
                $(#[doc = $t_doc:expr])*
                $t_vis:vis $t_name:ident : $t_owned:ty => $t_ref:ty
            ),* $(,)?
        ],
    ) => {
        /// Binary snapshot envelope — wraps the full `Simulation` state plus
        /// compatibility hashes for the map and rules that were active at save time.
        #[derive(Serialize, Deserialize)]
        pub struct GameSnapshot {
            $(
                $(#[doc = $p_doc])*
                $p_vis $p_name: $p_ty,
            )*
            $(
                $(#[doc = $h_doc])*
                $h_vis $h_name: $h_ty,
            )*
            /// Decoded world. Its skipped caches and live process state need restoration.
            #[cfg(not(any(test, feature = "test-support")))]
            #[serde(deserialize_with = "deserialize_simulation")]
            sim: Simulation,
            // Core fixtures inspect individual stages of this same wire field.
            #[cfg(any(test, feature = "test-support"))]
            #[serde(deserialize_with = "deserialize_simulation")]
            pub sim: Simulation,
            $(
                $(#[doc = $b_doc])*
                $b_vis $b_name: $b_owned,
            )*
            /// World-owned Miner, Bomb, Capture, Spawn, Slave and Cloak records. A
            /// current save writes these from the stores; an old save has none here,
            /// so the converter builds them from the entity caches it decoded.
            #[serde(
                default,
                skip_serializing_if = "manager_stores_absent",
                deserialize_with = "deserialize_manager_stores"
            )]
            manager_stores: ManagerStores,
            $(
                $(#[doc = $t_doc])*
                $t_vis $t_name: $t_owned,
            )*
        }

        /// Lightweight header extracted from a save file without deserializing the
        /// full `Simulation`. Generated from the same prefix fields as
        /// [`GameSnapshot`] so the save codec always decodes it as an exact prefix.
        #[derive(Serialize, Deserialize, Clone, Debug)]
        pub struct GameSnapshotHeader {
            $(
                $(#[doc = $p_doc])*
                $p_vis $p_name: $p_ty,
            )*
            $(
                $(#[doc = $h_doc])*
                $h_vis $h_name: $h_ty,
            )*
        }

        #[derive(Serialize, Deserialize)]
        struct GameSnapshotPreamble {
            $(
                $p_name: $p_ty,
            )*
        }

        /// Internal borrow-based envelope for serialization (avoids cloning Simulation).
        /// Generated from the same ordered field list as [`GameSnapshot`].
        #[derive(Serialize)]
        struct GameSnapshotRef<'a> {
            $(
                $p_name: $p_ty,
            )*
            $(
                $h_name: $h_ty,
            )*
            sim: &'a Simulation,
            $(
                $b_name: $b_ref,
            )*
            manager_stores: ManagerStoresRef<'a>,
            $(
                $t_name: $t_ref,
            )*
        }

        /// Fields written after `manager_stores`; legacy-layout conversion
        /// appends the manager block before their missing-byte fills.
        const SNAPSHOT_TAIL_FIELDS: &[&str] = &[
            $(stringify!($t_name)),*
        ];
    };
}

define_snapshot_envelopes! {
    preamble: [
        /// Stable VERA snapshot identity, independent of the file name.
        pub product_magic: [u8; 8],
        /// Public snapshot format version, checked before the layout or body.
        pub envelope_version: u32,
        /// [`snapshot_layout`] of the writing build; load rejects any other.
        pub layout: u32,
    ],
    header_tail: [
        /// Player-authored save description used by the load-game list.
        pub description: String,
        /// Hash of the map file — caller verifies on load to ensure same map.
        pub map_hash: u64,
        /// Hash of the merged rules — caller verifies on load to ensure same rules.
        pub rules_hash: u64,
        /// Simulation tick at save time — stored in header for quick preview.
        pub tick: u64,
        /// Unix timestamp (seconds) when the save was created.
        pub save_timestamp: u64,
        /// Map name at save time — stored in header for quick preview.
        pub map_name: String,
        /// Capability of the retained Rules owner, or this build for synthetic saves.
        compatibility: RulesCompatibility,
        /// VERA20K release version of the build that wrote this save. Empty in
        /// older saves that predate the field; lists fall back to the layout map.
        pub build_version: String,
    ],
    body: [
        /// Presentation-owned Techno+3CA waterline shorts by stable entity ID.
        /// Original AbstractLoad410380 reads the raw object, then FootLoad4DB60D
        /// and no-init Foot4D3540 preserve this short (naval_lifetime_controls).
        /// Kept in the neutral envelope so sim never depends on a render owner.
        pub sinking_waterlines: Vec<(u64, i16)> => &'a [(u64, i16)],
        /// Presentation-owned Anim+FC copies. AnimSave4253B0/AbstractSave410320
        /// retain the signed dword independently of depth+100; no lockstep input.
        pub anim_intensities: Vec<(u64, i32)> => &'a [(u64, i32)],
        /// Retained local sidebar order is presentation state, outside the lockstep
        /// simulation hash. The app validates/hydrates it before committing a load.
        sidebar_order: Option<SavedSidebarOrder> => Option<&'a SavedSidebarOrder>,
        tactical_view: Option<SavedTacticalView> => Option<&'a SavedTacticalView>,
        local_view: Option<SavedLocalView> => Option<&'a SavedLocalView>,
        scenario_resources: Option<SavedScenarioResources> => Option<&'a SavedScenarioResourcesRef<'a>>,
        continuation: Option<SnapshotContinuation<[ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>> => Option<SnapshotContinuation<&'a [ZoneLevelGraph; ZONE_PRECHECK_LEVELS]>>,
    ],
    tail: [
        /// Phobos `LaserTrailClass` state saved beside each Techno/Bullet/
        /// VoxelAnim owner. Restores the saved `LastLocation` and trail list after
        /// a load; older saves hold `None` and start fresh.
        /// Kept boxed to leave the large snapshot struct at its previous stack size.
        saved_laser_trails: Option<Box<SavedLaserTrails>> => Option<&'a SavedLaserTrails>,
    ],
}

fn deserialize_simulation<'de, D>(deserializer: D) -> Result<Simulation, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let mut simulation = Simulation::deserialize(deserializer)?;
    simulation.reseed_rngs_for_stock_load();
    Ok(simulation)
}

fn manager_stores_absent(_stores: &ManagerStores) -> bool {
    save_codec::historical_layout()
}

fn deserialize_manager_stores<'de, D>(deserializer: D) -> Result<ManagerStores, D::Error>
where
    D: serde::Deserializer<'de>,
{
    if save_codec::historical_layout() {
        Ok(ManagerStores::default())
    } else {
        ManagerStores::deserialize(deserializer)
    }
}

/// The metadata prefix used before the capability marker. An incompatible
/// schema remains listable; its absent mode is never used to admit a load.
#[derive(Deserialize)]
struct LegacyGameSnapshotHeader {
    product_magic: [u8; 8],
    envelope_version: u32,
    version: u32,
    description: String,
    map_hash: u64,
    rules_hash: u64,
    tick: u64,
    save_timestamp: u64,
    map_name: String,
}

/// The metadata prefix of version 1 saves written after the capability marker,
/// before the build version field existed. Freezing this shape keeps those
/// incompatible saves listable without reading body bytes as a newer header.
#[derive(Serialize, Deserialize)]
struct LegacyCompatibleGameSnapshotHeader {
    product_magic: [u8; 8],
    envelope_version: u32,
    layout: u32,
    description: String,
    map_hash: u64,
    rules_hash: u64,
    tick: u64,
    save_timestamp: u64,
    map_name: String,
    compatibility: RulesCompatibility,
}

/// Errors that can occur during snapshot deserialization.
#[derive(Debug, thiserror::Error)]
pub enum SnapshotError {
    #[error("save has no bound scenario resource inputs")]
    MissingScenarioResources,
    #[error("save has no retained local view")]
    MissingLocalView,
    #[error("invalid saved module projectile path")]
    InvalidModuleProjectilePath,
    #[error("snapshot contains an invalid simulation random number cursor")]
    InvalidRandomCursor,
    #[error("snapshot map continuation does not match the saved scenario rules and authority")]
    InvalidContinuation,
    #[error("snapshot names an unknown saved id: {0}")]
    UnknownSavedId(#[from] saved_ids::SavedIdError),
    #[error("snapshot product identity {found:?} is not a VERA20k save")]
    ProductMismatch { found: [u8; 8] },
    #[error("snapshot format version {found} is incompatible with this build's version {expected}")]
    EnvelopeVersionMismatch { expected: u32, found: u32 },
    #[error("save layout {found:#010x} does not match this build's {expected:#010x}")]
    LayoutMismatch { expected: u32, found: u32 },
    #[error("snapshot capability {found:?} does not match this build's {expected:?}")]
    CapabilityMismatch {
        expected: RulesCompatibility,
        found: RulesCompatibility,
    },
    #[error("map hash {found:#018x} does not match active map {expected:#018x}")]
    MapMismatch { expected: u64, found: u64 },
    #[error("rules hash {found:#018x} does not match active rules {expected:#018x}")]
    RulesMismatch { expected: u64, found: u64 },
    #[error("fixed ARTMD differs from the saved game")]
    ArtMismatch,
    #[cfg(any(test, feature = "test-support"))]
    #[error("snapshot map name {found:?} does not match active map {expected:?}")]
    MapNameMismatch { expected: String, found: String },
    #[error(
        "snapshot header tick {header_tick} does not match serialized simulation tick {simulation_tick}"
    )]
    TickMetadataMismatch {
        header_tick: u64,
        simulation_tick: u64,
    },
    #[error(
        "snapshot header map name {header_map_name:?} does not match serialized session map name {simulation_map_name:?}"
    )]
    MapNameMetadataMismatch {
        header_map_name: String,
        simulation_map_name: String,
    },
    #[error("deserialization failed: {0}")]
    DeserializeFailed(#[from] save_codec::Error),
}

/// The app presentation saved beside the simulation, in `GameSnapshotRef` order.
type SavedPresentationRef<'a> = (
    &'a [(u64, i16)],
    &'a [(u64, i32)],
    Option<&'a SavedSidebarOrder>,
    Option<&'a SavedTacticalView>,
    Option<&'a SavedLocalView>,
    Option<&'a SavedScenarioResourcesRef<'a>>,
    Option<&'a SavedLaserTrails>,
);

impl GameSnapshot {
    fn serialize(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        map_name: &str,
        description: &str,
        save_timestamp: u64,
        presentation: SavedPresentationRef<'_>,
    ) -> Result<Vec<u8>, save_codec::Error> {
        // Retail provenance: Save_Game_To_File @ 0x0067CEF0 supplies a distinct
        // outer file identity; Write_Savegame_Metadata_To_Storage @ 0x006812E0
        // writes public Version=1, exact internal version, and Scenario
        // Description. The active list admits only an exact internal-version
        // match at 0x00559ED0..0x0055A04A. VERA keeps its Rust-native bincode
        // body while making the same load-bearing envelope identities explicit.
        let (
            sinking_waterlines,
            anim_intensities,
            sidebar_order,
            tactical_view,
            local_view,
            scenario_resources,
            saved_laser_trails,
        ) = presentation;
        if sim.ext_modules().has_pending_slots() {
            return Err(save_codec::Error::Custom(
                "extension slots must be restored before saving again".into(),
            ));
        }
        let snapshot = GameSnapshotRef {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout: snapshot_layout(),
            description: description.to_string(),
            map_hash,
            rules_hash,
            tick: sim.session().tick(),
            save_timestamp,
            map_name: map_name.to_string(),
            compatibility: scenario_resources
                .map_or_else(RulesCompatibility::default, |resources| {
                    resources.compatibility()
                }),
            build_version: crate::util::version::GAME_VERSION.to_owned(),
            sim,
            sinking_waterlines,
            anim_intensities,
            sidebar_order,
            tactical_view,
            local_view,
            scenario_resources,
            continuation: sim.capture_snapshot_continuation(),
            manager_stores: ManagerStoresRef::capture(sim),
            saved_laser_trails,
        };
        save_codec::serialize(&snapshot)
    }

    /// Serialize a headless save with metadata owned by the active session.
    ///
    /// Map/rules digests come from the app's loaded content owners. Tick and map
    /// name are copied from `ScenarioSession`, so the envelope cannot disagree
    /// with the authoritative body. The app supplies the wall-clock timestamp;
    /// sim code remains clock-independent.
    #[cfg(any(test, feature = "test-support"))]
    pub fn save_validated(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        description: &str,
        save_timestamp: u64,
    ) -> Vec<u8> {
        Self::save_validated_with_presentation(
            sim,
            map_hash,
            rules_hash,
            description,
            save_timestamp,
            &[],
            &[],
            None,
            None,
            None,
            None,
        )
        .expect("serialize snapshot fixture")
    }

    /// Save the app's retained presentation alongside the simulation. A headless
    /// caller uses `save_validated`, whose presentation supplement is empty.
    pub fn save_validated_with_presentation(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        description: &str,
        save_timestamp: u64,
        sinking_waterlines: &[(u64, i16)],
        anim_intensities: &[(u64, i32)],
        sidebar_order: Option<&SavedSidebarOrder>,
        tactical_view: Option<&SavedTacticalView>,
        local_view: Option<&SavedLocalView>,
        scenario_resources: Option<&SavedScenarioResourcesRef<'_>>,
    ) -> Result<Vec<u8>, save_codec::Error> {
        Self::save_validated_with_presentation_and_laser_trails(
            sim,
            map_hash,
            rules_hash,
            description,
            save_timestamp,
            sinking_waterlines,
            anim_intensities,
            sidebar_order,
            tactical_view,
            local_view,
            scenario_resources,
            None,
        )
    }

    /// Save the retained presentation plus the Phobos LaserTrail owner state
    /// (`LaserTrailClass::Serialize` fields) captured from the presentation
    /// owner. Headless callers and tests without trails pass `None`.
    #[allow(clippy::too_many_arguments)]
    pub fn save_validated_with_presentation_and_laser_trails(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        description: &str,
        save_timestamp: u64,
        sinking_waterlines: &[(u64, i16)],
        anim_intensities: &[(u64, i32)],
        sidebar_order: Option<&SavedSidebarOrder>,
        tactical_view: Option<&SavedTacticalView>,
        local_view: Option<&SavedLocalView>,
        scenario_resources: Option<&SavedScenarioResourcesRef<'_>>,
        saved_laser_trails: Option<&SavedLaserTrails>,
    ) -> Result<Vec<u8>, save_codec::Error> {
        Self::serialize(
            sim,
            map_hash,
            rules_hash,
            sim.session().map_name(),
            description,
            save_timestamp,
            (
                sinking_waterlines,
                anim_intensities,
                sidebar_order,
                tactical_view,
                local_view,
                scenario_resources,
                saved_laser_trails,
            ),
        )
    }

    /// Scenario metadata needed to bind the incoming theater and terrain.
    pub fn session(&self) -> &crate::sim::scenario_session::ScenarioSession {
        self.sim.session()
    }

    /// Plug in the drivers of the crates above (`vera20k_core::sim_drivers()`)
    /// before restoring the saved simulation: the restore re-creates the
    /// save's modules through the module driver, and the team scripts take
    /// over its teams.
    pub fn attach_drivers(&mut self, drivers: crate::sim::drivers::SimDrivers) {
        self.sim.attach_drivers(drivers);
    }

    /// Whether an Options speed input was still queued when the player file was written.
    pub fn has_pending_game_speed_input(&self) -> bool {
        self.sim.pending_command_snapshot().iter().any(|command| {
            matches!(
                command.payload,
                crate::sim::command::Command::SetGameSpeed { .. }
            )
        })
    }

    /// Inspect an internal checkpoint or an intermediate player-load stage in a fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn into_simulation_for_test(self) -> Simulation {
        let mut simulation = self.sim;
        self.manager_stores.install(&mut simulation);
        simulation
    }

    /// Restore the reference graph of a fixture without applying the player-file resets.
    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_references_for_test(self) -> Result<Simulation, SnapshotRestoreError> {
        let mut simulation = self.sim;
        self.manager_stores.install(&mut simulation);
        simulation.restore_after_snapshot_load()?;
        Ok(simulation)
    }

    /// Restore an internal checkpoint whose external terrain is supplied by a client fixture.
    #[cfg(any(test, feature = "test-support"))]
    pub fn restore_checkpoint_map_for_test(
        self,
        rules: &crate::rules::ruleset::RuleSet,
        overlay_registry: &crate::rules::overlay_types::OverlayTypeRegistry,
        terrain: crate::map::resolved_terrain::ResolvedTerrainGrid,
        speed: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
    ) -> Result<Simulation, SnapshotRestoreError> {
        self.validate_match_cheat_digest(rules)?;
        self.validate_match_cheat_seat(rules)?;
        let mut simulation = self.restore_references_for_test()?;
        simulation.rebuild_caches_after_load(terrain, speed, rules);
        simulation.restore_map_authority_after_snapshot_load(rules, overlay_registry, None)?;
        Ok(simulation)
    }

    fn validate_match_cheat_digest(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<(), SnapshotRestoreError> {
        if rules.match_cheat().is_some() && self.rules_hash != rules.simulation_config_hash() {
            return Err(SnapshotRestoreError::InvalidMatchCheat(
                "offline profile requires the saved rules digest".into(),
            ));
        }
        Ok(())
    }

    fn validate_match_cheat_seat(
        &self,
        rules: &crate::rules::ruleset::RuleSet,
    ) -> Result<(), SnapshotRestoreError> {
        let Some(profile) = rules.match_cheat() else {
            return Ok(());
        };
        let invalid = || {
            SnapshotRestoreError::InvalidMatchCheat(
                "offline profile requires the saved skirmish seat".into(),
            )
        };
        if !self.sim.session().is_offline_skirmish() {
            return Err(invalid());
        }
        let owner = self
            .sim
            .houses()
            .order()
            .get(profile.seat())
            .ok_or_else(invalid)?;
        if self.sim.interner().try_resolve(*owner) != Some(profile.owner())
            || self.sim.houses().get(owner).is_none_or(|house| {
                house.multiplay_passive()
                    || profile.any_mobile_clones()
                        && (house.is_human() == profile.computer_mobile_clones()
                            || house.bot_seat())
            })
        {
            return Err(invalid());
        }
        Ok(())
    }

    /// Prepare a detached player world for the caller's transaction. All fallible
    /// world restoration finishes before the candidate can be published. An
    /// internal checkpoint or replay keeps its own simulation continuation.
    pub fn restore_player_world(
        self,
        process: crate::sim::world::SnapshotProcessState<'_>,
        rules: &crate::rules::ruleset::RuleSet,
        terrain_template: crate::map::resolved_terrain::ResolvedTerrainGrid,
        terrain_speed_config: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
        cells: PlayerSaveCells<'_, '_>,
    ) -> Result<(Simulation, SnapshotMapRestoreOutput), SnapshotRestoreError> {
        self.validate_match_cheat_digest(rules)?;
        self.restore_player_world_after_digest_check(
            process,
            rules,
            terrain_template,
            terrain_speed_config,
            cells,
        )
    }

    // Staged loads have already checked the incoming digest before the
    // terrain and image reset. Both paths must still check the active seat.
    fn restore_player_world_after_digest_check(
        self,
        process: crate::sim::world::SnapshotProcessState<'_>,
        rules: &crate::rules::ruleset::RuleSet,
        terrain_template: crate::map::resolved_terrain::ResolvedTerrainGrid,
        terrain_speed_config: crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
        cells: PlayerSaveCells<'_, '_>,
    ) -> Result<(Simulation, SnapshotMapRestoreOutput), SnapshotRestoreError> {
        self.validate_match_cheat_seat(rules)?;
        // The save's envelope parts name ids of the simulation's interner.
        saved_ids::check_saved_interned_ids(&self.sidebar_order, self.sim.interner().len())?;
        self.sim.restore_player_world_state(
            self.manager_stores,
            self.continuation,
            process,
            rules,
            terrain_template,
            terrain_speed_config,
            cells,
        )
    }

    pub fn sidebar_order(&self) -> Option<&SavedSidebarOrder> {
        self.sidebar_order.as_ref()
    }

    pub fn tactical_view(&self) -> Option<&SavedTacticalView> {
        self.tactical_view.as_ref()
    }

    pub fn take_local_view(&mut self) -> Option<SavedLocalView> {
        self.local_view.take()
    }

    pub fn take_scenario_resources(&mut self) -> Option<SavedScenarioResources> {
        self.scenario_resources.take()
    }

    pub fn take_saved_laser_trails(&mut self) -> Option<SavedLaserTrails> {
        self.saved_laser_trails.take().map(|saved| *saved)
    }

    /// Test-only constructor for deliberately synthetic envelope metadata.
    #[cfg(any(test, feature = "test-support"))]
    pub fn save(
        sim: &Simulation,
        map_hash: u64,
        rules_hash: u64,
        map_name: &str,
        save_timestamp: u64,
    ) -> Vec<u8> {
        Self::serialize(
            sim,
            map_hash,
            rules_hash,
            map_name,
            map_name,
            save_timestamp,
            (&[], &[], None, None, None, None, None),
        )
        .expect("serialize snapshot fixture")
    }

    /// Deserialize an internal current-layout checkpoint without content validation.
    ///
    /// This exists for internal tests and diagnostics. Production restoration
    /// uses [`Self::load_with_resources`] and validates the incoming resources.
    /// Keep planning state here. Only admitted stock player loads clear it.
    /// The stock Scenario RNG follows retail's post-read `Random__Seed(0)`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn load_unchecked(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        let _ = Self::read_header(bytes)?;
        crate::sim::game_entity::clear_legacy_bomb_decode();
        crate::sim::game_entity::clear_legacy_miner_decode();
        crate::sim::game_entity::clear_legacy_slave_manager_decode();
        crate::sim::game_entity::clear_legacy_spawn_manager_decode();
        let mut snapshot = Self::decode_world(bytes)?;
        snapshot.install_manager_stores();
        Ok(snapshot)
    }

    /// The byte length a current save appends for its manager tables. The
    /// release-save tests peel that block off before comparing the historical
    /// body byte for byte.
    #[cfg(any(test, feature = "test-support"))]
    pub fn manager_store_block_len(bytes: &[u8]) -> Result<usize, SnapshotError> {
        let snapshot: GameSnapshot = save_codec::deserialize(bytes)?;
        Ok(save_codec::serialize(&snapshot.manager_stores)?.len())
    }

    /// The absolute spans a historical writer used for the six entity manager
    /// caches, which the current layout no longer stores.
    #[cfg(any(test, feature = "test-support"))]
    pub fn removed_manager_cache_spans(
        bytes: &[u8],
        layout: u32,
    ) -> Result<Vec<(usize, usize)>, SnapshotError> {
        let Some(previous) = migration::previous_layout(layout) else {
            return Ok(Vec::new());
        };
        let mut removed = Vec::new();
        let _: (GameSnapshot, &[u8]) = save_codec::deserialize_previous_with_removals(
            bytes,
            previous,
            &mut Vec::new(),
            &mut removed,
            &mut Vec::new(),
        )?;
        Ok(removed)
    }

    /// The fields a historical writer did not store: the absolute offset
    /// conversion inserts each at, with the bytes it reads as.
    #[cfg(any(test, feature = "test-support"))]
    pub fn inserted_field_fills(
        bytes: &[u8],
        layout: u32,
    ) -> Result<Vec<(usize, &'static [u8])>, SnapshotError> {
        let Some(previous) = migration::previous_layout(layout) else {
            return Ok(Vec::new());
        };
        let mut inserted = Vec::new();
        let _: (GameSnapshot, &[u8]) = save_codec::deserialize_previous_with_removals(
            bytes,
            previous,
            &mut inserted,
            &mut Vec::new(),
            &mut Vec::new(),
        )?;
        Ok(inserted)
    }

    /// Write this snapshot as a historical layout wrote it, additionally
    /// dropping `extra_absent_fields` so a test can prove a missing history
    /// entry fails instead of relying on the table under test.
    #[cfg(any(test, feature = "test-support"))]
    pub fn serialize_previous_for_test(
        &self,
        layout: u32,
        extra_absent_fields: &'static [(&'static str, &'static [&'static str])],
    ) -> Result<Option<Vec<u8>>, SnapshotError> {
        let Some(base) = migration::previous_layout(layout) else {
            return Ok(None);
        };
        let mut absent_fields = base.absent_fields.to_vec();
        for &entry in extra_absent_fields {
            if !absent_fields.contains(&entry) {
                absent_fields.push(entry);
            }
        }
        let absent_fields: &'static _ = Box::leak(absent_fields.into_boxed_slice());
        let previous = save_codec::PreviousLayout {
            absent_fields,
            ..base
        };
        let mut bytes = save_codec::serialize_previous(self, &previous)?;
        let preamble = save_codec::serialize(&GameSnapshotPreamble {
            product_magic: SNAPSHOT_PRODUCT_MAGIC,
            envelope_version: SNAPSHOT_ENVELOPE_VERSION,
            layout,
        })?;
        bytes[..preamble.len()].copy_from_slice(&preamble);
        Ok(Some(bytes))
    }

    /// Put the saved manager tables into the stores and rebuild every entity
    /// cache from them. Repeated calls are idempotent.
    fn install_manager_stores(&mut self) {
        self.manager_stores.install_decoded(&mut self.sim);
    }

    /// Compatibility alias for existing unit fixtures that intentionally use
    /// synthetic zero hashes and header-only map names.
    #[cfg(any(test, feature = "test-support"))]
    pub fn load(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        Self::load_unchecked(bytes)
    }

    /// Deserialize only when the save belongs to the exact active content.
    ///
    /// Layout and compatibility metadata are rejected before the simulation
    /// body is admitted. The duplicated preview metadata must also agree with
    /// `ScenarioSession`; no warning/continue or zero-hash sentinel exists.
    /// A stock snapshot returns seed-zero RNG placeholders and
    /// [`Self::restore_player_world`] supplies its process cursors. A custom
    /// session retains its Scenario and MapGen continuations.
    #[cfg(any(test, feature = "test-support"))]
    pub fn load_validated(
        bytes: &[u8],
        expected_map_hash: u64,
        expected_rules_hash: u64,
        expected_map_name: &str,
    ) -> Result<GameSnapshot, SnapshotError> {
        let header = Self::read_header(bytes)?;
        if header.map_hash != expected_map_hash {
            return Err(SnapshotError::MapMismatch {
                expected: expected_map_hash,
                found: header.map_hash,
            });
        }
        if header.rules_hash != expected_rules_hash {
            return Err(SnapshotError::RulesMismatch {
                expected: expected_rules_hash,
                found: header.rules_hash,
            });
        }
        if header.map_name != expected_map_name {
            return Err(SnapshotError::MapNameMismatch {
                expected: expected_map_name.to_string(),
                found: header.map_name,
            });
        }

        Self::deserialize_admitted(bytes)
    }

    /// Production cold/cross-map admission. Compatibility is checked against
    /// the saved resource owner and its rebuilt RuleSet, never the outgoing
    /// match or header values passed back as their own expected content.
    pub fn load_with_resources(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        Self::read_header(bytes)?;
        let snapshot = Self::deserialize_admitted(bytes)?;
        snapshot.require_player_resources()?;
        Ok(snapshot)
    }

    fn require_player_resources(&self) -> Result<&SavedScenarioResources, SnapshotError> {
        let resources = self
            .scenario_resources
            .as_ref()
            .ok_or(SnapshotError::MissingScenarioResources)?;
        if resources.map().map_hash() != self.map_hash {
            return Err(SnapshotError::MapMismatch {
                expected: resources.map().map_hash(),
                found: self.map_hash,
            });
        }
        if self.local_view.is_none() {
            return Err(SnapshotError::MissingLocalView);
        }
        Ok(resources)
    }
}

/// Single authoritative classification of a save preamble's
/// `(envelope_version, layout)` pair across header admission, browser metadata,
/// compatibility checks, and world decoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SaveLayoutRoute {
    /// Current envelope version and current layout hash: direct deserialization.
    Current,
    /// Local epoch-3 column-store writers decoded in place by [`early_columns`].
    EarlyColumns(u32),
    /// Version 1 metadata-only saves (listable/deletable in browser, never admitted as world).
    LegacyMetadataOnly { pre_capability: bool },
    /// Current envelope version with an older or unknown layout hash (may be
    /// eligible for [`migration::migrate`]).
    LayoutMismatch { found: u32 },
    /// Unsupported envelope version.
    UnsupportedVersion { found: u32 },
}

fn classify_save_layout(envelope_version: u32, layout: u32) -> SaveLayoutRoute {
    if early_columns::accepts(envelope_version, layout) {
        return SaveLayoutRoute::EarlyColumns(layout);
    }
    if envelope_version == 1 {
        // Counter saves before 459 carry no capability marker. A layout id
        // always has its top bit set, so it is never below 459.
        return SaveLayoutRoute::LegacyMetadataOnly {
            pre_capability: layout < 459,
        };
    }
    if envelope_version != SNAPSHOT_ENVELOPE_VERSION {
        return SaveLayoutRoute::UnsupportedVersion {
            found: envelope_version,
        };
    }
    if layout == snapshot_layout() {
        SaveLayoutRoute::Current
    } else {
        SaveLayoutRoute::LayoutMismatch { found: layout }
    }
}

impl GameSnapshot {
    fn decode_world(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        let header = Self::read_preamble(bytes)?;
        match classify_save_layout(header.envelope_version, header.layout) {
            SaveLayoutRoute::EarlyColumns(layout) => early_columns::decode(bytes, layout),
            _ => Ok(save_codec::deserialize(bytes)?),
        }
    }

    fn deserialize_admitted(bytes: &[u8]) -> Result<GameSnapshot, SnapshotError> {
        crate::sim::game_entity::clear_legacy_bomb_decode();
        crate::sim::game_entity::clear_legacy_miner_decode();
        crate::sim::game_entity::clear_legacy_slave_manager_decode();
        crate::sim::game_entity::clear_legacy_spawn_manager_decode();
        let mut snapshot = Self::decode_world(bytes)?;
        Self::validate_admitted(&mut snapshot)?;
        snapshot.install_manager_stores();
        Ok(snapshot)
    }

    /// The checks a decoded snapshot passes before anything reads it, in
    /// place: a snapshot is large, and a load passes it on by value once.
    fn validate_admitted(snapshot: &mut GameSnapshot) -> Result<(), SnapshotError> {
        if snapshot.tick != snapshot.sim.session().tick() {
            return Err(SnapshotError::TickMetadataMismatch {
                header_tick: snapshot.tick,
                simulation_tick: snapshot.sim.session().tick(),
            });
        }
        if snapshot.map_name != snapshot.sim.session().map_name() {
            return Err(SnapshotError::MapNameMetadataMismatch {
                header_map_name: snapshot.map_name.clone(),
                simulation_map_name: snapshot.sim.session().map_name().to_owned(),
            });
        }
        saved_ids::check_saved_interned_ids(
            &snapshot.manager_stores,
            snapshot.sim.interner().len(),
        )?;
        if let Some(trails) = snapshot.saved_laser_trails.as_deref() {
            saved_ids::check_saved_interned_ids(trails, snapshot.sim.interner().len())?;
        }
        snapshot
            .sim
            .check_admitted_snapshot(snapshot.continuation.is_some())
            .map_err(|error| match error {
                AdmittedSnapshotCheckError::InvalidModuleProjectilePath => {
                    SnapshotError::InvalidModuleProjectilePath
                }
                AdmittedSnapshotCheckError::InvalidContinuation => {
                    SnapshotError::InvalidContinuation
                }
                AdmittedSnapshotCheckError::InvalidRandomCursor => {
                    SnapshotError::InvalidRandomCursor
                }
            })?;
        Ok(())
    }

    /// Admit a current-layout header without deserializing Simulation. The
    /// fixed preamble rejects other layouts before any variable-length header
    /// fields; browser metadata has a separate compatibility policy.
    pub fn read_header(bytes: &[u8]) -> Result<GameSnapshotHeader, SnapshotError> {
        let preamble = Self::read_preamble(bytes)?;
        match classify_save_layout(preamble.envelope_version, preamble.layout) {
            SaveLayoutRoute::Current | SaveLayoutRoute::EarlyColumns(_) => {
                Self::read_compatible_header(bytes)
            }
            SaveLayoutRoute::LayoutMismatch { found } => Err(SnapshotError::LayoutMismatch {
                expected: snapshot_layout(),
                found,
            }),
            SaveLayoutRoute::LegacyMetadataOnly { .. } => {
                Err(SnapshotError::EnvelopeVersionMismatch {
                    expected: SNAPSHOT_ENVELOPE_VERSION,
                    found: preamble.envelope_version,
                })
            }
            SaveLayoutRoute::UnsupportedVersion { found } => {
                Err(SnapshotError::EnvelopeVersionMismatch {
                    expected: SNAPSHOT_ENVELOPE_VERSION,
                    found,
                })
            }
        }
    }

    fn read_compatible_header(bytes: &[u8]) -> Result<GameSnapshotHeader, SnapshotError> {
        let preamble = Self::read_preamble(bytes)?;
        let header = Self::deserialize_header_for_layout(bytes, preamble.layout)?;
        if !header.compatibility.matches_build() {
            return Err(SnapshotError::CapabilityMismatch {
                expected: RulesCompatibility::default(),
                found: header.compatibility,
            });
        }
        Ok(header)
    }

    /// Read the header as its saved layout wrote it. A layout from the
    /// migration history predates fields this build added to the header.
    fn deserialize_header_for_layout(
        bytes: &[u8],
        layout: u32,
    ) -> Result<GameSnapshotHeader, save_codec::Error> {
        match migration::lacking(layout) {
            Some(previous) => save_codec::deserialize_previous_with_removals(
                bytes,
                previous,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
            )
            .map(|(header, _)| header),
            None => save_codec::deserialize(bytes),
        }
    }

    /// Read the plaintext header and return the bytes after it, using the saved
    /// layout when that layout predates fields added to the current header.
    pub fn read_stored_header(bytes: &[u8]) -> Result<(GameSnapshotHeader, &[u8]), SnapshotError> {
        let preamble = Self::read_preamble(bytes)?;
        match migration::lacking(preamble.layout) {
            Some(previous) => Ok(save_codec::deserialize_previous_with_removals(
                bytes,
                previous,
                &mut Vec::new(),
                &mut Vec::new(),
                &mut Vec::new(),
            )?),
            None => Ok(save_codec::deserialize_with_remainder(bytes)?),
        }
    }

    /// SaveInfo681840/559ED0 reads metadata even when its internal version is
    /// incompatible. Browser5596A0 sorts those rows before5599DF hides them;
    /// full load still requires the strict current-layout header above.
    pub fn read_metadata(bytes: &[u8]) -> Result<GameSnapshotHeader, SnapshotError> {
        let preamble = Self::read_preamble(bytes)?;
        // Version 1's metadata prefix stays readable for listing and deleting
        // incompatible saves. Its world body is never admitted.
        match classify_save_layout(preamble.envelope_version, preamble.layout) {
            SaveLayoutRoute::UnsupportedVersion { found } => {
                return Err(SnapshotError::EnvelopeVersionMismatch {
                    expected: SNAPSHOT_ENVELOPE_VERSION,
                    found,
                });
            }
            SaveLayoutRoute::LegacyMetadataOnly {
                pre_capability: true,
            } => {
                let header: LegacyGameSnapshotHeader = save_codec::deserialize(bytes)?;
                return Ok(GameSnapshotHeader {
                    product_magic: header.product_magic,
                    envelope_version: header.envelope_version,
                    layout: header.version,
                    description: header.description,
                    map_hash: header.map_hash,
                    rules_hash: header.rules_hash,
                    tick: header.tick,
                    save_timestamp: header.save_timestamp,
                    map_name: header.map_name,
                    // The schema mismatch always rejects this row. The old format
                    // did not record a capability and cannot certify either mode.
                    compatibility: RulesCompatibility::Retail,
                    build_version: String::new(),
                });
            }
            SaveLayoutRoute::LegacyMetadataOnly {
                pre_capability: false,
            } => {
                let header: LegacyCompatibleGameSnapshotHeader = save_codec::deserialize(bytes)?;
                return Ok(GameSnapshotHeader {
                    product_magic: header.product_magic,
                    envelope_version: header.envelope_version,
                    layout: header.layout,
                    description: header.description,
                    map_hash: header.map_hash,
                    rules_hash: header.rules_hash,
                    tick: header.tick,
                    save_timestamp: header.save_timestamp,
                    map_name: header.map_name,
                    compatibility: header.compatibility,
                    build_version: String::new(),
                });
            }
            SaveLayoutRoute::Current
            | SaveLayoutRoute::EarlyColumns(_)
            | SaveLayoutRoute::LayoutMismatch { .. } => {}
        }
        Ok(Self::deserialize_header_for_layout(bytes, preamble.layout)?)
    }

    /// Read the product and fixed version/layout words before variable data.
    fn read_preamble(bytes: &[u8]) -> Result<GameSnapshotPreamble, SnapshotError> {
        let preamble: GameSnapshotPreamble = save_codec::deserialize(bytes)?;
        if preamble.product_magic != SNAPSHOT_PRODUCT_MAGIC {
            return Err(SnapshotError::ProductMismatch {
                found: preamble.product_magic,
            });
        }
        Ok(preamble)
    }

    fn validate_version(found: u32) -> Result<(), SnapshotError> {
        if found != SNAPSHOT_ENVELOPE_VERSION {
            return Err(SnapshotError::EnvelopeVersionMismatch {
                expected: SNAPSHOT_ENVELOPE_VERSION,
                found,
            });
        }
        Ok(())
    }
}

impl GameSnapshotHeader {
    pub fn compatibility(&self) -> RulesCompatibility {
        self.compatibility
    }

    pub fn is_compatible(&self) -> bool {
        matches!(
            classify_save_layout(self.envelope_version, self.layout),
            SaveLayoutRoute::Current | SaveLayoutRoute::EarlyColumns(_)
        ) && self.compatibility.matches_build()
    }
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests;

#[cfg(test)] // shared by test groups
mod frozen_saves;

// These files were written by the stock desktop release configurations.
#[cfg(all(test, tests_release_save_tests, not(feature = "phobos")))]
#[path = "snapshot/release_save_tests.rs"]
mod release_save_tests;
