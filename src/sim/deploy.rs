//! Infantry deployment actions and the shared DEPLOY event receiver.
//!
//! Infantry's Doing and shared Techno Stage own its sequence. The completion
//! receiver applies the independent crush byte and passive-scan timer effects,
//! including when its requested next action refuses. Unit simple deployment
//! uses its Mission leaf, the same Techno Stage and attached AnimClass.

use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::{
    CellPassabilityArgs, CellPassabilityMap, CellRef, PlayfieldBounds, canonical_cell_ref,
    check_cell_passability,
};
use crate::sim::combat::{TargetKind, combat_weapon};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::teams::TeamRoster;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::WorldMap;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::lifecycle::shorten_passive_scan_timer;
use crate::sim::world::{SimSoundEvent, Simulation};

/// Techno `+0x2A4`, a deployed infantryman's crush immunity, which the crush
/// test reads (`movement::bump_crush`). Construction clears it. The
/// deployment completion of an infantryman whose type is not
/// `DeployedCrushable=` grants it after the Deployed request ([`Self::grant`],
/// `0x00520B4E`) and revokes it after the Ready request ([`Self::revoke`],
/// `0x00520BAD`), even when the requested sequence refuses. It is retained
/// independently of Doing.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct CrushImmunity(u8);

impl CrushImmunity {
    /// A fixture's raw byte.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn from_raw(raw: u8) -> Self {
        Self(raw)
    }

    /// The raw byte.
    pub(crate) const fn get(self) -> u8 {
        self.0
    }

    /// The Deployed completion's store of 1 (`0x00520B4E`).
    pub(crate) fn grant(&mut self) {
        self.0 = 1;
    }

    /// The Ready completion's store of 0 (`0x00520BAD`).
    pub(crate) fn revoke(&mut self) {
        self.0 = 0;
    }
}

