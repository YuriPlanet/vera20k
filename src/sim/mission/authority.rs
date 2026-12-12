//! Exact Mission authority and category-aware wrapper transactions.
//!
//! LIVE since the authority flip: player commands queue through
//! [`Simulation::mission_queue_exact`] (the event-execute shape), and the
//! per-object AI host promotes queued missions through
//! [`Simulation::mission_host_promote`] (the per-category AI Ready→Commence
//! shape). The methods preserve native base transitions, Aircraft leaf policy,
//! synchronous Queue/Ready/Commence order, and the verified Target/NavCom
//! wrapper order.  Concrete setters use a two-phase provider so unavailable
//! effects cannot leave a partially-written transaction.
//!
//! Readiness inputs: the Unit world lookups (Radio contact slot 0, the
//! building-under stored-order lookup, `WeaponsFactory=`) are live through
//! [`LiveReadyInputProvider`]. The locomotor moving state is live for all six
//! families that can reach this gate, derived per gate evaluation by
//! [`crate::sim::movement::ready_producer`] — native makes a fresh locomotor
//! call at each of its own gate sites rather than caching one per frame. The
//! signed object height (`Get_Height`) is read from the object's position on
//! the moving path.

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::components::NavTargetRef;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

#[cfg(any(test, feature = "test-support"))]
use super::concrete_effects::UnavailableConcreteMissionEffects;
use super::concrete_effects::{
    AuthorityUnavailable, ConcreteMissionEffects, ConcreteSetterRequest,
    RepresentedConcreteMissionEffects, RepresentedPrepared,
};
use super::readiness::{
    AircraftReadyView, BuildingReadyView, InfantryReadyView, ReadyLeptonPoint, ReadyResult,
    ReadyUnavailable, UnitReadyBuilding, UnitReadyContact, UnitReadyView, UnitReadyWorld,
    aircraft_ready_to_commence, building_ready_to_commence, infantry_ready_to_commence,
    unit_ready_to_commence,
};
use super::verb::{self, QueueContinuation};
use super::{MissionCom, MissionId};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;

mod ready_private {
    pub trait Sealed {}
}

/// SuspendedTarCom (`TechnoClass+0x2B8`): the target
/// `TechnoClass::Override_Mission @ 0x007013A0` archives from TarCom
/// (`+0x2B4`) before the override's own target ([`Self::archive`]), and
/// `TechnoClass::Restore_Mission @ 0x007013E0` hands back to Assign_Target
/// without clearing it. A megamission retask, a team's unlink and pointer
/// expiry drop it ([`Self::clear`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct SuspendedTarget {
    target: Option<crate::sim::combat::TargetKind>,
}

impl SuspendedTarget {
    /// The archived target.
    pub const fn target(self) -> Option<crate::sim::combat::TargetKind> {
        self.target
    }

    /// Override_Mission's archive of the live TarCom.
    pub(crate) fn archive(
        &mut self,
        target: Option<crate::sim::combat::TargetKind>,
        _: crate::sim::game_entity::NameNote,
    ) {
        self.target = target;
    }

    /// Drop the archived target.
    pub(crate) fn clear(&mut self) {
        self.target = None;
    }

    /// Install a fixture's archived target.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, target: Option<crate::sim::combat::TargetKind>) {
        self.archive(target, crate::sim::game_entity::NameNote::fixture());
    }
}

/// Entity-local category wrapper for `Queue_Mission(requested, false)`.
///
/// Receiver special-damage branches already hold the target's mutable entity
/// and must make the queued selector visible before the next ordered receiver.
/// `commence=false` performs no readiness query or synchronous promotion.
/// `AircraftClass::Queue_Mission @ 0x0041BA90`'s filter, then
/// `MissionClass::Queue_Mission @ 0x005B35E0` with `commence_now` false.
pub(crate) fn queue_entity_mission_deferred(
    entity: &mut crate::sim::game_entity::GameEntity,
    mission: &mut MissionCom,
    requested: MissionId,
) -> bool {
    if !aircraft_allows(entity, *mission, requested) {
        return false;
    }
    verb::queue_base(mission, requested) == QueueContinuation::Continue
}

/// Queue `mission` (commence_now = false) on `id`, if still stored.
pub(crate) fn queue_mission(entities: &mut EntityStore, id: u64, mission: super::MissionType) {
    if let Some((entity, entity_mission)) = entities.get_mut_with_mission(id) {
        queue_entity_mission_deferred(entity, entity_mission, MissionId::from_known(mission));
    }
}

