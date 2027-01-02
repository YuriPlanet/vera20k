//! `SlaveManagerClass` (Techno+0x2D8): the slaves of a Yuri Slave Miner or its
//! deployed refinery, and their harvest cycle.
//!
//! Evidence: `tools/spatial_oracle/slave_manager.{py,json,meta.json}` runs the
//! per-slave machine, the manager machine for a building owner (with the
//! refinery's relocation test) and for a Slave Miner, DeploySlaves (through
//! the original Unlimbo and Scatter), the slave's Mission_Harvest and its
//! deposit, the Slave Miner's recall rules, its Guard/AreaGuard kick and the
//! placement hand-off; `world/slave_manager_oracle_tests.rs` replays them
//! through this owner.
//!
//! - `TechnoClass::Init_Managers` (`0x006F4020..0x006F4077`) builds the manager
//!   for an `Enslaves=` type (constructor `0x006AF1A0`): `SlavesNumber` slaves,
//!   each constructed in limbo with its node in state 0.
//! - `SlaveManagerClass::AI @ 0x006AF5F0` runs from `TechnoClass::AI` after the
//!   passive block and the bomb (`0x006FA717`) and acts every 10 frames:
//!   AI_Update over the nodes in order (`0x006AF6C0`), then the manager's own
//!   state (`0x006AFD60`).
//! - A building owner leaves state 0 once it is neither building up nor being
//!   sold, and from then on lets its idle slaves out on every visit
//!   (DeploySlaves `0x006B04C0`: an infantry spot in the drop cell, Unlimbo,
//!   Scatter away from the building). A refinery deployed from a Slave Miner
//!   (state 4) waits for its BState (`+0x534`), 0 while it builds up. VERA
//!   keeps a building's build-up in `building_up`
//!   (`sim::building_construction`) without publishing the Construction
//!   mission or a BState, so both gates read it with the Selling mission
//!   (`MissionCom::is_constructing_or_selling`, `in_construction_bstate`).
//! - A slave looks for ore within `SlaveMinerSlaveScan` (the Foot
//!   Scan_For_Tiberium), walks there, digs one level per `HarvestRate` frames
//!   (`InfantryClass::Mission_Harvest @ 0x00522E70`), carries its full load to
//!   the drop cell, pays it to the master's house (`0x00522D50`) and waits
//!   inside for `SlaveReloadRate` frames.
//! - A lost slave is regrown after `SlaveRegenRate` frames (`0x006AF650`); a
//!   slave that dies leaves its node through RemoveSlave (`0x006B0A20`).
//! - A master that dies frees its slaves (`0x006B0AE0`): the killer's house
//!   takes the ones outside, which reset to Guard and cheer, and the ones
//!   inside die with it.
//! - Deploying a Slave Miner hands its manager to the refinery (SetOwner
//!   `0x006AF580`, with the hand-off `0x006B0D10`); undeploying hands it back
//!   at the conversion (`BuildingClass::Mission_Selling @ 0x0044A047`,
//!   `Simulation::finish_undeploy`). A refinery placed from production takes the same
//!   hand-off (`0x006B0D60`) once its Unlimbo succeeds.
//! - A Slave Miner hunts for a field: it sets out as it leaves its war
//!   factory (`UnitClass::PerCellProcess @ 0x0073A9CA`, ahead of the rally
//!   point), and idle on Guard, Sticky or Area Guard it sets out again once
//!   `SlaveMinerKickFrameDelay` has passed since its mission began and
//!   ShouldRecallSlaves (`0x006B1020`) answers yes (a computer house always; a
//!   human's on ore, or with ore within `SlaveMinerShortScan` after the
//!   delay). On Area Guard it sets out at once: every visit the kick does
//!   not take runs FootClass::Mission_AreaGuard, which starts an idle
//!   manager's hunt (`0x004D6D69..0x004D6D73`). State 1 finds the nearest field within `SlaveMinerLongScan` and
//!   a cell beside it to deploy on (FindDeployCell `0x006B0300`), state 2
//!   drives there and deploys (`UnitClass::Deploy`, `deploy_mcv`), state 3
//!   retries, state 4 waits for the deploy, and state 6 recalls its idle
//!   slaves and hunts again. A player's Harvest order onto a field runs
//!   HandleReturnedSlaves (`0x006B0DB0`) from the Harvest mission; any other
//!   order but Attack, and Stop, take it off the hunt (`0x006B0C80`).
//! - A refinery with no ore within `SlaveMinerShortScan` of its centre (the
//!   Building's Scan_For_Tiberium, `0x0070F8F0`) moves when a cell beside
//!   the nearest field within `SlaveMinerLongScan` lies
//!   `SlaveMinerScanCorrection` cells closer to it than the refinery does
//!   (state 5, `0x006B0062..0x006B01F5`); with no field in range it moves
//!   too. It archives its own cell and packs up (the Selling mission's
//!   UndeploysInto arm, `production::begin_selling`); the Slave Miner it
//!   becomes is sent to that cell and its manager, in state 6, recalls its
//!   idle slaves and hunts.
//!
//! ## Residuals
//! - The Slave Miner carries a Miner component (`MinerKind::Slave`) as
//!   VERA's order marker: input issues the Harvest order for it where native
//!   `UnitClass::What_Action` gives the Harvest action to a
//!   ResourceGatherer/ResourceDestination type. The dispatch treats it as
//!   the plain Unit it is natively (`techno_ai/mission_handlers.rs`).
//!
//! ## Dependency rules
//! - Part of sim/; sim/ never depends on render/, ui/, audio/, net/.

use std::collections::BTreeMap;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::{OverlayTypeRegistry, TiberiumImageError};
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::TargetKind;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::{harvest_cell_answer, harvest_cell_ask};
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::authority::queue_entity_mission_deferred;
use crate::sim::mission::retask::reset_orders_to_guard;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::bump_crush;
use crate::sim::movement::infantry_action::infantry_cheer;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::civilian_side_house;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::unlimbo_class_entry;
use crate::sim::world::{
    PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, SimSoundEvent, Simulation,
    UninitContext,
};

pub use vera20k_sim_world::sim::slave_manager_state::SlaveLink;
pub(crate) use vera20k_sim_world::sim::slave_manager_state::SlaveState;
pub use vera20k_sim_world::sim::slave_manager_state::{ManagerState, SlaveManager, SlaveNode};

/// Infantry actions the slave machine requests (`InfantryClass::Do_Action`).
const DO_READY: i32 = 0;
const DO_SHOVEL: i32 = 38;

/// Maximum terrain elevation difference (in levels) considered the same
/// ground level for slave harvesting, short-scan checks, and Slave Miner
/// deployment (matching `find_nearby_cell`'s `check_height` gate `|delta| < 2`).
const MAX_DEPLOY_ELEVATION_DELTA: i16 = 1;

/// Whether `terrain` spans more than [`MAX_DEPLOY_ELEVATION_DELTA`] levels, so
/// cliff/elevated-crossing separation is possible. Flat maps stay on the single
/// native scan/search pass with zero extra Dummy/zone work.
fn terrain_has_cliff_elevation(terrain: Option<&ResolvedTerrainGrid>) -> bool {
    terrain.is_some_and(|grid| {
        i16::from(grid.level_span_max()) - i16::from(grid.level_span_min())
            > MAX_DEPLOY_ELEVATION_DELTA
    })
}

/// World-owned master→SlaveManagerClass records, the only owner of the
/// class: no entity slot mirrors it. A current save carries them in the
/// snapshot's store block; an old layout's entity cache moves here on
/// conversion.
#[derive(Debug, Clone, Default)]
pub struct SlaveManagerStore {
    records: crate::sim::side_records::SideRecords<SlaveManager>,
}

impl SlaveManagerStore {
    /// Restart only the managers this store owns. Their links are unchanged.
    pub(crate) fn restart_after_player_load(&mut self, frame: i32) {
        for manager in self.records.values_mut() {
            manager.restart_timer_after_load(frame);
        }
    }

    /// Test-only writer: a fixture that holds the table without a world.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_record_for_test(&mut self, master: u64, manager: SlaveManager) {
        self.records.insert(master, manager);
    }

    pub(crate) fn records(&self) -> impl ExactSizeIterator<Item = (u64, &SlaveManager)> {
        self.records.iter()
    }

    /// The record of `master`, if this world holds one.
    pub(crate) fn get(&self, master: u64) -> Option<&SlaveManager> {
        self.records.get(master)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn get_mut(&mut self, master: u64) -> Option<&mut SlaveManager> {
        self.records.get_mut(master)
    }

    pub(crate) fn replace_records(&mut self, records: BTreeMap<u64, SlaveManager>) {
        self.records.replace_from_btree(records);
    }
}

/// The manager's owner's cell (`vt+0x1B8`): its coordinate's cell, as
/// `SlaveManagerClass::GetDeployCenter` (`0x006B0690`), `FindDeployCell`
/// (`0x006B0300`) and `Update_State`'s relocation check
/// (`0x006B0062..0x006B01F5`) read it.
pub(crate) fn owner_cell(owner: &GameEntity) -> (i16, i16) {
    let coord = crate::sim::movement::ground_pose::position_world_coord(&owner.position);
    ((coord.x / 256) as i16, (coord.y / 256) as i16)
}

/// `SlaveManagerClass::GetDeployCenter @ 0x006B0690` for the manager's
/// owner: its cell ([`owner_cell`]) plus `(FoundationWidth - 1,
/// FoundationHeight / 2)` for a building, whose type's `foundation` the
/// caller supplies, else the owner's own cell. CellStruct shorts; the height
/// halves with `CDQ; SUB EAX,EDX; SAR 1`. `None` for a building whose
/// foundation is unknown.
pub(crate) fn deploy_center(
    owner: &GameEntity,
    foundation: Option<(u16, u16)>,
) -> Option<(i16, i16)> {
    let cell = owner_cell(owner);
    if !owner.category().is_structure() {
        return Some(cell);
    }
    let (width, height) = foundation?;
    Some((
        cell.0.wrapping_add((i32::from(width) - 1) as i16),
        cell.1.wrapping_add((i32::from(height) / 2) as i16),
    ))
}

/// FindDeployCell's MapClass::Find_Nearby_Passable_Cell request, as pushed
/// at `0x006B03CF..0x006B0417`: Track over MovementZone Normal, not
/// bridge-aware, the foundation as the rectangle, any overlay refused, no
/// height or obstacle gate, bridge cells refused, the field cell as the
/// nearest-to reference, no quadrant skip, occupancy checked; the required
/// zone is MapClass::GetZoneID of the owner's cell for MovementZone Normal
/// without the bridge lookup (`0x006B0400`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DeployCellSearch {
    pub(crate) seed: (i32, i32),
    pub(crate) zone_cell: (i16, i16),
    pub(crate) zone_movement_zone: crate::rules::locomotor_type::MovementZone,
    pub(crate) zone_check_bridge: bool,
    pub(crate) speed_type: crate::rules::locomotor_type::SpeedType,
    pub(crate) movement_zone: crate::rules::locomotor_type::MovementZone,
    pub(crate) bridge_aware: bool,
    pub(crate) footprint: (i32, i32),
    pub(crate) reject_any_overlay: bool,
    pub(crate) check_height: bool,
    pub(crate) allow_bridge_cells: bool,
    pub(crate) target: (i32, i32),
    pub(crate) check_occupancy: bool,
}

impl DeployCellSearch {
    pub(crate) fn new(owner_cell: (i16, i16), seed: (u16, u16), foundation: (u16, u16)) -> Self {
        use crate::rules::locomotor_type::{MovementZone, SpeedType};
        let seed = (i32::from(seed.0), i32::from(seed.1));
        Self {
            seed,
            zone_cell: owner_cell,
            zone_movement_zone: MovementZone::Normal,
            zone_check_bridge: false,
            speed_type: SpeedType::Track,
            movement_zone: MovementZone::Normal,
            bridge_aware: false,
            footprint: (i32::from(foundation.0), i32::from(foundation.1)),
            reject_any_overlay: true,
            check_height: false,
            allow_bridge_cells: false,
            target: seed,
            check_occupancy: true,
        }
    }
}

/// `0x006B1A70`: `ftol(Sqrt_Approx(dx*dx + dy*dy))` over a cell difference,
/// read back as a signed short (`MOVSX EAX,AX` at `0x006AFB10`).
fn cell_distance(dx: i16, dy: i16) -> i32 {
    let length = crate::util::native_x87::sqrt_approx_length([dx, dy].map(i32::from));
    i32::from(length as i16)
}

/// The manager `TechnoClass::Init_Managers @ 0x006F4020..0x006F4077` gives
/// an `Enslaves=` master, as [`slave_manager_plan`] answers it. Its
/// constructor (`0x006AF1A0`) constructs `count` slaves of `slave_type` for
/// the master's house at the master's cell, body facing and height (each
/// the TechnoClass constructor's Scenario draw), left in limbo with the
/// master as their SlaveOwner. The caller
/// (`commit_constructor_owned_techno_children`) makes each
/// construction in order (`construct_resolved_object_limbo_at_height`) and
/// hands its answer to [`Self::add_slave`], then installs the manager
/// ([`Self::install`]).
pub(crate) struct SlaveManagerPlan<'r> {
    master: u64,
    /// The `Enslaves=` type.
    pub(crate) slave_type: &'r ObjectType,
    /// `SlavesNumber`, at least 0.
    pub(crate) count: i32,
    /// The master's house.
    pub(crate) owner: InternedId,
    /// The master's cell.
    pub(crate) cell: (u16, u16),
    /// The master's body facing.
    pub(crate) facing: u8,
    /// The master's height.
    pub(crate) z: u8,
    regen_rate: i32,
    reload_rate: i32,
    /// Each construction's answer, in order.
    slaves: Vec<Option<u64>>,
}

