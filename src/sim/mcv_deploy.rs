//! Ordinary Unit DeploysInto continuation. Native identities: EventClass event 9
//! 0x004C77EA..0x004C7812, UnitClass::Deploy 0x007393C0, Mission_Unload
//! 0x0073D630, and the computer house's own route to a base: UnitClass::AI's
//! Hunt queue (0x007363DE..0x0073645B), Mission_Hunt 0x0073EFC0 with
//! TryToDeploy 0x00738D30, and Mission_Guard's Unload arm (0x007408C7..).
//! See tools/mcv_deploy_oracle.py for executable boundary evidence.
//! MissionCom owns scheduling; the entity flag represents runtime Unit+0x68C.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ExtModules;
use crate::sim::ext_modules::module_claims;
use crate::sim::game_entity::GameEntity;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement;
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::owner_is_human;

/// Unit+0x68C, the runtime Deploy continuation (not the type's
/// DeployToFire). `UnitClass::Deploy @ 0x007393C0` raises it when the unit
/// must turn first (`0x0073965F`, [`Self::raise`]) and clears it on a refusal
/// (`0x0073957A`, `0x00739AA7`, [`Self::clear`]), as do the port's own
/// unavailable-prerequisite exits and a refused retry ([`finish_retry`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct DeployContinuation {
    pending: bool,
}

impl DeployContinuation {
    /// The deploy continues after the turn.
    pub(crate) const fn is_pending(self) -> bool {
        self.pending
    }

    /// Deploy's write when the unit must turn first.
    pub(crate) fn raise(&mut self) {
        self.pending = true;
    }

    /// Deploy's and the retry's clear.
    pub(crate) fn clear(&mut self) {
        self.pending = false;
    }

    /// Install a fixture's latch.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, pending: bool) {
        self.pending = pending;
    }
}

/// TryToDeploy's fallback sites (`0x00B1D010..0x00B1D09C`), offsets from the
/// unit's cell in visit order: north first, then south, then west and east
/// along the row. A function-local static filled on first use
/// (`0x00738F9C..0x007392C7`); executed in tools/mcv_deploy_oracle.py.
const TRY_TO_DEPLOY_SITES: [(i16, i16); 36] = [
    (0, -1),
    (0, -2),
    (1, -2),
    (-1, -2),
    (0, -3),
    (1, -3),
    (-1, -3),
    (2, -3),
    (-2, -3),
    (0, -4),
    (1, -4),
    (-1, -4),
    (2, -4),
    (-2, -4),
    (0, 1),
    (0, 2),
    (1, 2),
    (-1, 2),
    (0, 3),
    (1, 3),
    (-1, 3),
    (2, 3),
    (-2, 3),
    (0, 4),
    (1, 4),
    (-1, 4),
    (2, 4),
    (-2, 4),
    (-1, 0),
    (-2, 0),
    (-3, 0),
    (-4, 0),
    (1, 0),
    (2, 0),
    (3, 0),
    (4, 0),
];

/// UnitType+0x404 `DeploysInto`, the BuildingType it resolved to.
pub fn deploys_into<'r>(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &'r RuleSet,
) -> Option<&'r ObjectType> {
    let obj = interner.object_type(entity.type_ref(), rules)?;
    rules.object(obj.deploys_into.as_deref()?)
}

/// `DeploysInto` is one of `[AI] BuildConst=` (Rules `+0x8AC`, compared by
/// pointer): a Construction Yard maker.
fn deploys_into_build_const(
    interner: &StringInterner,
    entity: &GameEntity,
    rules: &RuleSet,
) -> bool {
    deploys_into(interner, entity, rules).is_some_and(|yard| yard.build_const_eligible())
}

