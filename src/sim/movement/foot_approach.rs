//! Foot4D5690, reached through Unit7414E0 by a unit's Approach (Attack, Hunt,
//! AreaGuard, Rescue, and TechnoClass::AI's reach block at `0x006FAB74`), and
//! through Infantry522340 by an infantryman's
//! ([`Simulation::approach_target`]), whatever their locomotor. Native execution:
//! tools/spatial_oracle/fv_cell_attack. The shared range,
//! Cell admission, zone-cost, target and destination owners retain their work.
//!
//! The head of `UnitClass::Approach_Target @ 0x007414E0` lives here too: its
//! computer and OmniCrusher crush arms ([`ApproachCrush`]) and its
//! BalloonHover arm, ahead of the Foot body.

use super::foot_path::{chebyshev, coord_cell};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::bomb::BombList;
use crate::sim::cell_kernel::cell_center;
use crate::sim::cell_rect;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld;
use crate::sim::combat::{self, TargetKind, in_range};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::{EntitySlot, EntityStore};
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::bump_crush::{CrushTarget, object_is_crushable_by};
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path::estimate_zone_cost;
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::movement::walk_head::foot_force_immediate_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ThreatPrecheckMemo;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::map_size_diamond;
use crate::sim::world::owner_is_human;
use crate::util::direction::cell_delta_unchecked;
use crate::util::direction_tables::facing16_between;
use crate::util::lookup_hash::LookupMap;
use crate::util::native_trig::facing_step_world_xy;
use crate::util::native_x87::{X87Chop53, distance_3d_leptons, sqrt_approx_f32};

const OFFSETS: [i16; 25] = [
    0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6, 8, -8, 16, -16, 24, -24, 32, -32, 48, -48, 64, -64,
]; // original signed table8224DC

/// Key identifying one exact `(owner, spatial_threat_generation, movement_zone,
/// threat_coefficient_bits)` threat-weighted zone precheck table.
type ApproachThreatMemoKey = (
    InternedId,
    u64,
    crate::rules::locomotor_type::MovementZone,
    u64,
);

/// Pass-level cache of [`ThreatPrecheckMemo`] tables reused across
/// `approach_foot_target` calls within one object pass (VERA-only, answers
/// unchanged). Invalidated automatically whenever `ZoneHierarchy::generation()`
/// or `HouseState::spatial_threat_generation()` changes, and cleared at pass end.
#[derive(Debug, Default)]
pub struct ApproachThreatMemoCache {
    hierarchy_generation: (u64, u64),
    entries: LookupMap<ApproachThreatMemoKey, ThreatPrecheckMemo>,
}

impl Clone for ApproachThreatMemoCache {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl ApproachThreatMemoCache {
    const MAX_ENTRIES: usize = 512;

    pub(super) fn path_key(
        houses: &crate::sim::houses::Houses,
        owner: InternedId,
        zone: crate::rules::locomotor_type::MovementZone,
        coefficient: crate::util::native_x87::NativeF64Bits,
    ) -> Option<ApproachThreatMemoKey> {
        crate::sim::pathfinding::zone::is_active_threat_coefficient(coefficient).then(
            || {
                let generation = houses
                    .get(&owner)
                    .map_or(0, |h| h.spatial_threat_generation());
                (owner, generation, zone, coefficient.bits())
            },
        )
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
        self.hierarchy_generation = (0, 0);
    }

    pub(crate) fn memo_for(
        &mut self,
        hierarchy_generation: (u64, u64),
        key: ApproachThreatMemoKey,
    ) -> &ThreatPrecheckMemo {
        debug_assert!(
            crate::sim::pathfinding::zone::is_active_threat_coefficient(
                crate::util::native_x87::NativeF64Bits::from_bits(key.3)
            ),
            "inactive threat coefficient should use ZoneHierarchy::memo directly"
        );
        if self.hierarchy_generation != hierarchy_generation {
            self.entries.clear();
            self.hierarchy_generation = hierarchy_generation;
        }
        if !self.entries.contains_key(&key) && self.entries.len() >= Self::MAX_ENTRIES {
            self.entries.clear();
        }
        self.entries.entry(key).or_default()
    }

    /// Pre-insert empty [`ThreatPrecheckMemo`] slots for `keys` before a
    /// parallel read-only batch so worker threads can share them lock-free
    /// via [`Self::get_prepared`].
    pub(crate) fn prepare_keys(
        &mut self,
        hierarchy_generation: (u64, u64),
        keys: impl IntoIterator<Item = ApproachThreatMemoKey>,
    ) {
        if self.hierarchy_generation != hierarchy_generation {
            self.entries.clear();
            self.hierarchy_generation = hierarchy_generation;
        }
        for key in keys {
            debug_assert!(
                crate::sim::pathfinding::zone::is_active_threat_coefficient(
                    crate::util::native_x87::NativeF64Bits::from_bits(key.3)
                ),
                "inactive threat coefficient should not pollute ApproachThreatMemoCache"
            );
            if !self.entries.contains_key(&key) {
                if self.entries.len() >= Self::MAX_ENTRIES {
                    break;
                }
                self.entries.insert(key, ThreatPrecheckMemo::default());
            }
        }
    }

    /// Borrow a previously prepared [`ThreatPrecheckMemo`] during parallel
    /// read-only planning.
    #[inline]
    pub(crate) fn get_prepared(
        &self,
        hierarchy_generation: (u64, u64),
        key: &ApproachThreatMemoKey,
    ) -> Option<&ThreatPrecheckMemo> {
        if self.hierarchy_generation != hierarchy_generation {
            return None;
        }
        self.entries.get(key)
    }
}

/// Snapshot key proving an actor's, target's, and NavCom's inputs to
/// `approach_foot_target` have not changed since [`ApproachBatch`] answered it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ApproachKey {
    owner: InternedId,
    type_ref: InternedId,
    actor_coord: DriveCoord,
    source_nav: DriveCoord,
    actor_on_bridge: bool,
    actor_in_tube: bool,
    actor_in_playfield: bool,
    active_locomotor: Option<LocomotorKind>,
    is_high_flying: bool,
    lift_target: Option<u64>,
    mission: Option<MissionType>,
    target: TargetKind,
    nav_com: Option<NavTargetRef>,
    nav_queue_empty: bool,
    veterancy_rank: u16,
    weapon_index: i32,
    weapon_range: i32,
    weapon_ptr: usize,
    warhead_ptr: usize,
    drain_active: bool,
    in_bunker: bool,
    in_open_transport: bool,
    passive_acquired: bool,
    house_threat_gen: u64,
    coeff_bits: u64,
    target_coord: Option<DriveCoord>,
    target_on_bridge: bool,
    target_owner: Option<InternedId>,
    target_type_ref: Option<InternedId>,
    target_cloaked: bool,
    nav_coord: Option<DriveCoord>,
}

/// Precomputed outcome of `approach_foot_target` for a `!close_range` Foot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum FootApproachPlan {
    /// Already in range (`can_fire && in_playfield`) or still navigating with
    /// an active `nav_com` (`!is_high_flying`): zero mutations.
    NoOp,
    /// Assign a chosen ring cell (optionally clearing stale `nav_com` first).
    AssignCell {
        clear_nav: bool,
        cell: (i16, i16),
        /// True if any earlier candidate in the ring/neighbor scan failed
        /// specifically due to `raw_occupation` (`IsClearToMoveResult::Occupied`),
        /// in which case any subsequent `raw_occupation` write could vacate it.
        skipped_for_raw_occ: bool,
    },
    /// Ring search exhausted: clear target and assign `fallback` cell (or null).
    Exhausted {
        clear_nav: bool,
        fallback: Option<(u16, u16)>,
    },
}

#[derive(Clone, Copy, Debug)]
struct BatchedApproach {
    key: ApproachKey,
    plan: FootApproachPlan,
}

/// Transient per-pass parallel cache of `approach_foot_target` ring searches
/// (VERA-only, never serialized or hashed; cleared at pass end).
#[derive(Debug, Default)]
pub struct ApproachBatch {
    answers: Vec<(u64, Option<BatchedApproach>)>,
    hierarchy_gen: (u64, u64),
    building_changes: u64,
    overlay_writes: u64,
    terrain_epoch: u64,
    alliance_writes: u64,
    owner_changes: u64,
    raw_occ_writes: u64,
}

impl Clone for ApproachBatch {
    fn clone(&self) -> Self {
        Self::default()
    }
}

impl ApproachBatch {
    pub(crate) fn clear(&mut self) {
        self.answers.clear();
    }

    #[inline]
    pub(crate) fn is_empty(&self) -> bool {
        self.answers.is_empty()
    }
}

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_approach_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "approach_crush_tests.rs"]
mod approach_crush_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "mission_approach_tests.rs"]
mod mission_approach_tests;

/// What the crush arms of `UnitClass::Approach_Target @ 0x007414E0` (vt+0x53C)
/// ask of a Unit and the object it targets. Either arm takes the Target as the
/// destination (`0x0074165F`: SetDestination(Target, 1), vt+0x480, unless
/// no-move) and returns it; the BalloonHover arm sits between them. The arms
/// ask for the distance and crushability, the costly facts, only where their
/// earlier tests pass, as native calls them.
///
/// Native execution: tools/unit_crush_oracle.json `approach` rows, replayed by
/// `approach_crush_tests::approach_crush_matches_native_execution`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ApproachCrush {
    /// `HouseClass::IsControlledByHuman @ 0x0050B730` of the owner.
    pub(crate) controlled_by_human: bool,
    /// The unit holds a NavCom (`+0x5A4`).
    pub(crate) nav_com: bool,
    /// UnitType `Crusher=` (`+0xD28`), or the rank's CRUSHER ability
    /// (`HasWeaponAbility(0x11) @ 0x0070D0D0`).
    pub(crate) crusher: bool,
    /// `[CombatDamage] Crush=` (`Rules+0x1728`).
    pub(crate) reach: i32,
    /// The Target is a Techno (`+0x14 & 1`).
    pub(crate) techno: bool,
    /// The Target is an Object (`+0x14 & 2`).
    pub(crate) object: bool,
    /// UnitType `OmniCrusher=` (`+0xD29`).
    pub(crate) omni: bool,
    /// The owner's IsHuman byte (`+0x1EC`), not IsControlledByHuman.
    pub(crate) is_human: bool,
    /// The Target came from the passive scan (`+0x50C`).
    pub(crate) passive: bool,
}

impl ApproachCrush {
    /// The computer arm (`0x007414E4..0x00741593`): an owner no human
    /// controls, no NavCom, a crusher, and a Techno Target strictly closer
    /// than `Crush=` (`distance`, `ObjectClass::Distance @ 0x005F6360` in
    /// leptons; `JGE` refuses at `0x00741560`) that it can crush
    /// (`crushable`, `ObjectClass::Is_Crushable_By @ 0x005F6CD0`). Its last
    /// test, `AutoCrush=` (`+0xD2D`) or no human control, always passes for
    /// that owner.
    pub(crate) fn computer_arm(
        self,
        distance: impl FnOnce() -> i32,
        crushable: impl FnOnce() -> bool,
    ) -> bool {
        !self.controlled_by_human
            && !self.nav_com
            && self.crusher
            && distance() < self.reach
            && self.techno
            && crushable()
    }

    /// The OmniCrusher arm (`0x00741603..0x0074165D`): any owner, reach and
    /// NavCom, and an Object Target it can crush (`crushable`), unless a
    /// human house (IsHuman) holds that Target from the passive scan.
    pub(crate) fn omni_arm(self, crushable: impl FnOnce() -> bool) -> bool {
        self.omni && !(self.is_human && self.passive) && self.object && crushable()
    }
}

/// The facts [`ApproachCrush`] tests for Unit `id` and the object it
/// targets, with that object; None where neither arm can take the call:
/// another actor, a Cell Target (neither Techno nor Object) or a unit
/// that crushes nothing. Every represented object is a Techno. The arms are
/// `UnitClass::Approach_Target` (`0x007414E0`)'s `0x007414E4..0x0074165D`.
fn approach_crush(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> Option<(ApproachCrush, u64)> {
    let actor = entities.get(id)?;
    let TargetKind::Entity(target) = entities.attack_target_of(id)? else {
        return None;
    };
    if !actor.category().is_unit() || !entities.contains(target) {
        return None;
    }
    let object = interner.object_type(actor.type_ref(), rules)?;
    let crusher = crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), object);
    // Every Approach asks this; most units crush nothing.
    if !crusher && !object.omni_crusher {
        return None;
    }
    let facts = ApproachCrush {
        controlled_by_human: owner_is_human(session, houses, actor.owner()),
        nav_com: actor.navigation.nav_com().is_some(),
        crusher,
        reach: rules.combat_damage.crush,
        techno: true,
        object: true,
        // Ares UnitClass_ApproachTarget_OmniCrusher (Ares.dll 1004BC10,
        // hook 0x741613): `OmniCrusher.Aggressive=no` skips the arm.
        omni: object.omni_crusher
            && (!rules.ares_form() || object.techno_combat().combat().omni_crusher_aggressive()),
        is_human: houses
            .get(&actor.owner())
            .is_some_and(|house| house.is_human()),
        passive: entities
            .passive_scan(id)
            .is_some_and(|scan| scan.acquired()),
    };
    Some((facts, target))
}

impl Simulation {
    /// `ObjectClass::Is_Crushable_By @ 0x005F6CD0` of `target` by Unit `id`,
    /// as the bump crush and the Unit's object action ask it.
    pub fn object_crushable_by_unit(&self, id: u64, target: u64, rules: &RuleSet) -> bool {
        object_crushable_by_unit(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            self.session.binary_frame(),
            id,
            target,
            rules,
        )
    }
}

