//! `CaptureManagerClass`: mind control (Yuri, Yuri Prime, Psychic Commando,
//! Mastermind, Psychic Tower).
//!
//! Native owner: one manager per Techno whose weapon 0 carries a
//! `MindControl=` warhead (`TechnoClass::Init_Managers @ 0x006F4090..
//! 0x006F40F2`, `TechnoClass+0x2BC`; ctor `0x004717D0(owner, Damage,
//! InfiniteMindControl)`). The firer's Inviso `[PsychicControl]` shot reaches
//! the MindControl arm of `BulletClass::DetonateAtCoord` (`0x0046920B..
//! 0x0046933E`), which calls [`Simulation::capture_unit`] on the bullet's own
//! target. The victim holds only the back-link [`MindControlLink`]
//! (`TechnoClass+0x2C0` MindControlledBy, `+0x2C8` its ring anim); the
//! controller owns the ordered nodes and every state change.
//!
//! Phobos extends this owner with `MindControlSize=`,
//! `MindControl.IgnoreSize=`, `MultiMindControl.ReleaseVictim=`,
//! `MindControlLink.VisibleToHouse=`, `MindControlRangeLimit=` and the
//! warhead `MindControl.Anim=`. Its `GetControlledCount` (`0x4722D0`)
//! replacement sums victim sizes when `IgnoreSize=` is off;
//! `CanCapture`/`CaptureUnit` (`src/Ext/CaptureManager/Body.cpp`) use that
//! size for the capacity gate and release-first block, and
//! `TechnoExt::OnEarlyUpdate` frees a victim outside the controller's range.
//!
//! Releases (`FreeUnit @ 0x00471FF0`, through `FreeAll @ 0x00472140`): the
//! controller's death arm (`TechnoClass::ReceiveDamage @ 0x00702112`; the
//! later `BuildingClass::ReceiveDamage` FreeAll at `0x004424F9` finds the
//! manager already empty), Foot UnInit (`0x004DE5DD`), a drain link
//! installed on it (`0x0070FDBD`), a Psychic Tower going offline (the
//! `0x004549B0` off edge, FreeAll at `0x00454B47`), which a sale reaches
//! because Selling ends Is_Operational (`0x004555D0`) before the tower is
//! removed, CaptureUnit's single-victim replacement (`0x00471D98`), a Chrono
//! beam's warp start on the controller (`TemporalClass::InitiateWarp @
//! 0x0071AF48`), and a captive boarding a building or transport (the
//! PerCellProcess sites `0x0051A2DA`, `0x0051A438`, `0x0073A2CD`,
//! `0x0073A72B`). A victim's own
//! death only drops its node (`TechnoClass::PointerExpired @ 0x00707B14` ->
//! `0x00471F90`): no owner change, no sound, no draw. The victim's
//! `+0x2C0` also bars deploying an MCV (`0x00700ED0`) and repacking a
//! Construction Yard (`0x00449C15`, `0x0044F614`).
//!
//! Scenario draws: DecideUnitFate takes one `RandomRanged(1, 100)` when the
//! object's current house is not human (`0x004724F2`); a Mastermind's damaging
//! overload check takes five pairs of `RandomRanged(-200, 200)` and, while it
//! survives above the first row, one `RandomRanged(0, 100)`.
//!
//! Evidence: control flow and ordering read from the disassembly at the
//! addresses cited here, with Ghidra plates on the functions. Native
//! execution (`tools/spatial_oracle/`, compared in the `native_` tests):
//! `capture_decide_fate.py` runs the original DecideUnitFate (reasons and
//! their boundaries, the draw, the choice walk; every row compared);
//! `capture_overload_update.py` the original constructor and overload Update
//! frame by frame (the frames that check, the damage amount, the voice
//! latch and where it plays, the spark offsets and draws, the lean draw;
//! the ReceiveDamage arguments are recorded natively and mirrored at the
//! call site, not observed on the Rust side); `capture_ring_height.py` the
//! static initializer behind a building ring's height. Retail data: `[Controller]`,
//! `[ControllerBuilding]`, `[PsychicControl]` (Inviso), `[CombatDamage]
//! Overload*=`, `[General] AICapture*=`.
//!
//! The Psychic Dominator's strike (`PsyDom::MindControlArea @ 0x0053B080`,
//! `superweapon::psychic_dominator`) captures through
//! [`Simulation::perma_capture`]: no manager holds the object, its permanent
//! byte `+0x2C4` stays set, and IsMindControlled reads it with `+0x2C0`.
//!
//! DrawLinks472160 reads each retained node timer and the existing selection
//! state. Tactical presentation consumes the shared GetFLH/live coordinates.
//!
//! RESIDUALS:
//! - `AICaptureWoundedMark=` is read natively as a double and stored with
//!   `FSTP float` under the process chop control word (`0x00670504..
//!   0x00670509`); VERA parses to the nearest `f32`. Equal for stock `.25`;
//!   an authored mark can differ by one ulp.

use std::collections::BTreeMap;

use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameEffects;
use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::mind_control_rules::CaptureReason;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::anim_class::{AnimId, AnimWorldCoord};
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_entry::foot_enter_bio_reactor;
use crate::sim::building_entry::foot_enter_grinder;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::modifiers::Immunity::MindControl;
use crate::sim::ext_modules::module_claims;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::retask::queue_guard_orders;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::passenger::open_topped_passengers_take_target;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{ProjectileDetonation, ProjectileTarget};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::WorldMap;
use crate::sim::world::announce_building_capture;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::{SimSoundEvent, Simulation};

/// The manager constructor's overload check countdown (`+0x4C = 30`).
const OVERLOAD_FIRST_CHECK_FRAMES: i32 = 30;
/// `AnimClass(type, coord, 0, 1, 0x600, 0, 0)` at `0x00471F1D`.
const RING_ANIM_DRAW_FLAGS: u32 = 0x600;
/// A building victim's ring ZAdjust (`anim+0x100 = -1024`, `0x00471F66`).
pub(crate) const BUILDING_RING_Z_ADJUST: i32 = -1024;

/// One `ControlNode` (`operator new(0x14)`): the victim and the house it had
/// before the capture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ControlNode {
    /// `+0x0` the controlled Techno.
    victim: u64,
    /// `+0x4` its house before the capture; FreeUnit restores it.
    original_owner: InternedId,
    /// Node+8/+10: capture471E3A..471E57 starts the Rules+310 countdown.
    line_timer: crate::sim::timer::CdTimer,
}

/// Retained `CaptureManagerClass` fields; the owner (`+0x48`) is the entity
/// storing this value.
#[derive(Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct CaptureManagerState {
    /// `+0x3C` weapon 0's signed `Damage=`: the link limit.
    max_control: i32,
    /// `+0x40` `InfiniteMindControl=`: no capacity gate; only such a manager
    /// overloads.
    infinite: bool,
    /// `+0x24` the ControlNode vector, in native order.
    nodes: Vec<ControlNode>,
    /// `+0x41` the overload voice played this overload episode.
    overload_sound_played: bool,
    /// `+0x4C` frames until the next overload check.
    overload_countdown: i32,
    /// `+0x44` positive countdown selecting the active overload pip.
    /// Constructors `0x00471832` / `0x004718EA` initialize it to zero.
    /// This is distinct from TechnoClass's hull-flash countdown.
    overload_pip_countdown: i32,
}

// `clone_from` keeps the target's node buffer: an infinite manager counts its
// overload check down every frame, and the entity cache copy
// (`CaptureManagerStore::update`) follows each count.
impl Clone for CaptureManagerState {
    fn clone(&self) -> Self {
        Self {
            nodes: self.nodes.clone(),
            ..*self
        }
    }

    fn clone_from(&mut self, source: &Self) {
        let mut nodes = std::mem::take(&mut self.nodes);
        nodes.clone_from(&source.nodes);
        *self = Self { nodes, ..*source };
    }
}

/// World-owned controller managers. The entity's manager box is a derived
/// read/save cache; this table is the only gameplay writer.
#[derive(Debug, Clone, Default)]
pub struct CaptureManagerStore {
    records: BTreeMap<u64, CaptureManagerState>,
}

impl CaptureManagerStore {
    pub(crate) fn records(&self) -> &BTreeMap<u64, CaptureManagerState> {
        &self.records
    }

    pub(crate) fn replace_records(&mut self, records: BTreeMap<u64, CaptureManagerState>) {
        self.records = records;
    }

    /// The authoritative manager record for `controller`.
    pub(crate) fn get(&self, controller: u64) -> Option<&CaptureManagerState> {
        self.records.get(&controller)
    }

    /// Mutate the authoritative record, then mirror it into the entity cache.
    pub(crate) fn update<T>(
        &mut self,
        entities: &mut EntityStore,
        controller: u64,
        mut update: impl FnMut(&mut CaptureManagerState) -> T,
    ) -> Option<T> {
        let record = self.records.get_mut(&controller)?;
        let result = update(record);
        if entities
            .get(controller)
            .and_then(|entity| entity.capture_manager())
            == Some(&*record)
        {
            return Some(result);
        }
        if let Some(cached) = entities
            .get_mut(controller)
            .and_then(|entity| entity.capture_manager_mut())
        {
            cached.clone_from(record);
        } else if let Some(entity) = entities.get_mut(controller) {
            entity.install_capture_manager(Box::new(record.clone()));
        }
        Some(result)
    }

    pub(crate) fn import_cache(&mut self, entity: &GameEntity, controller: u64) {
        if let Some(manager) = entity.capture_manager().cloned() {
            self.records.insert(controller, manager);
        }
    }

    fn remove(&mut self, entities: &mut EntityStore, controller: u64) {
        self.records.remove(&controller);
        if let Some(entity) = entities.get_mut(controller) {
            entity.clear_capture_manager();
        }
    }
}

impl ObjectSubstrate {
    pub(crate) fn capture_manager(&self, controller: u64) -> Option<&CaptureManagerState> {
        self.capture_managers.get(controller).or_else(|| {
            self.entities
                .get(controller)
                .and_then(|entity| entity.capture_manager())
        })
    }

    pub(crate) fn update_capture_manager<T>(
        &mut self,
        controller: u64,
        update: impl FnMut(&mut CaptureManagerState) -> T,
    ) -> Option<T> {
        if self.capture_managers.get(controller).is_none() {
            self.import_capture_manager_cache(controller);
        }
        self.capture_managers
            .update(&mut self.entities, controller, update)
    }

    pub(crate) fn import_capture_manager_cache(&mut self, controller: u64) {
        if let Some(entity) = self.entities.get(controller) {
            self.capture_managers.import_cache(entity, controller);
        }
    }

    pub(crate) fn remove_capture_manager(&mut self, controller: u64) {
        self.capture_managers.remove(&mut self.entities, controller);
    }

    #[cfg(debug_assertions)]
    pub(crate) fn debug_assert_capture_managers(&self) {
        for (id, entity) in self.entities.iter_sorted() {
            debug_assert_eq!(
                entity.capture_manager(),
                self.capture_managers.get(id),
                "capture manager cache differs from its authoritative record"
            );
        }
        debug_assert_eq!(
            self.capture_managers.records.len(),
            self.entities
                .iter_sorted()
                .filter(|(_, entity)| entity.capture_manager().is_some())
                .count(),
            "capture manager table contains a missing controller"
        );
    }
}

impl CaptureManagerState {
    /// CaptureManagerClass::Load 0x47282E..0x472841 restores the two node
    /// references and starts a zero-length line timer at the load frame.
    pub(crate) fn restart_timers_after_load(&mut self, frame: i32) {
        for node in &mut self.nodes {
            node.line_timer.start(frame, 0);
        }
    }

    fn constructed(max_control: i32, infinite: bool) -> Self {
        Self {
            max_control,
            infinite,
            nodes: Vec::new(),
            overload_sound_played: false,
            overload_countdown: OVERLOAD_FIRST_CHECK_FRAMES,
            overload_pip_countdown: 0,
        }
    }