const AIRCRAFT_ACTION_EXCEPTION: MissionId = MissionId::from_raw(0x1e);
const MISSION_GUARD: MissionId = MissionId::from_raw(5);
/// Mission id 1, the `[Attack]` control entry. The selector every ground
/// locomotor overrides onto when an object it is not allied with stands in the
/// way of its next step.
const MISSION_ATTACK: MissionId = MissionId::from_raw(1);
const AIRCRAFT_PROTECTED: [MissionId; 5] = [
    MissionId::from_raw(4),
    MissionId::from_raw(0x1a),
    MissionId::from_raw(0x1b),
    MissionId::from_raw(0x1e),
    MissionId::from_raw(0x1f),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OverridePacket {
    pub(crate) mission: MissionId,
    pub(crate) combat_target: Option<TargetKind>,
    pub(crate) destination: Option<NavTargetRef>,
}

#[derive(Debug, thiserror::Error)]
pub enum MissionAuthorityError {
    #[error("Mission receiver {0} does not exist")]
    MissingReceiver(u64),
    #[error(transparent)]
    Readiness(#[from] ReadyUnavailable),
    #[error(transparent)]
    AuthorityUnavailable(#[from] AuthorityUnavailable),
}

/// Answers Queue's synchronous readiness call (`0x005B362D`), after the queue
/// write, as the per-tick promotion answers it ([`ready_to_commence_answer`]).
/// The trait is sealed; tests script the answer.
pub trait ReadyInputProvider: ready_private::Sealed {
    fn ready_to_commence(&self, world: ReadyWorld<'_>, receiver: u64, mission: &MissionCom)
    -> bool;
}

/// What `Ready_To_Commence` (vt+0x200) reads besides the receiver's own
/// mission: the object stores, the cell lists, the terrain, the house and
/// type tables, and the frame.
#[derive(Clone, Copy)]
pub struct ReadyWorld<'a> {
    pub(crate) entities: &'a EntityStore,
    pub(crate) miners: &'a crate::sim::miner::MinerStore,
    pub(crate) occupancy: &'a OccupancyGrid,
    pub(crate) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(crate) interner: &'a StringInterner,
    pub(crate) houses: &'a Houses,
    pub(crate) binary_frame: u32,
}

/// The production readiness view: the live world, whose Unit contact and
/// factory lookups read the rules.
#[derive(Debug)]
pub struct LiveReadyInputProvider<'r> {
    pub rules: &'r RuleSet,
}

/// `Get_Height` (vt+0x1C8, `ObjectClass::GetHeight @ 0x005F5F40`): the
/// object's height above the ground or bridge deck under it.
fn unit_signed_height(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    entity: &crate::sim::game_entity::GameEntity,
    on_bridge: bool,
) -> i32 {
    crate::sim::movement::air_movement::current_fly_height(entity, on_bridge, resolved_terrain)
}

/// Live Unit-readiness world: Radio contact slot 0 identity and the
/// building-under lookup in the existing per-cell stored list order.
struct LiveUnitWorld<'a> {
    world: ReadyWorld<'a>,
    rules: &'a RuleSet,
    entity: &'a crate::sim::game_entity::GameEntity,
}

impl UnitReadyWorld for LiveUnitWorld<'_> {
    /// `UnitClass::Is_Ready_To_Commence @ 0x00744270`'s contact read:
    /// `GetNthLink(0)` (`0x0065AD40` at `0x0074433C`) and a Building's WeaponsFactory.
    fn contact_slot_zero(&self) -> Result<Option<UnitReadyContact>, ReadyUnavailable> {
        let Some(contact_id) = self.entity.seldom.radio_contacts.slot(0) else {
            return Ok(None);
        };
        let Some(contact) = self.world.entities.get(contact_id) else {
            // A live native slot always resolves; a stale id cannot be a
            // weapons-factory Building, so it classifies as a non-Building
            // contact rather than erroring the whole predicate.
            return Ok(Some(UnitReadyContact::Other));
        };
        if contact.category() != EntityCategory::Structure {
            return Ok(Some(UnitReadyContact::Other));
        }
        Ok(Some(UnitReadyContact::Building {
            weapons_factory: crate::sim::production::is_weapons_factory(
                self.world.entities,
                self.world.interner,
                contact_id,
                self.rules,
            ),
        }))
    }

    /// `UnitClass::Is_Ready_To_Commence @ 0x00744270`'s lookup without a contact:
    /// `Look_up_building_in_cell` (`0x0047C520` at `0x007443B8`) on its Location's cell.
    fn building_under_in_stored_order(
        &self,
        _unit_position: ReadyLeptonPoint,
    ) -> Result<Option<UnitReadyBuilding>, ReadyUnavailable> {
        let (rx, ry) = (self.entity.position.rx(), self.entity.position.ry());
        let Some(entity) = self
            .world
            .occupancy
            .first_building_on_layer(
                rx,
                ry,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
            .and_then(|sid| self.world.entities.get(sid))
        else {
            return Ok(None);
        };
        // Anchor: the Building's footprint-NW cell as a lepton point whose
        // native lepton→cell conversion lands on that cell. UNCHECKED
        // whether the native building coordinate is NW-cell-anchored for
        // multi-cell foundations; the affected branch is the narrow
        // no-contact factory-cell hold.
        let anchor = ReadyLeptonPoint::new(
            i32::from(entity.position.rx())
                .wrapping_mul(256)
                .wrapping_add(128),
            i32::from(entity.position.ry())
                .wrapping_mul(256)
                .wrapping_add(128),
        );
        Ok(Some(UnitReadyBuilding::new(
            crate::sim::production::is_weapons_factory(
                self.world.entities,
                self.world.interner,
                entity.stable_id(),
                self.rules,
            ),
            anchor,
        )))
    }

    fn signed_height(&self) -> i32 {
        unit_signed_height(
            self.world.resolved_terrain,
            self.entity,
            self.world.entities.on_bridge(self.entity.stable_id()),
        )
    }
}

impl ready_private::Sealed for LiveReadyInputProvider<'_> {}

/// Fallback moving-gate input for entities whose locomotor has no producer.
///
/// All six families that can actually reach this gate — Drive, Ship, Walk, Hover,
/// Teleport and Jumpjet — are produced live each tick by
/// `sim::movement::ready_producer`, so none of them land here any more. What
/// still lands here is Fly and Rocket, which that producer returns `None` for,
/// and an entity without a locomotor. (The dormant Tiberian Sun kinds resolve
/// to the constructor's Teleport.)
///
/// Those do not need a producer. `is_moving_now` has exactly two consumers here,
/// the Unit and Infantry branches in `sim::mission::readiness`; aircraft
/// readiness decides from its mission plus two flags and never reads the
/// locomotor, and no retail Unit or Infantry type runs Fly or Rocket. So this
/// is a floor for state the gate cannot reach, not a stand-in for missing work —
/// and answering "not moving" is also the safe direction if that ever changes.
/// It is not their native answer: Fly and Rocket have real `Is_Moving_Now`
/// bodies, which `motion_query::is_moving_now` answers.
const DEGRADED_NOT_MOVING: crate::sim::movement::locomotor_ready::LocomotorReadyState =
    crate::sim::movement::locomotor_ready::LocomotorReadyState::Drive {
        turning_active: false,
        slot_moving: false,
        head_to_nonnull: false,
        owner_speed: 0,
    };

fn evaluate_ready(
    world: ReadyWorld<'_>,
    receiver: u64,
    mission: &MissionCom,
    rules: &RuleSet,
) -> ReadyResult {
    {
        let (slot, entity) = world
            .entities
            .get_in_hot_slot(receiver)
            .ok_or(ReadyUnavailable::WorldLookup)?;
        // Derived here, at the gate, rather than read from a per-tick cache:
        // native's readiness virtual performs a fresh locomotor call every time
        // it runs, and it runs twice per object per tick — once either side of
        // that object's movement step — so a single stored value would answer
        // the second call with the first call's state.
        let locomotor = crate::sim::movement::ready_producer::ready_state_for(
            entity,
            world.entities.body_facing_at(slot),
            crate::sim::movement::SpeedRules::new(rules, world.interner, world.houses),
            world.binary_frame,
        )
        .or(Some(DEGRADED_NOT_MOVING));
        let attack_target_present = world.entities.attack_target_at(slot).target().is_some();
        let moving_check = rules.ready_to_next_mission_moving_check();

        match entity.category() {
            EntityCategory::Unit => {
                let leaf = entity
                    .mission_leaf
                    .as_unit()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
                let position = ReadyLeptonPoint::new(x, y);
                let unload_active = world
                    .miners
                    .get(receiver)
                    .is_some_and(|miner| miner.unload_active());
                unit_ready_to_commence(UnitReadyView {
                    mission,
                    leaf,
                    unload_active,
                    moving_check,
                    locomotor,
                    attack_target_present,
                    position,
                    world: &LiveUnitWorld {
                        world,
                        rules,
                        entity,
                    },
                })
            }
            EntityCategory::Infantry => {
                let leaf = entity
                    .mission_leaf
                    .as_infantry()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                infantry_ready_to_commence(InfantryReadyView {
                    mission,
                    leaf,
                    object_is_falling_down: u8::from(entity.is_falling_down()),
                    moving_check,
                    locomotor,
                    attack_target_present,
                })
            }
            EntityCategory::Aircraft => {
                let leaf = entity
                    .mission_leaf
                    .as_aircraft()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                aircraft_ready_to_commence(AircraftReadyView { mission, leaf })
            }
            EntityCategory::Structure => {
                let leaf = entity
                    .mission_leaf
                    .as_building()
                    .ok_or(ReadyUnavailable::WorldLookup)?;
                building_ready_to_commence(BuildingReadyView { leaf })
            }
        }
    }
}

impl ReadyInputProvider for LiveReadyInputProvider<'_> {
    fn ready_to_commence(
        &self,
        world: ReadyWorld<'_>,
        receiver: u64,
        mission: &MissionCom,
    ) -> bool {
        ready_to_commence_answer(world, receiver, mission, self.rules)
    }
}

/// `Ready_To_Commence` (vt+0x200) as VERA answers it, for Queue's synchronous
/// call and the per-tick promotion alike. Absent locomotor producers read as
/// "not moving now", so every later exact gate still evaluates.
///
/// A lookup the evaluation cannot make answers not ready, so the next
/// per-tick promotion decides.
fn ready_to_commence_answer(
    world: ReadyWorld<'_>,
    receiver: u64,
    mission: &MissionCom,
    rules: &RuleSet,
) -> bool {
    evaluate_ready(world, receiver, mission, rules).unwrap_or(false)
}

/// The five-mission filter `AircraftClass::Queue_Mission @ 0x0041BA90` and
/// `Assign_Mission @ 0x0041B9F0` share: current `+0xAC`, and no Airstrike (`+0x294`).
fn aircraft_allows(
    entity: &crate::sim::game_entity::GameEntity,
    mission: MissionCom,
    requested: MissionId,
) -> bool {
    let Some(_) = entity.mission_leaf.as_aircraft() else {
        return true;
    };
    entity.airstrike_link().is_some()
        || !AIRCRAFT_PROTECTED.contains(&mission.current())
        || AIRCRAFT_PROTECTED.contains(&requested)
}