/// The owner's AutoBaseBuilding latch (House+0x1F3) and that no human
/// controls it (`IsControlledByHuman 0x0050B730`).
///
/// VERA: false while a Wasm module claims the house's `Production` (RFC 0001
/// 6i, `sim::ext_modules::claims`): the module deploys the MCV by order.
fn owner_builds_its_own_base(
    session: &ScenarioSession,
    houses: &Houses,
    ext_modules: &ExtModules,
    entity: &GameEntity,
) -> bool {
    houses.get(&entity.owner()).is_some_and(|house| {
        house.ai_activation().auto_base_building
            && !house.is_controlled_by_human(session.rule_policy())
    }) && !module_claims(
        houses,
        ext_modules,
        entity.owner(),
        vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
    )
}

/// `UnitClass::AI @ 0x007363DE..0x0073645B`, just before the Ready/Commence
/// check (`0x00736465`): a base-building computer house with no Construction
/// Yard (House+0x60 == 0) in a nonzero game mode sends its Construction Yard
/// maker to Hunt unless it already hunts or unloads.
pub(crate) fn ai_queue_hunt(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ext_modules: &ExtModules,
    id: u64,
    rules: &RuleSet,
) {
    let Some((entity, hot)) = entities.get_with_hot(id) else {
        return;
    };
    let hunts = deploys_into_build_const(interner, entity, rules)
        && owner_builds_its_own_base(session, houses, ext_modules, entity)
        && session.rule_policy().uses_managed_ai_base()
        && houses.get(&entity.owner()).is_some_and(|house| {
            house.build_const_order().is_empty() && !house.commander_expands_bases(rules)
        })
        && !matches!(
            hot.mission().current().known(),
            Some(MissionType::Hunt | MissionType::Unload)
        );
    if hunts {
        queue(
            occupancy,
            entities,
            miners,
            interner,
            houses,
            terrain,
            session.binary_frame(),
            id,
            MissionType::Hunt,
            rules,
        );
    }
}

/// Whether `UnitClass::Mission_Hunt @ 0x0073EFC0` takes its deploy arm: the
/// type deploys into a building, and that building is a Construction Yard
/// maker, or the unit holds a target, or a human controls it
/// (`0x0073EFC4..0x0073F013`). Otherwise the Foot hunt runs.
pub(crate) fn hunt_deploys(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    deploys_into(interner, entity, rules).is_some_and(|yard| {
        yard.build_const_eligible()
            || entities.attack_target_of(id).is_some()
            || owner_is_human(session, houses, entity.owner())
    })
}

/// Mission_Hunt's deploy arm (`0x0073F015..0x0073F089`), switched on the
/// handler state (+0xBC): 0 tries to deploy and moves to 1 once Deploy
/// accepts; 1 falls back to 0 when no deploy is pending (+0x68C). Every
/// state returns `ftol(Rate * 900) + RandomRanged(0, 2)` with no scan, even
/// after the unit became a building.
pub(crate) fn mission_hunt_deploy(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    match sim
        .substrate
        .entities
        .mission(id)
        .map(|mission| mission.handler_state())
    {
        Some(0) => {
            if try_to_deploy(sim, id, rules, registry, effects)
                && sim.deploy_mcv(id, rules, registry, effects)
                && let Some(mission) = sim.substrate.entities.mission_mut(id)
            {
                mission.set_handler_state(1);
            }
        }
        Some(1) => {
            if let Some((entity, mission)) = sim.substrate.entities.get_mut_with_mission(id)
                && !entity.seldom.mcv_deploy_pending.is_pending()
            {
                mission.set_handler_state(0);
            }
        }
        _ => {}
    }
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Hunt,
    )
}