    /// `IsFull @ 0x004722A0`: a finite manager at its limit. Gates
    /// `ShouldRetaliate` (`0x0070882F`) and `CanAcquireTarget` (`0x00709230`).
    /// Phobos replaces the native count with `GetControlledCount`: the sum of
    /// `MindControlSize=` when `MindControl.IgnoreSize=` is false.
    pub fn is_full(&self, effective_count: i32) -> bool {
        !self.infinite && effective_count >= self.max_control
    }

    /// `HasAny @ 0x004722C0`.
    pub(crate) fn has_any(&self) -> bool {
        !self.nodes.is_empty()
    }

    /// The raw `ControlNodes` count. Phobos' `GetControlledCount` (`0x004722D0`)
    /// replacement lives in [`Simulation::capture_effective_count`], which
    /// sums `MindControlSize=` when `MindControl.IgnoreSize=` is false.
    pub fn count(&self) -> i32 {
        i32::try_from(self.nodes.len()).unwrap_or(i32::MAX)
    }

    /// `+0x3C MaxControlNodes`, the native display maximum.
    pub fn max_control(&self) -> i32 {
        self.max_control
    }

    /// `IsOverloading @ 0x004726C0`: no extra pip unless an infinite
    /// manager exceeds its retained capacity. The returned bool is the
    /// native out-parameter (`+0x44 > 0`), which selects the active frame.
    /// The base strip's maximum comes from the current type's weapon;
    /// this method owns only the manager's overload decision. Phobos'
    /// `GetControlledCount` replacement supplies `effective_count`.
    pub fn overload_pip_state(&self, effective_count: i32) -> Option<bool> {
        (self.infinite && effective_count > self.max_control)
            .then_some(self.overload_pip_countdown > 0)
    }