/// Aircraft action-clear hook, then base mission commence.
pub(crate) fn commence_entity_mission(
    entity: &mut crate::sim::game_entity::GameEntity,
    mission: &mut MissionCom,
    now: u32,
) -> bool {
    if entity.mission_leaf.as_aircraft().is_some() {
        let old_current = mission.current();
        if old_current != AIRCRAFT_ACTION_EXCEPTION {
            entity.mission_leaf.clear_aircraft_action_for_commence();
        }
    }
    verb::commence_base(mission, now)
}

/// Whether [`commence_entity_mission`] writes: an aircraft clears its action
/// byte first, and the base promotes a queued mission.
pub(crate) fn commence_entity_mission_writes(
    entity: &crate::sim::game_entity::GameEntity,
    mission: MissionCom,
) -> bool {
    entity.mission_leaf.as_aircraft().is_some() || verb::commences(&mission)
}

/// The `RandomRanged(0, 2)` ceiling of the Rate epilogue.
pub(crate) const RATE_EPILOGUE_JITTER_MAX_FRAMES: u32 = 2;

/// The handler return every `ftol(Rate × 900) + RandomRanged(0, 2)` exit
/// shares — Mission_Harvest (`0x0073EF77`), Mission_Enter (`0x004D946C`),
/// Mission_Unload (`0x0073E289`), the aircraft's Mission_Attack (`0x00418D1D`)
/// and Mission_Move (`0x00416713`) and the Foot handlers: the base is the
/// MissionControl slot of `mission` (`0x005B3A00` indexes the object's
/// CURRENT mission, so a handler that commenced another mission passes
/// that one), computed first with no RNG, then one draw on the Scenario
/// stream `rng` (`0x0065C7E0` on `*(0x00A8B230)+0x218`). Native evidence:
/// tools/spatial_oracle/refinery_dock.json (`delay` of the Enter, Harvest
/// and Unload rows, one `[0, 2]` draw each), aircraft_states.json and
/// aircraft_move.json.
pub(crate) fn rate_epilogue(
    rules: &RuleSet,
    mission: super::MissionType,
    rng: &mut crate::sim::rng::SimRng,
) -> i32 {
    let base = rules.mission_control.rate_frames(mission);
    base.wrapping_add(rng.next_range_u32_inclusive(0, RATE_EPILOGUE_JITTER_MAX_FRAMES) as i32)
}

impl Simulation {
    /// [`rate_epilogue`] on the Scenario stream for `receiver`'s current
    /// mission as the handler leaves it (`dispatched` when the object is gone
    /// or holds none).
    pub(crate) fn mission_rate_epilogue_for(
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        rules: &RuleSet,
        receiver: u64,
        dispatched: super::MissionType,
    ) -> i32 {
        let current = substrate
            .entities
            .mission(receiver)
            .and_then(|mission| mission.current().known())
            .unwrap_or(dispatched);
        rate_epilogue(rules, current, scenario_rng)
    }

    /// Host-time queued-mission promotion at the per-object AI position.
    ///
    /// Native shape: each per-category AI update calls ReadyToCommence and, on
    /// true, Commence — Unit AI (`0x00736473`/`0x007366FD`), Infantry AI
    /// (`0x0051BC51`/`0x0051BF03`), Aircraft AI (`0x00415058`), Building
    /// Update (`0x0043FE43`/`0x0043FFA3`); verified via
    /// `decompile_function 0x007360c0` / `0x0051bab0` and the Queue/Commence
    /// active-caller census. Commence is a fieldwise no-op on an empty queue,
    /// so the Ready read is skipped there (pure, result unused). Readiness is
    /// [`ready_to_commence_answer`].
    pub fn mission_host_promote(&mut self, receiver: u64, now: u32, rules: &RuleSet) {
        mission_host_promote(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            receiver,
            now,
            rules,
        )
    }
}

/// Host-time queued-mission promotion at the per-object AI position.
///
/// Native shape: each per-category AI update calls ReadyToCommence and, on
/// true, Commence — Unit AI (`0x00736473`/`0x007366FD`), Infantry AI
/// (`0x0051BC51`/`0x0051BF03`), Aircraft AI (`0x00415058`), Building
/// Update (`0x0043FE43`/`0x0043FFA3`); verified via
/// `decompile_function 0x007360c0` / `0x0051bab0` and the Queue/Commence
/// active-caller census. Commence is a fieldwise no-op on an empty queue,
/// so the Ready read is skipped there (pure, result unused). Readiness is
/// [`ready_to_commence_answer`].
pub(crate) fn mission_host_promote(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    now: u32,
    rules: &RuleSet,
) {
    if queued_mission_commences(
        occupancy,
        &*entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        receiver,
        rules,
    ) && let Some((entity, mission)) = entities.get_mut_with_mission(receiver)
    {
        commence_entity_mission(entity, mission, now);
    }
}

/// Whether [`mission_host_promote`] commences `receiver`'s queued mission:
/// one is queued and the object is ready to commence it
/// (`UnitClass::Is_Ready_To_Commence @ 0x00744270`,
/// `InfantryClass::Is_Ready_To_Commence @ 0x00521B60`). A moving object is
/// not, so the queued mission waits and the step writes nothing, unless its
/// mission is Guard or an Attack without a target, or Hunt for an
/// infantryman; a Unit also passes with a queued Enter, a negative height or
/// its movement bypass latch. Readiness changes with no write to the object:
/// a hull turn ends with the frame alone, and a radio contact or the
/// building under a Unit belongs to another object. So the passes that plan
/// visits side by side ask it at each visit.
#[allow(clippy::too_many_arguments)]
pub(crate) fn queued_mission_commences(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    rules: &RuleSet,
) -> bool {
    entities
        .mission(receiver)
        .is_some_and(|mission| mission.queued() != MissionId::NONE)
        && mission_ready_to_commence(
            occupancy,
            entities,
            miners,
            interner,
            houses,
            terrain,
            binary_frame,
            receiver,
            rules,
        )
}

/// `Ready_To_Commence` (vt+0x200) as a query, also for handlers that act
/// between the answer and the Commence (Mission_Unload state 4 sends
/// OVER_OUT first, `0x0073E264..0x0073E279`): [`ready_to_commence_answer`].
pub(crate) fn mission_ready_to_commence(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    rules: &RuleSet,
) -> bool {
    let Some(mission) = entities.mission(receiver) else {
        return false;
    };
    let world = ReadyWorld {
        entities,
        miners,
        occupancy,
        resolved_terrain: terrain,
        interner,
        houses,
        binary_frame,
    };
    ready_to_commence_answer(world, receiver, &mission, rules)
}

impl Simulation {
    /// `MissionClass::Queue_Mission @ 0x005B35E0` (vt+0x1E8): the guarded
    /// queue write (`0x005B35E7..0x005B361A`, which also clears the `+0xB8`
    /// bypass), then, when the low byte of `commence_now` is set,
    /// Ready_To_Commence (`0x005B362D`) and Commence (`0x005B363B`). The
    /// outer guards (Wait with Guard, Selling) return before both; the
    /// same-mission guard skips only the write. The readiness answer comes
    /// after the write, as native asks it.
    pub fn mission_queue_exact(
        &mut self,
        receiver: u64,
        requested: MissionId,
        commence_now: i32,
        now: u32,
        readiness: &impl ReadyInputProvider,
    ) -> Result<(), MissionAuthorityError> {
        mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.substrate.miners,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            receiver,
            requested,
            commence_now,
            now,
            readiness,
        )
    }
}