/// Event9 DEPLOY4C76BC..4C7812. MCV conversion, simple deployment, the
/// deploy-fire arm, Unit transports, garrison Buildings and a tank bunker's
/// occupant share this event. Each class uses its existing Unload branch.
/// Each concrete Mission_Unload branch owns its effects. A transport's
/// empty hold does not suppress this event: it still stops and queues Unload.
/// Native controls: tools/spatial_oracle/transport_unload.py --deploy-event.
///
/// The object must be alive (`+0x90`), out of limbo (`+0x81`), untethered
/// (`+0x418`) and not under EMP (`+0x504`, which nothing writes yet). Then it
/// sends OVER_OUT to its radio contact 0 (vt+0x274(3), `0x004C77E4`).
///
/// RESIDUAL: native refuses only an aircraft (`0x004C777E`) and the
/// Construction/Selling missions below; VERA admits Buildings, Infantry and
/// the Unit kinds whose Unload arms it ports: an MCV, a simple deployer, a
/// deploy-fire unit, a Unit transport and a unit in a tank bunker. Other Units
/// fail the deploy key's CanDeploySlashUnload query; their externally supplied
/// DEPLOY events remain outside these represented Unload arms. Self-click uses
/// its separate clicked-Mission owner and requires cargo for a transport.
pub(crate) fn issue_order(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    if !sim
        .substrate
        .entities
        .get_with_status(id)
        .is_some_and(|(e, status)| {
            status.is_object_alive()
                && !status.in_limbo()
            && e.seldom.tether.partner().is_none()
            // Event9 has no occupant/cargo gate. Selection730B28 owns the
            // garrison D admission; an accepted Building event may be empty.
            && (matches!(e.category(), EntityCategory::Structure | EntityCategory::Infantry)
                || crate::sim::mcv_deploy::is_mcv(&sim.interner, e, rules)
                || crate::sim::unit_simple_deploy::is_simple_deployer(&sim.interner, e, rules)
                || unit_fires_on_deploy(&sim.interner, e, rules)
                || (e.category() == EntityCategory::Unit
                    && (e.bunker.link().installed_in().is_some()
                        || crate::sim::transport_unload::is_vehicle_transport_type(&sim.interner, e, rules))))
    }) {
        return false;
    }
    // Event9 checks the current cell's slope before the Techno70C620 terrain
    // projection query. It does not test health/dying. EMP504 has no active
    // state producer in this engine yet.
    if crate::sim::movement::ground_pose::event_hidden_flat_cell(
        &sim.substrate.entities,
        sim.map.resolved_terrain.as_ref(),
        id,
    ) {
        return false;
    }
    //4C7768..4C7774 follows the projection query and its map lookup effects.
    if matches!(
        sim.substrate
            .entities
            .mission(id)
            .expect("admitted actor")
            .current()
            .known(),
        Some(MissionType::Construction | MissionType::Selling)
    ) {
        return false;
    }
    // `0x004C778A..0x004C77DE`: the event is ignored while the actor's cell
    // holds a WeaponsFactory= building (Cell_Building `0x0047C520`), so an
    // MCV still leaving its factory stays. Only the first ground Building's
    // type is tested; Mark owns membership independently of death state.
    let (rx, ry) = {
        let entity = sim.substrate.entities.get(id).unwrap();
        (entity.position.rx(), entity.position.ry())
    };
    if sim
        .substrate
        .occupancy
        .first_building_on_layer(rx, ry, MovementLayer::Ground)
        .and_then(|building| sim.substrate.entities.get(building))
        .and_then(|building| sim.object_type(building.type_ref(), rules))
        .is_some_and(|kind| kind.weapons_factory)
    {
        return false;
    }
    // Event DEPLOY: OVER_OUT to radio contact 0 (`0x004C77E4`), then the
    // actor's class setter takes a null destination (`0x004C77F8`, Building
    // `0x00455D50` / Unit `0x00741970`) and a null target (`0x004C7804`)
    // before Queue_Mission(Unload) (`0x004C7812`).
    crate::sim::radio::transmit_object_message_to_contact(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.map.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
    // Queue's same-mission guard keeps the handler and timer on a repeated D.
    assign_null_destination(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &*sim.team_script_vm,
        &sim.houses,
        sim.map.zone_grid.as_ref(),
        &sim.map.path_grid,
        &sim.map.resolved_terrain,
        &sim.map.shared_cell_dummy,
        sim.map.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &sim.ares_tunnels,
        &sim.trigger_runtime,
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    let _ = sim.assign_target_represented(id, None, rules, effects);
    sim.mission_queue_exact(
        id,
        MissionId::from_known(MissionType::Unload),
        0,
        sim.session.binary_frame(),
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    )
    .is_ok()
}

/// The head of `UnitClass::Mission_Unload @ 0x0073D630`: a Unit in no tank
/// bunker (`+0x2E4`) whose type has `Passengers=` below 1 and `DeployFire=`
/// without `IsSimpleDeployer=` takes the deploy-fire arm
/// ([`Simulation::unit_deploy_fire_unload`]) before every other Unload arm.
/// Retail: the Chaos Drone (`[CAOS]`).
pub fn unit_fires_on_deploy(
    interner: &StringInterner,
    entity: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
) -> bool {
    entity.category() == EntityCategory::Unit
        && entity.bunker.link().installed_in().is_none()
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                object.passengers < 1 && object.deploy_fire && !object.is_simple_deployer
            })
}

/// The object's own cell: GetMapCoords (vt+0x1B8) through
/// MapClass::GetCellAt (`0x005657A0`), whose miss is the shared dummy cell
/// stamped with the coordinate. None without terrain or a navigation
/// coordinate.
pub(crate) fn own_map_cell(
    entities: &EntityStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
) -> Option<(u16, u16)> {
    let coord = foot_navigation_coordinate(entities, terrain, id).ok()?;
    packed_map_cell(terrain, coord.x, coord.y)
}