/// `ObjectClass::Is_Crushable_By @ 0x005F6CD0` of `target` by Unit `id`,
/// as the bump crush and the Unit's object action ask it.
pub fn object_crushable_by_unit(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    binary_frame: u32,
    id: u64,
    target: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(actor), Some((victim_slot, victim))) =
        (entities.get(id), entities.get_in_hot_slot(target))
    else {
        return false;
    };
    let victim_mover_facts = entities.mover_facts_at(victim_slot);
    interner
        .object_type(actor.type_ref(), rules)
        .is_some_and(|object| {
            object_is_crushable_by(
                object.omni_crusher,
                CrushTarget::from_entity(
                    victim,
                    victim_mover_facts,
                    binary_frame,
                    entities.invulnerability_at(victim_slot),
                ),
                |owner| {
                    crate::sim::combat::combat_weapon::is_ally_by_object(
                        Some(alliances),
                        interner,
                        actor.owner(),
                        owner,
                    )
                },
            )
        })
}

/// The head of `UnitClass::Approach_Target @ 0x007414E0` for Unit `id`:
/// the computer crush arm, the BalloonHover arm
/// ([`Self::balloon_hover_approach`]), then the OmniCrusher arm
/// ([`ApproachCrush`]). Answers the destination of the first arm that takes
/// the call, or None where native goes on to FootClass::Approach_Target
/// (`0x00741685`).
///
/// Residual: with the no-move flag set, native returns the Target without
/// the destination. Every mission passes 0, and no VERA caller passes 1.
pub(crate) fn unit_approach_head(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    occupancy: Option<&OccupancyGrid>,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: Option<&BombList>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    let crush = approach_crush(entities, interner, session, houses, id, rules);
    if let Some((facts, target)) = crush
        && facts.computer_arm(
            || {
                object_distance_to(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    id,
                    TargetKind::Entity(target),
                )
                .unwrap_or(i32::MAX)
            },
            || {
                object_crushable_by_unit(
                    entities,
                    interner,
                    alliances,
                    session.binary_frame(),
                    id,
                    target,
                    rules,
                )
            },
        )
    {
        return Some(NavTargetRef::object(target));
    }
    let selection_world = bombs.map(|bombs| WeaponSelectionWorld {
        houses,
        bombs,
        occupancy,
    });
    if let Some(destination) = balloon_hover_approach(
        entities,
        interner,
        terrain_objects,
        alliances,
        selection_world.as_ref(),
        terrain,
        overlays,
        session.binary_frame(),
        id,
        rules,
    ) {
        return Some(destination);
    }
    crush
        .filter(|&(facts, target)| {
            facts.omni_arm(|| {
                object_crushable_by_unit(
                    entities,
                    interner,
                    alliances,
                    session.binary_frame(),
                    id,
                    target,
                    rules,
                )
            })
        })
        .map(|(_, target)| NavTargetRef::object(target))
}

/// Unit 0x7414E0's BalloonHover arm (0x741599..0x741600), as the Foot
/// missions call Approach (vt+0x53C) with no-move 0
/// ([`approach_unit_head`]). A `BalloonHover=` type (+0xD6A) whose GetWeapon(SelectWeapon(Target))
/// (vt+0x2E4, vt+0x3F8) has a `Vertical=` (+0x2C0) `Projectile=` (+0xA0)
/// takes its Target as its destination (vt+0x480 with 1) and returns.
/// Any other weapon, or none, goes on to the next arm (0x741603). This
/// answers that destination, or None for the next arm.
///
/// Native comparison: tools/spatial_oracle/balloon_hover.json `approach`
/// rows.
pub(crate) fn balloon_hover_approach(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    world: Option<&WeaponSelectionWorld<'_>>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    let actor = entities.get(id)?;
    let target = entities.attack_target_of(id)?;
    let object = interner.object_type(actor.type_ref(), rules)?;
    if !actor.category().is_unit() || !object.balloon_hover {
        return None;
    }
    let (_, selected) = foot_target_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        world,
        terrain,
        overlays,
        binary_frame,
        actor,
        object,
        target,
        rules,
    )?;
    balloon_hover_destination(selected.map(|selected| selected.weapon), target, rules)
}

/// SelectWeapon (vt+0x2E4) against `target`, and GetWeapon (vt+0x3F8) at
/// the index it answers ([`combat::combat_weapon::select_weapon_against`]),
/// as Approach (`0x004D56CA`, the BalloonHover arm at `0x007415BA`) and
/// the per-cell range stop (`0x004D883A`) ask them. The weapon is None for
/// an empty slot; the answer is None only when the target is gone.
/// Legality is not asked: both measure with InRange, without
/// GetFireError.
pub(super) fn foot_target_weapon<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    world: Option<&WeaponSelectionWorld<'_>>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    actor: &crate::sim::game_entity::GameEntity,
    object: &'r crate::rules::object_type::ObjectType,
    target: TargetKind,
    rules: &'r RuleSet,
) -> Option<(i32, Option<combat::combat_weapon::SelectedWeapon<'r>>)> {
    crate::sim::combat::phobos_multiweapon::select_weapon_against_with_world(
        rules,
        actor,
        object,
        &combat::combat_weapon::attacker_facts_with_gattling_stage(
            actor,
            entities.mission(actor.stable_id()).unwrap_or_default(),
            object,
            entities.gattling(actor.stable_id()).stage(),
        ),
        Some(&target),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        terrain,
        Some(alliances),
        world,
    )
}

/// Once a bomber has turned aside from a claimed centre, let it finish
/// that move and keep bombing. A vertical bomb falls where it is dropped,
/// so weapon range alone does not make a good hover position.
fn shared_bombing_position(
    entities: &EntityStore,
    slots: &crate::sim::occupancy::AirSlotGrid,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    world: &WeaponSelectionWorld<'_>,
    map: &WorldMap,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<NavTargetRef> {
    use super::jumpjet_movement::jumpjet_flight::{STATE_HOLD, STATE_TRANSLATE};
    use super::locomotor::MovementLayer;

    let actor = entities.get(id)?;
    let flight = actor.locomotor.as_ref()?.jumpjet_runtime()?;
    if !actor.category().is_unit() || !matches!(flight.phase(), STATE_HOLD | STATE_TRANSLATE) {
        return None;
    }
    let NavTargetRef::Cell { rx, ry } = actor.navigation.nav_com()? else {
        return None;
    };
    let target @ TargetKind::Entity(building) = entities.attack_target_of(id)? else {
        return None;
    };
    let structure = entities
        .get(building)
        .filter(|e| e.category().is_structure())?;
    let terrain = map.resolved_terrain.as_ref()?;
    let center = super::ground_pose::object_get_coords(structure, false, Some(terrain));
    let (cx, cy) = coord_cell(center);
    let heading = (rx as i16, ry as i16);
    // The turn starts from the last cell before the snap, which can
    // put its neighbour two cells from the centre of an even footprint.
    let here = coord_cell(super::ground_pose::position_world_coord(&actor.position));
    if heading == (cx, cy)
        || chebyshev(heading, (cx, cy)) > 2
        || chebyshev(here, (cx, cy)) > 2
        || heading != coord_cell(flight.destination())
        || slots.holder(cx as u16, cy as u16)? == id
    {
        return None;
    }
    let object = interner
        .object_type(actor.type_ref(), rules)
        .filter(|o| o.balloon_hover)?;
    let occupancy = world.occupancy?;
    let (_, selected) = foot_target_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        Some(world),
        Some(terrain),
        map.overlay_grid.as_ref(),
        binary_frame,
        actor,
        object,
        target,
        rules,
    )?;
    let selected = selected?;
    balloon_hover_destination(Some(selected.weapon), target, rules)?;

    // Prefer a direct hit. If the footprint is full, a bomb with
    // sufficient splash can still reach the occupied centre cell.
    let cells = NativeCellQuery::canonical(terrain);
    let impact = super::navcom::retained_cell_coord(cx as u16, cy as u16, Some(&cells));
    let spread = combat::cell_spread::splash_threshold_leptons(selected.warhead.cell_spread_f64);
    let mut memo = in_range::RangeMemo::default();
    let ground = |x, y| occupancy.first_building_on_layer(x, y, MovementLayer::Ground);
    let mut splash = None;
    // The outer columns of a War Factory are two cells from its centre.
    let neighbours = combat::cell_spread::sweep(2)
        .iter()
        .map(|&(dx, dy)| (cx.wrapping_add(dx), cy.wrapping_add(dy)));
    for (x, y) in std::iter::once(heading).chain(neighbours) {
        let (x, y) = (x as u16, y as u16);
        if slots.holder(x, y).is_some_and(|holder| holder != id) || terrain.cell(x, y).is_none() {
            continue;
        }
        let mut point = super::navcom::retained_cell_coord(x, y, Some(&cells));
        let direct = ground(x, y) == Some(building);
        if !direct
            && (splash.is_some()
                || ground(x, y).is_some()
                || ground(cx as u16, cy as u16) != Some(building)
                || i64::from(distance_3d_leptons(
                    [point.x, point.y, point.z],
                    [impact.x, impact.y, impact.z],
                )) >= spread)
        {
            continue;
        }
        // High fliers measure their firing range at the target's height.
        point.z = center.z;
        if approach_accepts(
            occupancy,
            entities,
            interner,
            terrain_objects,
            alliances,
            Some(terrain),
            map.overlay_grid.as_ref(),
            id,
            point,
            &target,
            Some(selected.weapon),
            None,
            rules,
            registry,
            &mut memo,
        )
        .ok()?
        {
            let destination = NavTargetRef::cell(x, y);
            if direct {
                return Some(destination);
            }
            splash = Some(destination);
        }
    }
    splash
}