/// `MissionClass::Queue_Mission @ 0x005B35E0` (vt+0x1E8): the guarded
/// queue write (`0x005B35E7..0x005B361A`, which also clears the `+0xB8`
/// bypass), then, when the low byte of `commence_now` is set,
/// Ready_To_Commence (`0x005B362D`) and Commence (`0x005B363B`). The
/// outer guards (Wait with Guard, Selling) return before both; the
/// same-mission guard skips only the write. The readiness answer comes
/// after the write, as native asks it.
pub(crate) fn mission_queue_exact(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    requested: MissionId,
    commence_now: i32,
    now: u32,
    readiness: &impl ReadyInputProvider,
) -> Result<(), MissionAuthorityError> {
    let (entity, mission) = entities
        .get_mut_with_mission(receiver)
        .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
    if !aircraft_allows(entity, *mission, requested)
        || verb::queue_base(mission, requested) == QueueContinuation::OuterGuardBlocked
    {
        return Ok(());
    }
    // Derived wrappers forward the full dword, but MissionClass::Queue
    // reads only its low byte to decide whether promotion is immediate.
    if commence_now as u8 == 0 {
        return Ok(());
    }
    let ready = {
        let mission = entities
            .mission(receiver)
            .expect("receiver remains present during synchronous Queue");
        let world = ReadyWorld {
            entities: &*entities,
            miners,
            occupancy,
            resolved_terrain: terrain,
            interner,
            houses,
            binary_frame,
        };
        readiness.ready_to_commence(world, receiver, &mission)
    };
    if ready {
        let (entity, mission) = entities
            .get_mut_with_mission(receiver)
            .expect("receiver remains present during synchronous Commence");
        commence_entity_mission(entity, mission, now);
    }
    Ok(())
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mission_restore_exact(
        &mut self,
        receiver: u64,
    ) -> Result<bool, MissionAuthorityError> {
        let mut effects = UnavailableConcreteMissionEffects;
        self.mission_restore_exact_with_effects(receiver, &mut effects)
    }

    /// The overlay registry serves Building target admission's line of fire
    /// and, with frame effects, the Infantry setter's `Infiltrate=` destination
    /// arm ([`Simulation::infiltrator_target_building`]).
    pub fn assign_target_represented(
        &mut self,
        receiver: u64,
        requested: Option<TargetKind>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), MissionAuthorityError> {
        let prepared = preflight_represented(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            receiver,
            ConcreteSetterRequest::Target { requested },
            rules,
        )?;
        RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow())
            .apply_target(self, &prepared, requested);
        Ok(())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn assign_destination_represented_for_test(
        &mut self,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), MissionAuthorityError> {
        self.assign_destination_represented(receiver, requested, rules, frame_effects)
    }

    /// Dispatch the same concrete destination owner used by Override/Restore,
    /// without changing a mission or its Target: vt+0x480(requested, 1).
    /// AreaGuard and Rescue require its synchronous Move_To/path/timer effects
    /// before their cadence tail.
    pub(crate) fn assign_destination_represented(
        &mut self,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), MissionAuthorityError> {
        let prepared = preflight_destination(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.map,
            receiver,
            requested,
            rules,
        )?;
        RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow())
            .apply_destination(self, &prepared, requested);
        Ok(())
    }

    /// [`Self::assign_destination_represented`] with vt+0x480's mode 0, which
    /// keeps NavQueue: Enter_Idle_Mode (`0x004D8395`), Foot Approach
    /// (`0x004D5A6A`) and Mission_Enter (`0x004D939A`) pass it when they take
    /// NavQueue[0].
    pub(crate) fn assign_destination_keeping_queue(
        &mut self,
        receiver: u64,
        requested: Option<NavTargetRef>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), MissionAuthorityError> {
        let prepared = preflight_destination(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.map,
            receiver,
            requested,
            rules,
        )?;
        RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow())
            .keeping_queue()
            .apply_destination(self, &prepared, requested);
        Ok(())
    }
}

/// [`Simulation::assign_target_represented`] as its caller's last act: the
/// setter's read-only preflight answers now, and the setter itself is
/// left for the first world caller up the chain
/// ([`crate::sim::world::CallFollowUp::Target`]), which makes it when its
/// call returns. `discard_effects`: the caller gave the setter fresh frame
/// effects.
pub(crate) fn leave_target_represented(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    requested: Option<TargetKind>,
    rules: &RuleSet,
    discard_effects: bool,
) -> Result<(), MissionAuthorityError> {
    preflight_represented(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        receiver,
        ConcreteSetterRequest::Target { requested },
        rules,
    )?;
    call_follow_ups.target(receiver, requested, discard_effects);
    Ok(())
}

/// [`Simulation::assign_destination_represented`], or with `keep_queue`
/// [`Simulation::assign_destination_keeping_queue`] (vt+0x480 with mode 0,
/// which keeps NavQueue), as its caller's last act or before the notes it
/// then leaves: the setter's read-only preflight, which reads no queue mode,
/// answers now, and the setter itself is left for the first world caller
/// up the chain ([`crate::sim::world::CallFollowUp::Destination`]), which
/// makes it when its call returns.
pub(crate) fn leave_destination_represented(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    requested: Option<NavTargetRef>,
    rules: &RuleSet,
    keep_queue: bool,
) -> Result<(), MissionAuthorityError> {
    preflight_represented(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        receiver,
        ConcreteSetterRequest::Destination { requested },
        rules,
    )?;
    call_follow_ups.destination(receiver, requested, keep_queue);
    Ok(())
}

/// The represented setters' read-only preflight: the receiver, then
/// whether the class setters take the request.
fn preflight_represented(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    request: ConcreteSetterRequest,
    rules: &RuleSet,
) -> Result<RepresentedPrepared, MissionAuthorityError> {
    if !entities.contains(receiver) {
        return Err(MissionAuthorityError::MissingReceiver(receiver));
    }
    // The preflight reads only the rules, never the frame effects or the
    // queue mode, so a fresh provider answers as the caller's would.
    Ok(
        RepresentedConcreteMissionEffects::new(rules, FrameEffects::empty()).preflight(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            terrain,
            overlays,
            receiver,
            request,
        )?,
    )
}

/// [`preflight_represented`] for a destination: the token
/// [`Simulation::assign_destination_represented`] and
/// [`Simulation::assign_destination_keeping_queue`] hand vt+0x480's represented
/// setter, whose `apply_destination` call they then make.
fn preflight_destination(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    receiver: u64,
    requested: Option<NavTargetRef>,
    rules: &RuleSet,
) -> Result<RepresentedPrepared, MissionAuthorityError> {
    preflight_represented(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        receiver,
        ConcreteSetterRequest::Destination { requested },
        rules,
    )
}

impl Simulation {
    /// `Restore_Mission` (vt+0x1F8) through the represented class setters.
    ///
    /// Its callers wrap it differently: the pointer-expiry site asks whether a
    /// mission is suspended and clears the target *before* restoring; the
    /// detach sweep that releases every object shooting at an object leaving
    /// play *while still alive* restores first, unconditionally, and clears
    /// the target afterwards only if the Restore did not install a different
    /// archived one; Aircraft Enter_Idle_Mode (`0x00417706`) restores only a
    /// suspended selector. Restore is a total field-wise no-op on an object
    /// with no suspended selector, so "unconditional" and "guarded" agree on
    /// the write set; the difference that matters is the ordering the caller
    /// wraps around it.
    pub fn mission_restore_represented(
        &mut self,
        receiver: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, MissionAuthorityError> {
        let mut effects = RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow());
        self.mission_restore_exact_with_effects(receiver, &mut effects)
    }