/// `UnitClass::TryToDeploy @ 0x00738D30`: true when the unit may deploy where
/// it stands. Otherwise it drives toward the first fallback site whose origin
/// the DeploysInto type can stand on, or, with no site and no destination, a
/// computer-controlled unit scatters.
///
/// The unit is lifted out of its cell (Mark(UP), `0x00738D58`) for the tests
/// and put back (`0x00738E1C` / `0x0073936C`). Every origin is the tested
/// cell plus `(-1, -1)` (`[0x0089F6A4]`), whatever the foundation's size, and
/// CanPlaceAt runs for no house. The BuildConst arm's AI site search
/// (`0x00738E2C..0x00738F8B`) needs House+0x1F1, which only ever stores zero
/// (`0x004F5704`, `0x00738F85`); it falls through to the ordinary test.
pub(crate) fn try_to_deploy(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((yard, cell, owner)) = sim.substrate.entities.get(id).and_then(|entity| {
        Some((
            deploys_into(&sim.interner, entity, rules)?,
            (entity.position.rx() as i16, entity.position.ry() as i16),
            entity.owner(),
        ))
    }) else {
        return true;
    };
    let has_destination = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(id)
            .is_some_and(|e| e.navigation.nav_com().is_some())
    };
    let origin_of = |cell: (i16, i16)| (cell.0.wrapping_sub(1), cell.1.wrapping_sub(1));
    foot_mark_remove(
        sim.playfield_bounds(),
        &mut sim.substrate,
        &sim.interner,
        &mut sim.lifecycle_test_events,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        id,
        rules,
        registry,
    );
    if !has_destination(sim) {
        if crate::sim::build_site::can_place_building_at(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            rules,
            registry,
            yard,
            origin_of(cell),
            None,
            None,
            None,
        ) {
            foot_mark_put(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &sim.fog,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &mut sim.map.zone_grid,
                &mut sim.map.path_grid,
                &sim.map.structure_navigation_cells,
                &mut sim.map.resolved_terrain,
                &mut sim.map.overlay_grid,
                &mut sim.power_states,
                &sim.trigger_runtime,
                id,
                rules,
                registry,
            );
            return true;
        }
        // 0x007392CA..0x00739360: the first fallback site the type can stand
        // on becomes the destination (vt+0x480 SetDestination(cell, 1)).
        if let Some(site) = TRY_TO_DEPLOY_SITES
            .iter()
            .map(|&(dx, dy)| (cell.0.wrapping_add(dx), cell.1.wrapping_add(dy)))
            .find(|&site| {
                crate::sim::build_site::can_place_building_at(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    sim.map.overlay_grid.as_ref(),
                    rules,
                    registry,
                    yard,
                    origin_of(site),
                    None,
                    None,
                    None,
                )
            })
        {
            // An admitted origin lies on the map, and the site is inside
            // its foundation or one cell past it, so it is too.
            sim.set_unit_destination(
                id,
                crate::sim::components::NavTargetRef::cell(site.0 as u16, site.1 as u16),
                rules,
                true,
                effects,
            );
        }
    }
    foot_mark_put(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.map.zone_grid,
        &mut sim.map.path_grid,
        &sim.map.structure_navigation_cells,
        &mut sim.map.resolved_terrain,
        &mut sim.map.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        rules,
        registry,
    );
    // 0x00739372..0x00739394: vt+0x174 Scatter(&ZeroCoord, 0, 0), the Unit
    // receiver's null arm.
    if !has_destination(sim)
        && !owner_is_human(&sim.session, &sim.houses, owner)
        && let Err(cause) = sim.scatter(
            id,
            None,
            ScatterFlags::new(false, false),
            rules,
            registry,
            effects,
        )
    {
        log::debug!("MCV {id} did not scatter: {cause}");
    }
    false
}