impl Simulation {
    /// Approach (vt+0x53C) with no-move 0, as Mission_Attack (`0x004D4E6A`),
    /// Mission_Hunt (`0x004D54E3`, `0x004D54D2`), Mission_AreaGuard
    /// (`0x004D6F32`), Mission_Rescue (`0x004DDFEB`) and TechnoClass::AI's
    /// reach block (`0x006FAB74`) call it: a Unit's head
    /// ([`approach_unit_head`]) or an infantryman's deploy arm
    /// ([`approach_infantry_deploy_arm`]) for a deploy action, then the
    /// Foot body ([`Self::approach_foot_target`]; Unit `0x00741689`, Infantry
    /// `0x0052236E`) for a mover [`owns_foot_approach`] represents.
    pub(crate) fn approach_target(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        // The harvest_attack_return corpus substitutes the Approach vcall
        // itself with a declared RET4 (`APPROACH_SEAM`); a replayed row takes
        // that declared answer here, ahead of the head and the body, without
        // touching the Target or the destination. Inactive outside a replay.
        #[cfg(test)]
        if super::approach_oracle_seam::take_approach_return().is_some() {
            return;
        }
        if let Some(plan) = take_validated_batched_approach(
            &mut self.approach_batch,
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            Some(&self.bombs),
            self.map.zone_grid.as_ref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            &self.trigger_runtime,
            id,
            rules,
        ) {
            match plan {
                FootApproachPlan::NoOp => {}
                FootApproachPlan::AssignCell {
                    clear_nav, cell, ..
                } => {
                    if clear_nav && let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.navigation.stop_moving();
                    }
                    self.assign_destination_represented(
                        id,
                        Some(NavTargetRef::cell(cell.0 as u16, cell.1 as u16)),
                        rules,
                        frame_effects,
                    )
                    .expect("batched Approach destination");
                    self.map
                        .resolved_terrain
                        .as_ref()
                        .unwrap()
                        .native_cell_identity(cell);
                }
                FootApproachPlan::Exhausted {
                    clear_nav,
                    fallback,
                    ..
                } => {
                    if clear_nav && let Some(entity) = self.substrate.entities.get_mut(id) {
                        entity.navigation.stop_moving();
                    }
                    self.assign_target_represented(id, None, rules, frame_effects)
                        .expect("batched Approach exhausted target clear");
                    if let Some((fx, fy)) = fallback {
                        self.assign_destination_represented(
                            id,
                            Some(NavTargetRef::cell(fx, fy)),
                            rules,
                            frame_effects,
                        )
                        .expect("batched Approach fallback destination");
                    } else {
                        self.assign_null_destination(id, rules);
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                }
            }
            return;
        }
        if rules.general.astar_corridor
            && let Some(cell) = shared_bombing_position(
                &self.substrate.entities,
                &self.substrate.air_slots,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &WeaponSelectionWorld {
                    houses: &self.houses,
                    bombs: &self.bombs,
                    occupancy: Some(&self.substrate.occupancy),
                },
                &self.map,
                self.session.binary_frame(),
                id,
                rules,
                registry,
            )
        {
            self.assign_destination_represented(id, Some(cell), rules, frame_effects)
                .expect("shared bombing position");
            return;
        }
        let headed = approach_unit_head(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            Some(&self.substrate.occupancy),
            &self.session,
            &self.house_alliances,
            &self.houses,
            Some(&self.bombs),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            id,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if headed {
            return;
        }
        // 0x0052234C..0x0052236A: an infantryman with a Target in a deploy
        // action (Doing 27..30) takes the deploy arm and never the Foot body.
        if self.substrate.entities.attack_target_of(id).is_some()
            && self
                .substrate
                .entities
                .get(id)
                .is_some_and(|actor| actor.infantry_deploy_doing())
        {
            approach_infantry_deploy_arm(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.bombs,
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
                &self.active_wave_links,
                &*self.team_script_vm,
                &self.houses,
                &self.map,
                &self.power_states,
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            return;
        }
        if !owns_foot_approach(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.map.zone_grid.as_ref(),
            &self.map.resolved_terrain,
            id,
            rules,
        ) {
            return;
        }
        self.approach_foot_target(id, rules, registry, frame_effects)
            .expect("ordinary Foot approach requires valid live map/navigation state");
        // Phobos `InfantryAutoDeploy`: the hook at `0x00522373`
        // (`InfantryClass_ApproachTarget_InfantryAutoDeploy`) turns the Foot
        // body's return into a jump to the deploy arm at `0x00522378`.
        if self
            .substrate
            .entities
            .get(id)
            .filter(|actor| actor.category().is_infantry())
            .and_then(|actor| self.object_type(actor.type_ref(), rules))
            .is_some_and(|object| rules.infantry_auto_deploy_for(object))
        {
            approach_infantry_deploy_arm(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.bombs,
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
                &self.active_wave_links,
                &*self.team_script_vm,
                &self.houses,
                &self.map,
                &self.power_states,
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
    }
}

/// The head of Approach ([`Simulation::approach_target`]) for a Unit
/// ([`unit_approach_head`]): the destination the head answers is set
/// (vt+0x480 with 1). Answers whether the head took the call.
pub(crate) fn approach_unit_head(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    occupancy: Option<&OccupancyGrid>,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: Option<&BombList>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(destination) = unit_approach_head(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        occupancy,
        session,
        alliances,
        houses,
        bombs,
        terrain,
        overlays,
        id,
        rules,
    ) else {
        return false;
    };
    let _ = leave_destination_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(destination),
        rules,
        false,
    );
    true
}

/// The deploy arm of `InfantryClass::Approach_Target @ 0x00522340`
/// (`0x00522378..0x005224C6`). Retail reaches it only for an infantryman
/// with a Target in a deploy action (Doing 27..30); Phobos
/// `InfantryAutoDeploy` also enters it after the Foot body
/// ([`Simulation::approach_target`]). A computer house's (`0x00522381`)
/// `Deployer=` (`+0xEC8`), `DeployFire=` (`+0x6AC`) man whose
/// `DeployFireWeapon=` (`+0x6A8`) slot holds a weapon that is not
/// `AreaFire=` (GetWeapon, vt+0x3F8) acts on whether he can fire on the
/// Target with it from where he stands (CanFireAt, vt+0x3A8, asked first):
/// - in a deploy action (Doing re-read at `0x005223EF`), out of reach, he
///   undeploys (Do_Action(0x1F, 0, 0), vt+0x558) so his next Approach can
///   walk;
/// - otherwise (`0x00522434`), in reach, a still man deploys (unforced
///   Do_Action(0x1B), `0x00522472`), and a moving one is stopped
///   (ILocomotion+0x48), marked pending-deploy (Infantry `+0x6E4`) and
///   draws one Scenario RandomRanged(0, 2) the arm discards
///   (`0x0052247F..0x005224C1`).
///
/// Both arms also test the no-move argument (`0x00522411`, `0x0052243C`),
/// which every Approach caller passes as 0. Not ported: the
/// `Get_MissionControl` call at `0x005224A8` only supplies a pointer the
/// arm discards. What the undeploy, the deploy request or the stop leave
/// waits for Approach, which applies it right after the arm; the stop's
/// rest waits behind what it left ([`approach_deploy_tail`]).
fn approach_infantry_deploy_arm(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    bombs: &crate::sim::bomb::BombList,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    active_wave_links: &ActiveWaveLinks,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    power_states: &PowerStates,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) {
    let blocks_landing = substrate.entities.flight_attitude(id).blocks_landing();
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    if owner_is_human(session, houses, actor.owner()) {
        return;
    }
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return;
    };
    if !object.deployer || !object.deploy_fire {
        return;
    }
    let slot = object.deploy_fire_weapon;
    // CanFireAt answers true for a null Target (`0x006F77BB..0x006F77C6`),
    // which only the Phobos re-entry after a Foot body that cleared it
    // can bring here.
    let in_reach = substrate
        .entities
        .attack_target_of(id)
        .is_none_or(|target| {
            crate::sim::world::can_fire_at(
                &substrate.occupancy,
                &substrate.entities,
                &substrate.spawn_managers,
                bombs,
                &substrate.voxel_anims,
                &*interner,
                terrain_objects,
                session,
                fog,
                alliances,
                active_wave_links,
                houses,
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
                power_states,
                rules,
                id,
                target,
                slot,
            )
        });
    if crate::sim::world::weapon_at_index(&substrate.entities, &*interner, rules, id, slot)
        .is_none_or(|weapon| weapon.area_fire)
    {
        return;
    }
    if actor.infantry_deploy_doing() {
        if !in_reach {
            let answer = infantry_do_action(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope.depth(),
                &mut *substrate,
                &mut *interner,
                terrain_objects,
                session,
                debug_tools,
                &mut *rng,
                fog,
                alliances,
                &mut *lifecycle_test_events,
                &mut *sounds,
                teams,
                houses,
                map.zone_grid.as_ref(),
                &map.path_grid,
                &map.resolved_terrain,
                &map.shared_cell_dummy,
                map.overlay_grid.as_ref(),
                ares_firestorm,
                triggers,
                id,
                super::infantry_action::DO_UNDEPLOY,
                false,
                rules,
            );
            if let Err(cause) = answer {
                log::debug!("infantry {id} Approach undeploy: {cause}");
            }
        }
        return;
    }
    if !in_reach {
        return;
    }
    if !crate::sim::movement::motion_query::is_moving(actor, blocks_landing).unwrap_or(false) {
        // A deploy the Wasm module `DeployAllowed` refuses leaves him
        // standing; the next Approach asks again.
        let deploy = crate::sim::deploy::infantry_request_deploy(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope.depth(),
            &mut *substrate,
            &mut *interner,
            terrain_objects,
            session,
            debug_tools,
            &mut *rng,
            fog,
            alliances,
            &mut *lifecycle_test_events,
            &mut *sounds,
            teams,
            houses,
            map.zone_grid.as_ref(),
            &map.path_grid,
            &map.resolved_terrain,
            &map.shared_cell_dummy,
            map.overlay_grid.as_ref(),
            ares_firestorm,
            triggers,
            id,
            rules,
        );
        if let Err(cause) = deploy {
            log::debug!("infantry {id} Approach deploy: {cause}");
        }
        return;
    }
    let left = substrate.call_follow_ups.len();
    let answer = locomotor_stop_moving(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope.depth(),
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        map.zone_grid.as_ref(),
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        rules,
    );
    if let Err(cause) = answer {
        log::debug!("infantry {id} Approach deploy stop: {cause}");
    }
    if substrate.call_follow_ups.len() > left {
        substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::ApproachDeployTail { id });
        return;
    }
    approach_deploy_tail(&mut substrate.entities, &mut *rng, id);
}

/// The rest of the Approach deploy arm after its stop
/// ([`Simulation::approach_target`]'s deploy arm): `0x005224A1` writes the
/// pending-deploy byte (Infantry `+0x6E4`) after Stop_Moving returns, so the
/// Stop callback that just ran could not consume it, and the arm draws one
/// Scenario RandomRanged(0, 2) it discards (`..0x005224C1`). When the stop
/// left notes, it waits behind them as
/// [`CallFollowUp::ApproachDeployTail`](crate::sim::world::CallFollowUp::ApproachDeployTail):
/// gamemd makes them inside the stop.
pub(crate) fn approach_deploy_tail(entities: &mut EntityStore, rng: &mut SimRng, id: u64) {
    if let Some(actor) = entities.get_mut(id) {
        actor.mission_leaf.set_infantry_pending_deploy(1);
    }
    let _ = rng.next_range_u32_inclusive(0, 2);
}

/// Whether the Foot body ([`Simulation::approach_foot_target`]) represents
/// `id`'s Approach: a Unit or an infantryman out of a deploy action (the
/// deploy arm is [`approach_infantry_deploy_arm`]) with a locomotor,
/// a type and a live target, on a map with zones. Unit7414E0 ends in
/// Foot4D5690(false) at 741689, and Infantry522340 calls it at 52236E,
/// whatever the locomotor: the body tells a Jumpjet apart itself. A
/// mapless fixture cannot execute native cell/zone queries. No aircraft
/// is represented (`sim::mission::rescue`'s approach residual).
pub(crate) fn owns_foot_approach(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = entities.get(id) else {
        return false;
    };
    let Some(target) = entities.attack_target_of(id) else {
        return false;
    };
    matches!(
        actor.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && actor.locomotor.is_some()
        && !actor.infantry_deploy_doing()
        && match target {
            TargetKind::Cell(..) => true,
            TargetKind::Entity(target) => {
                entities.contains(target) || terrain_objects.objects().contains_key(&target)
            }
        }
        && resolved_terrain.is_some()
        && zone_grid.is_some()
        && interner.object_type(actor.type_ref(), rules).is_some()
}

/// Phobos `ApproachTarget.StopWhenInRange`: the type's nullable value,
/// falling back to `[General]`, effective only while Phobos is on.
fn approach_stop_when_in_range(
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    rules.approach_target_stop_when_in_range_for(object)
}

/// Read-only check whether [`Simulation::approach_target`] for `id` will return
/// without mutating simulation state or drawing RNG (either because the head
/// and deploy arms do not apply and `owns_foot_approach` is false, or because
/// `approach_foot_target` takes one of its pure early returns: holding the
/// target in Magnetron lift, unresolved weapon selection, or already in range
/// / already moving toward the target without clearing NavCom).
///
/// Must be called inside `SharedCellDummy::detached_stamps` when used on a
/// worker thread so any off-map cell query that would stamp the shared Dummy
/// falls back to the serial walk.
#[allow(clippy::too_many_arguments)]
pub(crate) fn approach_target_is_noop(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: Option<&BombList>,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    approach_oracle_active: bool,
) -> bool {
    if approach_oracle_active {
        return false;
    }
    if unit_approach_head(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        Some(occupancy),
        session,
        alliances,
        houses,
        bombs,
        resolved_terrain,
        overlay_grid,
        id,
        rules,
    )
    .is_some()
    {
        return false;
    }
    let Some((actor, actor_status)) = entities.get_with_status(id) else {
        return true;
    };
    let Some(target) = entities.attack_target_of(id) else {
        return true;
    };
    if actor.infantry_deploy_doing() {
        return false;
    }
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return true;
    };
    if actor.category().is_infantry() && rules.infantry_auto_deploy_for(object) {
        return false;
    }
    let owns = matches!(
        actor.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && actor.locomotor.is_some()
        && match target {
            TargetKind::Cell(..) => true,
            TargetKind::Entity(target_id) => {
                entities.contains(target_id) || terrain_objects.objects().contains_key(&target_id)
            }
        }
        && resolved_terrain.is_some()
        && zone_grid.is_some();
    if !owns {
        return true;
    }
    if matches!(target, TargetKind::Entity(target_id) if actor.lift().target() == Some(target_id)) {
        return true;
    }
    if rules.approach_target_pursuit_for(object) || approach_stop_when_in_range(object, rules) {
        return false;
    }
    let selection_world = bombs.map(|bombs| WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: Some(occupancy),
    });
    let Some((index, selected)) = foot_target_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        selection_world.as_ref(),
        resolved_terrain,
        overlay_grid,
        session.binary_frame(),
        actor,
        object,
        target,
        rules,
    ) else {
        return true;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let weapon = selected.map(|selected| selected.weapon);
    let identity = target.cell_identity(terrain);
    let target_reference = NavTargetRef::from(target);
    let cells = NativeCellQuery::canonical(terrain);
    let mut range =
        combat::combat_weapon::weapon_range(actor, object, index, entities, rules, interner);
    if range >= 512 {
        range -= 128;
    }
    let los = combat::line_of_fire::LineOfFireInputs {
        overlay_grid,
        overlay_registry: registry,
        alliances: Some(alliances),
        buildings: Some(combat::line_of_fire::CellBuildings::of(occupancy, entities)),
    };
    let can_fire = match (weapon, identity) {
        (None, _) => false,
        (Some(weapon), Some(identity)) => {
            let Some(ok) = in_range::cell_target_in_range(
                actor,
                identity,
                weapon,
                rules,
                interner,
                terrain,
                &los,
                Some(entities),
            ) else {
                return false;
            };
            ok
        }
        (Some(_), None) => crate::sim::combat::in_range::can_fire_at_target_in_query_with_world(
            entities,
            terrain_objects,
            overlay_grid,
            session.binary_frame(),
            rules,
            interner,
            id,
            &target,
            &cells,
            Some(alliances),
            &los,
            Some(&target),
            selection_world.as_ref(),
        ),
    };
    let mission = entities.mission(id).and_then(|m| m.current().known());
    let human = houses
        .get(&actor.owner())
        .is_none_or(|h| h.is_controlled_by_human(session.rule_policy()));
    let passive_target = rules.ares_form()
        && entities
            .passive_scan(id)
            .is_some_and(|scan| scan.acquired());
    let may_approach = object.can_approach_target
        && actor.drain.target().is_none()
        && actor.bunker.link().installed_in().is_none()
        && !(actor.passenger_role().in_open_transport() || passive_target);
    if !can_fire
        && (mission == Some(MissionType::Sticky)
            || !may_approach
                && !(mission == Some(MissionType::Attack)
                    || human && mission == Some(MissionType::AreaGuard)
                    || !human && mission == Some(MissionType::Hunt)))
    {
        return false;
    }
    if let Some(nav) = actor.navigation.nav_com()
        && object.can_recalc_approach_target
        && !can_fire
    {
        let Ok(own) = approach_nav_center(
            entities,
            voxel_anims,
            terrain_objects,
            target_reference,
            &cells,
        ) else {
            return false;
        };
        let Ok(nav_coord) =
            approach_nav_center(entities, voxel_anims, terrain_objects, nav, &cells)
        else {
            return false;
        };
        if distance_3d_leptons(
            [own.x, own.y, own.z],
            [nav_coord.x, nav_coord.y, nav_coord.z],
        ) > range.wrapping_mul(rules.general.approach_target_reset_multiplier)
        {
            return false;
        }
    }
    (actor.navigation.nav_com().is_some()
        && !super::air_movement::is_high_flying_in_query(
            actor,
            actor_status,
            &cells,
            Some((rules, interner)),
        ))
        || (can_fire && actor_status.in_playfield())
}

impl Simulation {
    /// Common Foot4D5690 body (Unit741689 and Infantry52236C pass false).
    /// Its only RNG is PlaceInfantryInCell's centre-row draw: on a CloseRange
    /// infantryman's spot requests (the pre-search arm and each ring
    /// candidate), and in the destination setter of a Teleport or Jumpjet
    /// infantryman, which picks his spot in the cell it sets. MissionAttack
    /// draws its cadence after this returns.
    ///
    /// RESIDUAL: the `DeployToFire=` arm (UnitType `+0xE12`) is not ported. A
    /// Unit whose own cell fails `CellClass @ 0x00487C10` caps its range at
    /// Distance + 512 (`0x004D57EA..0x004D5863`), skips the in-range return
    /// (`0x004D5A2C`) and takes only ring candidates whose cell passes the
    /// same test (`0x004D613E..0x004D6162`). Trigger: a modded
    /// `DeployToFire=` unit; no retail type sets the key, and `0x00487C10`
    /// has no port (`fire_error_world` records the same gap). Effect: none in
    /// retail.
    ///
    /// An empty selected slot keeps the body, as native: GetWeaponRange
    /// answers 0 (`0x007012C0`), In_Range answers false before any query
    /// (`0x006F7242`), the drop arms (`0x004D5716..0x004D57E4`) still decide,
    /// and a search they admit runs its rings from the foundation-extended
    /// radius with every In_Range candidate test false. The exhausted arm
    /// (`0x004D68E7..0x004D6A58`) drops the Target and sets the passable cell
    /// nearest it. Retail's slotless movers (the Chrono Miner, an MCV) take
    /// no attack order; engineers, spies and the War Miner carry a weapon.
    pub fn approach_foot_target(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<NavTargetRef>, String> {
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(None);
        };
        let Some(target) = self.substrate.entities.attack_target_of(id) else {
            return Ok(None);
        };
        // 4D56A1..56B1: a Magnetron holding its target (+2AC == TarCom)
        // does not approach it.
        if matches!(target, TargetKind::Entity(target) if actor.lift().target() == Some(target)) {
            return Ok(None);
        }
        let object = self
            .object_type(actor.type_ref(), rules)
            .ok_or("Approach requires mover type")?;
        //4D56CA..4D56F8: SelectWeapon, then GetWeaponRange (vt+0x168) of its
        // index. An empty slot keeps the body (`0x007012C0` answers 0); only
        // a target the selection cannot resolve ends it here.
        let selection_world = WeaponSelectionWorld {
            houses: &self.houses,
            bombs: &self.bombs,
            occupancy: Some(&self.substrate.occupancy),
        };
        let Some((index, selected)) = foot_target_weapon(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            Some(&selection_world),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            actor,
            object,
            target,
            rules,
        ) else {
            return Ok(None);
        };
        let weapon = selected.map(|selected| selected.weapon);
        let terrain = self
            .map
            .resolved_terrain
            .as_ref()
            .ok_or("Approach requires map cells")?;
        let identity = target.cell_identity(terrain);
        let target_reference = NavTargetRef::from(target);
        let cells = NativeCellQuery::canonical(terrain);
        let mut range = combat::combat_weapon::weapon_range(
            actor,
            object,
            index,
            &self.substrate.entities,
            rules,
            &self.interner,
        );
        if range >= 512 {
            range -= 128;
        }
        let los = combat::line_of_fire::LineOfFireInputs {
            overlay_grid: self.map.overlay_grid.as_ref(),
            overlay_registry: registry,
            alliances: Some(&self.house_alliances),
            buildings: Some(combat::line_of_fire::CellBuildings::of(
                &self.substrate.occupancy,
                &self.substrate.entities,
            )),
        };
        let can_fire = match (weapon, identity) {
            //0x006F7242: In_Range answers false ahead of any map query when
            //GetWeapon gave no weapon (an empty slot), so CanFireAt is false.
            (None, _) => false,
            (Some(weapon), Some(identity)) => in_range::cell_target_in_range(
                actor,
                identity,
                weapon,
                rules,
                &self.interner,
                terrain,
                &los,
                Some(&self.substrate.entities),
            )
            .ok_or("Approach CanFireAt coordinate failed")?,
            (Some(_), None) => {
                crate::sim::combat::in_range::can_fire_at_target_in_query_with_world(
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.map.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    rules,
                    &self.interner,
                    id,
                    &target,
                    &cells,
                    Some(&self.house_alliances),
                    &los,
                    Some(&target),
                    Some(&selection_world),
                )
            }
        };
        let mission = self
            .substrate
            .entities
            .mission(id)
            .and_then(|m| m.current().known());
        let human = self
            .houses
            .get(&actor.owner())
            .is_none_or(|h| h.is_controlled_by_human(self.session.rule_policy()));
        // Ares 3.0 FootClass_ApproachTarget_Passive (1005C9F0, hook
        // 0x4D5782): a passively acquired Target (`+0x50C`) is not chased
        // either.
        let passive_target = rules.ares_form()
            && self
                .substrate
                .entities
                .passive_scan(id)
                .is_some_and(|scan| scan.acquired());
        let may_approach = object.can_approach_target
            && actor.drain.target().is_none()
            && actor.bunker.link().installed_in().is_none()
            && !(actor.passenger_role().in_open_transport() || passive_target);
        //4D5716..4D57E4: the drop arms ahead of the search. A Sticky mission,
        // or a mover that may not approach off Attack, a human's Area Guard or
        // a computer's Hunt, clears the Target and the destination.
        if !can_fire
            && (mission == Some(MissionType::Sticky)
                || !may_approach
                    && !(mission == Some(MissionType::Attack)
                        || human && mission == Some(MissionType::AreaGuard)
                        || !human && mission == Some(MissionType::Hunt)))
        {
            self.assign_target_represented(id, None, rules, frame_effects)
                .map_err(|e| format!("Approach target clear: {e}"))?;
            self.assign_null_destination(id, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            return Ok(None);
        }

        // Phobos ApproachTarget.StopWhenInRange (hook 0x4D5A34): once the
        // Target is in range the native return follows whether or not the
        // mover may be stopped; only a mover that is not in limbo, is really
        // moving and is not an open-topped transport with passengers stops.
        let stop_key = approach_stop_when_in_range(object, rules);
        let in_limbo = self.substrate.entities.in_limbo(id);
        //0x4D5A1A: an in-range mover outside the playfield skips the epilogue
        // at 0x4D5A34 and takes the NavQueue arm, so the stop hook never runs.
        let in_playfield = self.substrate.entities.in_playfield(id);
        let open_topped_passengers = object.open_topped
            && self
                .substrate
                .entities
                .get(id)
                .is_some_and(|actor| actor.passenger_role().passenger_count() > 0);
        if can_fire && stop_key && in_playfield {
            if !in_limbo && !open_topped_passengers {
                // Phobos `ApproachTarget.StopWhenInRange` hook at `0x4D5A34`:
                // `FootClass::StopMoving` (the active locomotor's
                // `Stop_Moving`) and then `FootClass::AbortMotion`
                // (`0x004DF0D0`, NavComAux and NavCom clear), only while
                // `Is_Really_Moving_Now` holds. A stopped mover keeps its
                // Target and does not search for a ring cell. Both callees
                // take the world themselves, so this body stays here rather
                // than in a world-taking helper the object-pass knot counts.
                let frame = self.session.binary_frame();
                let moving =
                    self.substrate
                        .entities
                        .get_with_core(id)
                        .is_some_and(|(actor, core)| {
                            super::motion_query::is_really_moving_now(
                                actor,
                                core.body_facing(),
                                super::SpeedRules::new(rules, &self.interner, &self.houses),
                                frame,
                            )
                        });
                if moving {
                    if let Err(cause) = self.locomotor_stop_moving(id, rules) {
                        log::debug!("Phobos Approach stop for {id}: {cause}");
                    }
                    // Native order: StopMoving(), its locomotor effects, then
                    // AbortMotion()'s NavCom clear.
                    self.apply_call_follow_ups(rules, frame_effects);
                    if let Some(actor) = self.substrate.entities.get_mut(id) {
                        actor.navigation.stop_moving();
                    }
                }
            }
            return Ok(None);
        }
        if !in_limbo && rules.approach_target_pursuit_for(object) && !(can_fire && stop_key) {
            // Phobos ApproachTarget.PursuitTarget (hook 0x4D57EA):
            // SetDestination(Target, 1), then the native 0x4D5A34 return.
            self.assign_destination_represented(id, Some(target_reference), rules, frame_effects)
                .map_err(|e| format!("Approach pursuit destination: {e}"))?;
            return Ok(Some(target_reference));
        }

        // Read target+48 before NavCom+48. Neither retained Cell receiver is a
        // fresh coord-to-Cell query: a Dummy may already have been restamped.
        let cells = NativeCellQuery::canonical(terrain);
        let mut clear_nav = false;
        if let Some(nav) = actor.navigation.nav_com()
            && object.can_recalc_approach_target
            && !can_fire
        {
            let own = approach_nav_center(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                target_reference,
                &cells,
            )?;
            let nav = approach_nav_center(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                nav,
                &cells,
            )?;
            clear_nav = distance_3d_leptons([own.x, own.y, own.z], [nav.x, nav.y, nav.z])
                > range.wrapping_mul(rules.general.approach_target_reset_multiplier);
        }
        if clear_nav {
            //4D59FB/5A01 are precisely FootStopMoving's two direct writes.
            // The independently retained locomotor head/destination stay live.
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .navigation
                .stop_moving();
        }
        let (actor, actor_status) = self.substrate.entities.get_with_status(id).unwrap();
        let terrain = self.map.resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);
        if actor.navigation.nav_com().is_some()
            && !super::air_movement::is_high_flying_in_query(
                actor,
                actor_status,
                &cells,
                Some((rules, &self.interner)),
            )
            || can_fire && actor_status.in_playfield()
        {
            return Ok(None);
        }
        //4D5A4D..5ABB: the first queued destination (+0x58C, a Cell or an
        // object) is taken (vt+0x480 with 0), leaves the queue and is the
        // answer.
        if let Some(entry) = actor.navigation.nav_queue().first().copied() {
            self.assign_destination_keeping_queue(id, Some(entry), rules, frame_effects)
                .map_err(|e| format!("Approach queued destination: {e}"))?;
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .navigation
                .pop_nav_queue_front();
            return Ok(Some(entry));
        }

        //4D5ABE..5B60: a Cell TarCom on a DestroyableCliffs tile
        // (Tile_Is_DestroyableCliff 0x00486900) is retargeted (vt+0x3C8) to
        // the tile's cell nearest the mover's own vt+0x4C cell (Map586FC0),
        // and the body goes on against it: every later TarCom read reloads
        // +0x2B4. The weapon and its range stay as selected above.
        let cliff = match target {
            TargetKind::Cell(rx, ry) if terrain.is_destroyable_cliff(rx, ry) => {
                let own = foot_navigation_coordinate(
                    &self.substrate.entities,
                    self.map.resolved_terrain.as_ref(),
                    id,
                )?;
                Some(destroyable_cliff_nearest_cell(
                    self.playfield_bounds(),
                    self.map.resolved_terrain.as_ref(),
                    (rx, ry),
                    ((own.x / 256) as i16, (own.y / 256) as i16),
                ))
            }
            _ => None,
        };
        let (target, identity, target_reference) = match cliff {
            Some((x, y)) => {
                let redirected = TargetKind::Cell(x as u16, y as u16);
                self.assign_target_represented(id, Some(redirected), rules, frame_effects)
                    .map_err(|e| format!("Approach cliff target: {e}"))?;
                (
                    redirected,
                    redirected.cell_identity(self.map.resolved_terrain.as_ref().unwrap()),
                    NavTargetRef::cell(x as u16, y as u16),
                )
            }
            None => (target, identity, target_reference),
        };
        let actor = self.substrate.entities.get(id).unwrap();
        let terrain = self.map.resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);