/// `TechnoClass::Init_Managers @ 0x006F4020..0x006F4077` for `master`: the
/// manager its `Enslaves=` type gets ([`SlaveManagerPlan`]), or `None`, and
/// no manager, without the master, its `Enslaves=` key or that InfantryType.
/// Runs after the master's own constructor, in the constructor-owned
/// children order.
#[must_use = "construct each slave (construct_resolved_object_limbo_at_height), add_slave, install"]
pub(crate) fn slave_manager_plan<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    master: u64,
    rules: &'r RuleSet,
) -> Option<SlaveManagerPlan<'r>> {
    let parent = entities.get(master)?;
    let object = entity_object_type(interner, parent, rules)?;
    let slave_type = object.enslaves.as_deref()?;
    // Enslaves714DD7 uses InfantryType reader67BAC0.
    let slave_type = rules.object_in_category(
        crate::rules::object_type::ObjectCategory::Infantry,
        slave_type,
    )?;
    let count = object.slaves_number.max(0);
    Some(SlaveManagerPlan {
        master,
        slave_type,
        count,
        owner: parent.owner(),
        cell: (parent.position.rx(), parent.position.ry()),
        facing: entities.body_facing_byte(master, session.binary_frame())?,
        z: parent.position.z(),
        regen_rate: object.slave_regen_rate,
        reload_rate: object.slave_reload_rate,
        slaves: Vec::with_capacity(count as usize),
    })
}

impl SlaveManagerPlan<'_> {
    /// One construction's answer, in order: its node, and a constructed
    /// slave takes the master as its SlaveOwner. A refused construction
    /// keeps its node ([`SlaveManager::new`]).
    pub(crate) fn add_slave(&mut self, entities: &mut EntityStore, slave: Option<u64>) {
        if let Some(entity) = slave.and_then(|slave| entities.get_mut(slave)) {
            // `0x006AF265` calls InfantryClass::Limbo on the slave it has just
            // made, which has him stand (`0x0051DF49` writes Doing 0), so he
            // can fidget in his first turn on the map.
            if let Err(error) = entity.mission_leaf.set_infantry_doing_verified(DO_READY) {
                log::debug!("new slave keeps his action: {error:?}");
            }
            entity.set_slave_owner(Some(self.master));
        }
        self.slaves.push(slave);
    }

    /// The constructor's (`0x006AF1A0`) manager over the answers
    /// [`Self::add_slave`] took, installed on the master.
    pub(crate) fn install(
        self,
        substrate: &mut ObjectSubstrate,
        interner: &mut StringInterner,
        session: &ScenarioSession,
    ) {
        let slave_type = interner.intern(&self.slave_type.id);
        let now = Simulation::now_frame(session);
        substrate.install_slave_manager_record(
            self.master,
            SlaveManager::new(
                slave_type,
                self.slaves,
                self.regen_rate,
                self.reload_rate,
                now,
            ),
        );
    }
}

impl Simulation {
    fn now_frame(session: &ScenarioSession) -> i32 {
        session.binary_frame() as i32
    }

    /// `SlaveManagerClass::AI @ 0x006AF5F0`, from the master's TechnoClass::AI
    /// (`0x006FA717`): every 10 frames, AI_Update then the manager's own state.
    pub(crate) fn slave_manager_ai(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), TiberiumImageError> {
        let now = Self::now_frame(&self.session);
        // 0x006AF5FD..0x006AF625: the timer's first write is its restart.
        if !self
            .substrate
            .slave_manager(master)
            .is_some_and(|manager| manager.ai_timer().expired(now))
        {
            return Ok(());
        }
        self.substrate
            .update_slave_manager(master, |manager| manager.restart_ai_timer(now, 10));
        // `SlaveManagerClass::AI_Update @ 0x006AF6C0`: each node in order.
        let count = self
            .substrate
            .slave_manager(master)
            .map_or(0, |m| m.nodes().len());
        for index in 0..count {
            let Some(mut node) = slave_ai_node(&self.substrate, master, index, now) else {
                break;
            };
            let result = self.slave_node_step(master, &mut node, rules, registry, frame_effects);
            store_slave_node(&mut self.substrate, master, index, node);
            // Preserve this node's writes preceding a failed native image
            // read, but stop before the next node or the manager's own AI.
            result?;
        }
        self.slave_manager_step(master, rules, registry, frame_effects)?;
        Ok(())
    }