/// `UnitClass::Mission_Guard`'s Construction Yard maker arm
/// (`0x007408C7..0x00740A19`), after the Slave Miner kick and the harvester
/// arms: a base-building computer house's unit queues Unload. Its caller
/// returns the Guard epilogue (`ftol(Rate * 900) + RandomRanged(0, 2)`).
pub(crate) fn guard_queues_unload(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    ext_modules: &ExtModules,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        deploys_into_build_const(interner, entity, rules)
            && owner_builds_its_own_base(session, houses, ext_modules, entity)
            // Phobos `UnitClass_Mission_Guard_AIAutoDeployMCV @ 0x740A11`:
            // `AIAutoDeployMCV=no` skips the Unload request at `0x740A50`
            // while the owner already has a Construction Yard.
            && (!rules.phobos()
                || rules.general.ai_auto_deploy_mcv
                || !crate::sim::ai_base_building::owner_has_con_yard(
                    entities,
                    interner,
                    rules,
                    entity.owner(),
                ))
    })
}

pub(crate) fn is_mcv(interner: &StringInterner, entity: &GameEntity, rules: &RuleSet) -> bool {
    entity.category() == EntityCategory::Unit
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|obj| {
                // The passenger/refinery branches precede DeploysInto in
                // 0x73D630. A Slave Miner deploys through the same body; its
                // manager moves with it (`deploy_mcv`, 0x00739956).
                obj.deploys_into
                    .as_deref()
                    .is_some_and(|name| rules.object(name).is_some())
                    && obj.passengers == 0
                    && !obj.harvester
            })
}

/// VERA (RFC 0001 6i): when a Wasm module claims house `owner`'s
/// `Production`, each of its Construction Yard makers the house AI sent to
/// Hunt ([`ai_queue_hunt`], current or queued) queues Guard instead, so the
/// Hunt's deploy arm ([`mission_hunt_deploy`]) does not deploy it: the
/// module deploys it by order.
pub(crate) fn yield_base_hunts(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    owner: InternedId,
    rules: &RuleSet,
) {
    let hunt = MissionId::from_known(MissionType::Hunt);
    let hunting: Vec<u64> = entities
        .owned_ids(owner, EntityCategory::Unit)
        .iter()
        .copied()
        .filter(|&id| {
            entities.get_with_hot(id).is_some_and(|(entity, hot)| {
                let mission = hot.mission();
                (mission.current() == hunt || mission.queued() == hunt)
                    && deploys_into_build_const(interner, entity, rules)
            })
        })
        .collect();
    for id in hunting {
        queue_guard(
            occupancy,
            entities,
            miners,
            interner,
            houses,
            terrain,
            binary_frame,
            id,
            rules,
        );
    }
}

pub(crate) fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    queue(
        occupancy,
        entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionType::Guard,
        rules,
    );
}

fn queue(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &RuleSet,
) {
    let _ = mission_queue_exact(
        occupancy,
        &mut *entities,
        miners,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        binary_frame,
        &LiveReadyInputProvider { rules },
    );
}