        let foundation = match target {
            TargetKind::Entity(id) => self
                .substrate
                .entities
                .get(id)
                .filter(|t| t.category().is_structure())
                .map(|t| {
                    let (width, height) = t.seldom.type_facts.foundation().dimensions();
                    (i32::from(width), i32::from(height))
                }),
            TargetKind::Cell(..) => None,
        };
        let mut radius = approach_search_radius(range, actor.category(), foundation);
        let own = approach_nav_center(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            target_reference,
            &cells,
        )?;
        let target_cell = ((own.x / 256) as i16, (own.y / 256) as i16);
        let source = super::ground_pose::position_world_coord(&actor.position);
        let facing = facing16_between([own.x, own.y], [source.x, source.y]);
        let facing_byte = ((u32::from(facing) + 128) >> 8) as u8;
        //4D5CBC..5CFE: Cell uses its flag; a Foot uses OnBridge. A
        // building has no Foot flag, even when its coordinate lies on a bridge.
        let target_bridge = match target {
            TargetKind::Cell(..) => cells.flags(identity.unwrap()) & 0x100 != 0,
            TargetKind::Entity(id) => {
                self.substrate
                    .entities
                    .get_with_status(id)
                    .is_some_and(|(target, target_status)| {
                        !target.category().is_structure() && target_status.on_bridge()
                    })
            }
        };
        let category = actor.category();
        //4D5909..590D: a mover whose locomotor is Jumpjet flies there, so
        // it takes the first admitted candidate without either path-cost
        // test (4D6764 -> 4D689A). 4D5873 sets the same flag for an
        // aircraft, which native brings here from Foot's Mission_Rescue
        // (AircraftClass vt+0x258 = 4DDF90, Approach at 4DDFEB).
        // RESIDUAL: an aircraft now runs Rescue (`sim::mission::rescue`),
        // but `owns_foot_approach` refuses it, so the approach arm native
        // reaches from Mission_Rescue (0x004DDFEB) is not ported. Trigger:
        // an aircraft on Rescue with a Target; VERA's one Rescue producer,
        // the base-defense response, queues it only on infantry and units.
        // Effect: the aircraft holds its position instead of approaching.
        let flies = actor
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.active_kind() == LocomotorKind::Jumpjet);
        let close_range = object.close_range;
        //4D5CFE..5D2F: a CloseRange= infantryman's radius under 332.8
        // (0x7E9248) becomes 332.
        if category.is_infantry() && close_range {
            radius = radius.max(332);
        }
        let forced = close_range && {
            let forced = approach_close_range_spot(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &*self.team_script_vm,
                &self.houses,
                self.map.zone_grid.as_ref(),
                &self.map.path_grid,
                &self.map.resolved_terrain,
                &self.map.shared_cell_dummy,
                self.map.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                target,
                own,
                rules,
                registry,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            forced?
        };
        let terrain = self.map.resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);
        //4D5F6F target+50 may resample ground and flags before any candidate.
        let _ = if let Some(identity) = identity {
            in_range::native_cell_range_coords(identity, &cells)
        } else {
            in_range::resolve_target_coords_3d(
                &target,
                &self.substrate.entities,
                &self.terrain_objects,
                rules,
                &self.interner,
                &cells,
            )
        }
        .ok_or("Approach target surface failed")?;
        // VERA: preserve every native ring (including CloseRange infantry spot RNG)
        // for any range that can span a supported map. Beyond that, start the
        // search at the farthest corner's Manhattan distance from the target,
        // rounding up for subcell positions and keeping the ring sequence.
        // This omits unplayable outer rings, their Dummy accesses and spot draws.
        let full_map_span = 2 * i32::from(crate::map::cell_index::MAX_CELL_SIDE);
        if radius / 256 > full_map_span {
            let (x, y) = (i32::from(target_cell.0), i32::from(target_cell.1));
            let dx = x.abs().max((i32::from(terrain.width()) - x).abs());
            let dy = y.abs().max((i32::from(terrain.height()) - y).abs());
            radius = radius.min((dx + dy + 2) * 256 + radius % 256);
        }
        let mut retained_candidate = target_cell;
        //4D5FE0: after the CloseRange= arm's spot the destination is the
        // Target's own cell, without the search (4D6892 -> 4D689A).
        let mut chosen = forced.then_some(target_cell);
        //4D6093..60F9: a CloseRange= infantryman's candidate is the spot
        // PlaceInfantryInCell picks in the radial cell for the Target's
        // coordinate; anyone else's is the cell centre (4D60FB..613A).
        let spots = category.is_infantry() && close_range;
        // Every candidate's In_Range measures the same attacker, target and
        // weapon ([`approach_accepts`]). Threat-weighted zone precheck memos
        // are shared across Approach calls via `self.approach_threat_memos`,
        // keyed by hierarchy generation, house threat generation, movement
        // zone, and threat coefficient.
        let mut range_memo = in_range::RangeMemo::default();
        let approach_movement_zone = object.movement_zone;
        let approach_speed_type = object.speed_type;
        let playfield_bounds = self.playfield_bounds();
        let (owner, coeff, actor_on_bridge, actor_in_tube) = {
            let actor_in_tube = self.substrate.entities.active_tube(id).is_some();
            let (actor, actor_status) = self
                .substrate
                .entities
                .get_with_status(id)
                .ok_or("Approach actor retired")?;
            (
                actor.owner(),
                actor.navigation.path_threat_coefficient_for_team(
                    self.team_script_vm.member_avoids_threats(id),
                ),
                actor_status.on_bridge(),
                actor_in_tube,
            )
        };
        let memo_key =
            ApproachThreatMemoCache::path_key(&self.houses, owner, approach_movement_zone, coeff);
        // Lazily hoisted once per ring search on first candidate that reaches
        // passability / zone-cost checks, preserving exact error semantics when
        // no candidate reaches them.
        let mut hoisted_source_zone: Option<u32> = None;
        let mut hoisted_start_bridge: Option<((i16, i16), bool)> = None;
        'rings: while chosen.is_none() && radius > 204 {
            for offset in OFFSETS {
                let direction = (i16::from(facing_byte).wrapping_add(offset) as u16) << 8;
                let [x, y] = facing_step_world_xy([own.x, own.y], direction, radius);
                let radial = ((x / 256) as i16, (y / 256) as i16);
                let mut point = if spots {
                    let cell =
                        NativeCellQuery::canonical(self.map.resolved_terrain.as_ref().unwrap())
                            .lookup_world(x, y);
                    // The empty coordinate is the origin.
                    self.place_infantry_spot_in_cell(rules, cell, own)?
                        .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
                } else {
                    DriveCoord::from(cell_center(radial.into(), 0))
                };
                let cells = NativeCellQuery::canonical(self.map.resolved_terrain.as_ref().unwrap());
                point.z = in_range::native_ground_target_z(point.x, point.y, &cells)
                    .ok_or("Approach candidate surface failed")? as i32;
                if !approach_accepts(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.house_alliances,
                    self.map.resolved_terrain.as_ref(),
                    self.map.overlay_grid.as_ref(),
                    id,
                    point,
                    &target,
                    weapon,
                    close_range.then_some(own),
                    rules,
                    registry,
                    &mut range_memo,
                )? {
                    continue;
                }
                retained_candidate = radial;
                if !cell_rect::cell_is_in_playfield_height_aware_in_query(
                    (i32::from(radial.0), i32::from(radial.1)),
                    playfield_bounds,
                    Some(cells.terrain()),
                    Some(&cells),
                ) {
                    continue;
                }
                let mut candidate = radial;
                let mut admitted = if close_range {
                    approach_admits(
                        playfield_bounds,
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &self.interner,
                        &self.session,
                        &self.fog,
                        &mut self.lifecycle_test_events,
                        &mut self.houses,
                        &mut self.map.zone_grid,
                        &mut self.map.path_grid,
                        &self.map.structure_navigation_cells,
                        &mut self.map.resolved_terrain,
                        &mut self.map.overlay_grid,
                        &mut self.power_states,
                        &self.trigger_runtime,
                        id,
                        candidate,
                        true,
                        rules,
                        registry,
                    )?
                } else {
                    let zones = self
                        .map
                        .zone_grid
                        .as_ref()
                        .ok_or("Approach requires zones")?;
                    let source_zone = match hoisted_source_zone {
                        Some(z) => z,
                        None => {
                            let navigation = foot_navigation_coordinate(
                                &self.substrate.entities,
                                self.map.resolved_terrain.as_ref(),
                                id,
                            )?;
                            let src = coord_cell(navigation);
                            let bridge = approach_source_bridge(
                                &cells,
                                navigation,
                                source,
                                actor_on_bridge,
                                actor_in_tube,
                                rules,
                            )?;
                            let z = zones
                                .get_zone_id_native_in_query(
                                    cells.terrain(),
                                    (src.0 as u16, src.1 as u16),
                                    approach_movement_zone,
                                    bridge,
                                    Some(&cells),
                                )
                                .ok_or("Approach source zone absent")?;
                            hoisted_source_zone = Some(z);
                            z
                        }
                    };
                    approach_cell_is_clear_with_zone(
                        &self.substrate.raw_cell_occupation,
                        zones,
                        self.map.overlay_grid.as_ref(),
                        approach_speed_type,
                        approach_movement_zone,
                        source_zone,
                        candidate,
                        &cells,
                    )
                };
                //4D642D..6437: an infantryman goes on to the next candidate
                // without the neighbour walk.
                if !admitted && !category.is_infantry() {
                    for direction in 0..8 {
                        let (dx, dy) = cell_delta_unchecked(direction);
                        candidate = (
                            candidate.0.wrapping_add(dx as i16),
                            candidate.1.wrapping_add(dy as i16),
                        );
                        //4D643D..671E: cumulative neighbors, Z0, no new bounds
                        // or ground lookup. Destination setting resolves Z later.
                        if approach_accepts(
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            &self.interner,
                            &self.terrain_objects,
                            &self.house_alliances,
                            self.map.resolved_terrain.as_ref(),
                            self.map.overlay_grid.as_ref(),
                            id,
                            DriveCoord::from(cell_center(candidate.into(), 0)),
                            &target,
                            weapon,
                            close_range.then_some(own),
                            rules,
                            registry,
                            &mut range_memo,
                        )? && if close_range {
                            approach_admits(
                                playfield_bounds,
                                self.object_placement_scope_depth(),
                                &mut self.substrate,
                                &self.interner,
                                &self.session,
                                &self.fog,
                                &mut self.lifecycle_test_events,
                                &mut self.houses,
                                &mut self.map.zone_grid,
                                &mut self.map.path_grid,
                                &self.map.structure_navigation_cells,
                                &mut self.map.resolved_terrain,
                                &mut self.map.overlay_grid,
                                &mut self.power_states,
                                &self.trigger_runtime,
                                id,
                                candidate,
                                true,
                                rules,
                                registry,
                            )?
                        } else {
                            let cells = NativeCellQuery::canonical(
                                self.map.resolved_terrain.as_ref().unwrap(),
                            );
                            let zones = self
                                .map
                                .zone_grid
                                .as_ref()
                                .ok_or("Approach requires zones")?;
                            let source_zone = hoisted_source_zone.expect("initialized above");
                            approach_cell_is_clear_with_zone(
                                &self.substrate.raw_cell_occupation,
                                zones,
                                self.map.overlay_grid.as_ref(),
                                approach_speed_type,
                                approach_movement_zone,
                                source_zone,
                                candidate,
                                &cells,
                            )
                        } {
                            admitted = true;
                            retained_candidate = candidate;
                            break;
                        }
                    }
                }
                if !admitted {
                    continue;
                }
                if flies {
                    chosen = Some(candidate);
                    break 'rings;
                }
                let hierarchy_gen = self
                    .map
                    .zone_grid
                    .as_ref()
                    .map_or((0, 0), |zones| zones.hierarchy_generation());
                let zone_costs =
                    memo_key.map(|key| self.approach_threat_memos.memo_for(hierarchy_gen, key));
                let cells = NativeCellQuery::canonical(self.map.resolved_terrain.as_ref().unwrap());
                let candidate_bridge = cells.flags(cells.lookup(candidate)) & 0x100 != 0;
                if estimate_zone_cost(
                    playfield_bounds,
                    &self.substrate.entities,
                    &self.interner,
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    self.map.resolved_terrain.as_ref(),
                    id,
                    candidate,
                    target_cell,
                    candidate_bridge,
                    target_bridge,
                    rules,
                    zone_costs,
                )? <= chebyshev(candidate, target_cell) + 8
                {
                    chosen = Some(candidate);
                    break 'rings;
                }
                let (hoisted_start, hoisted_source_bridge) = match hoisted_start_bridge {
                    Some(pair) => pair,
                    None => {
                        let source_nav = foot_navigation_coordinate(
                            &self.substrate.entities,
                            self.map.resolved_terrain.as_ref(),
                            id,
                        )?;
                        let start = coord_cell(source_nav);
                        let sb = super::ground_pose::navigation_should_be_on_bridge(
                            &cells,
                            source_nav,
                            source,
                            actor_on_bridge,
                            actor_in_tube,
                        )?;
                        hoisted_start_bridge = Some((start, sb));
                        (start, sb)
                    }
                };
                if estimate_zone_cost(
                    playfield_bounds,
                    &self.substrate.entities,
                    &self.interner,
                    &*self.team_script_vm,
                    &self.houses,
                    self.map.zone_grid.as_ref(),
                    self.map.resolved_terrain.as_ref(),
                    id,
                    hoisted_start,
                    candidate,
                    hoisted_source_bridge,
                    candidate_bridge,
                    rules,
                    zone_costs,
                )? <= chebyshev(hoisted_start, candidate) + 8
                {
                    chosen = Some(candidate);
                    break 'rings;
                }
            }
            radius -= 256;
        }
        if let Some(cell) = chosen {
            // A Wasm module's `ApproachPoint` (`ext_modules::paths`), after
            // the search and its draws, before the destination is set.
            let answer = crate::sim::ext_modules::approach_point_ask(
                &self.trigger_runtime,
                &self.substrate.entities,
                id,
                target,
                cell,
            )
            .and_then(|ask| self.decide(rules, ask).answer);
            let cell = crate::sim::ext_modules::approach_point_answer(
                self.playfield_bounds(),
                self.playfield_size_height(),
                cell,
                answer,
            );
            self.assign_destination_represented(
                id,
                Some(NavTargetRef::cell(cell.0 as u16, cell.1 as u16)),
                rules,
                frame_effects,
            )
            .map_err(|e| format!("Approach destination: {e}"))?;
            //4D68B8 and4D68C7 perform separate lookups for setter and return.
            self.map
                .resolved_terrain
                .as_ref()
                .unwrap()
                .native_cell_identity(cell);
            return Ok(Some(NavTargetRef::cell(cell.0 as u16, cell.1 as u16)));
        }
        //4D68E7..6919: a HunterSeeker, or a VehicleThief infantryman, takes
        // the Target itself as its destination (4D6A71, vt+0x480(TarCom, 1))
        // and returns it. Neither key is set in retail.
        if object.hunter_seeker || category.is_infantry() && object.vehicle_thief {
            self.assign_destination_represented(id, Some(target_reference), rules, frame_effects)
                .map_err(|e| format!("Approach Target destination: {e}"))?;
            return Ok(Some(target_reference));
        }
        let cells = NativeCellQuery::canonical(self.map.resolved_terrain.as_ref().unwrap());
        let fallback = approach_fallback(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.map.zone_grid.as_ref(),
            self.map.path_grid.as_deref(),
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            retained_candidate,
            rules,
            &cells,
        )?;
        self.assign_target_represented(id, None, rules, frame_effects)
            .map_err(|e| format!("Approach exhausted target clear: {e}"))?;
        if let Some(cell) = fallback {
            self.assign_destination_represented(
                id,
                Some(NavTargetRef::cell(cell.0, cell.1)),
                rules,
                frame_effects,
            )
            .map_err(|e| format!("Approach fallback destination: {e}"))?;
        } else {
            self.assign_null_destination(id, rules);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        Ok(None)
    }
}