    /// Concrete Override_Mission (Aircraft41BB30 -> Foot4D8F40 ->
    /// Techno7013A0 -> Mission5B3650). The transaction owns suspended
    /// mission/target/navigation and dispatches both live class setters.
    pub(crate) fn mission_override_represented(
        &mut self,
        receiver: u64,
        packet: OverridePacket,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, MissionAuthorityError> {
        let mut effects = RepresentedConcreteMissionEffects::new(rules, frame_effects.reborrow());
        self.mission_override_exact_with_effects(receiver, packet, &mut effects)
    }
}

/// `Override(Attack, attacker, NULL)` from the synchronous ReceiveDamage
/// retaliation.
///
/// `TechnoClass::ReceiveDamage @ 0x00701900` dispatches the concrete
impl Simulation {
    /// [`override_mission_on_damage_response`] for the damage commit,
    /// out of line: its owners would widen that recursive caller's frame,
    /// which the 2 MB Tag chain test bounds in unoptimized builds.
    #[inline(never)]
    pub(crate) fn override_mission_on_damage_response(
        &mut self,
        receiver: u64,
        attacker: u64,
        rules: &RuleSet,
    ) -> bool {
        override_mission_on_damage_response(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.map,
            receiver,
            attacker,
            rules,
        )
    }
}

/// Mission wrapper before returning to its caller, so an ordered receiver
/// makes the new mission visible to a later live-order combat slot in the
/// same frame. Buildings archive/set only TarCom; Foot-derived objects
/// archive NavCom first and then take the class setter's NULL destination
/// (Foot::Override_Mission `0x004D8F6D`), which for a Drive/Ship Unit is
/// Unit `0x00741970` ([`assign_null_destination`](crate::sim::movement::track_path::assign_null_destination)).
pub fn override_mission_on_damage_response(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    receiver: u64,
    attacker: u64,
    rules: &RuleSet,
) -> bool {
    if !entities.contains(attacker) || !entities.contains(receiver) {
        return false;
    }
    //7013CB dispatches the class target setter AFTER the mission writes.
    // A dying source or a refused Building target still takes the override;
    // target admission belongs to that live setter, not this caller.
    leave_mission_override_represented(
        &mut *entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        receiver,
        OverridePacket {
            mission: MISSION_ATTACK,
            combat_target: Some(TargetKind::Entity(attacker)),
            destination: None,
        },
        rules,
    )
    .expect("present represented retaliation receiver has concrete setters")
}

/// `Foot::Override_Mission(Attack, target, NULL)` (`0x004D8F40`) from the
/// ground locomotor code-4/5 arm (Drive `0x004B3BE9`, Ship `0x006A3238`,
/// Walk `0x0075BAEB`/`0x0075BB49`), after
/// that arm asked the mover's House about an object target. NavCom and
/// TarCom are archived, the mission overrides onto Attack and the target
/// is assigned, then the class setter receives NULL. Ordinary Walk
/// Infantry uses51AA40; the existing Unit path uses741970.
pub(crate) fn mission_override_movement_blocker(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    mover: u64,
    target: TargetKind,
    rules: &RuleSet,
) -> bool {
    if !entities.contains(mover) {
        return false;
    }
    // The locomotor caller owns its later head/Stop suffix. A refused
    // class destination must retain navigation through this transaction.
    leave_mission_override_represented(
        &mut *entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        mover,
        OverridePacket {
            mission: MISSION_ATTACK,
            combat_target: Some(target),
            destination: None,
        },
        rules,
    )
    .expect("present represented blocker receiver has concrete setters")
}

/// `JumpjetLocomotionClass::Move_To`'s lift tail for an unloading owner
/// (`0x0054B479..0x0054B4B1`): `Queue_Mission(Guard, 1)`, the queued
/// bypass latch `+0xB8`, then a second readiness gate and Commence.
pub(crate) fn mission_jumpjet_move_to_completion_exact(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    receiver: u64,
    now: u32,
    readiness: &impl ReadyInputProvider,
) -> Result<(), MissionAuthorityError> {
    mission_queue_exact(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        receiver,
        MISSION_GUARD,
        1,
        now,
        readiness,
    )?;
    {
        let mission = entities
            .mission_mut(receiver)
            .expect("Queue resolved the jumpjet-completion receiver");
        mission.set_movement_bypass_after_verified_queue();
    }
    let ready = {
        let mission = entities
            .mission(receiver)
            .expect("receiver remains present for the second Jumpjet gate");
        let world = ReadyWorld {
            entities: &*entities,
            miners,
            occupancy,
            resolved_terrain: terrain,
            interner,
            houses,
            binary_frame,
        };
        readiness.ready_to_commence(world, receiver, &mission)
    };
    if ready {
        let (entity, mission) = entities
            .get_mut_with_mission(receiver)
            .expect("receiver remains present for the second Jumpjet Commence");
        commence_entity_mission(entity, mission, now);
    }
    Ok(())
}

impl Simulation {
    /// Original Foot4D8F40 -> Techno7013A0 -> Mission5B3650, then the
    /// concrete Target7013CB and Destination4D8F6D. Refused setters retain
    /// their native partial effects; they do not undo the prior override.
    fn mission_override_exact_with_effects<E: ConcreteMissionEffects>(
        &mut self,
        receiver: u64,
        packet: OverridePacket,
        effects: &mut E,
    ) -> Result<bool, MissionAuthorityError> {
        let Some((prepared, _)) = override_before_setters(
            &mut self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            receiver,
            &packet,
            effects,
        )?
        else {
            return Ok(false);
        };
        effects.apply_target(self, &prepared, packet.combat_target);
        if !matches!(
            self.substrate
                .entities
                .get(receiver)
                .map(|entity| entity.category()),
            Some(EntityCategory::Structure)
        ) {
            effects.apply_destination(self, &prepared, packet.destination);
        }
        Ok(true)
    }