/// `MapClass::Get_CellClass @ 0x005657A0` for world XY divided by 256
/// toward zero and packed to 16 bits: the real cell, or the stamped shared
/// Dummy. `None` only without terrain.
pub(crate) fn packed_map_cell(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> Option<(u16, u16)> {
    let terrain = resolved_terrain?;
    let cell = terrain.native_cell_identity(((x / 256) as i16, (y / 256) as i16));
    let at = terrain.native_cell_coord(cell);
    Some((at.0 as u16, at.1 as u16))
}

impl Simulation {
    /// `UnitClass::Mission_Unload`'s deploy-fire arm
    /// (`0x0073DCD3..0x0073DD5A`, admitted by [`unit_fires_on_deploy`]): the
    /// unit targets its own cell (vt+0x3C8), fires weapon 0 at the Target it
    /// then holds when GetFireError (vt+0x3C0, range checked) answers OK
    /// (FireAt vt+0x3CC), keeps that Target and returns one Scenario draw
    /// `RandomRanged(0, 2)` plus 14. Returns the delay and whether the shot
    /// changed bridge state.
    pub(crate) fn unit_deploy_fire_unload(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (i32, bool) {
        let mut bridge_changed = false;
        // Native always has a cell; without one VERA fires at nothing rather
        // than at a Target the unit held before.
        let targeted = own_map_cell(
            &self.substrate.entities,
            self.map.resolved_terrain.as_ref(),
            id,
        )
        .is_some_and(|(rx, ry)| {
            self.assign_target_represented(id, Some(TargetKind::Cell(rx, ry)), rules, effects)
                .is_ok()
        });
        let shot = targeted
            .then(|| self.substrate.entities.get(id))
            .flatten()
            .and_then(|actor| {
                let object = self.object_type(actor.type_ref(), rules)?;
                let target = self.substrate.entities.attack_target_of(id)?;
                let subject = crate::sim::combat::fire_error_world::FireSubject {
                    occupancy: &self.substrate.occupancy,
                    entities: &self.substrate.entities,
                    spawn_managers: &self.substrate.spawn_managers,
                    bombs: &self.bombs,
                    voxel_anims: &self.substrate.voxel_anims,
                    interner: &self.interner,
                    terrain_objects: &self.terrain_objects,
                    session: &self.session,
                    alliances: &self.house_alliances,
                    active_wave_links: &self.active_wave_links,
                    houses: &self.houses,
                    terrain: self.map.resolved_terrain.as_ref(),
                    overlays: self.map.overlay_grid.as_ref(),
                    power_states: &self.power_states,
                    rules,
                    fog: None,
                    firer: actor,
                    obj: object,
                    target: Some(target),
                    weapon_index: 0,
                };
                (subject.fire_error(true) == crate::sim::combat::fire_error::FireError::Ok)
                    .then_some(target)
            });
        if let Some(target) = shot {
            bridge_changed = self
                .commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::Direct {
                        id,
                        target,
                        weapon_index: 0,
                    },
                    rules,
                    overlay_registry,
                    effects,
                )
                .bridge_state_changed;
        }
        (
            self.scenario_rng.next_range_u32_inclusive(0, 2) as i32 + 14,
            bridge_changed,
        )
    }
}

impl Simulation {
    /// `TechnoClass::CanDeploySlashUnload @ 0x00700D50` (vt+0x314, no class
    /// overrides it): may this object deploy or unload now? Its callers are
    /// the deploy key (`0x00730C74`), Unit self What_Action (`0x0073FFEA`,
    /// refusal answers NoDeploy) and `UnitClass::Deploy` (`0x007393CC`).
    ///
    /// Every class first refuses at a tunnel mouth (Cell `0x00484AE0`).
    /// - Unit: refused in a tube (Foot `+0x684 >= 0`); needs DeploysInto,
    ///   Passengers, `IsSimpleDeployer=`, a tank-bunker link (`+0x2E4`) or
    ///   `DeployFire=` (`0x00746D00`, Type `+0x6AC`). With DeploysInto it is
    ///   refused while a parasite eats it (`+0x694`) or, when DeploysInto is a
    ///   `ConstructionYard=`, while mind-controlled (`+0x2C0`). With
    ///   `Passengers=` above 0 a transport is also refused on a bridge
    ///   (`+0x8C`), beside a bridge deck (`CellClass+0x140` bit `0x100` on
    ///   its cell or a N/S/E/W neighbour, `0x00700F28..0x00701064`), on Water
    ///   when its owner's IsHuman byte is set (House `+0x1EC`, `0x0070106A`),
    ///   and in a building's cell unless the building is a `Bunker=`
    ///   (`0x00701087..0x007010BB`).
    /// - Building: `0x00465D30` always refuses.
    /// - Infantry: refused while webbed (Firestorm's Is_Immobilized); a type
    ///   with `UndeployDelay=` above -1 (`0x005224F0`) is
    ///   refused while deployed (Doing 27..30, `0x00522510`), in Doing 31, or
    ///   while its rearm timer runs (`+0x2EC`); then `Deployer=` decides
    ///   (`0x005224E0`).
    /// - Aircraft: `Passengers=` other than 0.
    ///
    /// `vt+0x310` (`0x00700D10`), the deploy key's other test, refuses only a
    /// Unit in a tube or under EMP, which this already refuses.
    ///
    /// A Unit is refused under vt+0x37C (`GameEntity::is_under_emp`): EMP or
    /// its running `DeathFrames=` counter. Aircraft EMP remains outside the
    /// ordinary live ground-victim chain.
    pub fn can_deploy_slash_unload(&self, id: u64, rules: &RuleSet) -> bool {
        can_deploy_slash_unload(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            self.map.resolved_terrain.as_ref(),
            Some(&self.substrate.raw_cell_occupation),
            self.map.zone_grid.as_ref(),
            self.map.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

/// `TechnoClass::CanDeploySlashUnload @ 0x00700D50` (vt+0x314, no class
/// overrides it): may this object deploy or unload now? Its callers are
/// the deploy key (`0x00730C74`), Unit self What_Action (`0x0073FFEA`,
/// refusal answers NoDeploy) and `UnitClass::Deploy` (`0x007393CC`).
///
/// Every class first refuses at a tunnel mouth (Cell `0x00484AE0`).
/// - Unit: refused in a tube (Foot `+0x684 >= 0`); needs DeploysInto,
///   Passengers, `IsSimpleDeployer=`, a tank-bunker link (`+0x2E4`) or
///   `DeployFire=` (`0x00746D00`, Type `+0x6AC`). With DeploysInto it is
///   refused while a parasite eats it (`+0x694`) or, when DeploysInto is a
///   `ConstructionYard=`, while mind-controlled (`+0x2C0`). With
///   `Passengers=` above 0 a transport is also refused on a bridge
///   (`+0x8C`), beside a bridge deck (`CellClass+0x140` bit `0x100` on
///   its cell or a N/S/E/W neighbour, `0x00700F28..0x00701064`), on Water
///   when its owner's IsHuman byte is set (House `+0x1EC`, `0x0070106A`),
///   and in a building's cell unless the building is a `Bunker=`
///   (`0x00701087..0x007010BB`).
/// - Building: `0x00465D30` always refuses.
/// - Infantry: refused while webbed (Firestorm's Is_Immobilized); a type
///   with `UndeployDelay=` above -1 (`0x005224F0`) is
///   refused while deployed (Doing 27..30, `0x00522510`), in Doing 31, or
///   while its rearm timer runs (`+0x2EC`); then `Deployer=` decides
///   (`0x005224E0`).
/// - Aircraft: `Passengers=` other than 0.
///
/// `vt+0x310` (`0x00700D10`), the deploy key's other test, refuses only a
/// Unit in a tube or under EMP, which this already refuses.
///
/// A Unit is refused under vt+0x37C (`GameEntity::is_under_emp`): EMP or
/// its running `DeathFrames=` counter. Aircraft EMP remains outside the
/// ordinary live ground-victim chain.
pub fn can_deploy_slash_unload(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    raw_occupation: Option<&crate::sim::occupancy::RawCellOccupationGrid>,
    zone_grid: Option<&ZoneGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((entity, status)) = entities.get_with_status(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let ares = rules.ares_form();
    let (rx, ry) = (entity.position.rx(), entity.position.ry());
    let terrain = resolved_terrain;
    if terrain.is_some_and(|terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
        cells.is_near_tube_northwest(cells.lookup((rx as i16, ry as i16)))
    }) {
        return false;
    }
    match entity.category() {
        EntityCategory::Unit => {
            //700E47..700E53 invokes Unit746C90 -> Techno70EFD0 before
            // admission (tools/mcv_deploy_oracle.json). For the live
            // Drive victim it vetoes both AI Hunt deploy and Guard→Unload
            // through this owner.
            if entity.is_under_emp(
                entities
                    .unit_death_counter(entity.stable_id())
                    .unwrap_or_default(),
            ) {
                return false;
            }
            // Ares 3.0 TechnoClass_CanDeploySlashUnload_Immobile
            // (1005D1C0, hook 0x700E47) also refuses a falling or
            // warping-in unit.
            if rules.refuses_deploy_while_falling()
                && (entity.is_falling_down() || entity.is_warping_in())
            {
                return false;
            }
            if entity.active_tube().is_some() {
                return false;
            }
            let bunkered = entity.bunker.link().installed_in().is_some();
            if object.deploys_into.is_none()
                && object.passengers == 0
                && !object.is_simple_deployer
                && !bunkered
                && !object.deploy_fire
            {
                return false;
            }
            if object.deploys_into.is_some()
                && (entity.parasite().eater().is_some()
                    || (crate::sim::mcv_deploy::deploys_into(interner, entity, rules)
                        .is_some_and(|yard| yard.construction_yard)
                        && entity.seldom.mind_control.controller().is_some()
                        && !(rules.phobos() && rules.general.allow_deploy_controlled_mcv)))
            {
                return false;
            }
            if object.passengers <= 0 {
                // Phobos `SimpleDeployerAllowedToDeploy` (UnitExt/Body.cpp
                // 255-272): the cell's `LandType` must not be in
                // `IsSimpleDeployer.DisallowedLandTypes=`, defaulting to
                // water|beach for a `DeployToLand=` lander.
                if rules.phobos() && object.is_simple_deployer {
                    let disallowed = object.is_simple_deployer_disallowed_land_types.unwrap_or(
                        if object.deploy_to_land {
                            (1 << 2) | (1 << 6)
                        } else {
                            0
                        },
                    );
                    if disallowed != 0
                        && let Some(terrain) = terrain
                        && let Some(own) = terrain.native_fixed_cell_index(rx as i16, ry as i16)
                        && disallowed & (1 << terrain.cells()[own].land_type) != 0
                    {
                        return false;
                    }
                    if object.is_simple_deployer_consider_pathfinding {
                        // Phobos `SimpleDeployerAllowedToDeploy` reads the
                        // Ares `Convert.Deploy` type's speed and movement zone
                        // when it exists; otherwise the deploying type's own.
                        let path_type = object
                            .techno_combat()
                            .convert_deploy()
                            .and_then(|target| {
                                rules.object_in_category(target.category, &target.id)
                            })
                            .unwrap_or(object);
                        if path_type.speed_type != SpeedType::Invalid
                            && path_type.movement_zone != MovementZone::Invalid
                            && let Some(terrain) = terrain
                            && let Some(own) = terrain.native_fixed_cell_index(rx as i16, ry as i16)
                        {
                            let cell = canonical_cell_ref(terrain, NativeCellIdentity::Real(own));
                            let is_bridge = match &cell {
                                CellRef::Real(cell) => {
                                    cell.bridge_flags()
                                        & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
                                        != 0
                                }
                                CellRef::Dummy { .. } => false,
                            };
                            let passability = CellPassabilityMap {
                                terrain: Some(terrain),
                                overlays,
                                zones: zone_grid,
                                native_cells: None,
                                raw_occupation,
                                listed_occupancy: Some(occupancy),
                            };
                            let args = CellPassabilityArgs {
                                speed_type: path_type.speed_type,
                                ignore_infantry: true,
                                ignore_vehicles: true,
                                zone: None,
                                movement_zone: path_type.movement_zone,
                                level: None,
                                is_bridge,
                            };
                            if !check_cell_passability(&cell, args, &passability).admits() {
                                return false;
                            }
                        }
                    }
                }
                return true;
            }
            // Ares 3.0 10049E70 (hook 0x700EEC): a `NoManualUnload`
            // transport outside a tank bunker refuses (0x700DCE).
            if ares && object.techno_combat().movement().no_manual_unload() && !bunkered {
                return false;
            }
            if status.on_bridge() {
                return false;
            }
            if let Some(terrain) = terrain
                && let Some(own) = terrain.native_fixed_cell_index(rx as i16, ry as i16)
            {
                let cell = |index: usize| &terrain.cells()[index];
                let (x, y) = (rx as i16, ry as i16);
                let near_deck = std::iter::once(Some(own))
                    .chain([4, 0, 2, 6].map(|direction| {
                        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
                        terrain.native_fixed_cell_index(x + dx as i16, y + dy as i16)
                    }))
                    .flatten()
                    .any(|index| cell(index).bridge_facts.has_structural_bridge());
                if near_deck
                    || (houses
                        .get(&entity.owner())
                        .is_some_and(|house| house.is_human())
                        && cell(own).land_type == LandType::Water.as_index())
                {
                    return false;
                }
            }
            !occupancy
                .first_building_on_layer(rx, ry, MovementLayer::Ground)
                .and_then(|building| entities.get(building))
                .and_then(|building| interner.object_type(building.type_ref(), rules))
                .is_some_and(|building| !building.bunker)
        }
        EntityCategory::Structure => false,
        EntityCategory::Infantry => {
            // Firestorm 2.0 `Can_Deploy_Now` 0x00631EC0 asks a non-Unit
            // Is_Immobilized (`0x006320BA`), which holds a webbed
            // infantryman (`0x004D5B10`).
            if entity.is_webbed(binary_frame as i32) {
                return false;
            }
            if object.undeploy_delay > -1
                && (entity.infantry_deploy_doing()
                    || entity
                        .mission_leaf
                        .as_infantry()
                        .is_some_and(|leaf| leaf.doing() == 31)
                    || entities
                        .rearm_timer(id)
                        .is_some_and(|timer| timer.remaining(binary_frame as i32) != 0))
            {
                return false;
            }
            object.deployer
        }
        EntityCategory::Aircraft => object.passengers != 0,
    }
}

impl Simulation {
    /// Shared DeploySound/UndeploySound receiver. Infantry Do_Action51D939
    /// requests it for an admitted changed action; Unit739AC0/739CD0 request
    /// it on each admitted updater visit. Every site plays at the actor's own
    /// Location: Infantry `0x0051D94F..0x0051D9CA`, Unit deploy
    /// `0x00739C86..0x00739CB9`, Unit undeploy `0x00739E81..0x00739EB3`.
    /// The interner and the sound channel are written only by a sound it
    /// plays (`util::forked`).
    pub(crate) fn emit_deploy_action_sound(
        interner: &mut StringInterner,
        substrate: &ObjectSubstrate,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        requested: i32,
        rules: &RuleSet,
    ) -> Result<(), String> {
        if !matches!(requested, 27 | 31) {
            return Ok(());
        }
        let (actor, status) = substrate
            .entities
            .get_with_status(id)
            .ok_or("deployment sound receiver retired")?;
        let object = interner
            .object_type(actor.type_ref(), rules)
            .ok_or("deployment sound requires the object type")?;
        let sound = if requested == 27 {
            object.deploy_sound.as_deref()
        } else {
            object.undeploy_sound.as_deref()
        };
        let Some(sound) = sound else {
            return Ok(());
        };
        let world =
            crate::sim::movement::ground_pose::object_location(actor, status.on_bridge(), terrain)
                .into();
        let sound_id = interner.intern(sound);
        sound_events.emit(if requested == 27 {
            SimSoundEvent::EntityDeployed {
                deploy_sound_id: sound_id,
                world,
            }
        } else {
            SimSoundEvent::EntityUndeployed {
                undeploy_sound_id: sound_id,
                world,
            }
        });
        Ok(())
    }

    /// Infantry vtable+54C = Stop callback521B40. Clear6E4 BEFORE calling
    /// unforced Do_Action27: a zero-health action may re-enter Stop_Driver.
    /// A module deciding `DeployAllowed` is asked with the world, so then
    /// the request waits for the stop to return
    /// ([`CallFollowUp::PendingDeploy`]); without one nothing refuses it
    /// and Do_Action runs in the stop, as in gamemd.
    #[cfg(test)]
    pub(crate) fn infantry_pending_deploy_stop_callback(
        &mut self,
        id: u64,
        rules: &RuleSet,
    ) -> Result<(), String> {
        infantry_pending_deploy_stop_callback(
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
            rules,
        )
    }
}

/// Infantry vtable+54C = Stop callback521B40. Clear6E4 BEFORE calling
/// unforced Do_Action27: a zero-health action may re-enter Stop_Driver.
/// A module deciding `DeployAllowed` is asked with the world, so then
/// the request waits for the stop to return
/// ([`CallFollowUp::PendingDeploy`]); without one nothing refuses it
/// and Do_Action runs in the stop, as in gamemd.
pub(crate) fn infantry_pending_deploy_stop_callback(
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
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("pending deployment Stop receiver retired")?;
    if !actor
        .mission_leaf
        .as_infantry()
        .is_some_and(|leaf| leaf.pending_deploy() != 0)
    {
        return Ok(());
    }
    substrate
        .entities
        .get_mut(id)
        .expect("same pending deployment receiver")
        .mission_leaf
        .take_infantry_pending_deploy();
    // A refused deploy (`DeployAllowed`) leaves the pending byte dropped
    // and the infantryman as he is.
    infantry_request_deploy(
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
        id,
        rules,
    )
}

/// An infantryman's unforced deploy request, Do_Action(Deploy 0x1B): the
/// pending deploy's Stop callback (`0x00521B40`), the computer's automatic
/// deploy in Guard (`0x00521631`) and the Approach deploy arm
/// (`0x00522472`). A Wasm module deciding `DeployAllowed` (veto,
/// `ext_modules::control`) is asked by the first caller holding the world:
/// then the request waits as [`CallFollowUp::PendingDeploy`], which that
/// caller applies right after the call. Without one nothing refuses it and
/// Do_Action runs here, as in gamemd.
pub(crate) fn infantry_request_deploy(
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
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    if crate::sim::ext_modules::module_decides_deploy(triggers) {
        substrate
            .call_follow_ups
            .push(CallFollowUp::PendingDeploy { id });
        return Ok(());
    }
    infantry_do_action(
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
        id,
        crate::sim::movement::infantry_action::DO_DEPLOY,
        false,
        rules,
    )?;
    Ok(())
}

/// Admitted completion arms of DoType_Sequencer520AE0. Its owner tests
/// signed Stage/count before entering here. The suffix is independent of
/// Do_Action's return:27→28 then2A4/timer70F770;31→0 then2A4 only.
/// Original controls: tools/spatial_oracle/infantry_deploy_action.json.
/// Answers whether the infantry deployed (27) rather than undeployed (31),
/// for the caller's Wasm module `Deployed` event
/// ([`ModuleEvent::deployed`](crate::sim::ext_modules::ModuleEvent::deployed)).
pub(crate) fn infantry_deploy_completion(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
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
    teams: &dyn TeamRoster,
    houses: &Houses,
    map: &WorldMap,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    completed_doing: i32,
    rules: &RuleSet,
) -> Result<bool, String> {
    let next = match completed_doing {
        27 => 28,
        31 => 0,
        other => return Err(format!("deployment completion received Doing{other}")),
    };
    let answer = infantry_do_action(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope.depth(),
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
        map.zone_grid.as_ref(),
        &map.path_grid,
        &map.resolved_terrain,
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        ares_firestorm,
        triggers,
        id,
        next,
        true,
        rules,
    );
    // Sim-scale deviation (notes wait for the world caller): what the
    // receiver leaves (a zero-health re-entry's notes, a Wasm
    // `DeployAllowed` deploy) applies after this body, where gamemd runs it
    // before 0x00520B3B: the crush flag, the scan timer and the `Deployed`
    // event come first.
    answer?;
    //520B3B/520B9A re-read the type AFTER the concrete action receiver.
    let actor = substrate
        .entities
        .get(id)
        .ok_or("deployment completion receiver retired")?;
    let crushable = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("deployment completion requires the Infantry type")?
        .deployed_crushable;
    if !crushable {
        let actor = substrate
            .entities
            .get_mut(id)
            .expect("same deployment completion receiver");
        if completed_doing == 27 {
            actor.seldom.native_crush_immunity.grant();
        } else {
            actor.seldom.native_crush_immunity.revoke();
        }
    }
    if completed_doing == 27 {
        shorten_passive_scan_timer(
            &mut substrate.entities,
            object_placement_scope.depth(),
            rng,
            session.binary_frame(),
            id,
        );
    }
    Ok(completed_doing == 27)
}

impl Simulation {
    /// Original Infantry Mission_Unload51F6E0. Action admission does not gate
    /// the subsequent weapon, direct Mission::Assign(Guard), or NULL class
    /// destination effects. FootUnload4DA2B0→Mission5B2EF0 returns450.
    /// A deploy the Wasm module `DeployAllowed` refuses requests nothing,
    /// aims no deploy weapon and ends in the same Guard, NULL destination
    /// and 450: the infantryman stays standing.
    pub(crate) fn infantry_mission_unload(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<i32, String> {
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("Infantry Unload receiver retired")?;
        let object = self
            .interner
            .object_type_in_category(
                actor.type_ref(),
                crate::rules::object_type::ObjectCategory::Infantry,
                rules,
            )
            .ok_or("Infantry Unload requires the type")?;
        let doing = actor
            .mission_leaf
            .as_infantry()
            .ok_or("Infantry Unload requires Infantry Doing")?
            .doing();
        if !object.deployer {
            return Ok(450);
        }
        let mut delay = -1;
        if (27..=30).contains(&doing) {
            if object.undeploy_delay <= -1 {
                let undeploy = infantry_do_action(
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
                    31,
                    true,
                    rules,
                );
                // Sim-scale deviation (notes wait for the world caller):
                // what Do_Action leaves (a zero-health re-entry's notes, a Wasm
                // `DeployAllowed` deploy) applies when Mission_Unload (0x0051F6E0) has
                // returned, after the Ares arm below; the deploy arm's request too.
                undeploy?;
            }
            // Ares 3.0 InfantryClass_Mi_Unload_Undeploy (1005CD20, hook
            // 0x51F716): this arm returns 1 after Guard instead of reaching
            // FootUnload's 450.
            if rules.undeploy_resumes_promptly() {
                delay = 1;
            }
        } else if !crate::sim::ext_modules::deploy_allowed_ask(&self.trigger_runtime, id)
            .is_some_and(|ask| self.decide(rules, ask).refuses())
        {
            // The forced Do_Action(Deploy 0x1B), once the Wasm module
            // `DeployAllowed` (veto, `ext_modules::control`) allows it:
            // Mission_Unload holds the world and asks first.
            infantry_do_action(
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
                crate::sim::movement::infantry_action::DO_DEPLOY,
                true,
                rules,
            )?;
            //70E120 uses the SprayAttack selector70DD70, not GetCurrentWeapon
            //70E1A0. The shared owner forwards it through GetWeapon70E140.
            let actor = self.substrate.entities.get(id).expect("same Unload actor");
            let (_, deployed_weapon) = combat_weapon::deploy_weapon(object, actor.veterancy.rank());
            let area_fire = deployed_weapon
                .and_then(|(weapon, _)| rules.weapon(weapon))
                .is_some_and(|weapon| weapon.area_fire);
            if area_fire {
                //5F3E50→410A40 compares native literal82557C "DESO";
                // Ares 3.0 10049790 (hook 0x51F76D) tests `IsDesolator`.
                let desolator = if rules.ares_form() {
                    object.techno_combat().roles().is_desolator()
                } else {
                    object.id.eq_ignore_ascii_case("DESO")
                };
                if desolator {
                    delay = rules
                        .animation_sequence_in_category(
                            crate::rules::object_type::ObjectCategory::Infantry,
                            &object.id,
                        )
                        .and_then(|set| set.infantry_action(27))
                        .ok_or("DESO Unload requires its native Deploy sequence record")?
                        .frames_per_facing
                        .wrapping_add(1);
                } else {
                    let coord = foot_navigation_coordinate(
                        &self.substrate.entities,
                        self.map.resolved_terrain.as_ref(),
                        id,
                    )?;
                    let requested = ((coord.x / 256) as i16, (coord.y / 256) as i16);
                    let terrain = self
                        .map
                        .resolved_terrain
                        .as_ref()
                        .ok_or("AreaFire Unload requires map cells")?;
                    let cell = terrain.native_cell_identity(requested);
                    let at = terrain.native_cell_coord(cell);
                    self.assign_target_represented(
                        id,
                        Some(TargetKind::Cell(at.0 as u16, at.1 as u16)),
                        rules,
                        effects,
                    )
                    .map_err(|cause| format!("AreaFire Unload target: {cause}"))?;
                }
            }
            if object.undeploy_delay > -1 {
                delay = object.undeploy_delay;
            }
        }
        self.substrate
            .mission_assign_exact(
                id,
                MissionId::from_known(MissionType::Guard),
                self.session.binary_frame(),
            )
            .map_err(|cause| format!("Infantry Unload Guard: {cause}"))?;
        self.assign_destination_represented(id, None, rules, effects)
            .map_err(|cause| format!("Infantry Unload destination: {cause}"))?;
        Ok(if delay > -1 { delay } else { 450 })
    }
}