/// `MapClass @ 0x00586FC0`, as Approach's DestroyableCliffs arm calls it
/// (`0x004D5B34`): of the destroyable-cliff tile under `target`
/// ([`crate::map::resolved_terrain::ResolvedTerrainGrid::destroyable_cliff_tile`]),
/// row by row, the cells whose subtile has an image (`0x005870D9`) and
/// that lie in the playfield (`Is_Cell_In_Playfield(cell, 1)`,
/// `0x005870EC`), the first whose Sqrt_Approx distance to `own`
/// (`0x00587127`) is strictly under the best so far, from 10000.0. With
/// none, the empty cell (0, 0) (`0x00ABD480`). A cell outside any
/// destroyable-cliff tile answers itself, as one without an IsoTile does
/// natively (`0x00587021..0x0058702A`).
fn destroyable_cliff_nearest_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: (u16, u16),
    own: (i16, i16),
) -> (i16, i16) {
    let terrain = resolved_terrain;
    let Some(tile) = terrain.and_then(|grid| grid.destroyable_cliff_tile(target.0, target.1))
    else {
        return (target.0 as i16, target.1 as i16);
    };
    let mut best = (0, 0);
    let mut best_distance = 10000.0_f64;
    for row in 0..tile.height {
        for column in 0..tile.width {
            let cell = (
                tile.origin.0.wrapping_add(i16::from(column)),
                tile.origin.1.wrapping_add(i16::from(row)),
            );
            if !tile.has_image(column, row)
                || !cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(cell.0), i32::from(cell.1)),
                    playfield_bounds,
                    terrain,
                )
            {
                continue;
            }
            let dx = i32::from(cell.0) - i32::from(own.0);
            let dy = i32::from(cell.1) - i32::from(own.1);
            let root = sqrt_approx_f32(X87Chop53::load_i32(dy * dy + dx * dx))
                .expect("a finite int32 has a finite root");
            let distance = f64::from(f32::from_bits(root.bits()));
            if distance < best_distance {
                best_distance = distance;
                best = cell;
            }
        }
    }
    best
}