    /// One node's step in AI_Update (`0x006AF6C0`), on the copy
    /// [`slave_ai_node`] answers; [`Self::slave_manager_ai`] stores it back
    /// ([`store_slave_node`]) afterwards, after an error too.
    fn slave_node_step(
        &mut self,
        master: u64,
        node: &mut SlaveNode,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), TiberiumImageError> {
        let now = Self::now_frame(&self.session);
        match node.state() {
            SlaveState::Ready => {}
            SlaveState::Scanning => {
                let Some(slave) = node.slave() else {
                    return Ok(());
                };
                // 0x006AF73B: the Foot Scan_For_Tiberium over SlaveMinerSlaveScan;
                // Ares 3.0 1004D560 (hook 0x6AF748): the slave's
                // Harvester.ShortScan.
                let range = crate::sim::miner::ore_scan::scan_cells(
                    crate::sim::miner::ore_scan::harvester_value(
                        self.substrate
                            .entities
                            .get(slave)
                            .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                        crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
                        rules.general.slave_miner_slave_scan,
                    ),
                );
                let scan_slave = |max_level_diff| {
                    crate::sim::miner::ore_scan::scan_for_tiberium_within_elevation(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.substrate.slave_managers,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &self.object_placement_scope,
                        &self.fog,
                        &self.house_alliances,
                        &*self.team_script_vm,
                        &self.houses,
                        &self.map,
                        &self.ares_firestorm,
                        rules,
                        registry,
                        crate::sim::miner::ore_scan::HarvestField::Ore,
                        slave,
                        range,
                        max_level_diff,
                    )
                };
                // On maps with cliffs, prefer ore on the slave's own elevation
                // band before falling back to an unrestricted scan so slaves do
                // not take a long detour around a cliff when ore lies on their
                // own level.
                let native = if terrain_has_cliff_elevation(self.map.resolved_terrain.as_ref()) {
                    match scan_slave(Some(MAX_DEPLOY_ELEVATION_DELTA))? {
                        Some(cell) => Some(cell),
                        None => scan_slave(None)?,
                    }
                } else {
                    scan_slave(None)?
                };
                // Wasm module `HarvestCell` on the scan's answer
                // (`ext_modules::control`).
                let answer = harvest_cell_ask(&self.trigger_runtime, slave, native)
                    .and_then(|ask| self.decide(rules, ask).answer);
                match harvest_cell_answer(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    native,
                    answer,
                ) {
                    Some(cell) => {
                        send_slave(
                            &mut self.substrate,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            &self.map,
                            slave,
                            cell,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                        node.enter(SlaveState::Moving);
                    }
                    None => {
                        if let Some(entity) = self.substrate.entities.get_mut(slave) {
                            entity.set_archive_target(None);
                        }
                        if let Some(drop) =
                            slave_drop_cell(&self.substrate.entities, &self.interner, master, rules)
                        {
                            send_slave(
                                &mut self.substrate,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.house_alliances,
                                &self.houses,
                                &self.map,
                                slave,
                                drop,
                                rules,
                            );
                            self.apply_call_follow_ups(rules, frame_effects);
                        }
                        node.enter(SlaveState::Returning);
                    }
                }
            }
            SlaveState::Moving => {
                let Some(slave) = node.slave() else {
                    return Ok(());
                };
                let Some(entity) = self.substrate.entities.get(slave) else {
                    return Ok(());
                };
                let cell = (entity.position.rx(), entity.position.ry());
                let driving = entity.navigation.nav_com().is_some();
                // 0x006AF7F8: Tiberium land under the slave (0x00487DF0).
                // A slave walking on an elevated bridge deck is above the ground
                // plane and must not dig ore four levels beneath the deck.
                if !self.substrate.entities.on_bridge(slave)
                    && crate::sim::miner::ore_scan::cell_is_tiberium_land(
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        registry,
                        cell,
                    )
                {
                    self.substrate.slave_start_harvest(slave);
                    node.enter(SlaveState::Harvesting);
                } else if !driving {
                    node.enter(SlaveState::Scanning);
                }
            }
            SlaveState::Harvesting => {
                let Some(slave) = node.slave() else {
                    return Ok(());
                };
                let Some((entity, hot)) = self.substrate.entities.get_with_hot(slave) else {
                    return Ok(());
                };
                let cell = (entity.position.rx(), entity.position.ry());
                // 0x00522FC0: Get_Mission (vt+0x184 = 0x005B3040, the current
                // mission, else the queued one) is Harvest.
                let harvesting = hot.mission().effective().known() == Some(MissionType::Harvest);
                if slave_is_full(&self.substrate, &self.interner, slave, rules) {
                    // 0x006AF8F3: archive its cell and carry the load home.
                    if let Some(entity) = self.substrate.entities.get_mut(slave) {
                        entity.set_archive_target(Some(TargetKind::Cell(cell.0, cell.1)));
                    }
                    if let Some(drop) =
                        slave_drop_cell(&self.substrate.entities, &self.interner, master, rules)
                    {
                        send_slave(
                            &mut self.substrate,
                            &self.interner,
                            &self.terrain_objects,
                            &self.session,
                            &self.house_alliances,
                            &self.houses,
                            &self.map,
                            slave,
                            drop,
                            rules,
                        );
                        self.apply_call_follow_ups(rules, frame_effects);
                    }
                    node.enter(SlaveState::Returning);
                } else if hot.status().on_bridge()
                    || !crate::sim::miner::ore_scan::cell_is_tiberium_land(
                        self.map.resolved_terrain.as_ref(),
                        self.map.overlay_grid.as_ref(),
                        registry,
                        cell,
                    )
                {
                    // 0x00522D20: Queue_Mission(Guard, 0).
                    self.substrate
                        .queue_slave_mission(slave, MissionType::Guard);
                    node.enter(SlaveState::Scanning);
                } else if !harvesting {
                    // 0x00522FC0: the mission is no longer Harvest.
                    node.enter(SlaveState::Scanning);
                }
            }
            SlaveState::Returning => {
                let Some(slave) = node.slave() else {
                    return Ok(());
                };
                slave_returning_step(
                    &mut self.substrate,
                    &self.interner,
                    &mut self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.native_unique_ids,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.projectiles,
                    &mut self.houses,
                    &self.map,
                    &mut self.alpha_shapes,
                    master,
                    slave,
                    node,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
            SlaveState::Reloading => {
                if !node.timer().expired(now) {
                    return Ok(());
                }
                // 0x006AFCDF..0x006AFCF4: Strength and EstimatedHealth back to
                // the type's Strength, then ready.
                if let Some(slave) = node.slave() {
                    let strength = self
                        .substrate
                        .entities
                        .get(slave)
                        .and_then(|e| self.object_type(e.type_ref(), rules))
                        .map(|object| object.strength);
                    if let (Some(strength), Some(health)) =
                        (strength, self.substrate.entities.health_mut(slave))
                    {
                        health.set(strength);
                        if let Some(est) = self.substrate.entities.estimated_health_mut(slave) {
                            est.reset(strength);
                        }
                    }
                }
                node.enter(SlaveState::Ready);
            }
            SlaveState::Dead => {
                if node.timer().expired(now) {
                    // `0x006AF650`: a new slave for the master's house
                    // ([`regrow_slave_order`]), constructed in limbo, then
                    // adopted ([`adopt_regrown_slave`]).
                    if let Some(order) = regrow_slave_order(&self.substrate, master) {
                        let slave = self.construct_object_limbo_at_height(
                            order.slave_type,
                            order.owner,
                            order.cell.0,
                            order.cell.1,
                            0,
                            order.z,
                            rules,
                            frame_effects,
                        );
                        adopt_regrown_slave(
                            &mut self.substrate,
                            &self.session,
                            master,
                            node,
                            slave,
                        );
                    }
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
        }
        Ok(())
    }
}

/// AI_Update's (`0x006AF6C0`) copy of node `index` of `master`'s manager at
/// `now`, which [`Simulation::slave_manager_ai`] steps
/// ([`Simulation::slave_node_step`]) and then stores back
/// ([`store_slave_node`]); `None`, which ends the walk, once the manager or
/// the node is gone.
#[must_use = "the node owes slave_node_step, then store_slave_node"]
fn slave_ai_node(
    substrate: &ObjectSubstrate,
    master: u64,
    index: usize,
    now: i32,
) -> Option<SlaveNode> {
    let manager = substrate.slave_manager(master)?;
    let mut node = manager.nodes().get(index).copied()?;
    // 0x006AF6EB..0x006AF724: a node whose slave is gone is lost.
    if node.slave().is_none() && node.state() != SlaveState::Dead {
        node.die(now, manager.regen_rate());
    }
    Some(node)
}

/// AI_Update's write of node `index` back to `master`'s manager after its
/// step ([`slave_ai_node`]).
fn store_slave_node(substrate: &mut ObjectSubstrate, master: u64, index: usize, node: SlaveNode) {
    substrate.update_slave_manager(master, |manager| manager.store_node(index, node));
}

/// AI_Update state 4 (`0x006AF9FE..0x006AFCD4`).
fn slave_returning_step(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &crate::sim::world::gated::DebugTools,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    map: &WorldMap,
    alpha_shapes: &mut AlphaShapes,
    master: u64,
    slave: u64,
    node: &mut SlaveNode,
    rules: &RuleSet,
) {
    let Some(drop) = slave_drop_cell(&substrate.entities, interner, master, rules) else {
        return;
    };
    let Some(entity) = substrate.entities.get(slave) else {
        return;
    };
    let cell = (entity.position.rx(), entity.position.ry());
    let nav_com = entity.navigation.nav_com();
    // 0x006AFA94..0x006AFB1B: a NavCom whose cell lies more than
    // ApproachTargetResetMultiplier cells from the drop cell is re-issued.
    let drifted = nav_com.is_some_and(|target| {
        let Ok(coord) = crate::sim::movement::nav_target_coordinate(
            target,
            Some(slave),
            &substrate.entities,
            &substrate.voxel_anims,
            &*terrain_objects,
            map.resolved_terrain.as_ref(),
            Some((rules, interner)),
        ) else {
            return false;
        };
        // The truncated cell, then 16-bit CellStruct subtraction.
        let to_cell = crate::util::lepton::lepton_to_cell_packed;
        let dx = to_cell(coord.x).wrapping_sub(drop.0 as i16);
        let dy = to_cell(coord.y).wrapping_sub(drop.1 as i16);
        cell_distance(dx, dy) > rules.general.approach_target_reset_multiplier
    });
    if cell == drop && nav_com.is_none() {
        // 0x006AFBCC: pay, go inside and reload.
        slave_deposit(
            &mut *substrate,
            interner,
            &mut *terrain_objects,
            session,
            debug_tools,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *projectiles,
            &mut *houses,
            map.resolved_terrain.as_ref(),
            &mut *alpha_shapes,
            slave,
            master,
            rules,
        );
        // Sim-scale deviation (notes wait for the world caller): the
        // Limbo (0x006AFBCC on) applies after the node's Reloading state
        // and timer, which only the manager reads.
        limbo_slave(&mut substrate.call_follow_ups, slave);
        let reload = substrate
            .slave_manager(master)
            .map_or(0, |m| m.reload_rate());
        node.enter(SlaveState::Reloading);
        node.start_timer(Simulation::now_frame(session), reload);
    } else if nav_com.is_none() || drifted {
        send_slave(
            substrate,
            interner,
            &*terrain_objects,
            session,
            alliances,
            &*houses,
            map,
            slave,
            drop,
            rules,
        );
    }
}

impl Simulation {
    /// The manager's own machine (`0x006AFD60`, jump table `0x006B0238`).
    pub(crate) fn slave_manager_step(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), TiberiumImageError> {
        let now = Self::now_frame(&self.session);
        let Some((owner, owner_hot)) = self.substrate.entities.get_with_hot(master) else {
            return Ok(());
        };
        let owner_mission = owner_hot.mission();
        let building = owner.category().is_structure();
        let unit = owner.category().is_unit();
        let driving = owner.navigation.nav_com().is_some();
        let deploy_pending = owner.seldom.mcv_deploy_pending.is_pending();
        let unloading = owner_mission.effective().known() == Some(MissionType::Unload);
        let guarding = owner_mission.current().known() == Some(MissionType::Guard);
        let constructing_or_selling = owner_mission.is_constructing_or_selling();
        let built = !owner.in_construction_bstate();
        let Some(state) = self
            .substrate
            .slave_manager(master)
            .map(SlaveManager::state)
        else {
            return Ok(());
        };
        match state {
            ManagerState::Ready => {
                // 0x006AFD7A..0x006AFDA7: a building whose mission is neither
                // Selling nor Construction.
                if building && !constructing_or_selling {
                    self.substrate
                        .set_manager_state(master, ManagerState::Working, i32::MAX);
                }
            }
            ManagerState::Scanning => {
                // 0x006AFDC1..0x006AFDE5: a Slave Miner already driving.
                if unit && driving {
                    self.substrate
                        .set_manager_state(master, ManagerState::Travelling, i32::MAX);
                    return Ok(());
                }
                // 0x006AFDF2..0x006AFEBF: the nearest field within
                // SlaveMinerLongScan (the owner's Scan_For_Tiberium), a cell
                // there to deploy on, and the drive to it. Ares 3.0 1004D470
                // (hook 0x6AFDFC): the owner's Harvester.LongScan.
                let range = crate::sim::miner::ore_scan::scan_cells(
                    crate::sim::miner::ore_scan::harvester_value(
                        self.substrate
                            .entities
                            .get(master)
                            .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                        crate::sim::miner::ore_scan::HarvesterKey::LongScan,
                        rules.general.slave_miner_long_scan,
                    ),
                );
                let native = crate::sim::miner::ore_scan::scan_for_tiberium(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.substrate.slave_managers,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.object_placement_scope,
                    &self.fog,
                    &self.house_alliances,
                    &*self.team_script_vm,
                    &self.houses,
                    &self.map,
                    &self.ares_firestorm,
                    rules,
                    registry,
                    crate::sim::miner::ore_scan::HarvestField::Ore,
                    master,
                    range,
                )?;
                // Wasm module `HarvestCell` on the scan's answer
                // (`ext_modules::control`).
                let answer = harvest_cell_ask(&self.trigger_runtime, master, native)
                    .and_then(|ask| self.decide(rules, ask).answer);
                let target = harvest_cell_answer(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    native,
                    answer,
                )
                .and_then(|field| {
                    find_deploy_cell(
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
                        master,
                        field,
                        rules,
                    )
                });
                match target {
                    None => self
                        .substrate
                        .set_manager_state(master, ManagerState::Ready, now),
                    Some(cell) => {
                        let routed = self.set_unit_destination(
                            master,
                            crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
                            rules,
                            true,
                            frame_effects,
                        );
                        send_slave_master(&mut self.substrate, master, cell, routed);
                        self.substrate.set_manager_state(
                            master,
                            ManagerState::Travelling,
                            i32::MAX,
                        );
                    }
                }
            }
            ManagerState::Travelling => {
                // 0x006AFEC0..0x006AFF42: a Slave Miner that has arrived
                // deploys (`UnitClass::Deploy`); a refused deploy retries in
                // 30 frames.
                if !unit {
                    self.substrate
                        .set_manager_state(master, ManagerState::Ready, now);
                } else if !driving {
                    // If a Slave Miner stopped prematurely on a cliff/elevated
                    // crossing (e.g., traffic-jammed on a bridgehead) while
                    // harvestable ore exists on another elevation with a
                    // same-elevation deploy site, re-scan instead of deploying
                    // on the elevated crossing where its slaves cannot reach
                    // the ore field.
                    if !deploy_pending
                        && !unloading
                        && terrain_has_cliff_elevation(self.map.resolved_terrain.as_ref())
                        && let Some((own, own_on_bridge, short, long)) =
                            self.substrate.entities.get_with_status(master).map(|(owner, status)| {
                                let object = entity_object_type(&self.interner, owner, rules);
                                (
                                    (owner.position.rx(), owner.position.ry()),
                                    status.on_bridge(),
                                    crate::sim::miner::ore_scan::scan_cells(
                                        crate::sim::miner::ore_scan::harvester_value(
                                            object,
                                            crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
                                            rules.general.slave_miner_short_scan,
                                        ),
                                    ),
                                    crate::sim::miner::ore_scan::scan_cells(
                                        crate::sim::miner::ore_scan::harvester_value(
                                            object,
                                            crate::sim::miner::ore_scan::HarvesterKey::LongScan,
                                            rules.general.slave_miner_long_scan,
                                        ),
                                    ),
                                )
                            })
                    {
                        let short_native =
                            crate::sim::miner::ore_scan::scan_for_tiberium_within_elevation(
                                self.playfield_bounds(),
                                self.playfield_size_height(),
                                &self.substrate.occupancy,
                                &self.substrate.raw_cell_occupation,
                                &self.substrate.entities,
                                &self.substrate.slave_managers,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.debug_tools,
                                &self.object_placement_scope,
                                &self.fog,
                                &self.house_alliances,
                                &*self.team_script_vm,
                                &self.houses,
                                &self.map,
                                &self.ares_firestorm,
                                rules,
                                registry,
                                crate::sim::miner::ore_scan::HarvestField::Ore,
                                master,
                                short,
                                Some(MAX_DEPLOY_ELEVATION_DELTA),
                            )?;
                        let short_answer =
                            harvest_cell_ask(&self.trigger_runtime, master, short_native)
                                .and_then(|ask| self.decide(rules, ask).answer);
                        if harvest_cell_answer(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            short_native,
                            short_answer,
                        )
                        .is_none()
                        {
                            let long_native = crate::sim::miner::ore_scan::scan_for_tiberium(
                                self.playfield_bounds(),
                                self.playfield_size_height(),
                                &self.substrate.occupancy,
                                &self.substrate.raw_cell_occupation,
                                &self.substrate.entities,
                                &self.substrate.slave_managers,
                                &self.interner,
                                &self.terrain_objects,
                                &self.session,
                                &self.debug_tools,
                                &self.object_placement_scope,
                                &self.fog,
                                &self.house_alliances,
                                &*self.team_script_vm,
                                &self.houses,
                                &self.map,
                                &self.ares_firestorm,
                                rules,
                                registry,
                                crate::sim::miner::ore_scan::HarvestField::Ore,
                                master,
                                long,
                            )?;
                            let long_answer =
                                harvest_cell_ask(&self.trigger_runtime, master, long_native)
                                    .and_then(|ask| self.decide(rules, ask).answer);
                            if let Some(field) = harvest_cell_answer(
                                self.playfield_bounds(),
                                self.playfield_size_height(),
                                long_native,
                                long_answer,
                            ) && off_elevation_deploy_spot_in_range(
                                self.playfield_bounds(),
                                self.playfield_size_height(),
                                &self.substrate.occupancy,
                                &self.substrate.raw_cell_occupation,
                                &self.substrate.entities,
                                &self.interner,
                                &self.terrain_objects,
                                &self.map,
                                self.session.binary_frame(),
                                master,
                                own,
                                own_on_bridge,
                                field,
                                short,
                                rules,
                            ) {
                                self.substrate.set_manager_state(
                                    master,
                                    ManagerState::Scanning,
                                    i32::MAX,
                                );
                                if self.substrate.slave_manager(master).is_some() {
                                    self.substrate.update_slave_manager(master, |manager| {
                                        manager.restart_ai_timer(now, 30)
                                    });
                                }
                                return Ok(());
                            }
                        }
                    }
                    presume_master_deployed(&mut self.substrate, master);
                    if !self.deploy_mcv(master, rules, registry, frame_effects) {
                        self.substrate
                            .set_manager_state(master, ManagerState::Deploying, i32::MAX);
                        if self.substrate.slave_manager(master).is_some() {
                            self.substrate.update_slave_manager(master, |manager| {
                                manager.restart_ai_timer(now, 30)
                            });
                        }
                    }
                }
            }
            ManagerState::Deploying => {
                // 0x006AFF43..0x006AFF8D, 0x006B0223: the retry; a second
                // refusal hunts again.
                if !unit {
                    self.substrate
                        .set_manager_state(master, ManagerState::Ready, now);
                } else {
                    presume_master_deployed(&mut self.substrate, master);
                    if !self.deploy_mcv(master, rules, registry, frame_effects) {
                        self.substrate
                            .set_manager_state(master, ManagerState::Scanning, i32::MAX);
                    }
                }
            }
            ManagerState::Deployed => {
                // 0x006AFF8E..0x006AFFC0: a building whose BState is not 0.
                if building && built {
                    self.substrate
                        .set_manager_state(master, ManagerState::Working, i32::MAX);
                } else if unit && !deploy_pending && guarding {
                    // 0x006AFFD6..0x006B003B: a Slave Miner whose deploy
                    // fell through (Unit+0x68C clear, back on Guard) drives
                    // on and tries again.
                    self.substrate
                        .set_manager_state(master, ManagerState::Travelling, i32::MAX);
                }
            }
            ManagerState::Working => {
                if unit {
                    // 0x006B003C: an undeployed Slave Miner stops working.
                    self.substrate
                        .set_manager_state(master, ManagerState::Ready, now);
                    return Ok(());
                }
                // 0x006B0062..0x006B009A: no ore within SlaveMinerShortScan
                // of the refinery puts its relocation to the test. Ares 3.0
                // 1004D510 (hooks 0x6B006D/0x6B026C): Harvester.ShortScan.
                let short = crate::sim::miner::ore_scan::scan_cells(
                    crate::sim::miner::ore_scan::harvester_value(
                        self.substrate
                            .entities
                            .get(master)
                            .and_then(|entity| entity_object_type(&self.interner, entity, rules)),
                        crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
                        rules.general.slave_miner_short_scan,
                    ),
                );
                // On maps with cliffs, a deployed refinery's short scan only
                // counts ore on its own elevation band so a refinery sitting on
                // an elevated crossing/cliff above an ore valley relocates down
                // to the ore field instead of treating cliff-separated ore as
                // nearby.
                let short_level_diff =
                    terrain_has_cliff_elevation(self.map.resolved_terrain.as_ref())
                        .then_some(MAX_DEPLOY_ELEVATION_DELTA);
                let native = crate::sim::miner::ore_scan::scan_for_tiberium_within_elevation(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.substrate.slave_managers,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.object_placement_scope,
                    &self.fog,
                    &self.house_alliances,
                    &*self.team_script_vm,
                    &self.houses,
                    &self.map,
                    &self.ares_firestorm,
                    rules,
                    registry,
                    crate::sim::miner::ore_scan::HarvestField::Ore,
                    master,
                    short,
                    short_level_diff,
                )?;
                // Wasm module `HarvestCell` on each scan's answer
                // (`ext_modules::control`).
                let answer = harvest_cell_ask(&self.trigger_runtime, master, native)
                    .and_then(|ask| self.decide(rules, ask).answer);
                let field = harvest_cell_answer(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    native,
                    answer,
                );
                if field.is_none() {
                    // 0x006B00B2: the relocation test's long scan. Ares 3.0
                    // 1004D470 (hooks 0x6B00BD/0x6B02CC): Harvester.LongScan.
                    let long = crate::sim::miner::ore_scan::scan_cells(
                        crate::sim::miner::ore_scan::harvester_value(
                            self.substrate.entities.get(master).and_then(|entity| {
                                entity_object_type(&self.interner, entity, rules)
                            }),
                            crate::sim::miner::ore_scan::HarvesterKey::LongScan,
                            rules.general.slave_miner_long_scan,
                        ),
                    );
                    let native = crate::sim::miner::ore_scan::scan_for_tiberium(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.substrate.slave_managers,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &self.object_placement_scope,
                        &self.fog,
                        &self.house_alliances,
                        &*self.team_script_vm,
                        &self.houses,
                        &self.map,
                        &self.ares_firestorm,
                        rules,
                        registry,
                        crate::sim::miner::ore_scan::HarvestField::Ore,
                        master,
                        long,
                    )?;
                    let answer = harvest_cell_ask(&self.trigger_runtime, master, native)
                        .and_then(|ask| self.decide(rules, ask).answer);
                    let field = harvest_cell_answer(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        native,
                        answer,
                    );
                    if refinery_should_relocate(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &self.substrate.occupancy,
                        &self.substrate.raw_cell_occupation,
                        &self.substrate.entities,
                        &self.interner,
                        &self.terrain_objects,
                        &self.map,
                        self.session.binary_frame(),
                        master,
                        field,
                        rules,
                    ) {
                        relocate_refinery(
                            &mut self.substrate,
                            &self.interner,
                            &self.houses,
                            self.map.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            master,
                            rules,
                        );
                        return Ok(());
                    }
                }
                self.deploy_slaves(master, rules, registry, frame_effects);
            }
            ManagerState::PackingUp => {
                // 0x006B020F..0x006B022A: a Slave Miner recalls its idle
                // slaves and hunts.
                if unit {
                    reset_live_slaves(&mut self.substrate, master);
                    self.apply_call_follow_ups(rules, frame_effects);
                    self.substrate
                        .set_manager_state(master, ManagerState::Scanning, i32::MAX);
                }
            }
        }
        Ok(())
    }
}

/// Whether `own` (possibly on a high bridge deck) sits on a different cliff
/// elevation from `field` while a same-elevation deploy spot exists within
/// slave harvesting range of `field`.
fn off_elevation_deploy_spot_in_range(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    binary_frame: u32,
    master: u64,
    own: (u16, u16),
    own_on_bridge: bool,
    field: (u16, u16),
    short: i32,
    rules: &RuleSet,
) -> bool {
    let terrain = map.resolved_terrain.as_ref();
    if crate::sim::miner::ore_scan::entity_within_cell_elevation(
        terrain,
        own,
        own_on_bridge,
        field,
        MAX_DEPLOY_ELEVATION_DELTA,
    ) {
        return false;
    }
    let Some(spot) = find_deploy_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        map.zone_grid.as_ref(),
        map.path_grid.as_deref(),
        terrain,
        map.overlay_grid.as_ref(),
        binary_frame,
        master,
        field,
        rules,
    ) else {
        return false;
    };
    let max_spot_dist =
        crate::sim::miner::ore_scan::scan_cells(rules.general.slave_miner_slave_scan).max(short);
    let spot_dist = cell_distance(
        (spot.0 as i16).wrapping_sub(field.0 as i16),
        (spot.1 as i16).wrapping_sub(field.1 as i16),
    );
    spot_dist <= max_spot_dist
        && crate::sim::miner::ore_scan::cells_within_elevation(
            terrain,
            spot,
            field,
            MAX_DEPLOY_ELEVATION_DELTA,
        )
}

/// States 2 and 3's write of state 4 (frame MAX) ahead of
/// `UnitClass::Deploy` (`deploy_mcv`), which the caller runs right after.
/// Natively they write it to the manager when Deploy answers yes
/// (`0x006AFF02`, `0x006AFF7A`). A deploy that converts moves the manager
/// to the refinery during the call (0x00739956), and native writes the
/// same manager afterwards; VERA's manager travels with the conversion,
/// so state 4 is written first and a refusal overwrites it. The
/// hand-off inside acts only on state 0, so it sees no difference.
fn presume_master_deployed(substrate: &mut ObjectSubstrate, master: u64) {
    substrate.set_manager_state(master, ManagerState::Deployed, i32::MAX);
}

/// State 5's relocation test (`0x006B00B2..0x006B01BF`), once no ore
/// lies within `SlaveMinerShortScan`: the nearest field `S` within
/// `SlaveMinerLongScan` (`field`, the Building's Scan_For_Tiberium as the
/// Wasm module `HarvestCell` decided it, which the caller asks; a miss is
/// `(0,0)`, which the test uses as it is), a deploy cell `D` beside it
/// (FindDeployCell, also run on a miss; its own miss is `(0,0)` too), and
/// the refinery moves when `D` is `SlaveMinerScanCorrection` cells closer
/// to `S` than the refinery's own cell (`vt+0x1B8`, the north-west
/// one): `(ScanCorrection >> 8) + |D - S| < |O - S|`, each distance
/// Sqrt_Approx's truncated root read back as a signed short
/// ([`cell_distance`]). With no field within the long scan and no cell
/// by `(0,0)`, both of `S` and `D` are `(0,0)`, so a refinery farther
/// than the correction from the map's corner moves.
fn refinery_should_relocate(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    binary_frame: u32,
    master: u64,
    field: Option<(u16, u16)>,
    rules: &RuleSet,
) -> bool {
    let field_opt = field;
    let field = field_opt.unwrap_or((0, 0));
    let spot_opt = find_deploy_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        map.zone_grid.as_ref(),
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        binary_frame,
        master,
        field,
        rules,
    );
    let spot = spot_opt.unwrap_or((0, 0));
    let Some(owner) = entities.get(master) else {
        return false;
    };
    let own = owner_cell(owner);
    let (fx, fy) = (field.0 as i16, field.1 as i16);
    // 0x00588C60: the CellStruct difference, 16-bit.
    let to_spot = cell_distance(
        (spot.0 as i16).wrapping_sub(fx),
        (spot.1 as i16).wrapping_sub(fy),
    );
    let to_own = cell_distance(own.0.wrapping_sub(fx), own.1.wrapping_sub(fy));
    let owner_object = entity_object_type(interner, owner, rules);
    // Ares 3.0 1004D4C0 (hook 0x6B01A3): Harvester.ScanCorrection.
    let correction =
        crate::sim::miner::ore_scan::scan_cells(crate::sim::miner::ore_scan::harvester_value(
            owner_object,
            crate::sim::miner::ore_scan::HarvesterKey::ScanCorrection,
            rules.general.slave_miner_scan_correction,
        ));
    let closer = correction.wrapping_add(to_spot) < to_own;
    let Some(real_field) = field_opt else {
        return closer;
    };
    let own_cell = (own.0 as u16, own.1 as u16);
    if crate::sim::miner::ore_scan::cells_within_elevation(
        map.resolved_terrain.as_ref(),
        own_cell,
        real_field,
        MAX_DEPLOY_ELEVATION_DELTA,
    ) {
        return closer;
    }
    // A cliff can put a nearby field into the long scan. A shorter trip to
    // a spot on this side of a wall does not make the ore reachable.
    if map.zone_grid.as_ref().is_some_and(|zones| {
        !zones.can_reach(
            crate::rules::locomotor_type::MovementZone::Normal,
            own_cell,
            crate::sim::movement::locomotor::MovementLayer::Ground,
            real_field,
            crate::sim::movement::locomotor::MovementLayer::Ground,
        )
    }) {
        return false;
    }
    if closer {
        return true;
    }
    // Even a small horizontal gain can avoid a long detour down a ramp.
    let short =
        crate::sim::miner::ore_scan::scan_cells(crate::sim::miner::ore_scan::harvester_value(
            owner_object,
            crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
            rules.general.slave_miner_short_scan,
        ));
    let max_spot_dist =
        crate::sim::miner::ore_scan::scan_cells(rules.general.slave_miner_slave_scan).max(short);
    to_spot <= max_spot_dist
        && spot_opt.is_some_and(|real_spot| {
            crate::sim::miner::ore_scan::cells_within_elevation(
                map.resolved_terrain.as_ref(),
                real_spot,
                real_field,
                MAX_DEPLOY_ELEVATION_DELTA,
            )
        })
}

/// The relocation (`0x006B01C1..0x006B01F5`): the refinery archives its
/// own cell (`vt+0x1BC`, the CellClass at its Location) and queues
/// Selling (`0x006B01E8`), which the building's ready check commences in
/// the same Update (`0x0043FF91`: the idle control holds `+0x6DD`).
/// Selling's UndeploysInto arm (`BuildingClass::Mission_Selling @ 0x00449C30`)
/// packs it up into the Slave Miner that its manager, now in state 6,
/// sends hunting: the conversion at its end
/// ([`Simulation::finish_undeploy`]) hands the manager over and sends the
/// Slave Miner to the archived cell. The byte `+0x4F8` written first
/// silences the undeploy voice Selling plays (`0x0044A9DF`: `0x00459C20`
/// -> `0x00708E00`). The resource-Archive VoiceHarvest override in
/// Building459C20 bypasses that suppression and leaves the byte set.
fn relocate_refinery(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    master: u64,
    rules: &RuleSet,
) {
    let Some(owner) = substrate.entities.get_mut(master) else {
        return;
    };
    owner.seldom.suppress_deploy_voice.suppress();
    let (x, y) = owner_cell(owner);
    owner.set_archive_target(Some(crate::sim::combat::TargetKind::Cell(
        x as u16, y as u16,
    )));
    // Original6B01E8 queues Selling only. Building's ready checks own
    // Commence; Sell_Back's synchronous queue+Commence is a different caller.
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.miners,
        interner,
        houses,
        terrain,
        binary_frame,
        master,
        MissionId::from_known(MissionType::Selling),
        0,
        binary_frame,
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    );
    substrate.set_manager_state(master, ManagerState::PackingUp, i32::MAX);
}

/// `Queue_Mission(Move, 0)` after the Slave Miner's class setter
/// (`vt+0x480(cell, 1)`, the Unit setter `0x00741970`), which the caller
/// runs right before (`set_unit_destination` to `cell`, clearing the
/// queue); `routed` is its answer.
fn send_slave_master(substrate: &mut ObjectSubstrate, master: u64, cell: (u16, u16), routed: bool) {
    if !routed {
        log::debug!("slave master {master} has no Unit setter for {cell:?}");
    }
    substrate.queue_slave_mission(master, MissionType::Move);
}

/// Every live node's slave (not state 6, not empty), last first, reset
/// to Guard (`vt+0x3D0`, `TechnoClass::ResetOrdersToGuard`): the loop
/// 0x006B0490, 0x006B0C80, 0x006B0CC0, 0x006B0D10 and
/// HandleReturnedSlaves each run. Each reset is a Guard note for the
/// world caller ([`CallFollowUp::GuardOrders`]), in the loop's order: the
/// slaves are listed before the first reset, and nothing follows the last.
pub(crate) fn reset_live_slaves(substrate: &mut ObjectSubstrate, master: u64) {
    let slaves: Vec<u64> = substrate
        .slave_manager(master)
        .map_or_else(Vec::new, |manager| {
            manager
                .nodes()
                .iter()
                .rev()
                .filter(|node| node.state() != SlaveState::Dead)
                .filter_map(|node| node.slave())
                .collect()
        });
    for slave in slaves {
        substrate
            .call_follow_ups
            .push(CallFollowUp::GuardOrders { id: slave });
    }
}

/// What ShouldRecallSlaves (`0x006B1020`) answers: decided, or whether its
/// last step's Scan_For_Tiberium finds ore. A Wasm module deciding
/// `HarvestCell` has the last word on that scan, so the scan's native answer
/// goes to the caller holding the world, which asks the module right after
/// the scan, as the scan's other callers do ([`Recall::decide`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Recall {
    /// The answer, found before the scan.
    Decided(bool),
    /// The short scan's native answer.
    Scanned(Option<(u16, u16)>),
}

impl Recall {
    /// The answer, `harvest_cell` deciding a scan's (Wasm module
    /// `HarvestCell`, [`harvest_cell_ask`]).
    pub(crate) fn decide(
        self,
        harvest_cell: impl FnOnce(Option<(u16, u16)>) -> Option<(u16, u16)>,
    ) -> bool {
        match self {
            Self::Decided(answer) => answer,
            Self::Scanned(native) => harvest_cell(native).is_some(),
        }
    }
}

/// `SlaveManagerClass::ShouldRecallSlaves @ 0x006B1020`: an idle manager
/// (state 0) sends its owner out when the owner's house is not human
/// (`House+0x1EC`), when the owner stands on Tiberium land (its cell's
/// LandType 5), or once `SlaveMinerKickFrameDelay` has passed since the
/// manager's frame stamp (`+0x60`; a signed add, strictly before now)
/// with ore within `SlaveMinerShortScan` of it ([`Recall::Scanned`]).
pub(crate) fn should_recall_slaves(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    master: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<Recall, TiberiumImageError> {
    let Some(manager) = substrate.slave_manager(master) else {
        return Ok(Recall::Decided(false));
    };
    if manager.state() != ManagerState::Ready {
        return Ok(Recall::Decided(false));
    }
    let stamp = manager.frame();
    let Some(owner) = substrate.entities.get(master) else {
        return Ok(Recall::Decided(false));
    };
    let cell = (owner.position.rx(), owner.position.ry());
    if !houses
        .get(&owner.owner())
        .is_some_and(|house| house.is_human())
    {
        return Ok(Recall::Decided(true));
    }
    if !substrate.entities.on_bridge(master)
        && crate::sim::miner::ore_scan::cell_is_tiberium_land(
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            registry,
            cell,
        )
    {
        return Ok(Recall::Decided(true));
    }
    // Ares 3.0 1004D3F0 (hook 0x6B1065): the owner's Harvester.KickDelay,
    // where a negative delay never wakes, then its Harvester.ShortScan.
    let object = substrate
        .entities
        .get(master)
        .and_then(|entity| entity_object_type(interner, entity, rules));
    let delay = crate::sim::miner::ore_scan::harvester_value(
        object,
        crate::sim::miner::ore_scan::HarvesterKey::KickDelay,
        rules.general.slave_miner_kick_frame_delay,
    );
    if !(rules.ares() && delay < 0) && delay.wrapping_add(stamp) < Simulation::now_frame(session) {
        let range =
            crate::sim::miner::ore_scan::scan_cells(crate::sim::miner::ore_scan::harvester_value(
                object,
                crate::sim::miner::ore_scan::HarvesterKey::ShortScan,
                rules.general.slave_miner_short_scan,
            ));
        return Ok(Recall::Scanned(
            crate::sim::miner::ore_scan::scan_for_tiberium(
                playfield_bounds,
                playfield_size_height,
                &substrate.occupancy,
                &substrate.raw_cell_occupation,
                &substrate.entities,
                &substrate.slave_managers,
                interner,
                terrain_objects,
                session,
                debug_tools,
                object_placement_scope,
                fog,
                alliances,
                teams,
                houses,
                map,
                ares_firestorm,
                rules,
                registry,
                crate::sim::miner::ore_scan::HarvestField::Ore,
                master,
                range,
            )?,
        ));
    }
    Ok(Recall::Decided(false))
}

/// `0x006B0CC0`: an idle manager (state 0) starts its owner's hunt for a
/// field (state 1, frame MAX) and resets its live slaves.
pub(crate) fn begin_slave_hunt(substrate: &mut ObjectSubstrate, master: u64) {
    if !substrate
        .slave_manager(master)
        .is_some_and(|manager| manager.state() == ManagerState::Ready)
    {
        return;
    }
    substrate.set_manager_state(master, ManagerState::Scanning, i32::MAX);
    // The reset is this state change's last act: left for the world
    // caller ([`CallFollowUp::ResetSlaves`]), which makes it when its
    // call returns.
    substrate
        .call_follow_ups
        .push(CallFollowUp::ResetSlaves { master });
}

/// `0x006B0C80`: back to state 0 at now, with the live slaves reset. The
/// order that takes a Slave Miner off its hunt runs it: a MEGAMISSION
/// other than Attack (`0x004C73E1..0x004C73EA`), the IDLE event for a
/// Unit (`0x004C769C..0x004C76AC`) and FootClass::Mission_Hunt's new
/// destination (`0x004D553D..0x004D5547`, `hunt_march_on_player`).
pub(crate) fn reset_slave_manager(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    master: u64,
) {
    if substrate.slave_manager(master).is_none() {
        return;
    }
    let now = Simulation::now_frame(session);
    substrate.set_manager_state(master, ManagerState::Ready, now);
    substrate
        .call_follow_ups
        .push(CallFollowUp::ResetSlaves { master });
}

impl Simulation {
    /// `SlaveManagerClass::HandleReturnedSlaves @ 0x006B0DB0`, the Enslaves
    /// prologue of `UnitClass::Mission_Harvest` (`0x0073E5E9..0x0073E612`):
    /// a Slave Miner sent to a field (its NavCom) drives to a cell there it
    /// can deploy on and hunts (state 2, its live slaves reset); with no
    /// such cell, or no NavCom, it guards (state 0 at now).
    ///
    /// Building6B0F14..6B0FEE uses ArchiveTarget instead: success replaces
    /// the archive with FindDeployCell, enters PackingUp and recalls slaves;
    /// a search miss leaves its state/archive intact. Selling44AA9F calls it.
    pub(crate) fn handle_returned_slaves(
        &mut self,
        master: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let now = Self::now_frame(&self.session);
        let Some(owner) = self.substrate.entities.get(master) else {
            return;
        };
        let building = owner.category().is_structure();
        let destination = if building {
            owner
                .archive_target()
                .map(crate::sim::components::NavTargetRef::from)
        } else if owner.category().is_unit() {
            owner.navigation.nav_com()
        } else {
            None
        };
        let field = destination
            .and_then(|target| {
                crate::sim::movement::nav_target_coordinate(
                    target,
                    Some(master),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.map.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )
                .ok()
            })
            .map(|coord| {
                // The truncated cell per axis (0x006B0E3E..).
                let cell = |leptons| crate::util::lepton::lepton_to_cell_packed(leptons) as u16;
                (cell(coord.x), cell(coord.y))
            });
        let Some(field) = field else {
            self.substrate
                .queue_slave_mission(master, MissionType::Guard);
            self.substrate
                .set_manager_state(master, ManagerState::Ready, now);
            return;
        };
        match find_deploy_cell(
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
            master,
            field,
            rules,
        ) {
            None if building => {} //6B0F8E..6B0FA0: no fallback writes.
            None => {
                self.substrate
                    .set_manager_state(master, ManagerState::Ready, now);
                self.substrate
                    .queue_slave_mission(master, MissionType::Guard);
            }
            Some(cell) => {
                if building {
                    if let Some(owner) = self.substrate.entities.get_mut(master) {
                        owner.set_archive_target(Some(TargetKind::Cell(cell.0, cell.1)));
                    }
                    self.substrate
                        .set_manager_state(master, ManagerState::PackingUp, i32::MAX);
                } else {
                    let routed = self.set_unit_destination(
                        master,
                        crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
                        rules,
                        true,
                        frame_effects,
                    );
                    send_slave_master(&mut self.substrate, master, cell, routed);
                    self.substrate
                        .set_manager_state(master, ManagerState::Travelling, i32::MAX);
                }
                reset_live_slaves(&mut self.substrate, master);
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }
    }
}

/// `SlaveManagerClass::FindDeployCell @ 0x006B0300`: a cell near `seed`
/// the owner can deploy on ([`DeployCellSearch`]). The foundation is a
/// building owner's own, else the unit's `DeploysInto=` type's, else 1x1.
/// A foundation wider (taller) than 2 moves the answer one cell east
/// (south) (`0x006B0449..0x006B0479`).
fn find_deploy_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    master: u64,
    seed: (u16, u16),
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    use crate::sim::find_nearby_cell::{
        NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
    };
    let owner = entities.get(master)?;
    let object = interner.object_type(owner.type_ref(), rules)?;
    let foundation = if owner.category().is_structure() {
        object.foundation.dimensions()
    } else if let Some(into) = object.deploys_into.as_deref().and_then(|n| rules.object(n)) {
        into.foundation.dimensions()
    } else {
        (1, 1)
    };
    let search = DeployCellSearch::new(owner_cell(owner), seed, foundation);
    let terrain = resolved_terrain?;
    let zone = zone_grid.and_then(|zones| {
        zones.get_zone_id_native(
            terrain,
            (search.zone_cell.0 as u16, search.zone_cell.1 as u16),
            search.zone_movement_zone,
            search.zone_check_bridge,
        )
    })?;
    let run_search = |check_height| {
        nearby_passable_cell(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            raw_occupation,
            entities,
            terrain_objects,
            zone_grid,
            path_grid,
            resolved_terrain,
            overlays,
            binary_frame,
            search.seed,
            NearbyArgs {
                passability: PassabilityArgs {
                    speed_type: search.speed_type,
                    // A DWORD -1 disables the comparison; FNPC turns a raw
                    // 0xFFFF into -1 as well (`find_nearby_cell`).
                    required_zone_id: Some(zone),
                    movement_zone: search.movement_zone,
                    bridge_aware_zone: search.bridge_aware,
                },
                footprint: NearbyFootprint::new(search.footprint.0, search.footprint.1),
                allow_bridge_cells: search.allow_bridge_cells,
                check_height,
                require_burrowable: false,
                check_occupancy: search.check_occupancy,
                target_cell: Some(search.target),
                options: NearbySearchOptions {
                    reject_any_overlay: search.reject_any_overlay,
                },
            },
        )
    };
    // On maps with cliffs, prefer a deploy site at the ore field's own
    // elevation (`|seed_level - candidate_level| < 2`) so Slave Miners do not
    // deploy atop elevated crossings/cliffs overlooking a valley ore field,
    // falling back to the unrestricted native search only if none exists.
    let found = if terrain_has_cliff_elevation(resolved_terrain) {
        run_search(true).or_else(|| run_search(search.check_height))
    } else {
        run_search(search.check_height)
    }?;
    Some((
        found.0 + u16::from(foundation.0 > 2),
        found.1 + u16::from(foundation.1 > 2),
    ))
}

/// Whether the Slave Miner kicks out of Guard or Area Guard
/// (`UnitClass::Mission_Guard @ 0x00740815..0x0074084F`,
/// `UnitClass::Mission_AreaGuard @ 0x00744103..0x0074416B`): once
/// `SlaveMinerKickFrameDelay` has passed since the mission began
/// (MissionClass `+0xC0`, strictly before now), ShouldRecallSlaves's
/// answer ([`Recall`]); before that, or for a Unit without a manager, no.
/// On a yes it kicks ([`slave_master_kick`]); on a no the ordinary
/// mission runs.
pub(crate) fn slave_master_kick_due(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<Recall, TiberiumImageError> {
    let Some(mission) = substrate.entities.mission(id) else {
        return Ok(Recall::Decided(false));
    };
    // The world table owns the manager record; a manager-less Unit answers
    // here without looking it up again on every Guard.
    if substrate.slave_managers.get(id).is_none() {
        return Ok(Recall::Decided(false));
    }
    let started = mission.mission_start_frame() as i32;
    // Ares 3.0 1004D5F0/1004D5A0 (hooks 0x74081F/0x74410D): the Unit's
    // Harvester.KickDelay; a negative delay never kicks.
    let delay = crate::sim::miner::ore_scan::harvester_value(
        substrate
            .entities
            .get(id)
            .and_then(|entity| entity_object_type(interner, entity, rules)),
        crate::sim::miner::ore_scan::HarvesterKey::KickDelay,
        rules.general.slave_miner_kick_frame_delay,
    );
    if rules.ares() && delay < 0 || delay.wrapping_add(started) >= Simulation::now_frame(session) {
        return Ok(Recall::Decided(false));
    }
    should_recall_slaves(
        playfield_bounds,
        playfield_size_height,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        object_placement_scope,
        fog,
        alliances,
        teams,
        houses,
        map,
        ares_firestorm,
        id,
        rules,
        registry,
    )
}

/// The Slave Miner's kick, once [`slave_master_kick_due`]
/// answered yes: the owner starts its hunt (`0x006B0CC0`) and the mission
/// returns its Rate epilogue.
pub(crate) fn slave_master_kick(
    substrate: &mut ObjectSubstrate,
    rng: &mut SimRng,
    rules: &RuleSet,
    id: u64,
    mission: MissionType,
) -> i32 {
    begin_slave_hunt(substrate, id);
    // Sim-scale deviation (notes wait for the world caller): the slaves'
    // Guard resets apply after the master's epilogue draw; a slave whose null
    // destination draws (a Jumpjet stop's failed search, mods only) takes its
    // draw after the master's.
    Simulation::mission_rate_epilogue_for(rng, substrate, rules, id, mission)
}

/// The master's drop cell ([`deploy_center`]).
pub(crate) fn slave_drop_cell(
    entities: &EntityStore,
    interner: &StringInterner,
    master: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    let owner = entities.get(master)?;
    let foundation = interner
        .object_type(owner.type_ref(), rules)
        .map(|object| object.foundation.dimensions());
    let (x, y) = deploy_center(owner, foundation)?;
    Some((x as u16, y as u16))
}

/// The slave's class setter `vt+0x480(cell, 1)` then
/// `Queue_Mission(Move, 0)`, the order every AI_Update send uses.
fn send_slave(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    map: &WorldMap,
    slave: u64,
    cell: (u16, u16),
    rules: &RuleSet,
) {
    if let Err(cause) = crate::sim::mission::authority::leave_destination_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        slave,
        Some(crate::sim::components::NavTargetRef::cell(cell.0, cell.1)),
        rules,
        false,
    ) {
        log::debug!("slave {slave} could not be sent to {cell:?}: {cause}");
    }
    substrate.queue_slave_mission(slave, MissionType::Move);
}

/// `0x00522D30`: Tiberium_Load (`0x00708BC0`, the stored amount over
/// `Storage`) equals 1.0. Every cut is a whole level, so that is a full
/// store.
pub(crate) fn slave_is_full(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    slave: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = substrate.entities.get(slave) else {
        return false;
    };
    let storage = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| object.storage);
    storage > 0
        && entity.storage_bales(substrate.miners.get(slave)).len() as i64 == i64::from(storage)
}

impl Simulation {
    /// DeploySlaves (`0x006B04C0`): every node in state 0, last first. The
    /// drop cell's GetCoords asks for an infantry spot (`0x004ACA10`, the
    /// CellClass::PlaceInfantryInCell `RandomRanged(0, 3)` row draw); a spot
    /// becomes the Unlimbo coordinate at facing 0, and a slave that lands
    /// scatters away from the owner's centre (`Scatter(coord, 1, 1)`) and
    /// goes looking for ore (state 1). A full cell, or a refused Unlimbo,
    /// keeps the node for the next visit.
    pub(crate) fn deploy_slaves(
        &mut self,
        master: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let count = self
            .substrate
            .slave_manager(master)
            .map_or(0, |m| m.nodes().len());
        for index in (0..count).rev() {
            let Some(node) = self
                .substrate
                .slave_manager(master)
                .and_then(|manager| manager.nodes().get(index).copied())
            else {
                return;
            };
            if node.state() != SlaveState::Ready {
                continue;
            }
            let Some(slave) = node.slave() else { continue };
            let Some(drop) =
                slave_drop_cell(&self.substrate.entities, &self.interner, master, rules)
            else {
                continue;
            };
            // 0x006B0590: the null cell deploys nothing.
            if drop == (0, 0) {
                continue;
            }
            // `0x006B05B9..0x006B05EF`: 0x004ACA10 at the drop cell's
            // GetCoords, whose floor Z never stands on a deck.
            let coords = crate::sim::movement::target_cell_coord(
                drop.0,
                drop.1,
                self.map
                    .resolved_terrain
                    .as_ref()
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            );
            let Some((spot, _)) = bump_crush::pick_infantry_sublocation(
                self.map.resolved_terrain.as_ref(),
                &self.substrate.raw_cell_occupation,
                &self.substrate.occupancy,
                &self.substrate.entities,
                rules,
                &self.interner,
                &mut self.scenario_rng,
                coords,
            ) else {
                continue;
            };
            let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(Some(spot));
            // Unlimbo at facing 0 (its test composite is `unlimbo_slave`).
            let revealed = unlimbo_slave_request(
                self.playfield_bounds(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &mut self.substrate.entities,
                &mut self.substrate.slave_managers,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &*self.team_script_vm,
                &self.houses,
                &self.map,
                &self.ares_firestorm,
                slave,
                drop,
                (sub_x, sub_y),
                rules,
            )
            .is_some_and(|reveal| {
                matches!(
                    self.try_reveal_entity_with_context(
                        slave,
                        reveal,
                        UninitContext::new(rules)
                            .with_effects(frame_effects)
                            .with_unlimbo_facing(Some(0)),
                    ),
                    RevealOutcome::Revealed { .. }
                )
            });
            if !revealed {
                continue;
            }
            if let Some(source) = slave_owner_centre(&self.substrate.entities, master)
                && let Err(cause) = self.infantry_scatter_from(
                    slave,
                    source,
                    crate::sim::movement::ScatterFlags::new(true, true),
                    rules,
                    registry,
                    frame_effects,
                )
            {
                log::debug!("slave {slave} did not scatter: {cause}");
            }
            self.substrate
                .update_slave_manager(master, |manager| manager.rescan_node(index));
        }
    }
}

/// The owner's Center_Coord (`vt+0x48`), the point its slaves scatter
/// away from.
fn slave_owner_centre(entities: &EntityStore, master: u64) -> Option<(i32, i32)> {
    let owner = entities.get(master)?;
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(owner);
    Some((x, y))
}

/// `InfantryClass::Unlimbo @ 0x0051DFF0` at `(cell, request)` up to its
/// Reveal, through the class Unlimbo ([`unlimbo_class_entry`]): its own
/// PlaceInfantryInCell for the requested coordinate (a quadrant request
/// takes its spot without a draw), then Object's class `+0x1AC` query
/// (`0x005F4F1B`), which can refuse the slave. Neither DeploySlaves nor
/// its callers (`0x006AFD60`, `0x006AF5F0`) raise `A8E7AC`. Answers the
/// slave's Reveal request, or `None` when the placement finds no spot.
/// The world caller (`deploy_slaves`) then makes the Reveal
/// (`try_reveal_entity_with_context`) with facing 0, through which the
/// Foot and Techno Unlimbo follow.
#[must_use = "try_reveal_entity_with_context the slave with it, facing 0"]
fn unlimbo_slave_request(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    slave_managers: &crate::sim::slave_manager::SlaveManagerStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    slave: u64,
    cell: (u16, u16),
    request: (
        crate::util::fixed_math::SimFixed,
        crate::util::fixed_math::SimFixed,
    ),
    rules: &RuleSet,
) -> Option<RevealRequest> {
    let z = terrain_cell_level(map.resolved_terrain.as_ref(), cell.0, cell.1).unwrap_or(0);
    // DeploySlaves6B04C0's Map4ACA10 caller placement remains in
    // deploy_slaves; Infantry51DFF0 owns this second placement.
    let (position, placement) = unlimbo_class_entry(
        playfield_bounds,
        object_placement_scope.depth(),
        occupancy,
        raw_occupation,
        entities,
        slave_managers,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        teams,
        houses,
        map.path_grid.as_deref(),
        map.resolved_terrain.as_ref(),
        map.overlay_grid.as_ref(),
        ares_firestorm,
        slave,
        RevealPosition::new(cell.0, cell.1, z, None, request.0, request.1),
        PlacementEvidence::EvaluateMark,
        rules,
    )?;
    Some(RevealRequest {
        position,
        placement,
        logic_eligible: true,
    })
}

impl Simulation {
    /// The slave's Unlimbo whole, for the tests: [`unlimbo_slave_request`],
    /// then the Reveal at facing 0, as its production world caller
    /// (`deploy_slaves`) runs them for each node. False leaves the slave in
    /// limbo.
    #[cfg(test)]
    fn unlimbo_slave(
        &mut self,
        slave: u64,
        cell: (u16, u16),
        request: (
            crate::util::fixed_math::SimFixed,
            crate::util::fixed_math::SimFixed,
        ),
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        unlimbo_slave_request(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &mut self.substrate.entities,
            &mut self.substrate.slave_managers,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.object_placement_scope,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &*self.team_script_vm,
            &self.houses,
            &self.map,
            &self.ares_firestorm,
            slave,
            cell,
            request,
            rules,
        )
        .is_some_and(|reveal| {
            matches!(
                self.try_reveal_entity_with_context(
                    slave,
                    reveal,
                    UninitContext::new(rules)
                        .with_effects(frame_effects)
                        .with_unlimbo_facing(Some(0)),
                ),
                RevealOutcome::Revealed { .. }
            )
        })
    }
}

/// The slave's Limbo (`vt+0xD4`, `InfantryClass::Limbo @ 0x0051DF10`).
/// Left for the world caller ([`CallFollowUp::Limbo`]), which makes it
/// when its call returns.
fn limbo_slave(call_follow_ups: &mut CallFollowUps, slave: u64) {
    call_follow_ups.push(CallFollowUp::Limbo { id: slave });
}

/// The new slave `0x006AF650` makes for a dead node ([`regrow_slave_order`]):
/// the manager's slave type for the master's house, at the master's cell and
/// height.
struct RegrownSlave {
    slave_type: InternedId,
    owner: InternedId,
    cell: (u16, u16),
    z: u8,
}

/// `0x006AF650`'s order for a dead node's new slave, or `None` without the
/// master's manager or the master. Its world caller
/// ([`Simulation::slave_node_step`]) constructs the slave in limbo with it
/// (facing 0), then runs [`adopt_regrown_slave`].
#[must_use = "construct the slave in limbo with it, then adopt_regrown_slave"]
fn regrow_slave_order(substrate: &ObjectSubstrate, master: u64) -> Option<RegrownSlave> {
    let slave_type = substrate
        .slave_manager(master)
        .map(|manager| manager.slave_type())?;
    let master = substrate.entities.get(master)?;
    Some(RegrownSlave {
        slave_type,
        owner: master.owner(),
        cell: (master.position.rx(), master.position.ry()),
        z: master.position.z(),
    })
}

/// `0x006AF650` after the constructor ([`regrow_slave_order`]): the node
/// takes the new slave, left in limbo with the master as its SlaveOwner, and
/// the node goes back to state 0 with its timer at now for 0. A refused
/// construction (`None`) leaves the node lost; its expired timer retries on
/// the next visit.
fn adopt_regrown_slave(
    substrate: &mut ObjectSubstrate,
    session: &ScenarioSession,
    master: u64,
    node: &mut SlaveNode,
    slave: Option<u64>,
) {
    node.bind_slave(slave);
    let Some(slave) = slave else {
        return;
    };
    // Sim-scale deviation (notes wait for the world caller): the new
    // slave's Limbo (0x006AF650) applies after its SlaveOwner and the
    // node's state are written.
    limbo_slave(&mut substrate.call_follow_ups, slave);
    if let Some(entity) = substrate.entities.get_mut(slave) {
        entity.set_slave_owner(Some(master));
    }
    node.enter(SlaveState::Ready);
    node.start_timer(Simulation::now_frame(session), 0);
}

/// `InfantryClass::Mission_Harvest @ 0x00522E70`, the slave's Harvest
/// handler (Infantry `vt+0x224`). No `Storage`: Do_Action(0) and
/// Queue_Mission(Guard), one frame. On Tiberium land and not full: dig
/// (Do_Action(0x26) unless already), take one level through
/// Reduce_Tiberium into its Storage, and wait `HarvestRate` frames.
/// Anywhere else: Do_Action(0) and Guard, one frame. Answers the delay
/// and whether Guard is queued. What Do_Action leaves is left for the
/// world caller, which applies it when this call returns.
pub(crate) fn infantry_mission_harvest(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    slave: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<(i32, bool), TiberiumImageError> {
    let Some(entity) = substrate.entities.get(slave) else {
        return Ok((1, false));
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return Ok((1, false));
    };
    let storage = object.storage;
    let harvest_rate = object.harvest_rate;
    let cell = (entity.position.rx(), entity.position.ry());
    let doing = entity.mission_leaf.as_infantry().map(|leaf| leaf.doing());
    let held = entity.storage_bales(substrate.miners.get(slave)).len() as i64;
    if storage != 0
        && !substrate.entities.on_bridge(slave)
        && crate::sim::miner::ore_scan::cell_is_tiberium_land(
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            registry,
            cell,
        )
        && held != i64::from(storage)
    {
        if doing != Some(DO_SHOVEL) {
            slave_do_action(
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
                slave,
                DO_SHOVEL,
                rules,
            );
            // Sim-scale deviation (notes wait for the world caller): what
            // Do_Action leaves (its Stop_Driver at Health exactly 0,
            // `0x0051DA96`) applies after the level is taken
            // (`Reduce_Tiberium`), not before it.
        }
        // A type change can leave more than the present capacity.
        // There is then no positive level to take from the field.
        if held < i64::from(storage)
            && let Some(bale) = crate::sim::miner::extract_bale(
                terrain_objects,
                ore_growth_config,
                &mut *ore_growth_state,
                session,
                &mut *rng,
                &*substrate,
                &mut map.resolved_terrain,
                &mut map.overlay_grid,
                &mut *dirty_cells,
                rules,
                registry,
                cell,
            )?
        {
            substrate.add_storage_bales(slave, bale, 1);
        }
        return Ok((harvest_rate, false));
    }
    slave_do_action(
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
        slave,
        DO_READY,
        rules,
    );
    Ok((1, true))
}

fn slave_do_action(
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
    slave: u64,
    action: i32,
    rules: &RuleSet,
) {
    // Mission_Harvest (`0x00522E87`, `0x00522EEB`, `0x00522F90`)
    // pushes force0. Cheer uses the shared Infantry virtual388 owner.
    if let Err(cause) = infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        slave,
        action,
        false,
        rules,
    ) {
        log::debug!("slave {slave} Do_Action({action}): {cause}");
    }
}

/// The slave's deposit (`InfantryClass 0x00522D50` with the master as its
/// argument): each non-empty Storage slot in native type order leaves
/// whole and is paid to the master's house, the base amount and then the
/// purifier bonus ([`crate::sim::miner::pay_refinery_owner`]); any payment
/// ends with the master's `vt+0x468` (a building's refinery smoke).
pub(crate) fn slave_deposit(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &crate::sim::world::gated::DebugTools,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    slave: u64,
    master: u64,
    rules: &RuleSet,
) {
    let Some(mut cargo) = substrate.take_storage_bales(slave) else {
        return;
    };
    let mut paid = false;
    while let Some((slot, bales)) = crate::sim::miner::drain_first_slot(&mut cargo, 0) {
        crate::sim::miner::pay_refinery_owner(
            &substrate.entities,
            interner,
            session,
            debug_tools,
            &mut *houses,
            rules,
            master,
            slot,
            bales,
            None,
        );
        paid = true;
    }
    if paid
        && substrate
            .entities
            .get(master)
            .is_some_and(|owner| owner.category().is_structure())
    {
        crate::sim::world::building_anim::emit_refinery_smoke(
            substrate,
            interner,
            terrain_objects,
            native_unique_ids_slot,
            lifecycle_test_events,
            projectiles,
            terrain,
            alpha_shapes,
            rules,
            master,
        );
    }
}

/// Phobos `NullableIdx<VocClass>` keeps an explicit `none`/`<none>` as a set
/// null index, so it suppresses the global `[AudioVisual] SlavesFreeSound`
/// rather than falling back to it. Only a missing unit key falls back.
fn resolve_slaves_free_sound_name<'a>(
    global: Option<&'a str>,
    type_sound: Option<&'a str>,
) -> Option<&'a str> {
    match type_sound {
        Some(name)
            if name.is_empty()
                || name.eq_ignore_ascii_case("none")
                || name.eq_ignore_ascii_case("<none>") =>
        {
            None
        }
        Some(name) => Some(name),
        None => global,
    }
}