/// Returns a delay to the existing MissionClass epilogue, even when Deploy
/// removed the caller. Every ordinary MCV branch reaches 0x0073DE3A's RNG draw.
pub(crate) fn mission_unload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> i32 {
    let state = sim
        .substrate
        .entities
        .mission(id)
        .map(|mission| mission.handler_state());
    if state == Some(0) {
        // 0x0073DD82..0x0073DD98: OVER_OUT to radio contact 0, then state 1.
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
        if let Some((e, mission)) = sim.substrate.entities.get_mut_with_mission(id) {
            // `Path[0] = -1`, the empty queue (`0x0073DD8E`).
            e.navigation.path_replay_mut().exhaust();
            mission.set_handler_state(1);
        }
        // Native state 0 falls through to state 1 in this same invocation.
    }
    let now = sim.session.binary_frame();
    match state {
        Some(0 | 1) => {
            // The locomotor's Is_Moving (vt+0x10 at `0x0073DDBD`).
            let moving = sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| movement::motion_query::is_moving(e) == Some(true));
            if moving {
                // 0x0073DE20..0x0073DE34: a queued mission other than Unload
                // commences while the unit still drives.
                let queued = sim
                    .substrate
                    .entities
                    .mission(id)
                    .map(|mission| mission.queued());
                if queued.is_some_and(|queued| {
                    queued != MissionId::NONE
                        && queued != MissionId::from_known(MissionType::Unload)
                }) {
                    let _ = sim.substrate.mission_commence_exact(id, now);
                }
            } else {
                sim.deploy_mcv(id, rules, registry, effects);
                finish_initial_attempt(
                    &sim.substrate.occupancy,
                    &mut sim.substrate.entities,
                    &sim.substrate.miners,
                    &sim.interner,
                    &sim.session,
                    &sim.houses,
                    sim.map.resolved_terrain.as_ref(),
                    &sim.ext_modules,
                    id,
                    rules,
                );
            }
        }
        Some(2) => {
            let pending = sim
                .substrate
                .entities
                .get(id)
                .is_some_and(|e| e.seldom.mcv_deploy_pending.is_pending());
            if pending {
                let accepted = sim.deploy_mcv(id, rules, registry, effects);
                finish_retry(&mut sim.substrate, id, accepted);
            } else {
                // 0x0073D6CA..0x0073D6DB: Enter_Idle_Mode(0, 1), then
                // NextMission.
                sim.unit_enter_idle_mode(id, rules, false, effects);
                let _ = sim.substrate.mission_commence_exact(id, now);
            }
        }
        _ => {}
    }
    Simulation::mission_rate_epilogue_for(
        &mut sim.scenario_rng,
        &sim.substrate,
        rules,
        id,
        MissionType::Unload,
    )
}

// Kept as the production result seam so original interior-block oracle outputs
// can be compared without claiming to emulate the whole construction transaction.
/// Mission_Unload state 1 after its Deploy (`0x0073DDCB..0x0073DE1E`): a
/// pending deploy moves to state 2; otherwise a computer house in a nonzero
/// game mode hunts and everyone else guards.
pub(crate) fn finish_initial_attempt(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    miners: &crate::sim::miner::MinerStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ext_modules: &ExtModules,
    id: u64,
    rules: &RuleSet,
) {
    if let Some((e, _)) = entities
        .get_with_status(id)
        .filter(|(_, status)| !status.is_dying())
    {
        if e.seldom.mcv_deploy_pending.is_pending() {
            entities.mission_mut(id).unwrap().set_handler_state(2);
        } else {
            // VERA: not for a house whose `Production` a Wasm module claimed
            // (RFC 0001 6i): its MCV guards and deploys again by order.
            let hunt = houses
                .get(&e.owner())
                .is_some_and(|house| !house.is_controlled_by_human(session.rule_policy()))
                && session.rule_policy().uses_managed_ai_base()
                && !module_claims(
                    houses,
                    ext_modules,
                    e.owner(),
                    vera20k_wasm_ext_abi::DOMAIN_PRODUCTION,
                );
            queue(
                occupancy,
                entities,
                miners,
                interner,
                houses,
                terrain,
                session.binary_frame(),
                id,
                if hunt {
                    MissionType::Hunt
                } else {
                    MissionType::Guard
                },
                rules,
            );
        }
    }
}

/// `UnitClass::Mission_Unload @ 0x0073D630`'s state-2 retry (`0x0073DD5D..0x0073DD76`):
/// a refused `Deploy` with a NavCom (`+0x5A4`) clears `+0x68C`.
pub(crate) fn finish_retry(substrate: &mut ObjectSubstrate, id: u64, accepted: bool) {
    if !accepted
        && let Some(e) = substrate.entities.get_mut(id)
        && e.navigation.nav_com().is_some()
    {
        e.seldom.mcv_deploy_pending.clear();
    }
}