fn approach_nav_center(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    target: NavTargetRef,
    cells: &NativeCellQuery<'_>,
) -> Result<DriveCoord, String> {
    let id = match target {
        NavTargetRef::Cell { rx, ry } => {
            let cell = TargetKind::Cell(rx, ry)
                .cell_identity(cells.terrain())
                .unwrap();
            let (x, y, z) = crate::sim::cell_kernel::native_cell_own_coords(cell, cells)
                .ok_or("NavCom Cell coordinate failed")?;
            return Ok(DriveCoord {
                x: x as i32,
                y: y as i32,
                z: z as i32,
            });
        }
        NavTargetRef::Object { id } => id,
    };
    super::ground_pose::target_get_coords(
        TargetKind::Entity(id),
        entities,
        voxel_anims,
        terrain_objects,
        Some(cells),
    )
    .ok_or_else(|| "retired Approach NavCom".to_owned())
}

/// The CloseRange= arm ahead of the search (`0x004D5D37..0x004D5F62`).
/// When the mover's cell centre lies at most 384 (`0x007E9240`) from the
/// Target's cell centre (the same cell or a neighbour), it asks for the
/// spot in its own cell that the Target's coordinate `target_center`
/// prefers ([`super::bump_crush::place_infantry_spot_in_cell`]). A spot strictly nearer
/// the Target's cell centre becomes its Locomotor's immediate destination
/// ([`Self::foot_force_immediate_destination`]; both callers pass no-move
/// false), and the body then sends it to the Target's cell. Answers
/// whether it did.
fn approach_close_range_spot(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    target: TargetKind,
    target_center: DriveCoord,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    use super::ground_pose::{position_world_coord, query_object_cell};
    use crate::sim::cell_kernel::{native_cell_own_xy, native_xy_distance};
    let terrain = resolved_terrain
        .as_ref()
        .ok_or("Approach requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let location = position_world_coord(
        &substrate
            .entities
            .get(id)
            .ok_or("Approach actor retired")?
            .position,
    );
    //4D5D4F..5DEB: the centre (vt+0x48) of this->GetCell() (vt+0x1BC),
    // then of a Techno Target's GetCell(), or of a Cell Target itself.
    let own_centre = native_cell_own_xy(query_object_cell(&cells, location), &cells);
    let target_centre = match target {
        TargetKind::Entity(target) => {
            // 4D5D83 tests the Techno bit before GetCell. Terrain
            // follows 4D5DCB's virtual+48 and the common Map565730.
            let coordinate = if let Some(target) = substrate.entities.get(target) {
                position_world_coord(&target.position)
            } else {
                super::ground_pose::target_get_coords(
                    TargetKind::Entity(target),
                    &substrate.entities,
                    &substrate.voxel_anims,
                    terrain_objects,
                    Some(&cells),
                )
                .ok_or("Approach Target retired")?
            };
            native_cell_own_xy(query_object_cell(&cells, coordinate), &cells)
        }
        TargetKind::Cell(..) => native_cell_own_xy(
            target
                .cell_identity(terrain)
                .ok_or("Approach Cell Target")?,
            &cells,
        ),
    };
    //4D5DF2..5E80: each centre's Cell again (Map 565730), then the XY
    // distance between their centres through Sqrt_Approx and ftol.
    let [ax, ay] = native_cell_own_xy(cells.lookup_world(own_centre[0], own_centre[1]), &cells);
    let [bx, by] = native_cell_own_xy(
        cells.lookup_world(target_centre[0], target_centre[1]),
        &cells,
    );
    let reach = native_xy_distance(ax - bx, ay - by);
    //4D5E84..5E93: FCOMP 384.0, TEST AH,0x41 admits equality.
    if reach > 384 {
        return Ok(false);
    }
    //4D5E99..5EC6: PlaceInfantryInCell(out, Target->Center, 0, 0, 1) on
    // this->GetCell().
    let cell = query_object_cell(&cells, location);
    let spot = super::bump_crush::place_infantry_spot_in_cell(
        &*interner,
        &mut *rng,
        &*substrate,
        resolved_terrain,
        rules,
        cell,
        target_center,
    )?;
    //4D5ECB..5F25: the spot's distance to the Target's cell centre, the
    // empty coordinate's from the origin.
    let [x, y] = spot.map_or([0, 0], |spot| [spot.x, spot.y]);
    if native_xy_distance(x - target_centre[0], y - target_centre[1]) >= reach {
        return Ok(false);
    }
    //4D5F2E..5F5F: Locomotor (+0x674) vt+0x78.
    let forced = foot_force_immediate_destination(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        spot,
        rules,
        registry,
    );
    forced?;
    Ok(true)
}

/// Whether an Approach candidate point will do: In_Range of it
/// (`TechnoClass::In_Range @ 0x006F7220`, at `0x004D622C` and
/// `0x004D6550`) or, for a CloseRange= mover (`close_range_target`, the
/// Target's coordinate), an XY distance to the Target under 307.2
/// (`0x007E9230`; `0x004D61A4..0x004D625C`, `0x004D64C0..0x004D6580`).
/// No weapon (an empty slot) fails the In_Range half at its
/// `0x006F7242` test; the CloseRange half never asks the weapon.
///
/// `memo` keeps what In_Range read of the attacker and the target for the
/// search's next candidates, as nothing is written between them; a
/// CloseRange= mover is picked up around each ([`approach_admits`]), so its
/// candidates keep nothing (VERA-only cost).
fn approach_accepts(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    point: DriveCoord,
    target: &TargetKind,
    weapon: Option<&crate::rules::weapon_type::WeaponType>,
    close_range_target: Option<DriveCoord>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    memo: &mut in_range::RangeMemo,
) -> Result<bool, String> {
    let actor = entities.get(id).ok_or("Approach actor retired")?;
    let cells = NativeCellQuery::canonical(terrain.ok_or("Approach requires map cells")?);
    let mut own_memo = in_range::RangeMemo::default();
    let memo = if close_range_target.is_some() {
        &mut own_memo
    } else {
        memo
    };
    let in_range = weapon.is_some_and(|weapon| {
        in_range::compute_in_range_kept(
            actor,
            (i64::from(point.x), i64::from(point.y), i64::from(point.z)),
            target,
            weapon,
            rules,
            interner,
            entities,
            terrain_objects,
            &cells,
            &combat::line_of_fire::LineOfFireInputs {
                overlay_grid: overlays,
                overlay_registry: registry,
                alliances: Some(alliances),
                buildings: Some(combat::line_of_fire::CellBuildings::of(occupancy, entities)),
            },
            memo,
        )
    });
    // The ftol'd distance is an integer: under 307.2 is at most 307.
    Ok(in_range
        || close_range_target.is_some_and(|target| {
            crate::sim::cell_kernel::native_xy_distance(point.x - target.x, point.y - target.y)
                <= 307
        }))
}

/// [`Self::approach_cell_is_clear`] for an Approach candidate. A
/// CloseRange= mover is picked up around it: Mark(UP) and Mark(DOWN)
/// (vt+0x124(0) and vt+0x124(1), `0x004D62C0..0x004D637D` and
/// `0x004D6586..0x004D664D`).
fn approach_admits(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    candidate: (i16, i16),
    close_range: bool,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    if close_range {
        foot_mark_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            id,
            rules,
            registry,
        );
    }
    let cells = NativeCellQuery::canonical(
        resolved_terrain
            .as_ref()
            .ok_or("Approach requires map cells")?,
    );
    let clear = approach_cell_is_clear(
        &substrate.raw_cell_occupation,
        &substrate.entities,
        interner,
        zone_grid_slot.as_ref(),
        resolved_terrain.as_ref(),
        overlay_grid.as_ref(),
        id,
        candidate,
        rules,
        &cells,
    );
    if close_range {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
        );
    }
    clear
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn approach_cell_passability_with_zone(
    raw_occupation: &RawCellOccupationGrid,
    zones: &ZoneGrid,
    overlays: Option<&OverlayGrid>,
    speed_type: crate::rules::locomotor_type::SpeedType,
    movement_zone: crate::rules::locomotor_type::MovementZone,
    source_zone: u32,
    candidate: (i16, i16),
    cells: &NativeCellQuery<'_>,
) -> cell_rect::IsClearToMoveResult {
    let cell = cell_rect::get_cellclass_in_query(
        Some(cells.terrain()),
        i32::from(candidate.0),
        i32::from(candidate.1),
        Some(cells),
    );
    cell_rect::check_cell_passability(
        &cell,
        cell_rect::CellPassabilityArgs {
            speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: Some(source_zone),
            movement_zone,
            level: None,
            is_bridge: true,
        },
        &cell_rect::CellPassabilityMap {
            terrain: Some(cells.terrain()),
            overlays,
            zones: Some(zones),
            native_cells: Some(cells),
            raw_occupation: Some(raw_occupation),
            listed_occupancy: None,
        },
    )
}

#[inline]
#[allow(clippy::too_many_arguments)]
fn approach_cell_is_clear_with_zone(
    raw_occupation: &RawCellOccupationGrid,
    zones: &ZoneGrid,
    overlays: Option<&OverlayGrid>,
    speed_type: crate::rules::locomotor_type::SpeedType,
    movement_zone: crate::rules::locomotor_type::MovementZone,
    source_zone: u32,
    candidate: (i16, i16),
    cells: &NativeCellQuery<'_>,
) -> bool {
    approach_cell_passability_with_zone(
        raw_occupation,
        zones,
        overlays,
        speed_type,
        movement_zone,
        source_zone,
        candidate,
        cells,
    )
    .admits()
}

fn approach_cell_is_clear(
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    candidate: (i16, i16),
    rules: &RuleSet,
    cells: &NativeCellQuery<'_>,
) -> Result<bool, String> {
    let (actor, actor_status) = entities
        .get_with_status(id)
        .ok_or("Approach actor retired")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Approach mover type absent")?;
    let zones = zone_grid.ok_or("Approach requires zones")?;
    let source = coord_cell(foot_navigation_coordinate(entities, terrain, id)?);
    let zone = zones
        .get_zone_id_native_in_query(
            cells.terrain(),
            (source.0 as u16, source.1 as u16),
            object.movement_zone,
            actor_status.on_bridge(),
            Some(cells),
        )
        .ok_or("Approach source zone absent")?;
    Ok(approach_cell_is_clear_with_zone(
        raw_occupation,
        zones,
        overlays,
        object.speed_type,
        object.movement_zone,
        zone,
        candidate,
        cells,
    ))
}

/// The bridge flag of the zone lookup that every candidate cell is compared
/// with ([`RuleSet::approach_reads_bridge_ahead`]).
fn approach_source_bridge(
    cells: &NativeCellQuery<'_>,
    navigation: DriveCoord,
    current: DriveCoord,
    on_bridge: bool,
    in_tube: bool,
    rules: &RuleSet,
) -> Result<bool, String> {
    if !rules.approach_reads_bridge_ahead() {
        return Ok(on_bridge);
    }
    super::ground_pose::navigation_should_be_on_bridge(
        cells, navigation, current, on_bridge, in_tube,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_approach_key(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    occupancy: &OccupancyGrid,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    bombs: Option<&BombList>,
    terrain: &ResolvedTerrainGrid,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    actor: &crate::sim::game_entity::GameEntity,
    actor_status: crate::sim::entity_store::HotStatus,
    actor_mission: crate::sim::mission::MissionCom,
    object: &crate::rules::object_type::ObjectType,
    id: u64,
    target: TargetKind,
    rules: &RuleSet,
) -> Option<ApproachKey> {
    let selection_world = bombs.map(|bombs| WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: Some(occupancy),
    });
    let actor_in_tube = entities.active_tube(id).is_some();
    let (weapon_index, selected) = foot_target_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        selection_world.as_ref(),
        Some(terrain),
        overlays,
        binary_frame,
        actor,
        object,
        target,
        rules,
    )?;
    let (weapon_ptr, warhead_ptr) = selected.map_or((0, 0), |s| {
        (
            std::ptr::from_ref(s.weapon) as usize,
            std::ptr::from_ref(s.warhead) as usize,
        )
    });
    let weapon_range =
        combat::combat_weapon::weapon_range(actor, object, weapon_index, entities, rules, interner);
    let source_nav = foot_navigation_coordinate(entities, Some(terrain), id).ok()?;
    let cells = NativeCellQuery::canonical(terrain);
    let is_high_flying = super::air_movement::is_high_flying_in_query(
        actor,
        actor_status,
        &cells,
        Some((rules, interner)),
    );
    let (target_coord, target_on_bridge, target_owner, target_type_ref, target_cloaked) =
        match target {
            TargetKind::Entity(tid) => {
                if let Some((t, t_core)) = entities.get_with_core(tid) {
                    let t_status = t_core.status();
                    if !t_core.is_alive() || t_status.in_limbo() {
                        return None;
                    }
                    (
                        Some(super::ground_pose::position_world_coord(&t.position)),
                        !t.category().is_structure() && t_status.on_bridge(),
                        Some(t.owner()),
                        Some(t.type_ref()),
                        entities.cloak(tid).is_some_and(|c| c.is_fully_cloaked()),
                    )
                } else if let Some(tobj) = terrain_objects.objects().get(&tid) {
                    let c = tobj.world_coord();
                    (
                        Some(DriveCoord {
                            x: c.x,
                            y: c.y,
                            z: c.z,
                        }),
                        false,
                        None,
                        None,
                        false,
                    )
                } else {
                    return None;
                }
            }
            TargetKind::Cell(..) => (None, false, None, None, false),
        };
    let nav_com = actor.navigation.nav_com();
    let nav_coord = match nav_com {
        Some(NavTargetRef::Object { id: nid }) => approach_nav_center(
            entities,
            voxel_anims,
            terrain_objects,
            NavTargetRef::Object { id: nid },
            &cells,
        )
        .ok(),
        _ => None,
    };
    let owner = actor.owner();
    let house_threat_gen = houses
        .get(&owner)
        .map_or(0, |house| house.spatial_threat_generation());
    let coeff_bits = actor
        .navigation
        .path_threat_coefficient_for_team(teams.member_avoids_threats(id))
        .bits();
    Some(ApproachKey {
        owner,
        type_ref: actor.type_ref(),
        actor_coord: super::ground_pose::position_world_coord(&actor.position),
        source_nav,
        actor_on_bridge: actor_status.on_bridge(),
        actor_in_tube,
        actor_in_playfield: actor_status.in_playfield(),
        active_locomotor: actor.locomotor.as_ref().map(|l| l.active_kind()),
        is_high_flying,
        lift_target: actor.lift().target(),
        mission: actor_mission.current().known(),
        target,
        nav_com,
        nav_queue_empty: actor.navigation.nav_queue().is_empty(),
        veterancy_rank: actor.veterancy.rank(),
        weapon_index,
        weapon_range,
        weapon_ptr,
        warhead_ptr,
        drain_active: actor.drain.target().is_some(),
        in_bunker: actor.bunker.link().installed_in().is_some(),
        in_open_transport: actor.passenger_role().in_open_transport(),
        passive_acquired: rules.ares_form()
            && entities
                .passive_scan(id)
                .is_some_and(|scan| scan.acquired()),
        house_threat_gen,
        coeff_bits,
        target_coord,
        target_on_bridge,
        target_owner,
        target_type_ref,
        target_cloaked,
        nav_coord,
    })
}