impl Simulation {
    /// RemoveSlave (`0x006B0A20`), from the dying slave's receiver
    /// (`0x0051808E`) and destructor (`0x00517E22`): the last node holding it
    /// loses it and waits `SlaveRegenRate` frames (state 6).
    pub(crate) fn remove_slave(
        session: &ScenarioSession,
        substrate: &mut ObjectSubstrate,
        slave: u64,
    ) {
        let Some(master) = substrate
            .entities
            .get(slave)
            .and_then(|entity| entity.seldom.slave.owner())
        else {
            return;
        };
        let now = Self::now_frame(session);
        substrate.update_slave_manager(master, |manager| manager.bury_slave(slave, now));
        if let Some(entity) = substrate.entities.get_mut(slave) {
            entity.set_slave_owner(None);
        }
    }

    /// With [`RuleSet::credits_freed_slaves`], frees `victim`'s slaves just
    /// before the landing of the dropped vehicle `falling` removes it without
    /// damage (`0x0054CD6E`, `0x00746381`). They go to whom that landing
    /// credits with the kill: the Magnetron, else the house recorded with the
    /// drop (the Magnetron's own side if it has died since), else, for a
    /// crushed `victim`, the vehicle itself (`0x0054CD1E..0x0054CD4F`).
    pub(crate) fn free_slaves_before_fall_removal(
        &mut self,
        victim: u64,
        falling: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !rules.credits_freed_slaves() || self.substrate.slave_manager(victim).is_none() {
            return;
        }
        let Some(vehicle) = self.substrate.entities.get(falling) else {
            return;
        };
        let credit = &vehicle.seldom.drop_credit;
        let house = credit.warped_by_house();
        let killer = credit
            .manipulated_by()
            .or_else(|| (house.is_none() && victim != falling).then_some(falling));
        self.free_slaves(
            victim,
            killer,
            house,
            rules,
            Some(rules.overlay_registry()),
            effects,
        );
    }