/// The MCV receiver of `UnitClass::Per_Cell_Process`
/// (`0x00739EEC..0x00739EF8`): a pending deploy is its last act
/// ([`CallFollowUp::McvDeploy`]), which its world caller applies right after
/// the call.
pub(crate) fn per_cell_process(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
    registry: Option<&OverlayTypeRegistry>,
) {
    // 0x739EEC..0x739EF8 has no current-mission guard. Stop and Move do not
    // erase pending intent; native Deploy decides whether NavCom allows it.
    if entities
        .get_with_status(id)
        .is_some_and(|(e, status)| !status.is_dying() && e.seldom.mcv_deploy_pending.is_pending())
    {
        call_follow_ups.push(CallFollowUp::McvDeploy {
            id,
            registry: registry.is_some(),
        });
    }
}

/// Phobos `TransferMindControlOnDeploy` (`Hooks.DeploysInto.cpp:21..100`,
/// called by hooks `0x00739956` and `0x0044A03C`): a deploying MCV and a
/// repacking Construction Yard keep their controller. The replacement object
/// takes the source's controller, perma-control bit, trigger house and capture
/// ring; the controller's node names the replacement instead of the source.
pub(crate) fn transfer_mind_control_on_deploy(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    from: u64,
    to: u64,
    saved: Option<(InternedId, crate::sim::timer::CdTimer)>,
    saved_ring: Option<crate::sim::anim_class::AnimId>,
) -> bool {
    if !rules.phobos() {
        return false;
    }
    let Some(source) = substrate.entities.get(from) else {
        return false;
    };
    if !substrate.entities.contains(to) {
        return false;
    }
    let mut link = source.seldom.mind_control;
    let ring = link.ring_anim().or(saved_ring);
    if link.controller().is_none()
        && !link.permanent()
        && link.house_controller().is_none()
        && ring.is_none()
    {
        return false;
    }
    if let Some(controller) = link.controller() {
        let moved = substrate.update_capture_manager(controller, |manager| {
            manager.retarget_victim(from, to, saved)
        });
        if moved != Some(true) {
            log::warn!("deploy control transfer: controller {controller} has no node for {from}");
        }
    }
    if let Some(anim) = ring {
        // Detach from the old owner first so we can re-center the ring on the
        // replacement object with its own `MindControlRingOffset` / building
        // height before re-attaching.
        if substrate
            .anims
            .get(anim)
            .is_some_and(|instance| instance.owner_entity().is_some())
        {
            crate::sim::anim_class::set_anim_owner_object(
                substrate,
                interner,
                terrain_objects,
                resolved_terrain,
                anim,
                None,
                rules,
            );
        }
        if let (Some(target), Some(centre)) = (
            substrate.entities.get(to),
            super::anim_class::anim_owner_coords(
                &substrate.entities,
                &*terrain_objects,
                resolved_terrain,
                to,
            ),
        ) && let Some(offset) =
            crate::sim::capture_manager::mind_control_ring_z_offset(target, interner, rules)
            && let Some(instance) = substrate.anims.get_mut(anim)
        {
            instance.recenter_at(crate::sim::anim_class::AnimWorldCoord {
                x: centre.x,
                y: centre.y,
                z: centre.z.wrapping_add(offset),
            });
        }
        let attached = crate::sim::anim_class::set_anim_owner_object(
            substrate,
            interner,
            terrain_objects,
            resolved_terrain,
            anim,
            Some(to),
            rules,
        );
        if attached {
            let building = substrate
                .entities
                .get(to)
                .is_some_and(|target| target.category() == EntityCategory::Structure);
            substrate.set_anim_z_adjust(
                anim,
                if building {
                    crate::sim::capture_manager::BUILDING_RING_Z_ADJUST
                } else {
                    0
                },
            );
            link.attach_ring_anim(anim);
        } else {
            log::warn!("deploy control transfer: ring {anim:?} could not follow {from} to {to}");
            link.clear_ring_anim();
        }
    }
    if let Some(target) = substrate.entities.get_mut(to) {
        target.seldom.mind_control = link;
    }
    if let Some(source) = substrate.entities.get_mut(from) {
        source.seldom.mind_control = Default::default();
    }
    true
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "mcv_deploy_tests.rs"]
mod tests;