#[allow(clippy::too_many_arguments)]
fn plan_foot_approach_readonly(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    bombs: Option<&BombList>,
    zones: &ZoneGrid,
    path_grid: Option<&PathGrid>,
    terrain: &ResolvedTerrainGrid,
    overlays: Option<&OverlayGrid>,
    memos: &ApproachThreatMemoCache,
    hierarchy_gen: (u64, u64),
    slot: EntitySlot,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Option<BatchedApproach> {
    if unit_approach_head(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        Some(occupancy),
        session,
        alliances,
        houses,
        bombs,
        Some(terrain),
        overlays,
        id,
        rules,
    )
    .is_some()
    {
        return None;
    }
    let target = entities.attack_target_at(slot).target()?;
    let actor_in_tube = entities.active_tube_at(slot).is_some();
    let actor_status = entities.status_at(slot);
    let actor = entities.get_slot(slot)?;
    if actor.infantry_deploy_doing()
        || !actor.navigation.nav_queue().is_empty()
        || matches!(target, TargetKind::Entity(tid) if actor.lift().target() == Some(tid))
    {
        return None;
    }
    let object = interner.object_type(actor.type_ref(), rules)?;
    if object.close_range
        || object.hunter_seeker
        || (actor.category().is_infantry() && object.vehicle_thief)
    {
        return None;
    }
    if actor.category().is_infantry() && rules.infantry_auto_deploy_for(object) {
        return None;
    }
    if matches!(target, TargetKind::Cell(rx, ry) if terrain.is_destroyable_cliff(rx, ry)) {
        return None;
    }
    if !matches!(
        actor.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) || actor.locomotor.is_none()
        || !match target {
            TargetKind::Cell(..) => true,
            TargetKind::Entity(target_id) => {
                entities.contains(target_id) || terrain_objects.objects().contains_key(&target_id)
            }
        }
    {
        return None;
    }
    let binary_frame = session.binary_frame();
    let selection_world = bombs.map(|bombs| WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: Some(occupancy),
    });
    let (index, selected) = foot_target_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        selection_world.as_ref(),
        Some(terrain),
        overlays,
        binary_frame,
        actor,
        object,
        target,
        rules,
    )?;
    let weapon = selected.map(|s| s.weapon);
    // Single-object deferral for Ares `SubjectToBuildings=yes` weapons, whose
    // LoS checks live gate traversability (`BuildingClass::IsTraversable`).
    if rules.ares()
        && weapon.is_some_and(|w| {
            rules
                .weapon_projectile(w)
                .is_some_and(|p| p.bullet_type_ext.subject_to_solid)
        })
    {
        return None;
    }
    let identity = target.cell_identity(terrain);
    let target_reference = NavTargetRef::from(target);
    let cells = NativeCellQuery::canonical(terrain);
    let raw_range =
        combat::combat_weapon::weapon_range(actor, object, index, entities, rules, interner);
    let mut range = raw_range;
    if range >= 512 {
        range -= 128;
    }
    let los = combat::line_of_fire::LineOfFireInputs {
        overlay_grid: overlays,
        overlay_registry: registry,
        alliances: Some(alliances),
        buildings: Some(combat::line_of_fire::CellBuildings::of(occupancy, entities)),
    };
    let can_fire = match (weapon, identity) {
        (None, _) => false,
        (Some(weapon), Some(identity)) => in_range::cell_target_in_range(
            actor,
            identity,
            weapon,
            rules,
            interner,
            terrain,
            &los,
            Some(entities),
        )?,
        (Some(_), None) => crate::sim::combat::in_range::can_fire_at_target_in_query_with_world(
            entities,
            terrain_objects,
            overlays,
            binary_frame,
            rules,
            interner,
            id,
            &target,
            &cells,
            Some(alliances),
            &los,
            Some(&target),
            selection_world.as_ref(),
        ),
    };
    // A queued attack can start and dispatch in the same visit. Model the
    // promotion on a copy. The commit checks the actual mission, weapon,
    // target, navigation and world again, so a held order cannot use it.
    let mut actor_mission = entities.mission_at(slot);
    if actor_mission.queued().known() == Some(MissionType::Attack) {
        actor_mission.promote_queue(binary_frame);
    }
    let mission = actor_mission.current().known();
    let human = houses
        .get(&actor.owner())
        .is_none_or(|h| h.is_controlled_by_human(session.rule_policy()));
    let passive_target = rules.ares_form() && entities.passive_scan_at(slot).acquired();
    let may_approach = object.can_approach_target
        && actor.drain.target().is_none()
        && actor.bunker.link().installed_in().is_none()
        && !(actor.passenger_role().in_open_transport() || passive_target);
    if !can_fire
        && (mission == Some(MissionType::Sticky)
            || !may_approach
                && !(mission == Some(MissionType::Attack)
                    || human && mission == Some(MissionType::AreaGuard)
                    || !human && mission == Some(MissionType::Hunt)))
    {
        // Defer target-drop arm to serial path.
        return None;
    }
    let mut clear_nav = false;
    if let Some(nav) = actor.navigation.nav_com()
        && object.can_recalc_approach_target
        && !can_fire
    {
        let own = approach_nav_center(
            entities,
            voxel_anims,
            terrain_objects,
            target_reference,
            &cells,
        )
        .ok()?;
        let nav_pos =
            approach_nav_center(entities, voxel_anims, terrain_objects, nav, &cells).ok()?;
        clear_nav = distance_3d_leptons([own.x, own.y, own.z], [nav_pos.x, nav_pos.y, nav_pos.z])
            > range.wrapping_mul(rules.general.approach_target_reset_multiplier);
    }
    let key = build_approach_key(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        occupancy,
        alliances,
        teams,
        houses,
        bombs,
        terrain,
        overlays,
        binary_frame,
        actor,
        actor_status,
        actor_mission,
        object,
        id,
        target,
        rules,
    )?;
    let has_nav_after_clear = !clear_nav && actor.navigation.nav_com().is_some();
    if has_nav_after_clear
        && !super::air_movement::is_high_flying_in_query(
            actor,
            actor_status,
            &cells,
            Some((rules, interner)),
        )
        || can_fire && actor_status.in_playfield()
    {
        return (!clear_nav).then_some(BatchedApproach {
            key,
            plan: FootApproachPlan::NoOp,
        });
    }
    let foundation = match target {
        TargetKind::Entity(tid) => entities
            .get(tid)
            .filter(|t| t.category().is_structure())
            .map(|t| {
                let (width, height) = t.seldom.type_facts.foundation().dimensions();
                (i32::from(width), i32::from(height))
            }),
        TargetKind::Cell(..) => None,
    };
    let mut radius = approach_search_radius(range, actor.category(), foundation);
    let own = approach_nav_center(
        entities,
        voxel_anims,
        terrain_objects,
        target_reference,
        &cells,
    )
    .ok()?;
    let target_cell = ((own.x / 256) as i16, (own.y / 256) as i16);
    let source = super::ground_pose::position_world_coord(&actor.position);
    let facing = facing16_between([own.x, own.y], [source.x, source.y]);
    let facing_byte = ((u32::from(facing) + 128) >> 8) as u8;
    let target_bridge = match target {
        TargetKind::Cell(..) => cells.flags(identity?) & 0x100 != 0,
        TargetKind::Entity(tid) => entities
            .get_with_status(tid)
            .is_some_and(|(t, t_status)| {
                !t.category().is_structure() && t_status.on_bridge()
            }),
    };
    let category = actor.category();
    let flies = actor
        .locomotor
        .as_ref()
        .is_some_and(|loco| loco.active_kind() == LocomotorKind::Jumpjet);
    // 4D5F6F target+50 ground/flags probe (inside detached_stamps).
    if let Some(identity) = identity {
        in_range::native_cell_range_coords(identity, &cells)?;
    } else {
        in_range::resolve_target_coords_3d(
            &target,
            entities,
            terrain_objects,
            rules,
            interner,
            &cells,
        )?;
    }
    let full_map_span = 2 * i32::from(crate::map::cell_index::MAX_CELL_SIDE);
    if radius / 256 > full_map_span {
        let (x, y) = (i32::from(target_cell.0), i32::from(target_cell.1));
        let dx = x.abs().max((i32::from(terrain.width()) - x).abs());
        let dy = y.abs().max((i32::from(terrain.height()) - y).abs());
        radius = radius.min((dx + dy + 2) * 256 + radius % 256);
    }
    let mut retained_candidate = target_cell;
    let mut chosen: Option<(i16, i16)> = None;
    let mut skipped_for_raw_occ = false;
    let mut range_memo = in_range::RangeMemo::default();
    let approach_movement_zone = object.movement_zone;
    let approach_speed_type = object.speed_type;
    let source_nav = foot_navigation_coordinate(entities, Some(terrain), id).ok()?;
    let start = coord_cell(source_nav);
    let source_bridge = super::ground_pose::navigation_should_be_on_bridge(
        &cells,
        source_nav,
        source,
        actor_status.on_bridge(),
        actor_in_tube,
    )
    .ok()?;
    let source_zone = zones.get_zone_id_native_in_query(
        terrain,
        (start.0 as u16, start.1 as u16),
        approach_movement_zone,
        approach_source_bridge(
            &cells,
            source_nav,
            source,
            actor_status.on_bridge(),
            actor_in_tube,
            rules,
        )
        .ok()?,
        Some(&cells),
    )?;
    let coeff = actor
        .navigation
        .path_threat_coefficient_for_team(teams.member_avoids_threats(id));
    let zone_costs =
        ApproachThreatMemoCache::path_key(houses, actor.owner(), approach_movement_zone, coeff)
            .and_then(|key| memos.get_prepared(hierarchy_gen, &key));
    'rings: while chosen.is_none() && radius > 204 {
        for offset in OFFSETS {
            let direction = (i16::from(facing_byte).wrapping_add(offset) as u16) << 8;
            let [x, y] = facing_step_world_xy([own.x, own.y], direction, radius);
            let radial = ((x / 256) as i16, (y / 256) as i16);
            let mut point = DriveCoord::from(cell_center(radial.into(), 0));
            point.z = in_range::native_ground_target_z(point.x, point.y, &cells)? as i32;
            if !approach_accepts(
                occupancy,
                entities,
                interner,
                terrain_objects,
                alliances,
                Some(terrain),
                overlays,
                id,
                point,
                &target,
                weapon,
                None,
                rules,
                registry,
                &mut range_memo,
            )
            .ok()?
            {
                continue;
            }
            retained_candidate = radial;
            if !cell_rect::cell_is_in_playfield_height_aware_in_query(
                (i32::from(radial.0), i32::from(radial.1)),
                playfield_bounds,
                Some(terrain),
                Some(&cells),
            ) {
                continue;
            }
            let mut candidate = radial;
            let radial_pass = approach_cell_passability_with_zone(
                raw_occupation,
                zones,
                overlays,
                approach_speed_type,
                approach_movement_zone,
                source_zone,
                candidate,
                &cells,
            );
            let mut admitted = radial_pass.admits();
            if matches!(radial_pass, cell_rect::IsClearToMoveResult::Occupied { .. }) {
                skipped_for_raw_occ = true;
            }
            if !admitted && !category.is_infantry() {
                for direction in 0..8 {
                    let (dx, dy) = cell_delta_unchecked(direction);
                    candidate = (
                        candidate.0.wrapping_add(dx as i16),
                        candidate.1.wrapping_add(dy as i16),
                    );
                    if approach_accepts(
                        occupancy,
                        entities,
                        interner,
                        terrain_objects,
                        alliances,
                        Some(terrain),
                        overlays,
                        id,
                        DriveCoord::from(cell_center(candidate.into(), 0)),
                        &target,
                        weapon,
                        None,
                        rules,
                        registry,
                        &mut range_memo,
                    )
                    .ok()?
                    {
                        let neighbor_pass = approach_cell_passability_with_zone(
                            raw_occupation,
                            zones,
                            overlays,
                            approach_speed_type,
                            approach_movement_zone,
                            source_zone,
                            candidate,
                            &cells,
                        );
                        if neighbor_pass.admits() {
                            admitted = true;
                            retained_candidate = candidate;
                            break;
                        }
                        if matches!(
                            neighbor_pass,
                            cell_rect::IsClearToMoveResult::Occupied { .. }
                        ) {
                            skipped_for_raw_occ = true;
                        }
                    }
                }
            }
            if !admitted {
                continue;
            }
            if flies {
                chosen = Some(candidate);
                break 'rings;
            }
            let candidate_bridge = cells.flags(cells.lookup(candidate)) & 0x100 != 0;
            if estimate_zone_cost(
                playfield_bounds,
                entities,
                interner,
                teams,
                houses,
                Some(zones),
                Some(terrain),
                id,
                candidate,
                target_cell,
                candidate_bridge,
                target_bridge,
                rules,
                zone_costs,
            )
            .ok()?
                <= chebyshev(candidate, target_cell) + 8
            {
                chosen = Some(candidate);
                break 'rings;
            }
            if estimate_zone_cost(
                playfield_bounds,
                entities,
                interner,
                teams,
                houses,
                Some(zones),
                Some(terrain),
                id,
                start,
                candidate,
                source_bridge,
                candidate_bridge,
                rules,
                zone_costs,
            )
            .ok()?
                <= chebyshev(start, candidate) + 8
            {
                chosen = Some(candidate);
                break 'rings;
            }
        }
        radius -= 256;
    }
    if let Some(cell) = chosen {
        // Touch native_cell_identity inside detached_stamps so off-map Dummy
        // stamps safely defer to the serial path.
        let _ = terrain.native_cell_identity(cell);
        return Some(BatchedApproach {
            key,
            plan: FootApproachPlan::AssignCell {
                clear_nav,
                cell,
                skipped_for_raw_occ,
            },
        });
    }
    let fallback = approach_fallback(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        Some(zones),
        path_grid,
        Some(terrain),
        overlays,
        binary_frame,
        id,
        retained_candidate,
        rules,
        &cells,
    )
    .ok()?;
    Some(BatchedApproach {
        key,
        plan: FootApproachPlan::Exhausted {
            clear_nav,
            fallback,
        },
    })
}