    /// Phobos `GetControlledTotalSize`: the sum of the live nodes'
    /// `MindControlSize=`. A missing victim contributes 0, like a null node.
    #[cfg(feature = "phobos")]
    pub(crate) fn controlled_total_size(&self, mut size_of: impl FnMut(u64) -> i32) -> i32 {
        self.nodes.iter().fold(0_i32, |total, node| {
            total.wrapping_add(size_of(node.victim))
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn victims_for_test(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.victims()
    }

    /// The controlled objects, in node order.
    pub(crate) fn victims(&self) -> impl DoubleEndedIterator<Item = u64> + '_ {
        self.nodes.iter().map(|node| node.victim)
    }

    /// `GetOriginalOwner @ 0x004722F0`: reverse node scan, `None` (native
    /// null) without a node. Read through `TechnoClass 0x0070F820` by the
    /// HouseClass defeat blow-up (`house_defeat`); FreeUnit reads its node
    /// directly.
    pub(crate) fn original_owner(&self, victim: u64) -> Option<InternedId> {
        self.nodes
            .iter()
            .rev()
            .find(|node| node.victim == victim)
            .map(|node| node.original_owner)
    }

    /// The rewrite half of `SetOriginalOwnerToCivilian @ 0x00472330`: every
    /// node controlling `victim` (reverse scan, all matches) now returns it
    /// to `house`. The caller found the Civilian-side house.
    pub(crate) fn set_original_owner(&mut self, victim: u64, house: InternedId) {
        for node in self.nodes.iter_mut().rev() {
            if node.victim == victim {
                node.original_owner = house;
            }
        }
    }

    /// Phobos `TransferMindControlOnDeploy` (`Hooks.DeploysInto.cpp:21..100`)
    /// moves the controller's link from the deploying Techno to the object it
    /// becomes. Keep the node's position, original owner and line timer: the
    /// deploy replacement is one continuous control, not a fresh capture.
    /// `saved` restores a node that Limbo's pointer-expiry sweep already
    /// dropped before the new object existed.
    pub(crate) fn retarget_victim(
        &mut self,
        from: u64,
        to: u64,
        saved: Option<(InternedId, crate::sim::timer::CdTimer)>,
    ) -> bool {
        let mut found = false;
        for node in self.nodes.iter_mut() {
            if node.victim == from {
                node.victim = to;
                found = true;
            }
        }
        if !found && let Some((original_owner, line_timer)) = saved {
            self.nodes.push(ControlNode {
                victim: to,
                original_owner,
                line_timer,
            });
            found = true;
        }
        found
    }

    /// The node `victim` holds, for a conversion that crosses Limbo.
    pub(crate) fn victim_node(
        &self,
        victim: u64,
    ) -> Option<(InternedId, crate::sim::timer::CdTimer)> {
        self.nodes
            .iter()
            .find(|node| node.victim == victim)
            .map(|node| (node.original_owner, node.line_timer))
    }

    /// `RemoveNode @ 0x00471F90`, the pointer-expiry listener: a dead
    /// victim's node goes silently. It compares the [`Self::victims`], which
    /// the pointer-expiry index reaches the owner by.
    pub(crate) fn pointer_expired(&mut self, stable_id: u64) {
        self.nodes.retain(|node| node.victim != stable_id);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn with_victims_for_test(max_control: i32, infinite: bool, victims: &[u64]) -> Self {
        crate::sim::game_entity::NameNote::fixture();
        let mut state = Self::constructed(max_control, infinite);
        state.nodes = victims
            .iter()
            .map(|&victim| ControlNode {
                victim,
                original_owner: InternedId::default(),
                line_timer: Default::default(),
            })
            .collect();
        state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn reverse_nodes_for_test(&mut self) {
        self.nodes.reverse();
    }

    /// A manager holding these `(victim, original owner)` nodes in order.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn with_nodes_for_test(nodes: &[(u64, InternedId)]) -> Self {
        crate::sim::game_entity::NameNote::fixture();
        let mut state = Self::constructed(3, false);
        state.nodes = nodes
            .iter()
            .map(|&(victim, original_owner)| ControlNode {
                victim,
                original_owner,
                line_timer: Default::default(),
            })
            .collect();
        state
    }
}

/// One DrawLinks472160 node's live coordinates; presentation consumes these
/// without a second FLH, selection or timer owner. Colors use `owner`'s House.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureLinkCoordinates {
    /// Stable target identity lets presentation sample this endpoint without
    /// guessing which overlapping actor supplied the coordinate.
    pub victim: u64,
    pub from: crate::sim::components::DriveCoord,
    pub to: crate::sim::components::DriveCoord,
    pub owner: InternedId,
    /// Phobos `MindControlLink.VisibleToHouse=` resolved for the controller
    /// type; presentation compares it with the local viewer.
    #[cfg(feature = "phobos")]
    pub visible_to: crate::rules::phobos_shields::AffectedHouse,
}

impl Simulation {
    /// DrawLinks472160..472299, reverse node order. The caller owns Tactical's
    /// Health/planning gate; the node predicate is selected owner/victim OR a
    /// positive timer remainder. No RNG draws, timer writes or detach calls.
    pub fn capture_link_coordinates(
        &self,
        id: u64,
        rules: &RuleSet,
    ) -> Vec<CaptureLinkCoordinates> {
        capture_link_coordinates(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

/// DrawLinks472160..472299, reverse node order. The caller owns Tactical's
/// Health/planning gate; the node predicate is selected owner/victim OR a
/// positive timer remainder. No RNG draws, timer writes or detach calls.
pub fn capture_link_coordinates(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Vec<CaptureLinkCoordinates> {
    capture_link_coordinates_inner(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        binary_frame,
        id,
        rules,
        false,
    )
}

impl Simulation {
    /// NPatch (NPExt items 62-63, #2974/#2975): a selected transport or
    /// battle fortress also exposes the links of the psychics riding inside,
    /// and their origin follows the outermost hull the chain rides in.
    pub fn selected_capture_link_coordinates(
        &self,
        id: u64,
        rules: &RuleSet,
    ) -> Vec<CaptureLinkCoordinates> {
        selected_capture_link_coordinates(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.map.resolved_terrain.as_ref(),
            &self.map.shared_cell_dummy,
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

/// NPatch (NPExt items 62-63, #2974/#2975): a selected transport or
/// battle fortress also exposes the links of the psychics riding inside,
/// and their origin follows the outermost hull the chain rides in.
pub fn selected_capture_link_coordinates(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Vec<CaptureLinkCoordinates> {
    let mut links = capture_link_coordinates_inner(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        binary_frame,
        id,
        rules,
        false,
    );
    if !rules.npatch_fixes() {
        return links;
    }
    let Some(entity) = entities.get(id) else {
        return links;
    };
    if entity.capture_manager().is_some() {
        return links;
    }
    if let Some(cargo) = entity.passenger_role().cargo() {
        for passenger in cargo.passengers() {
            links.extend(capture_link_coordinates_inner(
                entities,
                interner,
                terrain_objects,
                terrain,
                shared_cell_dummy,
                binary_frame,
                *passenger,
                rules,
                true,
            ));
        }
    }
    links
}

fn capture_link_coordinates_inner(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    force_selected: bool,
) -> Vec<CaptureLinkCoordinates> {
    use crate::rules::flh::Flh;
    use crate::sim::combat::fire_coord::{FireSource, fire_coordinate};
    use crate::sim::movement::ground_pose::position_world_coord;
    let Some(controller) = entities.get(id) else {
        return Vec::new();
    };
    let Some(controller_body_facing) = entities.body_facing(id) else {
        return Vec::new();
    };
    let controller_attack_target = entities.attack_target_of(id);
    let Some(manager) = controller.capture_manager() else {
        return Vec::new();
    };
    let Some(object) = interner.object_type(controller.type_ref(), rules) else {
        return Vec::new();
    };
    let selected = force_selected || controller.seldom.selection.is_selected();
    // A controller riding in a hull keeps a stale position. NPExt draws
    // from the outermost transport instead.
    let origin = if rules.npatch_fixes() {
        outermost_transporter(entities, id).unwrap_or(id)
    } else {
        id
    };
    let Some(origin_entity) = entities.get(origin) else {
        return Vec::new();
    };
    #[cfg(feature = "phobos")]
    let visible_to = rules.mind_control_link_visible_to_house_for(object);
    // Rendering queries isolate the canonical fallback CellClass.
    effective_shared_cell_dummy(terrain, shared_cell_dummy).detached(|| {
        manager
            .nodes
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(index, node)| {
                let victim = entities.get(node.victim)?;
                if !selected
                    && !victim.seldom.selection.is_selected()
                    && node.line_timer.remaining(binary_frame as i32) <= 0
                {
                    return None;
                }
                let victim_type = interner.object_type(victim.type_ref(), rules)?;
                let mut to = position_world_coord(&victim.position);
                to.z = to.z.wrapping_add(victim_type.lepton_mind_control_offset);
                let from = fire_coordinate(
                    entities,
                    interner,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    rules,
                    &FireSource::of_entity_at(
                        controller,
                        origin_entity,
                        controller_body_facing,
                        controller_attack_target,
                    ),
                    object,
                    -1 - (index % 5) as i32,
                    controller.seldom.weapon_burst.index(),
                    Flh::default(),
                )
                .coord;
                Some(CaptureLinkCoordinates {
                    victim: node.victim,
                    from: crate::sim::components::DriveCoord {
                        x: from.x,
                        y: from.y,
                        z: from.z,
                    },
                    to,
                    owner: controller.owner(),
                    #[cfg(feature = "phobos")]
                    visible_to,
                })
            })
            .collect()
    })
}

/// Follow `TechnoClass+0x11C` links outward. A cycle or a missing hull
/// keeps the last known controller position.
pub(crate) fn outermost_transporter(entities: &EntityStore, id: u64) -> Option<u64> {
    let mut current = id;
    for _ in 0..8 {
        let Some(next) = entities
            .get(current)
            .and_then(|entity| entity.passenger_role().transporter())
        else {
            break;
        };
        if next == id || entities.get(next).is_none() {
            break;
        }
        current = next;
    }
    (current != id).then_some(current)
}

/// The victim side: `TechnoClass+0x2C0` MindControlledBy, `+0x2C4` the
/// Psychic Dominator's permanent control and `+0x2C8` the ring anim.
/// Written only by this module.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MindControlLink {
    controller: Option<u64>,
    ring_anim: Option<AnimId>,
    /// `+0x2C4`: set by `PsyDom::MindControlArea` (`0x0053B2A2`); nothing
    /// clears it.
    permanent: bool,
    /// Techno+2CC: the House controlling a trigger-transferred building.
    /// Constructor6F2E5D=null; House50D290 writes it after ChangeOwner.
    /// Independent of both the unit controller and the Dominator bit.
    #[serde(default)]
    house_controller: Option<InternedId>,
    /// Techno+2E0: its pre-transfer House. ChangeOwner7017A0 clears only
    /// this pointer, so a later ordinary capture can leave +2CC nonnull
    /// while GetOriginalOwner70F820 returns NULL. Do not merge the pair.
    #[serde(default)]
    house_original_owner: Option<InternedId>,
    /// Phobos `TechnoExt::BeControlledThreatFrame`: absolute frame until which
    /// the original owner's side ignores this victim's automatic targeting and
    /// retaliation; 0 when no delay is pending.
    #[serde(default)]
    controlled_threat_frame: i32,
}

/// The world hash folds the controller and ring as it always has, and the
/// permanent byte only when it is set.
impl std::hash::Hash for MindControlLink {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.controller.hash(hasher);
        self.ring_anim.hash(hasher);
        if self.permanent {
            0x2c4_u32.hash(hasher);
        }
        if self.house_controller.is_some() || self.house_original_owner.is_some() {
            b"trigger-house-control-v1".hash(hasher);
            self.house_controller.hash(hasher);
            self.house_original_owner.hash(hasher);
        }
        if self.controlled_threat_frame != 0 {
            b"phobos-mind-control-threat-delay-v1".hash(hasher);
            self.controlled_threat_frame.hash(hasher);
        }
    }
}

impl MindControlLink {
    /// Retail gamemd.exe TechnoClass::Detach710435..71043D clears only the
    /// matching ring; the controller and permanent-control flag survive.
    pub(crate) fn anim_pointer_expired(&mut self, animation: AnimId) {
        if self.ring_anim == Some(animation) {
            self.ring_anim = None;
        }
    }

    /// `TechnoClass::IsMindControlled @ 0x007105E0`: a controller (`+0x2C0`)
    /// or the Dominator's permanent control (`+0x2C4`).
    pub fn is_mind_controlled(&self) -> bool {
        self.controller.is_some() || self.permanent
    }

    /// Whether a ring anim (`+0x2C8`) is attached, whose visibility the
    /// disguise update sets ([`update_disguise_ring_visibility`]).
    pub(crate) fn has_ring_anim(&self) -> bool {
        self.ring_anim.is_some()
    }

    /// The ring animation (`+0x2C8`) that follows a deploy or repack.
    pub(crate) fn ring_anim(&self) -> Option<AnimId> {
        self.ring_anim
    }

    /// Drops the ring animation when it cannot follow its victim.
    pub(crate) fn clear_ring_anim(&mut self) {
        self.ring_anim = None;
    }

    /// Attaches a preserved mind-control ring animation to a replacement object
    /// during Phobos deploy or repack control transfer.
    pub(crate) fn attach_ring_anim(&mut self, anim: AnimId) {
        self.ring_anim = Some(anim);
    }

    /// Tests: hold `anim` as the ring anim (`+0x2C8`) without spawning it.
    #[cfg(test)]
    pub(crate) fn set_ring_anim_for_test(&mut self, anim: Option<AnimId>) {
        self.ring_anim = anim;
    }

    /// `+0x2C0` MindControlledBy alone, which the deploy and repack tests
    /// read (`0x00700ED0`, `0x00449C15`, `0x0044F614`, `0x00449D50`).
    pub fn controller(&self) -> Option<u64> {
        self.controller
    }

    /// `+0x2C4` alone, which All_To_Hunt's Dominator arm reads (`0x0050144B`).
    pub fn permanent(&self) -> bool {
        self.permanent
    }

    /// Phobos `TechnoExt::BeControlledThreatFrame`: the frame through which
    /// the victim's original side ignores it as an automatic target.
    pub(crate) fn controlled_threat_frame(&self) -> i32 {
        self.controlled_threat_frame
    }

    pub(crate) fn house_controller(&self) -> Option<InternedId> {
        self.house_controller
    }

    /// Installed Ares KillDriver10045892 clears Techno+2CC explicitly;
    /// ordinary ChangeOwner deliberately preserves this separate controller.
    pub(crate) fn clear_house_controller(&mut self) {
        self.house_controller = None;
    }

    pub(crate) fn house_original_owner(&self) -> Option<InternedId> {
        self.house_original_owner
    }

    /// The shared ChangeOwner7017A0 write, after Added_To_Game and before
    /// the mission tail. +2CC is deliberately preserved.
    pub(crate) fn clear_house_original_owner_on_owner_change(&mut self) {
        self.house_original_owner = None;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn controlled_by_for_test(controller: u64) -> Self {
        Self {
            controller: Some(controller),
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn controlled_by_house_for_test(
        controller: InternedId,
        original: InternedId,
    ) -> Self {
        Self {
            house_controller: Some(controller),
            house_original_owner: Some(original),
            ..Self::default()
        }
    }
}

/// CanCapture's victim-side gates (`0x00471C90`): gates 3-7 and 9 read the
/// target alone; gate 2 compares its house with the controller's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureVictimFacts {
    owner: InternedId,
    capturable: bool,
    /// Phobos `MindControlSize=`; 1 in non-Phobos builds.
    mind_control_size: i32,
}

impl CaptureVictimFacts {
    /// `frame` evaluates gate 7 (vt+0x160, an active Iron Curtain or Force
    /// Shield). `ares` is the game's `RuleSet::ares_form`.
    pub(crate) fn of(
        target: &GameEntity,
        target_mission: crate::sim::mission::MissionCom,
        target_obj: &ObjectType,
        frame: u32,
        ares: bool,
    ) -> Self {
        // 3: `ImmuneToPsionics=` (`+0xD35`); 4: a Unit in a tank bunker
        // (`+0x2E4`); 5: already controlled; 6: a trigger transfer (+0x2CC,
        // 471CF0); 7: the Iron Curtain; 9: Selling or Construction. A
        // module's `ImmunityFlags` bit 0 replaces gate 3.
        let refused = target.module_immune(MindControl, target_obj.immune_to_psionics)
            || (target.category() == EntityCategory::Unit
                && target.bunker.link().installed_in().is_some())
            || target.seldom.mind_control.is_mind_controlled()
            || target.seldom.mind_control.house_controller.is_some()
            || crate::sim::superweapon::invulnerability::is_invulnerable(
                target.invulnerability(),
                frame,
            )
            // CanCapture471D1E..471D2C reads raw current +AC for every
            // Techno. A queued Construction is still capturable until it
            // commences; GetFireError repeats this gate at discharge.
            || matches!(
                target_mission.current().known(),
                Some(MissionType::Construction | MissionType::Selling)
            );
        // Ares CanCapture10048FB8 refuses a killed driver for every consumer.
        let refused = refused || (ares && target.driver_killed());
        #[cfg(feature = "phobos")]
        let mind_control_size = target_obj.mind_control_size;
        #[cfg(not(feature = "phobos"))]
        let mind_control_size = 1;
        Self {
            owner: target.owner(),
            capturable: !refused,
            mind_control_size,
        }
    }
}

/// CanCapture's manager side: the controller's house and the effective
/// capacity facts Phobos reads for `MindControl.IgnoreSize=` and
/// `MultiMindControl.ReleaseVictim=`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CaptureControllerFacts {
    owner: InternedId,
    max_control: i32,
    count: i32,
    total_size: i32,
    infinite: bool,
    ignore_size: bool,
    release_victim: bool,
}

impl CaptureControllerFacts {
    /// `None` without a manager or resolvable owner type. GetFireError
    /// dereferences the manager unconditionally for a MindControl warhead
    /// (`0x006FCB3B`); a type whose weapon 0 is not MindControl but whose
    /// other weapon is would crash there, which no stock type authors.
    pub(crate) fn of(
        entities: &EntityStore,
        interner: &StringInterner,
        controller: &GameEntity,
        rules: &RuleSet,
    ) -> Option<Self> {
        #[cfg(not(feature = "phobos"))]
        let _ = interner;
        #[cfg(not(feature = "phobos"))]
        let _ = entities;
        let manager = controller.capture_manager()?;
        #[cfg(feature = "phobos")]
        let (ignore_size, release_victim) = {
            let object = interner.object_type(controller.type_ref(), rules)?;
            (
                rules.mind_control_ignore_size_for(object),
                rules.multi_mind_control_release_victim_for(object),
            )
        };
        #[cfg(not(feature = "phobos"))]
        let (ignore_size, release_victim) = {
            let _ = rules;
            (true, false)
        };
        // Phobos sums sizes only in CanCapture's finite multi-slot
        // `IgnoreSize=no` branch.
        #[cfg(feature = "phobos")]
        let total_size = if manager.infinite || manager.max_control == 1 || ignore_size {
            0
        } else {
            manager.controlled_total_size(|victim| {
                mind_control_size_of(entities, interner, victim, rules)
            })
        };
        #[cfg(not(feature = "phobos"))]
        let total_size = 0;
        Some(Self {
            owner: controller.owner(),
            max_control: manager.max_control,
            count: manager.count(),
            total_size,
            infinite: manager.infinite,
            ignore_size,
            release_victim,
        })
    }
}

/// `CaptureManagerClass::CanCapture @ 0x00471C90` (gate 1, a null target, is
/// the caller's). Allies are not refused: only the controller's own house is.
pub(crate) fn can_capture_facts(
    controller: CaptureControllerFacts,
    victim: CaptureVictimFacts,
) -> bool {
    victim.owner != controller.owner && victim.capturable && capacity_admits(controller, victim)
}

/// Phobos `CanCapture`'s capacity gate: `MaxControlNodes <= 0` refuses;
/// infinite or single-slot managers skip it; otherwise `MindControlSize=`
/// decides when `IgnoreSize=false`, and node count otherwise.
#[cfg(feature = "phobos")]
fn capacity_admits(controller: CaptureControllerFacts, victim: CaptureVictimFacts) -> bool {
    if controller.max_control <= 0 {
        return false;
    }
    if controller.infinite || controller.max_control == 1 {
        return true;
    }
    if controller.ignore_size {
        !(controller.count >= controller.max_control && !controller.release_victim)
    } else {
        let available = if controller.release_victim {
            controller.max_control
        } else {
            controller.max_control - controller.total_size
        };
        victim.mind_control_size <= available
    }
}

/// Stock capacity gate: a finite manager below its limit, or one limited to a
/// single victim, which CaptureUnit replaces.
#[cfg(not(feature = "phobos"))]
fn capacity_admits(controller: CaptureControllerFacts, _victim: CaptureVictimFacts) -> bool {
    controller.infinite || controller.count < controller.max_control || controller.max_control == 1
}

/// `TechnoClass::Init_Managers @ 0x006F3F40` (`0x006F4090..0x006F40F2`): a
/// manager for every class (buildings too) whose `GetWeapon(0)` warhead is
/// MindControl. It runs from the constructors and InitFromType
/// (`0x007355F1`, `0x00517CC4`, `0x00442C43`, ...), before a map reader sets
/// veterancy (`0x0051FB00` -> `0x007500E0`), so the weapon is always the
/// rookie one: an elite Psychic Commando keeps one link.
pub(crate) fn init_capture_manager(
    object_type: &ObjectType,
    rules: &RuleSet,
) -> Option<CaptureManagerState> {
    let weapon_name =
        crate::sim::combat::combat_weapon::weapon_for_index(object_type, 0, 0)?.weapon_id?;
    let weapon = rules.weapon(weapon_name)?;
    let warhead = rules.weapon_warhead(weapon)?;
    warhead.mind_control.then(|| {
        if rules.ra2() {
            // Original RA2 reads MindControl.Damage only as the "considered
            // offensive" flag (rules.ini Damage=10); link capacity is
            // hardcoded 1 for both MindControl and SuperMindControl. Only YR
            // reinterpreted Damage as the number of links (rulesmd.ini=1).
            // Always one link on the RA2 profile, never infinite.
            CaptureManagerState::constructed(1, false)
        } else {
            CaptureManagerState::constructed(weapon.damage, weapon.infinite_mind_control)
        }
    })
}

/// House50D290 /50D2D0, reached by active TAction123/124 through
/// 6E0CA0/6E0D00 (Steam gamemd): the walk of the source House's building
/// list backwards. ChangeOwner callbacks mutate that same list, so each step
/// reads it again at the next lower index. No health/limbo/type filter and
/// no independent ownership copy.
///
/// Action123/124's world caller (`execute_live_trigger_action`) runs the
/// walk: [`Self::next`] answers a building and its new House, the caller
/// changes the building's owner (`change_owner_with_rules`), then
/// [`Self::after_change_owner`] writes its `+0x2E0` and `+0x2CC`.
#[derive(Debug, Clone, Copy)]
pub(crate) struct HouseControlWalk {
    /// The action's incoming House, which takes `selected`'s buildings
    /// (50D290) or gives back those it took from `selected` (50D2D0).
    incoming: InternedId,
    /// The House the action's value selects.
    selected: InternedId,
    /// 50D2D0's give-back rather than 50D290's take.
    restore: bool,
    /// The walk's place in the source House's list: it reads the entry
    /// below this index next.
    index: usize,
}

impl HouseControlWalk {
    /// The walk from the end of the source House's building list:
    /// `selected`'s, whose buildings `incoming` takes (50D290), or with
    /// `restore` `incoming`'s, whose buildings taken from `selected` go back
    /// to it (50D2D0).
    #[must_use = "walk it: next, change_owner_with_rules, then after_change_owner"]
    pub(crate) fn new(
        houses: &Houses,
        incoming: InternedId,
        selected: InternedId,
        restore: bool,
    ) -> Self {
        let walk = Self {
            incoming,
            selected,
            restore,
            index: 0,
        };
        let (source, _) = walk.transfer();
        Self {
            index: houses
                .get(&source)
                .map_or(0, |house| house.base_projection().buildings().len()),
            ..walk
        }
    }

    /// The House whose buildings change owner, and the House they go to.
    fn transfer(&self) -> (InternedId, InternedId) {
        if self.restore {
            (self.incoming, self.selected)
        } else {
            (self.selected, self.incoming)
        }
    }

    /// The next building down the source House's current list and the House
    /// it goes to; with `restore`, only one whose original owner (`+0x2E0`)
    /// is `selected`. `None` at the list's start.
    #[must_use = "change_owner_with_rules the building to the House, then after_change_owner"]
    pub(crate) fn next(
        &mut self,
        houses: &Houses,
        entities: &EntityStore,
    ) -> Option<(u64, InternedId)> {
        let (source, destination) = self.transfer();
        while self.index != 0 {
            self.index -= 1;
            let Some(id) = houses
                .get(&source)
                .and_then(|house| house.base_projection().buildings().get(self.index))
                .copied()
            else {
                continue;
            };
            if self.restore
                && entities.get(id).is_none_or(|entity| {
                    entity.seldom.mind_control.house_original_owner != Some(self.selected)
                })
            {
                continue;
            }
            return Some((id, destination));
        }
        None
    }

    /// The writes to `id` after its ChangeOwner: `+0x2E0` (original owner)
    /// and `+0x2CC` (controlling House) after a take, both cleared after a
    /// give-back.
    pub(crate) fn after_change_owner(&self, entities: &mut EntityStore, id: u64) {
        if let Some(entity) = entities.get_mut(id) {
            // Native writes AFTER the entire virtual ChangeOwner. The
            // shared Techno half has already cleared its old +2E0.
            entity.seldom.mind_control.house_original_owner =
                (!self.restore).then_some(self.selected);
            entity.seldom.mind_control.house_controller = (!self.restore).then_some(self.incoming);
        }
    }
}

/// Phobos `GetControlledTotalSize` for one live victim.
#[cfg(feature = "phobos")]
fn mind_control_size_of(
    entities: &EntityStore,
    interner: &StringInterner,
    victim: u64,
    rules: &RuleSet,
) -> i32 {
    entities
        .get(victim)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map_or(0, |object| object.mind_control_size)
}

impl Simulation {
    /// Phobos `GetControlledCount` (`0x004722D0`): node count unless the
    /// controller type's `MindControl.IgnoreSize=` is false, then the sum of
    /// the victims' `MindControlSize=`.
    #[cfg(feature = "phobos")]
    pub fn capture_effective_count(&self, controller_id: u64, rules: &RuleSet) -> Option<i32> {
        capture_effective_count(
            &self.substrate.entities,
            &self.interner,
            controller_id,
            rules,
        )
    }
}

/// Phobos `GetControlledCount` (`0x004722D0`): node count unless the
/// controller type's `MindControl.IgnoreSize=` is false, then the sum of
/// the victims' `MindControlSize=`.
#[cfg(feature = "phobos")]
pub fn capture_effective_count(
    entities: &EntityStore,
    interner: &StringInterner,
    controller_id: u64,
    rules: &RuleSet,
) -> Option<i32> {
    let controller = entities.get(controller_id)?;
    let object = interner.object_type(controller.type_ref(), rules)?;
    let manager = controller.capture_manager()?;
    Some(if rules.mind_control_ignore_size_for(object) {
        manager.count()
    } else {
        manager
            .controlled_total_size(|victim| mind_control_size_of(entities, interner, victim, rules))
    })
}

impl Simulation {
    /// Non-Phobos builds keep the stock node count for shared callers.
    #[cfg(not(feature = "phobos"))]
    pub fn capture_effective_count(&self, controller_id: u64, _rules: &RuleSet) -> Option<i32> {
        capture_effective_count(
            &self.substrate.entities,
            &self.interner,
            controller_id,
            _rules,
        )
    }
}

/// Non-Phobos builds keep the stock node count for shared callers.
#[cfg(not(feature = "phobos"))]
pub fn capture_effective_count(
    entities: &EntityStore,
    _interner: &StringInterner,
    controller_id: u64,
    _rules: &RuleSet,
) -> Option<i32> {
    entities
        .get(controller_id)?
        .capture_manager()
        .map(CaptureManagerState::count)
}

/// `IsFull`/`CannotControlAnyMore` over the effective count.
pub(crate) fn capture_manager_is_full(
    entities: &EntityStore,
    interner: &StringInterner,
    controller_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(manager) = entities
        .get(controller_id)
        .and_then(|controller| controller.capture_manager())
    else {
        return false;
    };
    let count = capture_effective_count(entities, interner, controller_id, rules)
        .unwrap_or_else(|| manager.count());
    manager.is_full(count)
}

impl Simulation {
    /// Phobos `TechnoExt::ApplyMindControlRangeLimit` (`OnEarlyUpdate`): a
    /// victim farther than its controller's type's `MindControlRangeLimit=`
    /// is freed. The distance is `ObjectClass::Distance_To` (`0x005F6440`),
    /// which has no altitude term.
    #[cfg(feature = "phobos")]
    pub(crate) fn apply_mind_control_range_limit(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(controller_id) = self
            .substrate
            .entities
            .get(id)
            .and_then(|victim| victim.seldom.mind_control.controller)
        else {
            return;
        };
        let Some(controller) = self.substrate.entities.get(controller_id) else {
            return;
        };
        let Some(object) = self.object_type(controller.type_ref(), rules) else {
            return;
        };
        let limit = object.mind_control_range_limit;
        if limit <= 0 {
            return;
        }
        let distance = crate::sim::combat::object_distance_to(
            controller_id,
            &crate::sim::combat::TargetKind::Entity(id),
            &self.substrate.entities,
            &self.terrain_objects,
            &self.projectiles,
            self.map.resolved_terrain.as_ref(),
        );
        if distance.is_some_and(|distance| distance > limit) {
            self.free_unit(controller_id, id, rules, registry, frame_effects);
        }
    }

    /// CanCapture for the live pair.
    #[cfg(test)]
    pub(crate) fn can_capture(&self, controller_id: u64, target_id: u64, rules: &RuleSet) -> bool {
        can_capture(
            &self.substrate.entities,
            &self.interner,
            self.session.binary_frame(),
            controller_id,
            target_id,
            rules,
        )
    }
}

/// game.exe `CaptureManagerClass::CanCapture @ 0x00467F80` / `Capture @
/// 0x00467FF0` victim gates (RA2 Mode): different house, not
/// `ImmuneToPsionics=`, not already controlled and not Iron-Curtained
/// (`vt+0x32C`), with none of gamemd's `Construction`/`Selling`, bunker or
/// `house_controller` gates.
fn ra2_can_capture_victim(
    controller_owner: InternedId,
    target: &GameEntity,
    target_obj: &ObjectType,
    binary_frame: u32,
) -> bool {
    target.owner() != controller_owner
        && !target.module_immune(MindControl, target_obj.immune_to_psionics)
        && !target.seldom.mind_control.is_mind_controlled()
        && !crate::sim::superweapon::invulnerability::is_invulnerable(
            target.invulnerability(),
            binary_frame,
        )
}

/// CanCapture for the live pair.
pub(crate) fn can_capture(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    controller_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(controller) = entities.get(controller_id) else {
        return false;
    };
    let Some((target, target_hot)) = entities.get_with_hot(target_id) else {
        return false;
    };
    let Some(target_obj) = interner.object_type(target.type_ref(), rules) else {
        return false;
    };
    if rules.ra2() {
        return controller.capture_manager().is_some()
            && ra2_can_capture_victim(controller.owner(), target, target_obj, binary_frame);
    }
    let Some(controller) = CaptureControllerFacts::of(entities, interner, controller, rules) else {
        return false;
    };
    can_capture_facts(
        controller,
        CaptureVictimFacts::of(
            target,
            target_hot.mission(),
            target_obj,
            binary_frame,
            rules.ares_form(),
        ),
    )
}

/// The announce=1 that CaptureUnit (`0x00471DAE`) and FreeUnit
/// (`0x004720D5`) pass to the target's ChangeOwner (vt+0x3D4). Only
/// `BuildingClass::ChangeOwner @ 0x00448260` reads it: radar event 10 and
/// `EVA_BuildingCaptured` for the player on either side. Run before the
/// owner swap, as that block reads the old owner.
fn announce_controlled_building(
    entities: &EntityStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    target_id: u64,
    new_owner: InternedId,
    rules: &RuleSet,
) {
    if entities
        .get(target_id)
        .is_some_and(|target| target.category() == EntityCategory::Structure)
    {
        announce_building_capture(
            entities, interner, session, sounds, houses, target_id, new_owner, rules,
        );
    }
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn capture_unit_for_test(
        &mut self,
        controller_id: u64,
        target_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.capture_unit(controller_id, target_id, rules, registry, frame_effects)
    }

    /// Test entry to a warhead capture with an explicit Phobos
    /// `MindControl.ThreatDelay` frame, which the no-delay helper above
    /// cannot represent from another crate's tests.
    #[cfg(any(test, feature = "test-support"))]
    pub fn capture_unit_with_threat_delay_for_test(
        &mut self,
        controller_id: u64,
        target_id: u64,
        threat_delay: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.capture_unit_with_ring(
            controller_id,
            target_id,
            None,
            threat_delay,
            rules,
            registry,
            frame_effects,
        )
    }

    /// `CaptureManagerClass::CaptureUnit @ 0x00471D40`.
    pub(crate) fn capture_unit(
        &mut self,
        controller_id: u64,
        target_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        self.capture_unit_with_ring(
            controller_id,
            target_id,
            None,
            0,
            rules,
            registry,
            frame_effects,
        )
    }

    /// Phobos `CaptureUnit`'s release-first block
    /// (`src/Ext/CaptureManager/Body.cpp`): only a finite manager releases.
    /// A single-slot one replaces its victim; a multi-slot one frees the
    /// oldest node only with `MultiMindControl.ReleaseVictim=`, and with
    /// `MindControl.IgnoreSize=no` keeps freeing until the target's
    /// `MindControlSize=` fits. `false` when the pair cannot be resolved.
    #[cfg(feature = "phobos")]
    fn phobos_release_before_capture(
        &mut self,
        controller_id: u64,
        target_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(controller) = self.substrate.entities.get(controller_id) else {
            return false;
        };
        let (Some(controller_object), Some(manager)) = (
            self.object_type(controller.type_ref(), rules),
            controller.capture_manager(),
        ) else {
            return false;
        };
        let ignore_size = rules.mind_control_ignore_size_for(controller_object);
        let release_victim = rules.multi_mind_control_release_victim_for(controller_object);
        let (max_control, infinite) = (manager.max_control, manager.infinite);
        let Some(target_size) = self
            .substrate
            .entities
            .get(target_id)
            .and_then(|target| self.object_type(target.type_ref(), rules))
            .map(|object| object.mind_control_size)
        else {
            return false;
        };
        if infinite {
            return true;
        }
        loop {
            let Some(manager) = self
                .substrate
                .entities
                .get(controller_id)
                .and_then(|controller| controller.capture_manager())
            else {
                break;
            };
            let count = manager.count();
            let Some(first) = manager.nodes.first().map(|node| node.victim) else {
                break;
            };
            let should_release = if max_control == 1 {
                count == 1
            } else if !release_victim {
                false
            } else if ignore_size {
                count == max_control
            } else {
                let total = manager.controlled_total_size(|victim| {
                    mind_control_size_of(&self.substrate.entities, &self.interner, victim, rules)
                });
                target_size > max_control - total
            };
            if !should_release
                || !self.free_unit(controller_id, first, rules, registry, frame_effects)
            {
                break;
            }
        }
        true
    }

    /// [`Self::capture_unit`] with the warhead's `MindControl.Anim` override;
    /// a missing or unknown name falls back to `ControlledAnimationType=`.
    pub(crate) fn capture_unit_with_ring(
        &mut self,
        controller_id: u64,
        target_id: u64,
        ring_anim: Option<&str>,
        threat_delay: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        if rules.ra2() {
            let threat_frame = (rules.phobos() && threat_delay > 0)
                .then(|| (self.session.binary_frame() as i32).wrapping_add(threat_delay));
            return self.ra2_capture_unit(
                controller_id,
                target_id,
                threat_frame,
                rules,
                registry,
                frame_effects,
            );
        }
        if !can_capture(
            &self.substrate.entities,
            &self.interner,
            self.session.binary_frame(),
            controller_id,
            target_id,
            rules,
        ) {
            return false;
        }
        #[cfg(feature = "phobos")]
        if !self.phobos_release_before_capture(
            controller_id,
            target_id,
            rules,
            registry,
            frame_effects,
        ) {
            return false;
        }
        // 0x00471D8A: a single-victim manager releases its victim first,
        // infinite or not.
        #[cfg(not(feature = "phobos"))]
        {
            let released: Vec<u64> = self
                .substrate
                .entities
                .get(controller_id)
                .and_then(|controller| controller.capture_manager())
                .filter(|manager| manager.max_control == 1)
                .map(|manager| manager.victims().rev().collect())
                .unwrap_or_default();
            for victim in released {
                self.free_unit(controller_id, victim, rules, registry, frame_effects);
            }
        }
        let (Some(controller_owner), Some(original_owner)) = (
            self.substrate
                .entities
                .get(controller_id)
                .map(GameEntity::owner),
            self.substrate
                .entities
                .get(target_id)
                .map(GameEntity::owner),
        ) else {
            return false;
        };
        // 0x00471DB8: ChangeOwner(controller's house, 1). It refuses only an
        // unchanged house, which CanCapture already excluded.
        announce_controlled_building(
            &self.substrate.entities,
            &mut self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            target_id,
            controller_owner,
            rules,
        );
        self.change_owner_by_mind_control(
            target_id,
            controller_owner,
            rules,
            registry,
            frame_effects,
        );
        if let Some(controller) = self.substrate.entities.get_mut(controller_id) {
            // A node's victim is a name the pointer-expiry index reads.
            let _ = controller.note_names();
        }
        let node = ControlNode {
            victim: target_id,
            original_owner,
            line_timer: crate::sim::timer::CdTimer::started(
                self.session.binary_frame() as i32,
                rules.mind_control.attack_line_frames,
            ),
        };
        self.substrate
            .update_capture_manager(controller_id, |manager| manager.nodes.push(node));
        let threat_frame = (rules.phobos() && threat_delay > 0)
            .then(|| (self.session.binary_frame() as i32).wrapping_add(threat_delay));
        if let Some(target) = self.substrate.entities.get_mut(target_id) {
            target.seldom.mind_control.controller = Some(controller_id);
            target.seldom.mind_control.controlled_threat_frame = threat_frame.unwrap_or(0);
        }
        reset_captured_orders(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.interner,
            target_id,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        decide_unit_fate(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut *self.team_script_vm,
            &mut self.houses,
            &self.map,
            &mut self.power_states,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &mut self.trigger_runtime,
            &self.ext_modules,
            controller_id,
            target_id,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        let ring = ring_anim
            .filter(|name| {
                let upper = name.to_ascii_uppercase();
                rules.anim_type_names.contains(&upper)
            })
            .or(rules.mind_control.controlled_anim.as_deref());
        if let Some(ring) = ring {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                target_id,
                ring,
                rules,
                Some(&self.houses),
            );
        }
        true
    }
}

/// `TechnoClass::CanBePermaMindControlled @ 0x0053C450`, which
/// `PsyDom::MindControlArea` inlines (`0x0053B219..0x0053B270`): not a
/// Building (vt+0x2C), not `ImmuneToPsionics=` (`+0xD35`), not under an
/// Iron Curtain or Force Shield (vt+0x160), not `BalloonHover=`
/// (`+0xD6A`) and not in the air (vt+0x54). Nothing tests an object
/// already controlled.
pub(crate) fn can_be_perma_mind_controlled(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((object, status)) = entities.get_with_status(id) else {
        return false;
    };
    // Ares CanBePermaMindControlled10049E54 shares the driverless refusal.
    if rules.ares_form() && object.driver_killed() {
        return false;
    }
    if object.category() == EntityCategory::Structure {
        return false;
    }
    let Some(object_type) = interner.object_type(object.type_ref(), rules) else {
        return false;
    };
    !object.module_immune(MindControl, object_type.immune_to_psionics)
        && !crate::sim::superweapon::invulnerability::is_invulnerable(
            object.invulnerability(),
            binary_frame,
        )
        && !object_type.balloon_hover
        && !crate::sim::movement::air_movement::is_high_flying(
            object,
            status,
            terrain,
            Some((rules, interner)),
        )
}

impl Simulation {
    /// MindControlArea's capture of one object (`0x0053B276..0x0053B31C`):
    /// its controller lets it go (FreeUnit through the controller's manager,
    /// `0x0053B287`), it joins `house` (`SetOwningHouse(house, 1)`, vt+0x3D4),
    /// its `+0x2C4` is set and `PermaControlledAnimationType=` rings it. A
    /// ring it already wears stays on it: `+0x2C8` only takes the new one.
    pub(crate) fn perma_capture(
        &mut self,
        id: u64,
        house: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(controller) = self
            .substrate
            .entities
            .get(id)
            .and_then(|object| object.seldom.mind_control.controller)
        {
            self.free_unit(controller, id, rules, registry, frame_effects);
        }
        self.change_owner_by_mind_control(id, house, rules, registry, frame_effects);
        if let Some(object) = self.substrate.entities.get_mut(id) {
            object.seldom.mind_control.permanent = true;
        }
        if let Some(ring) = rules.mind_control.perma_controlled_anim.as_deref() {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                ring,
                rules,
                Some(&self.houses),
            );
        }
    }

    /// Ares TechnoExt::ApplyPermaMC (installed 10045E30), the body of a
    /// `MindControl.Permanent=yes` warhead's applyPermaMC (10052CD0): a type
    /// that is `ImmuneToPsionics=` or has the rank's `PSIONICSIMMUNE` ability
    /// refuses. Otherwise, like the Dominator's [`Self::perma_capture`], its
    /// controller lets it go and it joins `house` with its `+0x2C4` set; then
    /// it queues Guard (vt+0x1E8 `(Guard, 0)`), the ring it wears is UnInit
    /// (vt+0xF8) and `PermaControlledAnimationType=` rings it
    /// (CreateMindControlRingAnim 10043F90 inlined: a building's ring at its
    /// height with ZAdjust -1024). Buildings are not refused.
    pub(crate) fn ares_apply_perma_mc(
        &mut self,
        id: u64,
        house: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(object) = self.substrate.entities.get(id) else {
            return false;
        };
        let Some(object_type) = self.object_type(object.type_ref(), rules) else {
            return false;
        };
        if object.module_immune(
            MindControl,
            object_type.immune_to_psionics
                || object_type
                    .promotion_abilities()
                    .is_some_and(|abilities| abilities.psionics_immune(object.veterancy.raw())),
        ) {
            return false;
        }
        if let Some(controller) = object.seldom.mind_control.controller {
            self.free_unit(controller, id, rules, registry, frame_effects);
        }
        self.change_owner_by_mind_control(id, house, rules, registry, frame_effects);
        let ring =
            self.substrate
                .entities
                .get_mut_with_mission(id)
                .and_then(|(object, mission)| {
                    object.seldom.mind_control.permanent = true;
                    crate::sim::mission::authority::queue_entity_mission_deferred(
                        object,
                        mission,
                        MissionId::from_known(MissionType::Guard),
                    );
                    object.seldom.mind_control.ring_anim.take()
                });
        if let Some(ring) = ring {
            destroy_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                ring,
                rules,
            );
        }
        if let Some(ring) = rules.mind_control.perma_controlled_anim.as_deref() {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                ring,
                rules,
                Some(&self.houses),
            );
        }
        true
    }

    /// The capture of SW_PsychicDominator's Dominate lambda (Ares 3.0
    /// `10035FE0`, from the PsyDom_Fire hook 53B080): a controller lets the
    /// object go (FreeUnit), it joins `house` (SetOwningHouse), its `+0x2C4`
    /// takes `permanent` (`Dominator.PermanentCapture`), the ring it wears is
    /// UnInit and `ring` (`Dominator.ControlAnim`, else
    /// `PermaControlledAnimationType=`) rings it through
    /// CreateMindControlRingAnim. Unlike ApplyPermaMC it queues nothing.
    pub(crate) fn ares_dominate(
        &mut self,
        id: u64,
        house: InternedId,
        permanent: bool,
        ring: Option<&str>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(controller) = self
            .substrate
            .entities
            .get(id)
            .and_then(|object| object.seldom.mind_control.controller)
        {
            self.free_unit(controller, id, rules, registry, frame_effects);
        }
        self.change_owner_by_mind_control(id, house, rules, registry, frame_effects);
        let old_ring = self.substrate.entities.get_mut(id).and_then(|object| {
            object.seldom.mind_control.permanent = permanent;
            object.seldom.mind_control.ring_anim.take()
        });
        if let Some(old_ring) = old_ring {
            destroy_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.building_upgrade_art_names,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.fog,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.expiry_listeners,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &self.power_states,
                &mut self.alpha_shapes,
                old_ring,
                rules,
            );
        }
        if let Some(ring) = ring {
            attach_control_ring(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                &mut self.map.overlay_grid,
                &mut self.map.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                ring,
                rules,
                Some(&self.houses),
            );
        }
    }
}

/// Installed Ares capture10045C03..10045C1C clears permanent control
/// and UnInit's the ring after any controller's FreeUnit has finished.
pub(crate) fn clear_permanent_control_and_ring(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let ring = substrate.entities.get_mut(id).and_then(|object| {
        object.seldom.mind_control.permanent = false;
        object.seldom.mind_control.ring_anim.take()
    });
    if let Some(ring) = ring {
        destroy_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            ring,
            rules,
        );
    }
}

impl Simulation {
    /// The MindControl arm of `BulletClass::DetonateAtCoord` (`0x0046920B..
    /// 0x0046933E`): no firer or no manager ends it; otherwise the firer's
    /// manager captures the bullet's own target (a cell or none fails), and a
    /// success plays `YuriMindControlSound=` at the target when the firer's
    /// house or the target's house before the capture passes
    /// `HouseClass::IsHumanPlayer @ 0x0050B6F0` (the local player in skirmish;
    /// the app resolves it from the two houses on the event).
    /// An alive Object target raises attached-object events 6 and 44 before
    /// the capture attempt (`0x0046929D`/`0x004692B8`). Their synchronous
    /// actions can change the Tag, bullet source/target and capture admission.
    pub(crate) fn mind_control_detonation(
        &mut self,
        detonation: ProjectileDetonation,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let initial = self.projectiles.current_detonation(detonation);
        let Some(firer) = self.substrate.entities.get(initial.source_id) else {
            return;
        };
        if firer.capture_manager().is_none() {
            return;
        }
        // 469249 casts to Object, not Techno. Terrain can raise the events
        // even though CaptureUnit's later Techno cast rejects it.
        let (actor, target_owner) = match initial.target {
            ProjectileTarget::Entity(id) => self
                .substrate
                .entities
                .get_with_status(id)
                .map_or((None, None), |(target, status)| {
                    (Some((id, status.is_object_alive())), Some(target.owner()))
                }),
            ProjectileTarget::Terrain(id) => (
                self.terrain_objects
                    .objects()
                    .get(&id)
                    .map(|target| (id, target.object_alive())),
                None,
            ),
            ProjectileTarget::Cell { .. }
            | ProjectileTarget::DummyCell
            | ProjectileTarget::None => (None, None),
        };
        // 46927A reads Object+90, not HP. EDI retains this original actor;
        // neither a changed bullet target nor an Alive reread replaces it.
        if let Some((actor, true)) = actor {
            let mut context =
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
            if self.dispatch_object_tag_event(
                actor,
                6,
                Some(actor),
                Some(initial.source_id),
                context.reborrow(),
            ) {
                // 4692A2 rereads Bullet+B0 after event 6. PointerExpired
                // may have cleared it; the dispatcher also rereads the Tag.
                let current = self.projectiles.current_detonation(detonation);
                self.dispatch_object_tag_event(
                    actor,
                    44,
                    Some(actor),
                    (current.source_id != crate::sim::combat::RAD_NO_ATTACKER)
                        .then_some(current.source_id),
                    context,
                );
            }
        }
        // 4692BD..4692D0 rereads source, target and the source's manager.
        // CaptureUnit owns all Techno admission; no HP/Alive filter belongs
        // here. A non-Techno target fails its cast before CanCapture.
        let current = self.projectiles.current_detonation(detonation);
        let ProjectileTarget::Entity(target_id) = current.target else {
            return;
        };
        // Phobos `BulletClass_Detonate` uses
        // `pWHExt->MindControl_Anim.Get(ControlledAnimationType)`.
        #[cfg(feature = "phobos")]
        let ring_anim = self
            .interner
            .warhead_type(current.payload.warhead, rules)
            .and_then(|warhead| warhead.mind_control_anim.as_deref());
        #[cfg(not(feature = "phobos"))]
        let ring_anim: Option<&str> = None;
        // Phobos `BulletClass_Logics_ApplyMindControl` (hook 0x4692BD):
        // `pWHExt->MindControl_ThreatDelay.Get(global)`.
        let threat_delay = if rules.phobos() {
            self.interner
                .warhead_type(current.payload.warhead, rules)
                .and_then(|warhead| warhead.mind_control_threat_delay())
                .unwrap_or(rules.mind_control.mind_control_threat_delay)
        } else {
            0
        };
        if !self.capture_unit_with_ring(
            current.source_id,
            target_id,
            ring_anim,
            threat_delay,
            rules,
            registry,
            frame_effects,
        ) {
            return;
        }
        let Some(sound) = rules.mind_control.mind_control_sound.as_deref() else {
            return;
        };
        // 4692F0 rereads the bullet source after CaptureUnit's callbacks.
        // The target-house candidate was saved before either Tag call;
        // 46930D still takes Location from the original Object in EDI.
        let current = self.projectiles.current_detonation(detonation);
        let Some(firer_owner) = self
            .substrate
            .entities
            .get(current.source_id)
            .map(GameEntity::owner)
        else {
            return;
        };
        let location = match initial.target {
            ProjectileTarget::Entity(id) => {
                self.substrate
                    .entities
                    .get_with_status(id)
                    .map(|(target, status)| {
                        let location = crate::sim::movement::ground_pose::object_location(
                            target,
                            status.on_bridge(),
                            self.map.resolved_terrain.as_ref(),
                        );
                        AnimWorldCoord {
                            x: location.x,
                            y: location.y,
                            z: location.z,
                        }
                    })
            }
            ProjectileTarget::Terrain(id) => {
                self.terrain_objects.objects().get(&id).map(|target| {
                    let location = target.world_coord();
                    AnimWorldCoord {
                        x: location.x,
                        y: location.y,
                        z: location.z,
                    }
                })
            }
            ProjectileTarget::Cell { .. }
            | ProjectileTarget::DummyCell
            | ProjectileTarget::None => None,
        };
        let Some(location) = location else {
            return;
        };
        let (rx, ry, sub_x, sub_y, _) = location.to_cell_sub_z();
        self.sound_events.emit(SimSoundEvent::TacticalVocAt {
            sound_id: rules.sound_name(sound),
            audible_to: [firer_owner, target_owner.unwrap_or(firer_owner)],
            rx,
            ry,
            sub_x,
            sub_y,
            world_z_leptons: location.z,
        });
    }
}

/// Gate `0x00471E55..0x00471E9F`, then `vt+0x3D0` at471EA5: unless a Simple Deployer
/// is deploying (Unload) or the object is Selling or under Construction,
/// the captive's orders reset to Guard ([`Simulation::reset_orders_to_guard`]).
fn reset_captured_orders(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    target_id: u64,
    rules: &RuleSet,
) {
    let Some((target, target_hot)) = entities.get_with_hot(target_id) else {
        return;
    };
    let target_mission = target_hot.mission();
    let simple_deployer_unloading = target.category() == EntityCategory::Unit
        && target_mission.current().known() == Some(MissionType::Unload)
        && interner
            .object_type(target.type_ref(), rules)
            .is_some_and(|object| object.is_simple_deployer);
    if simple_deployer_unloading || target_mission.is_constructing_or_selling() {
        return;
    }
    // Left for the world caller ([`CallFollowUp::GuardOrders`]), which
    // makes it when its call returns.
    call_follow_ups.push(CallFollowUp::GuardOrders { id: target_id });
}

/// The ring (`0x00471EB8..0x00471F6D`): `ControlledAnimationType=` at the
/// victim's GetCoords (`vt+0x48`, the foundation centre for a building)
/// raised by its type's `MindControlRingOffset=`, or for a building by
/// its `Height=` in levels (`BuildingType+0xEF4 * [0x0089E178]`, 104 once
/// the file's static initializer `0x00471610` has run:
/// `tools/spatial_oracle/capture_ring_height.py`), attached to the victim.
/// MindControlArea builds its `PermaControlledAnimationType=` ring the
/// same way (`0x0053B2A9..0x0053B31C`), never for a building.
/// Vertical offset of a mind-control ring above its owner's center coordinate:
/// buildings use `Height * GROUND_LEVEL_HEIGHT_LEPTONS` (defaulting to 2 levels
/// when no art section exists); mobile units use `MindControlRingOffset=`.
pub(crate) fn mind_control_ring_z_offset(
    target: &crate::sim::game_entity::GameEntity,
    interner: &StringInterner,
    rules: &RuleSet,
) -> Option<i32> {
    let object = interner.object_type(target.type_ref(), rules)?;
    Some(if target.category() == EntityCategory::Structure {
        let height = rules
            .art()
            .get(&object.image)
            .or_else(|| rules.art().get(&object.id))
            .map_or(2, |art| art.height);
        height.wrapping_mul(crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS)
    } else {
        object.mind_control_ring_offset
    })
}

fn attach_control_ring(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    target_id: u64,
    anim_name: &str,
    rules: &RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let Some(target) = substrate.entities.get(target_id) else {
        return;
    };
    let building = target.category() == EntityCategory::Structure;
    let Some(offset) = mind_control_ring_z_offset(target, interner, rules) else {
        return;
    };
    let Some(centre) = anim_owner_coords(
        &substrate.entities,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        target_id,
    ) else {
        return;
    };
    let coord = AnimWorldCoord {
        x: centre.x,
        y: centre.y,
        z: centre.z.wrapping_add(offset),
    };
    let type_id = interner.intern(anim_name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: RING_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        owner: Some(target_id),
        ..crate::sim::components::AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    let anim_id = match spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
        houses,
    ) {
        Ok(anim_id) => anim_id,
        Err(error) => {
            log::debug!("capture ring [{anim_name}] did not construct: {error}");
            return;
        }
    };
    if let Some(target) = substrate.entities.get_mut(target_id) {
        target.seldom.mind_control.ring_anim = Some(anim_id);
    }
    if building {
        substrate.set_anim_z_adjust(anim_id, BUILDING_RING_Z_ADJUST);
    }
}

/// Unit UpdateDisguise's attached-ring tail746A9C..746B19. Read the
/// capture owner's existing +2C8 link and the shared House50B6F0 predicate;
/// neither allocation nor controller/owner identity changes here.
/// In a network game House50B6F0 is each client's own PlayerPtr test, so
/// a disguised unit's ring is hidden per viewer: only its owner sees it.
pub(crate) fn update_disguise_ring_visibility(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(ring) = entity.seldom.mind_control.ring_anim else {
        return;
    };
    let owner = entity.owner();
    let disguised = entity.active_disguise().is_some();
    if disguised && session.execution_topology().is_lockstep() {
        substrate.set_anim_viewer_hidden(ring, vec![(owner, false)], true);
        return;
    }
    let hidden = disguised && !house_is_human_player(session, houses, owner);
    substrate.set_anim_hidden(ring, hidden);
}

impl Simulation {
    /// game.exe's `CaptureManagerClass::Capture @ 0x00467FF0` (RA2 Mode):
    /// the slot's victim goes back first, whatever follows. A Techno of
    /// another house, not `ImmuneToPsionics=`, not controlled and not
    /// Iron-Curtained (`vt+0x32C`) changes to the controller's house
    /// (announce 1); a Foot leaves its team (`0x006B8FB0`), every captured
    /// Techno takes [`crate::sim::mission::retask::queue_guard_orders`] (mission 5), and a Temporal
    /// it holds lets go. No
    /// DecideUnitFate (no draw, no AICapture), no ring, none of gamemd's
    /// Selling, Construction or bunker gates.
    fn ra2_capture_unit(
        &mut self,
        controller_id: u64,
        target_id: u64,
        threat_frame: Option<i32>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(manager) = self.substrate.capture_manager(controller_id) else {
            return false;
        };
        let released: Vec<_> = manager.victims().rev().collect();
        for victim in released {
            self.free_unit(controller_id, victim, rules, registry, frame_effects);
        }
        let Some(controller_owner) = self
            .substrate
            .entities
            .get(controller_id)
            .map(GameEntity::owner)
        else {
            return false;
        };
        let Some(target) = self.substrate.entities.get(target_id) else {
            return false;
        };
        let Some(target_obj) = self.object_type(target.type_ref(), rules) else {
            return false;
        };
        let original_owner = target.owner();
        if !ra2_can_capture_victim(
            controller_owner,
            target,
            target_obj,
            self.session.binary_frame(),
        ) {
            return false;
        }
        let foot = target.category() != EntityCategory::Structure;
        announce_controlled_building(
            &self.substrate.entities,
            &mut self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            target_id,
            controller_owner,
            rules,
        );
        self.change_owner_by_mind_control(
            target_id,
            controller_owner,
            rules,
            registry,
            frame_effects,
        );
        if let Some(controller) = self.substrate.entities.get_mut(controller_id) {
            // A node's victim is a name the pointer-expiry index reads.
            let _ = controller.note_names();
        }
        let node = ControlNode {
            victim: target_id,
            original_owner,
            line_timer: crate::sim::timer::CdTimer::started(
                self.session.binary_frame() as i32,
                rules.mind_control.attack_line_frames,
            ),
        };
        if self
            .substrate
            .update_capture_manager(controller_id, |manager| manager.nodes.push(node))
            .is_some()
            && let Some(target) = self.substrate.entities.get_mut(target_id)
        {
            target.seldom.mind_control.controller = Some(controller_id);
            target.seldom.mind_control.controlled_threat_frame = threat_frame.unwrap_or(0);
        }
        if foot {
            crate::sim::teams::leave_team(
                self.object_placement_scope.depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut *self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                target_id,
                false,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        queue_guard_orders(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &self.trigger_runtime,
            target_id,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            target_id,
            rules.refreshes_temporal_factories(),
        );
        true
    }

    /// `CaptureManagerClass::FreeUnit @ 0x00471FF0`: every node of `victim`,
    /// newest first. Returns false for a missing controller or manager.
    /// game.exe's release (`0x004681E0`, RA2 Mode) only clears the victim's
    /// controller and gives it back to its house (announce 1): no ring, no
    /// MindClearedSound, no DecideUnitFate.
    pub fn free_unit(
        &mut self,
        controller_id: u64,
        victim_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(manager) = self
            .substrate
            .entities
            .get(controller_id)
            .and_then(|controller| controller.capture_manager())
        else {
            return false;
        };
        let matches: Vec<(usize, InternedId)> = manager
            .nodes
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, node)| node.victim == victim_id)
            .map(|(index, node)| (index, node.original_owner))
            .collect();
        let controller_owner = self
            .substrate
            .entities
            .get(controller_id)
            .map(|controller| controller.owner());
        for (index, original_owner) in matches {
            if rules.ra2() {
                if let Some(victim) = self.substrate.entities.get_mut(victim_id) {
                    victim.seldom.mind_control.controller = None;
                    victim.seldom.mind_control.controlled_threat_frame = 0;
                }
                announce_controlled_building(
                    &self.substrate.entities,
                    &mut self.interner,
                    &self.session,
                    &mut self.sound_events,
                    &self.houses,
                    victim_id,
                    original_owner,
                    rules,
                );
                self.change_owner_by_mind_control(
                    victim_id,
                    original_owner,
                    rules,
                    registry,
                    frame_effects,
                );
                self.substrate
                    .update_capture_manager(controller_id, |manager| {
                        if manager
                            .nodes
                            .get(index)
                            .is_some_and(|node| node.victim == victim_id)
                        {
                            manager.nodes.remove(index);
                        }
                    });
                continue;
            }
            // The ring goes (`vt+0xF8` UnInit), then MindClearedSound: the
            // type's own, else the global.
            if let Some(ring) = self
                .substrate
                .entities
                .get_mut(victim_id)
                .and_then(|victim| victim.seldom.mind_control.ring_anim.take())
            {
                destroy_anim(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.building_upgrade_art_names,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.expiry_listeners,
                    &mut self.map.resolved_terrain,
                    &self.map.shared_cell_dummy,
                    &mut self.map.overlay_grid,
                    &mut self.map.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    ring,
                    rules,
                );
            }
            if let Some(victim) = self.substrate.entities.get(victim_id) {
                let sound = self
                    .object_type(victim.type_ref(), rules)
                    .and_then(|object| object.mind_cleared_sound.as_deref())
                    .or(rules.mind_control.mind_cleared_sound.as_deref());
                if let Some(sound) = sound {
                    // NPATCH (NPExt bug-fix changelog item 70, issue #2984):
                    // the removal sound is audible only to the two involved
                    // parties, the controller and the original owner the
                    // victim returns to. Native plays it through a plain
                    // `VocClass::PlayAt`, so every player heard it.
                    let audience = controller_owner
                        .filter(|_| rules.npatch_fixes())
                        .map(|controller| [controller, original_owner]);
                    let event = match audience {
                        Some(houses) => SimSoundEvent::tactical_voc_at(
                            rules.sound_name(sound),
                            houses,
                            &victim.position,
                        ),
                        None => SimSoundEvent::voc_at_for(
                            rules.sound_name(sound),
                            None,
                            &victim.position,
                        ),
                    };
                    self.sound_events.emit(event);
                }
            }
            // 0x004720D5..0x004720DA: ChangeOwner(original house, 1).
            announce_controlled_building(
                &self.substrate.entities,
                &mut self.interner,
                &self.session,
                &mut self.sound_events,
                &self.houses,
                victim_id,
                original_owner,
                rules,
            );
            self.change_owner_by_mind_control(
                victim_id,
                original_owner,
                rules,
                registry,
                frame_effects,
            );
            // DecideUnitFate runs while `+0x2C0` still names the controller.
            decide_unit_fate(
                self.playfield_bounds(),
                &mut self.substrate,
                &self.interner,
                &self.type_tech_levels,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut *self.team_script_vm,
                &mut self.houses,
                &self.map,
                &mut self.power_states,
                &self.ares_firestorm,
                &self.ares_tunnels,
                &mut self.trigger_runtime,
                &self.ext_modules,
                controller_id,
                victim_id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            if let Some(victim) = self.substrate.entities.get_mut(victim_id) {
                victim.seldom.mind_control.controller = None;
                victim.seldom.mind_control.controlled_threat_frame = 0;
            }
            self.substrate
                .update_capture_manager(controller_id, |manager| {
                    if index < manager.nodes.len() {
                        manager.nodes.remove(index);
                    }
                });
        }
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn free_all_captures_for_test(
        &mut self,
        controller_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.free_all_captures(controller_id, rules, registry, frame_effects)
    }

    /// `CaptureManagerClass::FreeAll @ 0x00472140`: every victim, newest node
    /// first.
    pub(crate) fn free_all_captures(
        &mut self,
        controller_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let victims: Vec<u64> = self
            .substrate
            .entities
            .get(controller_id)
            .and_then(|controller| controller.capture_manager())
            .map(|manager| manager.victims().rev().collect())
            .unwrap_or_default();
        for victim in victims {
            self.free_unit(controller_id, victim, rules, registry, frame_effects);
        }
    }
}

/// `CaptureManagerClass::DecideUnitFate @ 0x004723B0`, called with the
/// unit's house already changed (to the controller's on capture, back to
/// the original on release). The unit first leaves its team
/// (`0x004723DF`). A controller in a team whose TeamType sets
/// `MindControlDecision=` decides by it instead of the roll, which is
/// still drawn (`0x00472586..0x004725A9`). "Add To Team" puts a unit that
/// did not change house on this call into the controller's team
/// (constrained `Add_Member @ 0x006EA4F0`), else it hunts; "Put in Bio
/// Reactor" sends it to the house's nearest absorber that takes it
/// (`sim::building_entry`), else it hunts. "Put in Grinder" shares
/// that module's Foot seek and also hunts only when no Grinder is found.
///
/// The idle entry the team leave leaves (`0x004723DF`) applies before the
/// rest ([`decide_unit_fate_tail`]), which reads the unit's team
/// and mission: when there is one, the rest waits behind it as
/// [`CallFollowUp::FateTail`](crate::sim::world::CallFollowUp::FateTail).
/// The notes are left for the caller, which applies them right after
/// the call.
fn decide_unit_fate(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &mut dyn TeamRoster,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &mut TriggerRuntime,
    ext_modules: &ExtModules,
    controller_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    let Some(unit) = substrate.entities.get(unit_id) else {
        return;
    };
    if unit.category() != EntityCategory::Structure {
        let left = substrate.call_follow_ups.len();
        crate::sim::teams::leave_team(
            object_placement_scope.depth(),
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            session,
            &mut *teams,
            &*houses,
            &mut *triggers,
            unit_id,
            false,
        );
        if substrate.call_follow_ups.len() > left {
            substrate
                .call_follow_ups
                .push(crate::sim::world::CallFollowUp::FateTail {
                    controller: controller_id,
                    unit: unit_id,
                });
            return;
        }
    }
    decide_unit_fate_tail(
        playfield_bounds,
        substrate,
        interner,
        type_tech_levels,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        teams,
        houses,
        map,
        power_states,
        ares_firestorm,
        ares_tunnels,
        triggers,
        ext_modules,
        controller_id,
        unit_id,
        rules,
    );
}

impl Simulation {
    /// The applier's call of [`decide_unit_fate_tail`]
    /// ([`CallFollowUp::FateTail`](crate::sim::world::CallFollowUp::FateTail)),
    /// out of line: its owners would widen the applier's frame, which the
    /// 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn decide_unit_fate_tail(
        &mut self,
        controller_id: u64,
        unit_id: u64,
        rules: &RuleSet,
    ) {
        decide_unit_fate_tail(
            self.playfield_bounds(),
            &mut self.substrate,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut *self.team_script_vm,
            &mut self.houses,
            &self.map,
            &mut self.power_states,
            &self.ares_firestorm,
            &self.ares_tunnels,
            &mut self.trigger_runtime,
            &self.ext_modules,
            controller_id,
            unit_id,
            rules,
        );
    }
}

/// The rest of `CaptureManagerClass::DecideUnitFate` after the unit left
/// its team (`0x004723E4..0x0047263C`): run by
/// [`decide_unit_fate`], or behind the leave's idle entry as
/// [`CallFollowUp::FateTail`](crate::sim::world::CallFollowUp::FateTail).
/// Its notes are left for the caller; each fate's notes are its last act.
///
/// Sim-scale deviation (notes wait for the world caller): an OpenTopped
/// unit's riders drop their targets (`0x00472405`, each passenger's
/// `Assign_Target(NULL)` through `0x00710550`) after the roll
/// (`0x004724E3`) and the fate's own writes, not before them. The clears
/// draw nothing (Infantry `0x0051B1F0` asks `Do_Action` for no draw;
/// `0x006FCDB0` has none) and write only the riders, which the rest
/// (`0x00472414..0x0047263C`) never reads. A Wasm module's target hook
/// runs after the roll too.
pub(crate) fn decide_unit_fate_tail(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    teams: &mut dyn TeamRoster,
    houses: &mut Houses,
    map: &WorldMap,
    power_states: &mut PowerStates,
    ares_firestorm: &FirestormHouses,
    ares_tunnels: &AresTunnels,
    triggers: &mut TriggerRuntime,
    ext_modules: &ExtModules,
    controller_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    // 0x004723E4..0x004723F3: a unit holding a Temporal target lets go.
    Simulation::temporal_release_if_warping(
        &mut *substrate,
        &mut *houses,
        &mut *power_states,
        unit_id,
        rules.refreshes_temporal_factories(),
    );
    let Some(unit) = substrate.entities.get(unit_id) else {
        return;
    };
    let unit_is_foot = unit.category() != EntityCategory::Structure;
    let Some(object) = interner.object_type(unit.type_ref(), rules) else {
        return;
    };
    let strength = object.strength;
    // 0x00472405: an OpenTopped unit's passengers drop their targets
    // (`0x00710550(unit, 0)`).
    open_topped_passengers_take_target(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        &*houses,
        map,
        unit_id,
        None,
        rules,
    );
    let Some((unit, unit_core)) = substrate.entities.get_with_core(unit_id) else {
        return;
    };
    let (unit_owner, health) = (unit.owner(), unit_core.health());
    // 0x0047242A: an object of a human house keeps its orders; no draw.
    if houses.get(&unit_owner).is_none_or(|house| house.is_human()) {
        return;
    }
    // Ares 3.0 CaptureManagerClass_DecideUnitFate_BuildingFate
    // (1005C680, hook 0x47243F): a building queues Guard, with no roll;
    // the other fates do nothing for a building.
    if rules.ares_form() && !unit_is_foot {
        let now = session.binary_frame();
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            &mut substrate.miners,
            interner,
            &*houses,
            map.resolved_terrain.as_ref(),
            session.binary_frame(),
            unit_id,
            MissionId::from_known(MissionType::Guard),
            0,
            now,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        return;
    }
    let Some(controller_owner) = substrate.entities.get(controller_id).map(GameEntity::owner)
    else {
        return;
    };
    // 0x00472414..0x0047242C: whether this call changed the unit's house.
    let changed_house = unit_owner != controller_owner;
    let reason = capture_reason(
        &*houses,
        &*power_states,
        controller_owner,
        health,
        strength,
        rules,
    );
    // 0x004724E3: `RandomRanged(1, 100)` on the Scenario stream.
    let roll = rng.next_range_i32_inclusive(1, 100);
    // A house whose `Forces` a Wasm module claims (RFC 0001 6i) keeps
    // the unit's orders, as a human's does; the roll is still drawn so
    // the Scenario stream does not move.
    if module_claims(
        &*houses,
        ext_modules,
        unit_owner,
        vera20k_wasm_ext_abi::DOMAIN_FORCES,
    ) {
        return;
    }
    let Some(choice) = capture_decision(rules.mind_control.ai_capture_table(reason), roll) else {
        return;
    };
    let mut choice = i32::from(choice);
    let controller_team = teams.team_of(controller_id);
    if let Some(decision) = controller_team
        .and_then(|team_id| teams.mind_control_decision(team_id))
        .filter(|&decision| decision != 0)
    {
        choice = decision;
    }
    // 5 "Do Nothing" keeps orders.
    if choice == 5 {
        return;
    }
    if choice == 1
        && !changed_house
        && unit_is_foot
        && let Some(team_id) = controller_team
        && teams.team_add_member(
            playfield_bounds,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &mut substrate.entities,
            &mut substrate.slave_managers,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            interner,
            type_tech_levels,
            terrain_objects,
            session,
            debug_tools,
            object_placement_scope,
            fog,
            alliances,
            &*houses,
            map,
            ares_firestorm,
            &mut *triggers,
            team_id,
            unit_id,
            true,
            rules,
        )
    {
        return;
    }
    // 47260E..47261D ->4725E5: preserve PutInGrinder's Eaten and
    // destination on success; only a failed seek falls through to Hunt.
    if choice == 2 && unit_is_foot {
        let found = foot_enter_grinder(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            &*houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            unit_id,
            rules,
        );
        if found {
            return;
        }
    }
    // `0x0047261F..0x0047262E` -> `0x004725E5`: 3 "Put in Bio Reactor"
    // keeps the seek's orders when it found one (a building's vt+0x340
    // is the `0x00459E00` stub, false); otherwise the unit hunts.
    let entered = choice == 3
        && unit_is_foot
        && foot_enter_bio_reactor(
            &mut *substrate,
            interner,
            terrain_objects,
            session,
            alliances,
            &mut *lifecycle_test_events,
            &*houses,
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            ares_tunnels,
            unit_id,
            rules,
        );
    if entered {
        return;
    }
    let now = session.binary_frame();
    let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        &*houses,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        unit_id,
        MissionId::from_known(MissionType::Hunt),
        0,
        now,
        &readiness,
    );
}

/// DecideUnitFate's reason (`0x00472438..0x004724D5`), read from the
/// CONTROLLER's house, on release too: money below
/// `AICaptureLowMoneyMark=`, then a power ratio (`GetPowerRatio
/// @ 0x004FCE30`) below one, then the unit's Health/Strength below
/// `AICaptureWoundedMark=`.
fn capture_reason(
    houses: &Houses,
    power_states: &PowerStates,
    controller_owner: InternedId,
    health: crate::sim::combat::Health,
    strength: i32,
    rules: &RuleSet,
) -> CaptureReason {
    let mind_control = &rules.mind_control;
    if crate::sim::credit_income::available_money(houses, controller_owner)
        < mind_control.ai_capture_low_money_mark
    {
        return CaptureReason::LowMoney;
    }
    // A house without a power state has produced 0 of 0 drained: ratio 1.
    if power_states
        .get(&controller_owner)
        .is_some_and(|power| !power.has_full_power())
    {
        return CaptureReason::LowPower;
    }
    // `FILD Health; FSTP float; FILD Strength; FDIVR float; FCOMP mark;
    // TEST AH,1` (`0x00472497..0x004724C3`): GetHealthRatio's PC53/chop
    // quotient (Health passes through a float store, exact up to 2^24),
    // and C0 is set for less OR unordered, so 0/0 is wounded and x/0
    // (+inf) is not.
    use crate::util::native_x87::MaskedX87Ordering;
    match health.compare_ratio(strength, f64::from(mind_control.ai_capture_wounded_mark)) {
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => CaptureReason::Wounded,
        MaskedX87Ordering::Equal | MaskedX87Ordering::Greater => CaptureReason::Normal,
    }
}

/// What `CaptureManagerClass::Update @ 0x00471A50` decided before its
/// overload hit on the controller (`0x00471B04`), for
/// [`capture_overload_aftermath`] after the hit.
#[derive(Debug, Clone, Copy)]
pub(crate) struct OverloadHit {
    /// The `C4Warhead=` hit, which the world caller commits
    /// (`commit_direct_damage_receiver`).
    pub(crate) event: crate::sim::combat::EntityDamageEvent,
    /// The overload voice has played in this episode.
    sound_played: bool,
    /// The `Overload*=` row.
    index: usize,
    /// The controller's Location, read before the hit.
    position: crate::sim::components::Position,
}

/// `CaptureManagerClass::Update @ 0x00471A50`, the Mastermind overload, up to
/// its hit on the controller (`0x00471B04`), from `TechnoClass::AI_Update`
/// (`0x006FA730`, after mission, targeting, the bomb fuse and SlaveManager,
/// and before the IsAlive gate at `0x006FA735`). Only an infinite manager
/// overloads. The captive count picks the `Overload*=` row; a damaging row
/// answers its `C4Warhead=` hit on the controller. Its world caller
/// (`update_attached_managers`) commits the hit
/// (`commit_direct_damage_receiver`), then
/// [`capture_overload_aftermath`] plays the overload voice once
/// per episode and throws five spark systems.
#[must_use = "commit_direct_damage_receiver the event, then capture_overload_aftermath"]
pub(crate) fn capture_overload_hit(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    controller_id: u64,
    rules: &RuleSet,
) -> Option<OverloadHit> {
    let table = &rules.mind_control;
    // Only an infinite manager overloads; checking it before the
    // effective-count lookup keeps finite managers off the size scan.
    let infinite = substrate
        .entities
        .get(controller_id)
        .and_then(|controller| controller.capture_manager())
        .map(|manager| manager.infinite)?;
    if !infinite {
        return None;
    }
    // Phobos `GetControlledCount`: size-aware when IgnoreSize=false.
    let effective_count =
        capture_effective_count(&substrate.entities, interner, controller_id, rules);
    let position = substrate
        .entities
        .get(controller_id)
        .map(|entity| entity.position)?;
    let (damage, sound_played, index) = substrate
        .update_capture_manager(controller_id, |manager| {
            // `0x00471A64..0x00471A6C`: this precedes the overload-check
            // countdown's early return, so the pip also expires on quiet visits.
            if manager.overload_pip_countdown > 0 {
                manager.overload_pip_countdown -= 1;
            }
            if manager.overload_countdown > 0 {
                manager.overload_countdown -= 1;
                return None;
            }
            // `0x00471A82..0x00471AB1` reads `OverloadCount[0]` unguarded; stock
            // authors the table.
            let Some(&first) = table.overload_count.first() else {
                return None;
            };
            let count = effective_count.unwrap_or_else(|| manager.count());
            let mut index = 0;
            if count > first {
                while index + 1 < table.overload_count.len() {
                    index += 1;
                    if count <= table.overload_count[index] {
                        break;
                    }
                }
            }
            manager.overload_countdown = table.overload_frames.get(index).copied().unwrap_or(0);
            let damage = table.overload_damage.get(index).copied().unwrap_or(0);
            if damage <= 0 {
                // `0x00471C83`: leaving overload re-arms the voice.
                manager.overload_sound_played = false;
                return None;
            }
            // `0x00471ADF`: store ten before ReceiveDamage, including a fatal
            // receiver. Non-damaging rows leave the earlier decrement intact.
            manager.overload_pip_countdown = 10;
            Some((damage, manager.overload_sound_played, index))
        })
        .flatten()?;
    // 0x00471B04: `ReceiveDamage(&damage, 0, C4Warhead, NULL, 0, 0, NULL)`.
    let warhead = interner.intern(&rules.bridge_warheads.c4_name);
    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
        controller_id,
        damage,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        warhead,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    Some(OverloadHit {
        event,
        sound_played,
        index,
        position,
    })
}

/// `CaptureManagerClass::Update @ 0x00471A50` after its overload hit on
/// the controller (`0x00471B04`), which the world caller
/// (`update_attached_managers`) commits between [`capture_overload_hit`]
/// and this: the overload voice once per episode, five spark systems and
/// a surviving controller's sideways rock, at the Location read before
/// the hit.
pub(crate) fn capture_overload_aftermath(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    map: &WorldMap,
    alpha_shapes: &mut AlphaShapes,
    controller_id: u64,
    hit: OverloadHit,
    rules: &RuleSet,
) {
    let OverloadHit {
        sound_played,
        index,
        position,
        ..
    } = hit;
    let location = crate::sim::movement::ground_pose::position_world_coord(&position);
    if !sound_played {
        if let Some(sound) = rules.mind_control.overload_sound.as_deref() {
            sounds.emit(SimSoundEvent::voc_at(rules.sound_name(sound), &position));
        }
        substrate.update_capture_manager(controller_id, |manager| {
            manager.overload_sound_played = true;
        });
    }
    // 0x00471B48..0x00471C23: five `DefaultSparkSystem=` systems, each at
    // the controller's Location offset by (second draw, first draw, +100).
    let spark_type = rules
        .combat_damage
        .default_spark_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name));
    for _ in 0..5 {
        let dy = rng.next_range_i32_inclusive(-200, 200);
        let dx = rng.next_range_i32_inclusive(-200, 200);
        if let Some(system_type) = spark_type {
            spawn_particle_system(
                substrate,
                interner,
                terrain_objects,
                native_unique_ids_slot,
                lifecycle_test_events,
                projectiles,
                waves,
                map.resolved_terrain.as_ref(),
                map.smudge_grid.as_ref(),
                alpha_shapes,
                system_type,
                glam::IVec3::new(
                    location.x.wrapping_add(dx),
                    location.y.wrapping_add(dy),
                    location.z.wrapping_add(100),
                ),
                None,
                None,
                glam::IVec3::ZERO,
                None,
                rules,
            );
        }
    }
    // 0x00471C29..0x00471C78: after the receiver and all five full Spark
    // constructors, a surviving controller above row zero replaces its
    // sideways angular rate. These are original MOV binary32 literals,
    // with FCHS for draws below 50, not an ApplyRocker impulse. The common
    // Techno rocking slot already ran, so integration waits for its next
    // visit; preserve both angles and the forward rate here.
    let alive = substrate.entities.is_object_alive(controller_id);
    if index > 0 && alive {
        let lean_left = rng.next_range_i32_inclusive(0, 100) < 50;
        let magnitude = if index == 1 { 0x3c75_c28f } else { 0x3cf5_c28f };
        let velocity = crate::util::native_x87::NativeF32Bits::from_bits(
            magnitude | if lean_left { 0x8000_0000 } else { 0 },
        );
        substrate
            .entities
            .get_mut(controller_id)
            .expect("live overload controller remains represented")
            .rocking_mut()
            .set_vel_sideways_native(velocity);
    }
}

/// `CaptureManagerClass::Update @ 0x00471A50` whole, as its production world
/// caller (`update_attached_managers`, `world::techno_ai::common_body`) runs
/// it: [`capture_overload_hit`], the hit's commit, then
/// [`capture_overload_aftermath`].
#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    pub(crate) fn capture_manager_update(
        &mut self,
        controller_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if let Some(hit) = capture_overload_hit(
            &mut self.substrate,
            &mut self.interner,
            controller_id,
            rules,
        ) {
            self.commit_direct_damage_receiver(rules, overlay_registry, hit.event, frame_effects);
            capture_overload_aftermath(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &self.map,
                &mut self.alpha_shapes,
                controller_id,
                hit,
                rules,
            );
        }
    }
}

/// The choice walk of DecideUnitFate (`0x004724FD..0x00472537`): the running
/// sum of the table's weights until it reaches the roll. `None` when the
/// table runs out first (or at choice 6), which returns without an order.
fn capture_decision(table: &[i32], roll: i32) -> Option<u8> {
    let mut choice = 0_u8;
    let mut sum = 0_i32;
    for &weight in table {
        if choice == 6 {
            return None;
        }
        choice += 1;
        sum = sum.wrapping_add(weight);
        if roll <= sum {
            return Some(choice);
        }
    }
    None
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "capture_manager_tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
impl MindControlLink {
    pub fn set_controller_for_test(&mut self, controller: Option<u64>) {
        self.controller = controller;
    }
}