    /// FreeSlaves (`0x006B0AE0`, `killer`, `house`), last node first. Each
    /// slave loses its SlaveOwner. One inside (limbo) dies with its master:
    /// the kill is recorded for `killer` (`vt+0xE0`) and it is UnInit. One
    /// outside passes to the killer's house, else `house`, else the Civilian
    /// house: the owner change (`vt+0x3D4`), ResetOrdersToGuard and a cheer
    /// (`vt+0x388(1)` = Do_Action(0x20)); with no house at all it takes its
    /// Strength in `C4Warhead` damage. `SlavesFreeSound` plays at the first
    /// one freed. The manager leaves the master (`+0x24 = 0`).
    pub(crate) fn free_slaves(
        &mut self,
        master: u64,
        killer: Option<u64>,
        house: Option<InternedId>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let _ = self.free_slaves_retaining_storage(
            master,
            killer,
            house,
            rules,
            registry,
            frame_effects,
        );
    }

    // FreeSlaves clears Native+24 but does not destroy the manager's storage.
    // Ordinary callers retire it; Ares100458F3 reattaches this same manager
    // after clearing its nodes. Move it at that boundary, never clone it.
    fn free_slaves_retaining_storage(
        &mut self,
        master: u64,
        killer: Option<u64>,
        house: Option<InternedId>,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Option<SlaveManager> {
        let Some(count) = self
            .substrate
            .slave_manager(master)
            .map(|manager| manager.nodes().len())
        else {
            return None;
        };
        let civilian = civilian_side_house(&self.interner, &self.houses, rules);
        let killer_house = killer
            .and_then(|id| self.substrate.entities.get(id))
            .map(|entity| entity.owner());
        let new_house = killer_house.or(house).or(civilian);
        let mut first_freed = None;
        // 6B0B3C retains the initial count; 6B0B4C..56 rereads each live
        // node. Keep Techno+2D8 attached so a synchronous slave death in an
        // owner-change Tag callback can RemoveSlave from a later node.
        for index in (0..count).rev() {
            let Some(slave) = self
                .substrate
                .slave_manager(master)
                .and_then(|manager| manager.nodes().get(index))
                .and_then(|node| node.slave())
            else {
                continue;
            };
            let Some((type_ref, current_owner)) = self
                .substrate
                .entities
                .get(slave)
                .map(|entity| (entity.type_ref(), entity.owner()))
            else {
                continue;
            };
            let owner_choice = if rules.phobos() {
                self.interner
                    .object_type(type_ref, rules)
                    .map(|object| object.slaved_owner_when_master_killed())
                    .unwrap_or_default()
            } else {
                crate::rules::object_type::SlaveChangeOwnerType::Killer
            };
            let Some((entity, status)) = self.substrate.entities.get_mut_with_status(slave) else {
                continue;
            };
            entity.set_slave_owner(None);
            if status.in_limbo() {
                self.slave_dies_inside(slave, killer, rules, frame_effects);
                continue;
            }
            let target_house = match owner_choice {
                crate::rules::object_type::SlaveChangeOwnerType::Suicide => {
                    slave_dies_unfreed(
                        &self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &mut self.interner,
                        slave,
                        rules,
                        true,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    continue;
                }
                crate::rules::object_type::SlaveChangeOwnerType::Master => Some(current_owner),
                crate::rules::object_type::SlaveChangeOwnerType::Neutral => {
                    self.houses.find_neutral(&self.interner).or(new_house)
                }
                crate::rules::object_type::SlaveChangeOwnerType::Killer => new_house,
            };
            let Some(new_house) = target_house else {
                slave_dies_unfreed(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &mut self.interner,
                    slave,
                    rules,
                    false,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                continue;
            };
            self.change_owner_with_rules(slave, new_house, rules, registry, frame_effects);
            reset_orders_to_guard(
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
                slave,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            infantry_cheer(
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
                slave,
                true,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            first_freed.get_or_insert(slave);
        }
        if let Some(slave) = first_freed
            && let Some(entity) = self.substrate.entities.get(slave)
        {
            let type_ref = entity.type_ref();
            let type_sound = if rules.phobos() {
                self.interner
                    .object_type(type_ref, rules)
                    .and_then(|object| object.slaved_free_sound())
            } else {
                None
            };
            let sound_name = if rules.phobos() {
                resolve_slaves_free_sound_name(
                    rules.general.slaves_free_sound.as_deref(),
                    type_sound,
                )
            } else {
                rules.general.slaves_free_sound.as_deref()
            };
            if let Some(sound) = sound_name.map(|name| rules.sound_name(name).to_owned()) {
                self.sound_events.emit(SimSoundEvent::voc_at(
                    sound,
                    &entity.position,
                ));
            }
        }
        // 6B0C67 clears the manager's owner only after callbacks and sound.
        self.substrate.take_slave_manager_record(master)
    }

    /// Ares100458F3..10045953: FreeSlaves, then100038E0 clears every node,
    /// reattach the owner and pause/resume its AI clock before ChangeOwner.
    pub(crate) fn free_slaves_for_driver_change(
        &mut self,
        master: u64,
        invoker: Option<u64>,
        passive: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(mut manager) =
            self.free_slaves_retaining_storage(master, invoker, None, rules, registry, effects)
        else {
            return;
        };
        let now = Self::now_frame(&self.session);
        let entities = &mut self.substrate.entities;
        manager.release_all_slaves(now, |slave| {
            if let Some(entity) = entities.get_mut(slave) {
                entity.set_slave_owner(None);
            }
        });
        if passive {
            manager.suspend_work();
        } else {
            manager.resume_work(now);
        }
        if self.substrate.slave_manager(master).is_none() {
            self.substrate.install_slave_manager_record(master, manager);
        }
    }

    /// Phobos `FootExt::UpdateTypeData` (`Ext/Foot/Body.cpp:269..340`): the
    /// slaves of object `master`, just converted into `destination`.
    ///
    /// Another `Enslaves=` type, or none, frees the held slaves (`Killed`,
    /// [`Self::free_slaves`]); a new type then gets the constructor's
    /// manager. The same type with another `SlavesNumber=` gains nodes that
    /// grow their slave after the new `SlaveRegenRate`, or loses its last
    /// ones: a slave inside is recorded as the master's kill and UnInits,
    /// one outside takes its own Health through `C4Warhead`.
    pub(crate) fn convert_slave_manager(
        &mut self,
        master: u64,
        destination: &ObjectType,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let registry = Some(rules.overlay_registry());
        let wanted = destination
            .enslaves
            .as_deref()
            .filter(|_| destination.slaves_number > 0)
            .and_then(|name| {
                rules.object_in_category(crate::rules::object_type::ObjectCategory::Infantry, name)
            })
            .map(|slave| self.interner.intern(&slave.id));
        let held = self
            .substrate
            .slave_manager(master)
            .map(|manager| (manager.slave_type(), manager.nodes().len()));
        if let (Some(wanted), Some((slave_type, nodes))) = (wanted, held)
            && wanted == slave_type
        {
            let count = destination.slaves_number as usize;
            if nodes < count {
                let now = Self::now_frame(&self.session);
                self.substrate.update_slave_manager(master, |manager| {
                    manager.add_dead_nodes(count - nodes, now, destination.slave_regen_rate);
                });
            }
            for _ in count..nodes {
                let mut node = None;
                self.substrate
                    .update_slave_manager(master, |manager| node = manager.pop_node());
                if let Some(slave) = node.and_then(|node| node.slave()) {
                    self.retire_excess_slave(master, slave, rules, registry, frame_effects);
                }
            }
            return;
        }
        if held.is_some() {
            self.free_slaves(master, None, None, rules, registry, frame_effects);
        }
        if wanted.is_none() {
            return;
        }
        let Some(mut plan) = slave_manager_plan(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            master,
            rules,
        ) else {
            return;
        };
        for _ in 0..plan.count {
            let slave = self.construct_resolved_object_limbo_at_height(
                plan.slave_type,
                plan.owner,
                plan.cell.0,
                plan.cell.1,
                plan.facing,
                plan.z,
                rules,
                frame_effects,
            );
            plan.add_slave(&mut self.substrate.entities, slave);
        }
        plan.install(&mut self.substrate, &mut self.interner, &self.session);
    }

    /// The end of a slave whose node a type conversion took away.
    fn retire_excess_slave(
        &mut self,
        master: u64,
        slave: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some((entity, status)) = self.substrate.entities.get_mut_with_status(slave) else {
            return;
        };
        entity.set_slave_owner(None);
        if status.in_limbo() {
            self.slave_dies_inside(slave, Some(master), rules, frame_effects);
            return;
        }
        let Some(health) = self
            .substrate
            .entities
            .health(slave)
            .map(|health| health.current())
        else {
            return;
        };
        let c4 = self.interner.intern(&rules.bridge_warheads.c4_name);
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            slave,
            health,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            c4,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        self.commit_direct_damage_receiver(rules, registry, event, frame_effects);
    }

    /// `vt+0xE0` (TechnoClass::RecordKill) for `killer`, then `vt+0xF8`
    /// (FootClass::UnInit).
    fn slave_dies_inside(
        &mut self,
        slave: u64,
        killer: Option<u64>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        self.record_the_kill(
            slave,
            crate::sim::combat::KillSource::Techno(killer),
            crate::sim::combat::KillCallback::Terminal,
            UninitContext::new(rules).with_effects(frame_effects),
        );
        self.uninit_with_context(slave, UninitContext::new(rules).with_effects(frame_effects));
    }
}

/// `vt+0x16C(&Strength, 0, C4Warhead, 0, 0, 0, 0)` (`0x006B0BDF..`), left
/// for the world caller ([`crate::sim::world::DamageNote`]).
fn slave_dies_unfreed(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    slave: u64,
    rules: &RuleSet,
    ignore_defenses: bool,
) {
    let Some(health) = entities.health(slave).map(|health| health.current()) else {
        return;
    };
    let c4 = interner.intern(&rules.bridge_warheads.c4_name);
    let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
        slave,
        health,
        0,
        crate::sim::combat::RAD_NO_ATTACKER,
        None,
        c4,
        crate::sim::combat::ReceiverCallFlags {
            ignore_defenses,
            arg6: false,
        },
    );
    call_follow_ups.damage(crate::sim::world::DamageNote::Object(event));
}

/// The hand-off (`0x006B0D10`, and `0x006B0D60`, the same body): an idle
/// manager (state 0) moves to 4 (frame MAX) and resets every slave that
/// is not lost to Guard, last first. `UnitClass::Deploy` runs it before
/// SetOwner (`0x00739956`); a refinery placed from production runs it
/// once its Unlimbo succeeds (`BuildingClass::ExitObject @ 0x004452FA`,
/// `HouseClass::Place_Production @ 0x004FB252`), so it waits out its
/// build-up in state 4 as a deployed one does.
pub(crate) fn slave_manager_hand_off(substrate: &mut ObjectSubstrate, master: u64) {
    if substrate
        .slave_manager(master)
        .is_some_and(|manager| manager.state() == ManagerState::Ready)
    {
        substrate.set_manager_state(master, ManagerState::Deployed, i32::MAX);
        substrate
            .call_follow_ups
            .push(CallFollowUp::ResetSlaves { master });
    }
}

impl Simulation {
    /// SetOwner (`0x006AF580`): the manager moves from `from` to `to`. A
    /// manager `to` already holds (the one its constructor built) frees its
    /// slaves with no killer and no house, which UnInits them in limbo, and
    /// is deleted; every node's slave then names `to` as its SlaveOwner.
    /// `UnitClass::Deploy` first runs the hand-off
    /// ([`slave_manager_hand_off`]).
    pub(crate) fn transfer_slave_manager(
        &mut self,
        from: u64,
        to: u64,
        deploying: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if deploying {
            slave_manager_hand_off(&mut self.substrate, from);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        let Some(manager) = self.substrate.take_slave_manager_record(from) else {
            return;
        };
        self.free_slaves(to, None, None, rules, registry, frame_effects);
        for slave in manager.slaves() {
            if let Some(entity) = self.substrate.entities.get_mut(slave) {
                entity.set_slave_owner(Some(to));
            }
        }
        self.substrate.install_slave_manager_record(to, manager);
    }
}

impl crate::sim::world::ObjectSubstrate {
    pub(crate) fn slave_manager(&self, master: u64) -> Option<&SlaveManager> {
        self.slave_managers.get(master)
    }

    pub(crate) fn update_slave_manager(
        &mut self,
        master: u64,
        update: impl FnOnce(&mut SlaveManager),
    ) -> Option<()> {
        update(self.slave_managers.records.get_mut(master)?);
        Some(())
    }

    pub(crate) fn install_slave_manager_record(&mut self, master: u64, manager: SlaveManager) {
        if self.entities.get(master).is_none() {
            return;
        }
        // The record is external state the sleeping-object tests read
        // (`rests`), so a manager appearing wakes the master.
        self.entities.wake(master);
        self.slave_managers.records.insert(master, manager);
    }

    pub(crate) fn take_slave_manager_record(&mut self, master: u64) -> Option<SlaveManager> {
        let manager = self.slave_managers.records.remove(master)?;
        self.entities.wake(master);
        Some(manager)
    }

    pub(crate) fn remove_slave_manager(&mut self, master: u64) {
        if self.slave_managers.records.remove(master).is_some() {
            self.entities.wake(master);
        }
    }

    fn set_manager_state(&mut self, master: u64, state: ManagerState, frame: i32) {
        self.update_slave_manager(master, |manager| manager.enter(state, frame));
    }
    fn queue_slave_mission(&mut self, slave: u64, mission: MissionType) {
        if let Some((entity, entity_mission)) = self.entities.get_mut_with_mission(slave) {
            queue_entity_mission_deferred(entity, entity_mission, MissionId::from_known(mission));
        }
    }
    /// `0x00522D00`: queue Harvest unless it is already the mission.
    fn slave_start_harvest(&mut self, slave: u64) {
        if let Some((entity, entity_mission)) = self.entities.get_mut_with_mission(slave)
            && entity_mission.current().known() != Some(MissionType::Harvest)
        {
            queue_entity_mission_deferred(
                entity,
                entity_mission,
                MissionId::from_known(MissionType::Harvest),
            );
        }
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::sim::timer::CdTimer;

    #[test]
    fn explicit_none_slaves_free_sound_suppresses_global_fallback() {
        assert_eq!(
            resolve_slaves_free_sound_name(Some("GlobalFree"), Some("none")),
            None
        );
        assert_eq!(
            resolve_slaves_free_sound_name(Some("GlobalFree"), Some("<none>")),
            None
        );
        assert_eq!(
            resolve_slaves_free_sound_name(Some("GlobalFree"), Some("SlaveFree")),
            Some("SlaveFree")
        );
        assert_eq!(
            resolve_slaves_free_sound_name(Some("GlobalFree"), None),
            Some("GlobalFree")
        );
    }

    #[test]
    fn sparse_slave_link_avoids_default_storage_and_roundtrips() {
        let mut link = crate::util::sparse::Sparse::<SlaveLink>::default();
        assert!(!link.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&link).unwrap(),
            crate::util::save_codec::serialize(&SlaveLink::default()).unwrap()
        );

        *link = SlaveLink::for_test(Some(7), Vec::new());
        assert!(link.is_stored());
        let bytes = crate::util::save_codec::serialize(&link).unwrap();
        let loaded: crate::util::sparse::Sparse<SlaveLink> =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert!(loaded.is_stored());
        assert_eq!(*loaded, *link);
        assert_eq!(
            crate::util::save_codec::layout::describe::<crate::util::sparse::Sparse<SlaveLink>>()
                .unwrap(),
            crate::util::save_codec::layout::describe::<SlaveLink>().unwrap()
        );
    }

    #[test]
    fn slave_unlimbo_uses_shared_priority_and_preserves_facing_on_refusal() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let slave = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .entities
            .body_facing_mut(slave)
            .unwrap()
            .snap(0x4000, 0);
        sim.substrate.raw_cell_occupation.mark_ground(15, 15, 0x20);
        let before = sim.scenario_rng.logical_state();
        let centre = crate::util::lepton::CELL_CENTER_LEPTON;
        assert!(!sim.unlimbo_slave(
            slave,
            (15, 15),
            (centre, centre),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        assert!(sim.substrate.entities.in_limbo(slave));
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_current(slave, 0)
                .unwrap(),
            0x4000
        );
        assert_eq!(sim.scenario_rng.logical_state(), before);

        assert!(sim.with_object_placement_scope(|sim| sim.unlimbo_slave(
            slave,
            (15, 15),
            (centre, centre),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )));
        let (entity, status) = sim.substrate.entities.get_with_status(slave).unwrap();
        assert!(!status.in_limbo());
        assert_eq!(entity.sub_cell(), Some(0));
        assert_eq!(
            (entity.position.sub_x(), entity.position.sub_y()),
            (centre, centre)
        );
        assert_eq!(
            sim.substrate
                .entities
                .body_facing_current(slave, 0)
                .unwrap(),
            0
        );
        assert_eq!(sim.scenario_rng.logical_state(), before);
        assert!(!sim.object_placement_scope_active());
    }

    /// Phobos `FootExt::UpdateTypeData`: a master converted into a type with
    /// more slaves of the same kind gains nodes that grow one, with fewer
    /// loses the last ones, with another kind gets a full new set, and with
    /// none loses its manager.
    #[test]
    fn a_type_conversion_follows_the_new_types_slaves() {
        let text = "[General]\nPhobos=yes\n[InfantryTypes]\n0=SLAV\n1=OTHER\n\
             [VehicleTypes]\n0=TWO\n1=THREE\n2=OTHERS\n3=PLAIN\n\
             [SLAV]\nStrength=50\nSpeed=4\n[OTHER]\nStrength=50\nSpeed=4\n\
             [TWO]\nStrength=500\nSpeed=4\nEnslaves=SLAV\nSlavesNumber=2\n\
             [THREE]\nStrength=500\nSpeed=4\nEnslaves=SLAV\nSlavesNumber=3\nSlaveRegenRate=9\n\
             [OTHERS]\nStrength=500\nSpeed=4\nEnslaves=OTHER\nSlavesNumber=2\n\
             [PLAIN]\nStrength=500\nSpeed=4\n";
        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(text)).unwrap();
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 5);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        let master = sim
            .spawn_object("TWO", "Americans", 20, 20, 0, &rules)
            .unwrap();
        let slaves = |sim: &Simulation| -> Vec<Option<u64>> {
            sim.substrate
                .slave_manager(master)
                .map(|manager| manager.nodes().iter().map(|node| node.slave()).collect())
                .unwrap_or_default()
        };
        let convert = |sim: &mut Simulation, to: &str| {
            let target = crate::rules::superweapon_type::DeliveryType {
                category: crate::rules::object_type::ObjectCategory::Vehicle,
                id: to.to_owned(),
            };
            assert!(sim.convert_techno_type(
                master,
                &target,
                &rules,
                &mut crate::sim::world::FrameEffects::default()
            ));
        };
        let first = slaves(&sim);
        assert!(first.len() == 2 && first.iter().all(Option::is_some));

        convert(&mut sim, "THREE");
        assert_eq!(slaves(&sim), [first[0], first[1], None]);
        let node = sim.substrate.slave_manager(master).unwrap().nodes()[2];
        assert_eq!(node.state(), SlaveState::Dead);
        assert_eq!(node.timer().duration(), 9);

        convert(&mut sim, "TWO");
        assert_eq!(slaves(&sim), first);

        convert(&mut sim, "OTHERS");
        let others = slaves(&sim);
        assert!(others.len() == 2 && others.iter().all(Option::is_some));
        for slave in first.into_iter().flatten() {
            assert!(!sim.substrate.entities.is_object_alive(slave));
        }
        for slave in others.iter().flatten() {
            let slave = sim.substrate.entities.get(*slave).unwrap();
            assert_eq!(sim.interner.resolve(slave.type_ref()), "OTHER");
            assert_eq!(slave.seldom.slave.owner(), Some(master));
        }

        convert(&mut sim, "PLAIN");
        assert!(sim.substrate.slave_manager(master).is_none());
        for slave in others.into_iter().flatten() {
            assert!(!sim.substrate.entities.is_object_alive(slave));
        }
    }

    /// `InfantryClass::Unlimbo @ 0x0051DFF0` and the Foot, Techno and Object
    /// Unlimbo it reaches store no OnBridge (`Object+0x8C`), so a slave that
    /// left a bridge deck for its miner keeps the flag when it deploys again.
    #[test]
    fn slave_unlimbo_keeps_on_bridge() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let slave = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        sim.substrate
            .entities
            .status_mut_for_test(slave)
            .unwrap()
            .set_on_bridge_for_test(true);
        let centre = crate::util::lepton::CELL_CENTER_LEPTON;
        assert!(sim.with_object_placement_scope(|sim| sim.unlimbo_slave(
            slave,
            (15, 15),
            (centre, centre),
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        )));
        assert!(sim.substrate.entities.on_bridge(slave));
    }

    #[test]
    fn cell_distance_truncates_the_approximate_root() {
        assert_eq!(cell_distance(0, 0), 0);
        assert_eq!(cell_distance(1, 0), 1);
        assert_eq!(cell_distance(1, 1), 1);
        assert_eq!(cell_distance(7, 7), 9);
        assert_eq!(cell_distance(-3, 4), 5);
    }

    #[test]
    fn slave_manager_table_owns_writes_and_wakes_the_master() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let master = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let slave_type = sim.interner.intern("ENGINEER");
        let manager = SlaveManager::new(slave_type, std::iter::empty(), 10, 20, 30);
        sim.substrate.entities.set_steady(master);
        assert!(sim.substrate.entities.is_steady(master));
        sim.substrate
            .install_slave_manager_record(master, manager.clone());
        assert!(
            !sim.substrate.entities.is_steady(master),
            "a manager appearing is external state the sleeping-object tests read"
        );

        sim.substrate.update_slave_manager(master, |manager| {
            manager.set_for_test(
                ManagerState::Working,
                40,
                Vec::new(),
                CdTimer::started(40, 10),
            );
        });
        let record = sim
            .substrate
            .slave_managers
            .get(master)
            .expect("store record");
        assert_eq!(record.state(), ManagerState::Working);

        sim.substrate.entities.set_steady(master);
        assert!(sim.substrate.take_slave_manager_record(master).is_some());
        assert!(
            !sim.substrate.entities.is_steady(master),
            "a manager leaving wakes the master too"
        );
        assert!(sim.substrate.slave_manager(master).is_none());
    }

    /// An AI pass restarts the AI timer and steps every node, and it writes
    /// into the record's node buffer.
    #[test]
    fn a_manager_write_keeps_its_node_buffer() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture();
        let master = sim
            .construct_object_limbo_at_height(
                "ENGINEER",
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap();
        let slave_type = sim.interner.intern("ENGINEER");
        sim.substrate.install_slave_manager_record(
            master,
            SlaveManager::new(slave_type, [None, None], 10, 20, 30),
        );
        let record_nodes = |sim: &crate::sim::world::Simulation| {
            sim.substrate
                .slave_managers
                .get(master)
                .expect("store record")
                .nodes()
                .as_ptr()
        };
        let before = record_nodes(&sim);

        sim.substrate
            .update_slave_manager(master, |manager| manager.restart_ai_timer(40, 10));

        let record = sim.substrate.slave_managers.get(master);
        assert_eq!(
            record.map(|manager| manager.ai_timer()),
            Some(CdTimer::started(40, 10))
        );
        assert_eq!(
            record_nodes(&sim),
            before,
            "the write reuses the node buffer"
        );
    }

    /// A Slave Miner's slaves are made standing (`0x006AF265`, `0x0051DF49`),
    /// ready to fidget in their first turn; no other new soldier is.
    #[test]
    fn new_slaves_stand_ready() {
        let (mut sim, rules, _) = crate::sim::world::entry_test_fixture::fixture_with_rules(
            "[CABHUT]\nEnslaves=ENGINEER\nSlavesNumber=2\n",
        );
        let mut construct = |kind| {
            sim.construct_object_limbo_at_height(
                kind,
                "Americans",
                15,
                15,
                0,
                0,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .unwrap()
        };
        let ordinary = construct("ENGINEER");
        let master = construct("CABHUT");
        let doing = |id| {
            let man = sim.substrate.entities.get(id).unwrap();
            man.mission_leaf.as_infantry().unwrap().doing()
        };
        assert_eq!(doing(ordinary), -1);
        let manager = sim.substrate.slave_manager(master).unwrap();
        assert_eq!(manager.slaves().count(), 2);
        assert!(manager.slaves().all(|slave| doing(slave) == DO_READY));
    }
}