/// Precompute `approach_foot_target` ring searches in parallel for deferred
/// Phase 1 Foots that are due to approach a target this pass.
#[allow(clippy::too_many_arguments)]
pub(crate) fn answer_batched_approaches(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    bombs: Option<&BombList>,
    map: &WorldMap,
    trigger_runtime: &TriggerRuntime,
    path_batch_active: bool,
    approach_threat_memos: &mut ApproachThreatMemoCache,
    approach_batch: &mut ApproachBatch,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    initial_logic: &[u64],
    deferred_phase1: &[usize],
) {
    approach_batch.clear();
    if !path_batch_active
        || deferred_phase1.is_empty()
        || trigger_runtime.module_decides(vera20k_wasm_ext_abi::decide::EVENT_APPROACH_POINT)
    {
        return;
    }
    #[cfg(test)]
    if super::approach_oracle_seam::has_approach_returns() {
        return;
    }
    let (Some(terrain), Some(zones)) = (map.resolved_terrain.as_ref(), map.zone_grid.as_ref())
    else {
        return;
    };
    let frame = session.binary_frame();
    let hierarchy_gen = zones.hierarchy_generation();
    let mut jobs: Vec<(EntitySlot, u64)> = Vec::new();
    let mut memo_keys: Vec<ApproachThreatMemoKey> = Vec::new();
    for &idx in deferred_phase1 {
        let id = initial_logic[idx];
        let Some(slot) = entities.slot_of(id) else {
            continue;
        };
        let cat = entities.category_at(slot);
        if !matches!(cat, EntityCategory::Unit | EntityCategory::Infantry) {
            continue;
        }
        let Some(target) = entities.attack_target_at(slot).target() else {
            continue;
        };
        let status = entities.status_at(slot);
        if !status.is_object_alive() || status.in_limbo() || status.is_dying() {
            continue;
        }
        let Some(entity) = entities.get_slot(slot) else {
            continue;
        };
        if entity.infantry_deploy_doing()
            || !entity.navigation.nav_queue().is_empty()
            || matches!(target, TargetKind::Entity(tid) if entity.lift().target() == Some(tid))
        {
            continue;
        }
        let actor_mission = entities.mission_at(slot);
        let mission = actor_mission.current().known();
        let handler_due = actor_mission.queued() == MissionId::NONE
            && entities.mission_handler_due_at(slot, frame)
            && matches!(
                mission,
                Some(
                    MissionType::Attack
                        | MissionType::Hunt
                        | MissionType::AreaGuard
                        | MissionType::Patrol
                        | MissionType::Rescue
                )
            );
        let queued_attack = actor_mission.queued().known() == Some(MissionType::Attack);
        let reach_block_due = !handler_due
            && !queued_attack
            && entity.navigation.nav_com().is_none()
            && teams.team_of(id).is_none();
        if !handler_due && !reach_block_due && !queued_attack {
            continue;
        }
        let Some(object) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if object.close_range
            || object.hunter_seeker
            || (cat.is_infantry() && object.vehicle_thief)
        {
            continue;
        }
        if cat.is_infantry() && rules.infantry_auto_deploy_for(object) {
            continue;
        }
        if matches!(target, TargetKind::Cell(rx, ry) if terrain.is_destroyable_cliff(rx, ry)) {
            continue;
        }
        let coeff = entity
            .navigation
            .path_threat_coefficient_for_team(teams.member_avoids_threats(id));
        if let Some(key) =
            ApproachThreatMemoCache::path_key(houses, entity.owner(), object.movement_zone, coeff)
            && !memo_keys.contains(&key)
        {
            memo_keys.push(key);
        }
        jobs.push((slot, id));
    }
    if jobs.is_empty() {
        return;
    }
    approach_threat_memos.prepare_keys(hierarchy_gen, memo_keys);
    let dummy = crate::sim::world::effective_shared_cell_dummy(
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
    );
    let path_grid = map.path_grid.as_deref();
    let overlays = map.overlay_grid.as_ref();
    let memos = &*approach_threat_memos;
    let mut answers: Vec<(u64, Option<BatchedApproach>)> =
        crate::sim::parallel::filter_map_indices(jobs.len(), |i| {
            let (slot, id) = jobs[i];
            let (answer, stamped) = dummy.detached_stamps(|| {
                plan_foot_approach_readonly(
                    playfield_bounds,
                    playfield_size_height,
                    occupancy,
                    raw_occupation,
                    entities,
                    voxel_anims,
                    interner,
                    terrain_objects,
                    session,
                    alliances,
                    teams,
                    houses,
                    bombs,
                    zones,
                    path_grid,
                    terrain,
                    overlays,
                    memos,
                    hierarchy_gen,
                    slot,
                    id,
                    rules,
                    registry,
                )
            });
            (!stamped)
                .then_some(answer)
                .flatten()
                .map(|a| (id, Some(a)))
        });
    answers.sort_unstable_by_key(|&(id, _)| id);
    *approach_batch = ApproachBatch {
        answers,
        hierarchy_gen,
        building_changes: occupancy.building_changes(),
        overlay_writes: map
            .overlay_grid
            .as_ref()
            .map_or(0, OverlayGrid::cell_writes),
        terrain_epoch: terrain_objects.membership_epoch(),
        alliance_writes: alliances.writes(),
        owner_changes: entities.owner_changes(),
        raw_occ_writes: raw_occupation.writes(),
    };
}

#[allow(clippy::too_many_arguments)]
fn take_validated_batched_approach(
    approach_batch: &mut ApproachBatch,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    bombs: Option<&BombList>,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlay_grid: Option<&OverlayGrid>,
    trigger_runtime: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Option<FootApproachPlan> {
    if approach_batch.is_empty() {
        return None;
    }
    let direct_pursuit = entities
        .get(id)
        .and_then(|actor| interner.object_type(actor.type_ref(), rules))
        .is_some_and(|object| {
            rules.approach_target_pursuit_for(object) || approach_stop_when_in_range(object, rules)
        });
    if direct_pursuit {
        // These two keys change the destination outside the parallel
        // planner's geometry (target-as-destination or an early stop), so
        // their actors take the serial Approach.
        return None;
    }
    let index = approach_batch
        .answers
        .binary_search_by_key(&id, |&(actor_id, _)| actor_id)
        .ok()?;
    let answer = approach_batch.answers[index].1.take()?;
    if trigger_runtime.module_decides(vera20k_wasm_ext_abi::decide::EVENT_APPROACH_POINT) {
        return None;
    }
    let (terrain, zones) = (resolved_terrain?, zone_grid?);
    if zones.hierarchy_generation() != approach_batch.hierarchy_gen
        || occupancy.building_changes() != approach_batch.building_changes
        || overlay_grid.map_or(0, OverlayGrid::cell_writes) != approach_batch.overlay_writes
        || terrain_objects.membership_epoch() != approach_batch.terrain_epoch
        || alliances.writes() != approach_batch.alliance_writes
        || entities.owner_changes() != approach_batch.owner_changes
    {
        return None;
    }
    if unit_approach_head(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        Some(occupancy),
        session,
        alliances,
        houses,
        bombs,
        Some(terrain),
        overlay_grid,
        id,
        rules,
    )
    .is_some()
    {
        return None;
    }
    let (actor, core, mission) = entities.get_with_core_and_mission(id)?;
    let actor_status = core.status();
    let actor_mission = *mission;
    let target = core.attack_target().target()?;
    if actor.infantry_deploy_doing() {
        return None;
    }
    let object = interner.object_type(actor.type_ref(), rules)?;
    let live_key = build_approach_key(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        occupancy,
        alliances,
        teams,
        houses,
        bombs,
        terrain,
        overlay_grid,
        session.binary_frame(),
        actor,
        actor_status,
        actor_mission,
        object,
        id,
        target,
        rules,
    )?;
    if live_key != answer.key {
        return None;
    }
    let raw_occ_changed = raw_occupation.writes() != approach_batch.raw_occ_writes;
    match answer.plan {
        FootApproachPlan::NoOp => Some(FootApproachPlan::NoOp),
        FootApproachPlan::AssignCell {
            clear_nav,
            cell,
            skipped_for_raw_occ,
        } => {
            if raw_occ_changed {
                if skipped_for_raw_occ {
                    return None;
                }
                let cells = NativeCellQuery::canonical(terrain);
                let still_clear = approach_cell_is_clear(
                    raw_occupation,
                    entities,
                    interner,
                    Some(zones),
                    Some(terrain),
                    overlay_grid,
                    id,
                    cell,
                    rules,
                    &cells,
                )
                .unwrap_or(false);
                if !still_clear {
                    return None;
                }
            }
            Some(FootApproachPlan::AssignCell {
                clear_nav,
                cell,
                skipped_for_raw_occ,
            })
        }
        FootApproachPlan::Exhausted {
            clear_nav,
            fallback,
        } => {
            if raw_occ_changed {
                return None;
            }
            Some(FootApproachPlan::Exhausted {
                clear_nav,
                fallback,
            })
        }
    }
}

fn approach_fallback(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    retained: (i16, i16),
    rules: &RuleSet,
    cells: &NativeCellQuery<'_>,
) -> Result<Option<(u16, u16)>, String> {
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let actor_in_tube = entities.active_tube(id).is_some();
    let (actor, actor_status) = entities
        .get_with_status(id)
        .ok_or("Approach actor retired")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Approach mover type absent")?;
    let source = foot_navigation_coordinate(entities, terrain, id)?;
    //4D6994 reads the retained candidate before sourceShouldBeOnBridge.
    let bridge_aware = cells.flags(cells.lookup(retained)) & 0x100 != 0;
    let should_bridge = super::ground_pose::navigation_should_be_on_bridge(
        cells,
        source,
        super::ground_pose::position_world_coord(&actor.position),
        actor_status.on_bridge(),
        actor_in_tube,
    )?;
    let source = coord_cell(source);
    let zone = zone_grid
        .ok_or("Approach requires zones")?
        .get_zone_id_native_in_query(
            cells.terrain(),
            (source.0 as u16, source.1 as u16),
            object.movement_zone,
            should_bridge,
            Some(cells),
        )
        .ok_or("Approach source zone absent")?;
    map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("Approach requires map dimensions")?;
    Ok(nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        (i32::from(retained.0), i32::from(retained.1)),
        NearbyArgs {
            allow_bridge_cells: false,
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: object.speed_type,
                    required_zone_id: (zone != u32::MAX).then_some(zone),
                    movement_zone: object.movement_zone,
                    bridge_aware_zone: bridge_aware,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0)))
}

/// Foot4D5B97..4D5BEE: building dimensions expand the search radius before
/// Infantry RTTI15 subtracts281.6; the other represented class subtracts179.2.
/// Integral inputs permit integer-only truncation toward zero, preserving
/// CRT ftol's consumed low i32 and the wrapping foundation addition.
/// Executed controls: fv_cell_attack/cleg_approach_vectors.json (original CRT,
/// both ambient precision controls); no host floating-point math is needed.
fn approach_search_radius(
    range: i32,
    class: EntityCategory,
    foundation: Option<(i32, i32)>,
) -> i32 {
    let range = foundation.map_or(range, |(width, height)| {
        range.wrapping_add(width.wrapping_add(height).wrapping_mul(64))
    });
    let whole = if class.is_infantry() {
        281
    } else {
        179
    };
    // Original ftol truncates toward zero into i64, then consumes its low
    // i32. For a negative intermediate the fractional part truncates up;
    // the low word can wrap at i32::MIN (native corpus boundary controls).
    let subtraction = whole + i32::from(range > whole);
    let radius = range.wrapping_sub(subtraction).max(0);
    if radius > 0 { radius.max(256) } else { 0 }
}

/// The BalloonHover arm once SelectWeapon has answered
/// (`0x007415BA..0x007415F8`): a selected weapon whose `Projectile=` (+0xA0)
/// is `Vertical=` (+0x2C0) makes the Target the destination; no weapon, no
/// projectile or a level one goes on to the next arm.
fn balloon_hover_destination(
    weapon: Option<&crate::rules::weapon_type::WeaponType>,
    target: TargetKind,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    rules
        .weapon_projectile(weapon?)
        .is_some_and(|projectile| projectile.vertical)
        .then_some(NavTargetRef::from(target))
}