    fn mission_restore_exact_with_effects<E: ConcreteMissionEffects>(
        &mut self,
        receiver: u64,
        effects: &mut E,
    ) -> Result<bool, MissionAuthorityError> {
        let mission = self
            .substrate
            .entities
            .mission(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        if mission.suspended() == MissionId::NONE {
            return Ok(false);
        }
        let entity = self
            .substrate
            .entities
            .get(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        let saved_target = entity.seldom.suspended_attack_target.target();
        let saved_destination = entity.navigation.suspended_nav_com();
        let category = entity.category();
        let request = match category {
            EntityCategory::Structure => ConcreteSetterRequest::Target {
                requested: saved_target,
            },
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft => {
                ConcreteSetterRequest::TargetAndDestination {
                    requested_target: saved_target,
                    requested_destination: saved_destination,
                }
            }
        };
        let prepared = effects.preflight(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            self.map.overlay_grid.as_ref(),
            receiver,
            request,
        )?;

        let restored = {
            let mission = self
                .substrate
                .entities
                .mission_mut(receiver)
                .expect("preflight cannot remove receiver");
            verb::restore_base(mission)
        };
        debug_assert!(restored);
        effects.apply_target(self, &prepared, saved_target);
        if category != EntityCategory::Structure {
            let setter_ran = effects.apply_destination(self, &prepared, saved_destination);
            if saved_destination.is_some()
                && !setter_ran
                && let Some(entity) = self.substrate.entities.get_mut(receiver)
            {
                // The original calls the class setter with the saved NavCom
                // (`FootClass::Restore_Mission` `0x004D8F99`: vt+0x480
                // (Foot+5A8, 1)); the stored path array is never archived,
                // only the destination is. A receiver without a represented
                // class setter owes that call; `complete_pending_order`
                // makes it at the object's next Process entry. Without it a
                // restored object holds its order and never moves toward it,
                // which is exactly the state a blocked-step Override leaves it
                // in.
                entity.navigation.owe_destination_setter();
            }
        }
        Ok(true)
    }
}

/// What `Override_Mission` does before its two class setters: Aircraft's
/// filter (`0x0041BB30`), the setters' read-only preflight, then the
/// archived NavCom (Foot `0x004D8F40`) and TarCom and the overridden mission
/// (Techno `0x007013A0` -> Mission `0x005B3650`). `None`: the filter refused
/// the mission, and nothing changed.
fn override_before_setters<E: ConcreteMissionEffects>(
    entities: &mut EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    packet: &OverridePacket,
    effects: &mut E,
) -> Result<Option<(E::Prepared, EntityCategory)>, MissionAuthorityError> {
    let (entity, mission) = entities
        .get(receiver)
        .zip(entities.mission(receiver))
        .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
    if !aircraft_allows(entity, mission, packet.mission) {
        return Ok(None);
    }
    let category = entity.category();
    let request = match category {
        EntityCategory::Structure => ConcreteSetterRequest::Target {
            requested: packet.combat_target,
        },
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft => {
            ConcreteSetterRequest::TargetAndDestination {
                requested_target: packet.combat_target,
                requested_destination: packet.destination,
            }
        }
    };
    let prepared = effects.preflight(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        receiver,
        request,
    )?;
    let target = entities.attack_target_of(receiver);
    let (entity, mission) = entities
        .get_mut_with_mission(receiver)
        .expect("preflight cannot remove receiver");
    if category != EntityCategory::Structure {
        entity.navigation.suspend_nav_com();
    }
    let note = entity.note_names();
    entity.seldom.suspended_attack_target.archive(target, note);
    verb::override_base(mission, packet.mission);
    Ok(Some((prepared, category)))
}

/// [`Simulation::mission_override_represented`] as its caller's last act or
/// before the notes it then leaves: what Override_Mission does before its
/// class setters happens now ([`override_before_setters`]), and the Target
/// setter (`0x007013CB`) and, but for a building, the destination setter
/// (`0x004D8F6D`) are left for the first world caller up the chain
/// ([`crate::sim::world::CallFollowUp::Target`],
/// [`crate::sim::world::CallFollowUp::Destination`]), which makes them when
/// its call returns. Answers whether the mission was overridden.
pub(crate) fn leave_mission_override_represented(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    receiver: u64,
    packet: OverridePacket,
    rules: &RuleSet,
) -> Result<bool, MissionAuthorityError> {
    // The preflight reads only the rules, never the frame effects or the
    // queue mode, so a fresh provider answers as the caller's would.
    let mut effects = RepresentedConcreteMissionEffects::new(rules, FrameEffects::empty());
    let Some((_, category)) = override_before_setters(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        receiver,
        &packet,
        &mut effects,
    )?
    else {
        return Ok(false);
    };
    call_follow_ups.target(receiver, packet.combat_target, false);
    if category != EntityCategory::Structure {
        call_follow_ups.destination(receiver, packet.destination, false);
    }
    Ok(true)
}

impl crate::sim::world::ObjectSubstrate {
    /// `AircraftClass::Assign_Mission @ 0x0041B9F0`'s filter, then
    /// `MissionClass::Assign_Mission @ 0x005B2FD0`.
    pub fn mission_assign_exact(
        &mut self,
        receiver: u64,
        requested: MissionId,
        now: u32,
    ) -> Result<(), MissionAuthorityError> {
        let (entity, mission) = self
            .entities
            .get_mut_with_mission(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        if !aircraft_allows(entity, *mission, requested) {
            return Ok(());
        }
        verb::assign_base(mission, requested, now);
        Ok(())
    }
    pub fn mission_commence_exact(
        &mut self,
        receiver: u64,
        now: u32,
    ) -> Result<bool, MissionAuthorityError> {
        let (entity, mission) = self
            .entities
            .get_mut_with_mission(receiver)
            .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
        Ok(commence_entity_mission(entity, mission, now))
    }
    /// A building's ready check in its Update (`0x0043FE27..0x0043FE54`
    /// before the Techno AI, which also needs BState out of 0, and
    /// `0x0043FF91..0x0043FFB4` after it): with `+0x6DD` set
    /// (Ready_To_Commence, building vt+0x200 = `0x00454250`), a successful
    /// Commence clears the byte. Commence fails with nothing queued and then
    /// leaves it set.
    pub(crate) fn mission_building_ready_commence(
        &mut self,
        receiver: u64,
        now: u32,
    ) -> Result<bool, MissionAuthorityError> {
        let ready = {
            let entity = self
                .entities
                .get(receiver)
                .ok_or(MissionAuthorityError::MissingReceiver(receiver))?;
            let leaf = entity
                .mission_leaf
                .as_building()
                .ok_or(ReadyUnavailable::WorldLookup)?;
            building_ready_to_commence(BuildingReadyView { leaf })?
        };
        if !ready {
            return Ok(false);
        }

        // With nothing queued, Commence fails and writes nothing.
        let writes = {
            let Some(entity) = self.entities.get(receiver) else {
                return Ok(false);
            };
            let Some(mission) = self.entities.mission(receiver) else {
                return Ok(false);
            };
            commence_entity_mission_writes(entity, mission)
        };
        if !writes {
            return Ok(false);
        }
        let Some((entity, mission)) = self.entities.get_mut_with_mission(receiver) else {
            return Ok(false);
        };
        if !commence_entity_mission(entity, mission, now) {
            return Ok(false);
        }
        entity.mission_leaf.set_building_ready_latch(0);
        Ok(true)
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use std::cell::{Cell, RefCell};

    use super::super::MissionDispatchTimer;
    use super::super::concrete_effects::{ConcreteEffectEvent, RecordingConcreteMissionEffects};
    use super::super::leaf::MissionLeafState;
    use super::super::state::MissionTestFixture;
    use super::*;
    use crate::sim::combat::TargetKind;
    use crate::sim::game_entity::GameEntity;

    const GUARD: MissionId = MissionId::from_raw(5);
    const MOVE: MissionId = MissionId::from_raw(2);
    const ATTACK: MissionId = MissionId::from_raw(1);

    struct TestReadyProvider {
        ready: bool,
        reads: Cell<u32>,
        missions: RefCell<Vec<MissionCom>>,
    }

    impl TestReadyProvider {
        fn ready(value: bool) -> Self {
            Self {
                ready: value,
                reads: Cell::new(0),
                missions: RefCell::new(Vec::new()),
            }
        }
    }

    impl ready_private::Sealed for TestReadyProvider {}

    impl ReadyInputProvider for TestReadyProvider {
        fn ready_to_commence(
            &self,
            _world: ReadyWorld<'_>,
            _receiver: u64,
            mission: &MissionCom,
        ) -> bool {
            self.reads.set(self.reads.get() + 1);
            self.missions.borrow_mut().push(mission.clone());
            self.ready
        }
    }

    fn entity(
        category: EntityCategory,
        current: MissionId,
    ) -> (GameEntity, crate::sim::entity_store::HotRow) {
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 5, 5);
        entity.set_category_for_test(category);
        entity.mission_leaf = MissionLeafState::for_entity_category(category);
        let mut hot = crate::sim::entity_store::HotRow::constructed(0, 100);
        hot.mission_mut_for_test()
            .apply_test_fixture(MissionTestFixture {
                current,
                suspended: MissionId::NONE,
                queued: MissionId::NONE,
                movement_bypass_latch: 0xa5,
                handler_state: 0x1122_3344,
                mission_start_frame: 0x5566_7788,
                ai_counter: 0x99aa_bbcc,
                dispatch_timer: MissionDispatchTimer::from_raw(-17, -29),
            });
        (entity, hot)
    }

    fn sim_with(pair: (GameEntity, crate::sim::entity_store::HotRow)) -> Simulation {
        let mut sim = Simulation::new();
        sim.substrate.entities.insert_pair(pair);
        sim
    }

    #[test]
    fn mission_authority_assign_applies_aircraft_gate_before_writes() {
        let (mut aircraft, hot) = entity(EntityCategory::Aircraft, MissionId::from_raw(4));
        aircraft.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
        let before = hot.mission();
        let mut sim = sim_with((aircraft, hot));

        sim.substrate
            .mission_assign_exact(1, MissionId::NONE, 10)
            .unwrap();
        assert_eq!(sim.substrate.entities.mission(1).unwrap(), before);

        sim.substrate
            .mission_assign_exact(1, MissionId::from_raw(0x1a), 10)
            .unwrap();
        assert_eq!(
            sim.substrate.entities.mission(1).unwrap().current(),
            MissionId::from_raw(0x1a)
        );
    }

    #[test]
    fn mission_authority_assign_preserves_base_guard_and_raw_ids() {
        let mut sim = sim_with(entity(EntityCategory::Unit, MissionId::from_raw(28)));
        let before = sim.substrate.entities.mission(1).unwrap();
        sim.substrate.mission_assign_exact(1, GUARD, 10).unwrap();
        assert_eq!(sim.substrate.entities.mission(1).unwrap(), before);

        let unknown = MissionId::from_raw(0x1234_5678);
        sim.substrate.mission_assign_exact(1, unknown, 11).unwrap();
        assert_eq!(
            sim.substrate.entities.mission(1).unwrap().current(),
            unknown
        );
    }

    /// `0x005B3614` writes the queue before `0x005B362D` asks
    /// Ready_To_Commence, so a Unit that is not ready keeps the queued
    /// mission for the per-tick promotion rather than losing it.
    #[test]
    fn mission_authority_queue_writes_before_a_not_ready_answer() {
        let mut sim = sim_with(entity(EntityCategory::Unit, GUARD));

        mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &mut sim.substrate.miners,
            &sim.interner,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            1,
            MOVE,
            1,
            10,
            &TestReadyProvider::ready(false),
        )
        .unwrap();

        let after_mission = sim.substrate.entities.mission(1).unwrap();
        assert_eq!(after_mission.current(), GUARD);
        assert_eq!(after_mission.queued(), MOVE);
        assert_eq!(after_mission.movement_bypass_latch(), 0);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn native_e1_override_callers_keep_target_action_and_destination_refusal_order() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::sim::combat::Health;
        use crate::sim::house_state::HouseState;
        use crate::sim::movement::locomotor::LocomotorState;
        use crate::sim::rng::SimRng;
        use serde_json::Value;

        let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let Some(art) = crate::rules::retail_ini_fixture::retail_ini("artmd.ini") else {
            return;
        };
        let rules: std::collections::BTreeMap<_, _> = ["yes", "no"]
            .into_iter()
            .map(|raw| {
                let mut layers = RulesLayerStack::new(ini.clone());
                layers.push(
                    RulesLayerKind::Scenario,
                    IniFile::from_str(&format!("[E1]\nDeployFire={raw}\n")),
                );
                let mut rules =
                    RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap())
                        .unwrap();
                rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
                (raw, rules)
            })
            .collect();
        let native: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/base_defense_response.json",
        ))
        .unwrap();
        let completion: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/walk_completion.json",
        ))
        .unwrap();

        // Original51B1F0/51D6F0/6FCDB0 establish each target/action result.
        // Original51AA40's human Doing gate in walk_completion establishes
        // NULL destination admission after the resulting action. Foot4D8F40
        // and Techno7013A0 call those setters in this order, even on refusal.
        for name in [
            "doing_4_target_assign",
            "doing_0_target_same",
            "deployfire_false_27_assign",
            "deployfire_false_29_assign",
        ] {
            let row = native["infantry_assignment"]["rows"]
                .as_array()
                .unwrap()
                .iter()
                .find(|row| row["input"]["name"] == name)
                .unwrap();
            let before = &row["before"];
            let after = &row["after"];
            let destination = completion
                .as_array()
                .unwrap()
                .iter()
                .find(|row| {
                    row["input"]["human"] == 1
                        && row["input"]["doing"] == after["doing"]
                        && row["input"]["mission"] == 1
                        && row["input"]["queued_mission"] == -1
                        && row["input"]["contact"] == 0
                        && row["input"]["alive"] == 1
                        && row["input"]["limbo"] == 0
                        && row["input"]["falling"] == 0
                })
                .unwrap();
            for damage_response in [true, false] {
                let rules = &rules[row["input"]["deploy_fire_raw"].as_str().unwrap()];
                let mut sim = Simulation::new();
                let owner = sim.interner.intern("Receiver");
                sim.houses
                    .register(HouseState::new(owner, 0, None, true, 0, 0));
                let (mut actor, mut actor_hot) = GameEntity::new_at_frame_zero_for_test(
                    1,
                    10,
                    10,
                    0,
                    0,
                    owner,
                    Health::new(100),
                    sim.interner.intern("E1"),
                    EntityCategory::Infantry,
                    0,
                    0,
                    false,
                );
                actor_hot
                    .mission_mut_for_test()
                    .apply_test_fixture(MissionTestFixture {
                        current: MOVE,
                        suspended: MissionId::NONE,
                        queued: GUARD,
                        movement_bypass_latch: 0,
                        handler_state: 0,
                        mission_start_frame: 0,
                        ai_counter: 0,
                        dispatch_timer: MissionDispatchTimer::at_frame(0),
                    });
                let doing = before["doing"].as_i64().unwrap() as i32;
                actor
                    .mission_leaf
                    .set_infantry_doing_verified(doing)
                    .unwrap();
                actor
                    .mission_leaf
                    .set_foot_firing_sequence(before["firing_latch"].as_u64().unwrap() as u8);
                let prior_target =
                    (before["target"] == "new_target").then_some(TargetKind::Entity(2));
                actor
                    .navigation
                    .set_nav_com_for_test(Some(NavTargetRef::cell(12, 10)));
                actor
                    .navigation
                    .path_replay_mut()
                    .set_directions_for_test(vec![
                        before["path_field"].as_u64().unwrap() as u8,
                        2,
                        3,
                    ]);
                actor.locomotor = Some(LocomotorState::for_test_kind(
                    crate::rules::locomotor_type::LocomotorKind::Walk,
                ));
                let signed = |value: &Value| value.as_i64().unwrap() as i32;
                let words = &before["action_timer"];
                // Supplied native raw entity backing in the existing oracle;
                // FC/110 do not enter this setter comparison or its expected outputs.
                let stage_fixture = crate::sim::stage::StageClass::from_native_fixture(
                    signed(&before["frame"]),
                    0,
                    crate::sim::timer::CdTimer::from_raw(signed(&words[0]), signed(&words[2])),
                    signed(&before["action_repeat"]),
                    0,
                );
                sim.substrate
                    .entities
                    .insert_with_hot_for_test(actor, actor_hot);
                sim.substrate
                    .entities
                    .status_mut_for_test(1)
                    .unwrap()
                    .lifecycle_mut_for_test()
                    .set_in_limbo_for_test(false);
                sim.substrate
                    .entities
                    .attack_target_mut_for_test(1)
                    .unwrap()
                    .set_for_test(prior_target.map(|_| TargetKind::Entity(2)));
                sim.substrate
                    .entities
                    .install_native_stage_fixture(1, stage_fixture);
                sim.substrate
                    .entities
                    .passive_scan_mut_for_test(1)
                    .unwrap()
                    .set_passively_acquired_target_for_test(
                        before["passive"].as_u64().unwrap() != 0,
                    );
                sim.substrate
                    .entities
                    .insert_pair(GameEntity::new_at_frame_zero_for_test(
                        2,
                        11,
                        10,
                        0,
                        0,
                        owner,
                        Health::new(100),
                        sim.interner.intern("MTNK"),
                        EntityCategory::Unit,
                        0,
                        0,
                        true,
                    ));
                sim.session
                    .set_binary_frame_for_test(row["input"]["frame"].as_u64().unwrap() as u32);
                sim.scenario_rng = SimRng::new(row["input"]["seed"].as_u64().unwrap());
                assert_eq!(sim.scenario_rng.native_state_hex(), row["rng_before"]);

                let ran = if damage_response {
                    override_mission_on_damage_response(
                        &mut sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.house_alliances,
                        &sim.houses,
                        &sim.map,
                        1,
                        2,
                        rules,
                    )
                } else {
                    mission_override_movement_blocker(
                        &mut sim.substrate.entities,
                        &mut sim.substrate.call_follow_ups,
                        &sim.substrate.voxel_anims,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.house_alliances,
                        &sim.houses,
                        &sim.map,
                        1,
                        TargetKind::Entity(2),
                        rules,
                    )
                };
                sim.apply_call_follow_ups_for_test(rules);
                assert!(ran, "{name}, damage={damage_response}");
                let actor = sim.substrate.entities.get(1).unwrap();
                let actor_mission = sim.substrate.entities.mission(1).unwrap();
                assert_eq!(actor_mission.current(), ATTACK, "{name}");
                // Original5B3675..5B367B archives the non-null queued
                // selector; current Move is used only without a queue.
                assert_eq!(actor_mission.suspended(), GUARD, "{name}");
                assert_eq!(
                    actor.seldom.suspended_attack_target.target(),
                    prior_target,
                    "{name}"
                );
                assert_eq!(
                    actor.navigation.suspended_nav_com(),
                    Some(NavTargetRef::cell(12, 10)),
                    "{name}",
                );
                let leaf = actor.mission_leaf.as_infantry().unwrap();
                assert_eq!(
                    leaf.doing(),
                    after["doing"].as_i64().unwrap() as i32,
                    "{name}"
                );
                assert_eq!(
                    leaf.firing_sequence_latch(),
                    after["firing_latch"].as_u64().unwrap() as u8,
                    "{name}",
                );
                assert_eq!(
                    sim.substrate.entities.attack_target_of(1),
                    (after["target"] == "new_target").then_some(TargetKind::Entity(2)),
                    "{name}",
                );
                assert_eq!(
                    sim.substrate.entities.passive_scan(1).unwrap().acquired(),
                    after["passive"].as_u64().unwrap() != 0,
                    "{name}",
                );
                let stage = sim.substrate.entities.stage(1).unwrap();
                assert_eq!(
                    stage.value(),
                    after["frame"].as_i64().unwrap() as i32,
                    "{name}",
                );
                let words = &after["action_timer"];
                assert_eq!(
                    (
                        stage.timer().start_frame(),
                        stage.timer().duration(),
                        stage.rate(),
                    ),
                    (
                        signed(&words[0]),
                        signed(&words[2]),
                        signed(&after["action_repeat"]),
                    ),
                    "{name}: native retained action clock",
                );
                assert_eq!(
                    actor.navigation.nav_com().is_some(),
                    destination["nav"].as_bool().unwrap(),
                    "{name}",
                );
                let expected_head = (after["path_field"] != -1)
                    .then(|| after["path_field"].as_u64().unwrap() as u8);
                assert_eq!(
                    actor
                        .navigation
                        .path_replay()
                        .remaining_directions()
                        .first()
                        .copied(),
                    expected_head,
                    "{name}",
                );
                assert_eq!(
                    sim.scenario_rng.native_state_hex(),
                    row["rng_after"],
                    "{name}"
                );
            }
        }
    }

    #[test]
    fn blocked_aircraft_override_has_empty_trace_and_byte_identical_state() {
        let (mut aircraft, hot) = entity(EntityCategory::Aircraft, MissionId::from_raw(4));
        aircraft.mission_leaf = MissionLeafState::aircraft_raw_for_test(9, 1);
        aircraft
            .navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(1, 2)));
        let before =
            crate::util::save_codec::serialize(&aircraft).expect("serialize blocked Aircraft");
        let mission_before = hot.mission();
        let mut sim = sim_with((aircraft, hot));
        sim.substrate
            .entities
            .attack_target_mut_for_test(1)
            .unwrap()
            .set_for_test(Some(TargetKind::Entity(7)));
        let mut effects = RecordingConcreteMissionEffects::available();

        sim.mission_override_exact_with_effects(
            1,
            OverridePacket {
                mission: MissionId::NONE,
                combat_target: Some(TargetKind::Entity(8)),
                destination: Some(NavTargetRef::cell(8, 9)),
            },
            &mut effects,
        )
        .unwrap();

        let after = crate::util::save_codec::serialize(sim.substrate.entities.get(1).unwrap())
            .expect("serialize result");
        assert_eq!(after, before);
        assert_eq!(sim.substrate.entities.mission(1).unwrap(), mission_before);
        assert_eq!(
            sim.substrate.entities.attack_target_of(1),
            Some(TargetKind::Entity(7))
        );
        assert!(effects.events.is_empty());
    }

    #[test]
    fn restore_success_unavailable_does_not_pop_mission() {
        let (unit, mut hot) = entity(EntityCategory::Unit, ATTACK);
        hot.mission_mut_for_test()
            .apply_test_fixture(MissionTestFixture {
                current: ATTACK,
                suspended: GUARD,
                queued: MOVE,
                movement_bypass_latch: 9,
                handler_state: 10,
                mission_start_frame: 11,
                ai_counter: 12,
                dispatch_timer: MissionDispatchTimer::from_raw(13, 14),
            });
        let before = hot.mission();
        let mut sim = sim_with((unit, hot));

        assert!(matches!(
            sim.mission_restore_exact(1),
            Err(MissionAuthorityError::AuthorityUnavailable(_))
        ));
        assert_eq!(sim.substrate.entities.mission(1).unwrap(), before);
    }

    #[test]
    fn restore_provider_order_is_target_then_destination_and_retains_archives() {
        let (mut unit, mut hot) = entity(EntityCategory::Unit, ATTACK);
        hot.mission_mut_for_test()
            .apply_test_fixture(MissionTestFixture {
                current: ATTACK,
                suspended: GUARD,
                queued: MOVE,
                movement_bypass_latch: 9,
                handler_state: 10,
                mission_start_frame: 11,
                ai_counter: 12,
                dispatch_timer: MissionDispatchTimer::from_raw(13, 14),
            });
        unit.seldom
            .suspended_attack_target
            .set_for_test(Some(TargetKind::Entity(7)));
        unit.navigation
            .set_suspended_nav_com_for_test(Some(NavTargetRef::cell(8, 9)));
        let mut sim = sim_with((unit, hot));
        let mut effects = RecordingConcreteMissionEffects::available();

        assert!(
            sim.mission_restore_exact_with_effects(1, &mut effects)
                .unwrap()
        );
        let entity = sim.substrate.entities.get(1).unwrap();
        let entity_mission = sim.substrate.entities.mission(1).unwrap();
        assert_eq!(entity_mission.current(), GUARD);
        assert_eq!(entity_mission.queued(), MOVE);
        assert_eq!(
            entity.seldom.suspended_attack_target.target(),
            Some(TargetKind::Entity(7))
        );
        assert_eq!(
            entity.navigation.suspended_nav_com(),
            Some(NavTargetRef::cell(8, 9))
        );
        assert!(matches!(
            effects.events.as_slice(),
            [
                ConcreteEffectEvent::Preflight { .. },
                ConcreteEffectEvent::Target { .. },
                ConcreteEffectEvent::Destination { .. }
            ]
        ));
    }
}
