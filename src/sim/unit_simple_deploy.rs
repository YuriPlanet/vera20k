//! Unit simple deployment,739AC0/739CD0 and Mission_Unload73DE6E.
//! The Unit Mission leaf owns6E0..6E2; Techno owns its one Stage and retained
//! deployment Anim. Jumpjet consumes the same landing-for-deploy byte134.
//! Evidence and executable boundary controls: tools/spatial_oracle/unit_simple_deploy.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{AnimClassSpawnDescriptor, NavTargetRef};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::find_nearby_cell::techno_nearby_location;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::WorldMap;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::ObjectPlacementScope;
use crate::sim::world::{FrameEffects, Simulation};

pub fn is_simple_deployer(interner: &StringInterner, entity: &GameEntity, rules: &RuleSet) -> bool {
    entity.category().is_unit()
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                object.is_simple_deployer
                    && object.passengers <= 0
                    && !object.harvester
                    && !object.weeder
                    && object.deploys_into.is_none()
            })
}

impl Simulation {
    /// Unload73DE6E..73DEC8 observes6E0 before choosing its updater. Pending
    /// animation/landing returns1; completed work queues/commences Guard then
    /// FootUnload4DA2B0 returns450. Neither tail consumes scenario RNG.
    pub(crate) fn unit_simple_mission_unload(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<i32, String> {
        let entity = self
            .substrate
            .entities
            .get(id)
            .ok_or("simple deploy receiver retired")?;
        let deployed = entity.is_fully_deployed();
        // Wasm module `DeployAllowed` (veto) before a deploy begins
        // (`ext_modules::control`): refused, nothing starts and the Unload
        // takes Guard below as a finished one does.
        let starting = !deployed && !entity.unit_deploying() && !entity.landing_for_deploy();
        let refused = starting
            && crate::sim::ext_modules::deploy_allowed_ask(&self.trigger_runtime, id)
                .is_some_and(|ask| self.decide(rules, ask).refuses());
        if !refused {
            let updated = update_unit_simple_deploy(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &self.object_placement_scope,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &self.houses,
                &mut self.map,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                id,
                !deployed,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
            updated?;
        }
        // Ares 3.0 UnitClass_Mi_Unload_SimpleDeployer (1004C070, hook
        // 0x73DE90), past the updater: a deployed (6E0) unit whose type has
        // `Convert.Deploy` converts in place (TechnoExt::ConvertToType
        // 10043650) and, converted, is no longer deployed; then the Unload
        // waits (return 1 at 0x73E5B1) while the locomotor is moving.
        if rules.ares_form() {
            let entity = self
                .substrate
                .entities
                .get(id)
                .ok_or("simple deploy receiver retired")?;
            if entity.is_fully_deployed()
                && let Some(target) = entity_object_type(&self.interner, entity, rules)
                    .and_then(|object| object.techno_combat().convert_deploy())
                    .cloned()
                && self.convert_techno_type(id, &target, rules, effects)
                && let Some(entity) = self.substrate.entities.get_mut(id)
            {
                entity.mission_leaf.set_unit_deployed(0);
            }
        }
        // Wasm module `Deployed` once the updater and any Ares in-place
        // conversion finished: report the unit's net deployment transition.
        // Convert.Deploy clears Deployed before the Unload returns, so the
        // converted object never publishes a stale Deployed=true (and no
        // Birth: its identity is unchanged).
        let alive = self.substrate.entities.is_object_alive(id);
        let deployed_now = self
            .substrate
            .entities
            .get(id)
            .map_or(deployed, |entity| entity.is_fully_deployed());
        if alive && deployed_now != deployed {
            self.raise_module_event(
                rules,
                effects,
                ModuleEvent::deployed(id, None, deployed_now),
            );
        }
        if rules.ares_form() {
            // An expire weapon the conversion fired can kill the unit.
            if !alive {
                return Ok(1);
            }
            let entity = self
                .substrate
                .entities
                .get(id)
                .ok_or("simple deploy receiver retired")?;
            let body_facing = self
                .substrate
                .entities
                .body_facing(id)
                .ok_or("simple deploy receiver retired")?;
            if crate::sim::movement::motion_query::is_moving_now(
                entity,
                body_facing,
                crate::sim::movement::SpeedRules::new(rules, &self.interner, &self.houses),
                self.session.binary_frame(),
            ) {
                return Ok(1);
            }
        }
        let entity = self
            .substrate
            .entities
            .get(id)
            .ok_or("simple deploy receiver retired")?;
        if entity.unit_deploying() || entity.landing_for_deploy() {
            return Ok(1);
        }
        self.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Guard),
            0,
            self.session.binary_frame(),
            &LiveReadyInputProvider { rules },
        )
        .map_err(|error| error.to_string())?;
        self.substrate
            .mission_commence_exact(id, self.session.binary_frame())
            .map_err(|error| error.to_string())?;
        Ok(450)
    }
}

/// UpdateSimpleDeployState739AC0 and Undeploy739CD0. The two native bodies
/// share an attachment/Stage setup but have different admission/completion
/// effects. AnimClass advances its own forward/reverse display clock.
pub(crate) fn update_unit_simple_deploy(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    object_placement_scope: &ObjectPlacementScope,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    map: &mut WorldMap,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    deploying: bool,
    rules: &RuleSet,
) -> Result<(), String> {
    let entity = substrate
        .entities
        .get(id)
        .ok_or("simple deploy receiver retired")?;
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("simple deploy type missing")?;
    let leaf = entity
        .mission_leaf
        .as_unit()
        .ok_or("simple deploy requires Unit")?;
    // GetHeight (vt+0x1C8) at `0x00739ADE` and `0x00739B22`.
    let height = crate::sim::movement::air_movement::current_fly_height(
        entity,
        substrate.entities.on_bridge(id),
        map.resolved_terrain.as_ref(),
    );
    // Ares 3.0 UnitClass_SimpleDeploy_Height (1004C380, hook 0x739ADA)
    // drops the airborne non-DeployToLand refusal: such a deployer
    // deploys where it is.
    let airborne_refused = !rules.ares() && height > 0 && !object.deploy_to_land;
    if deploying {
        if !object.is_simple_deployer || airborne_refused || leaf.deployed() != 0 {
            return Ok(());
        }
    } else if leaf.deployed() == 0 {
        return Ok(());
    }
    let deploy_to_land = object.deploy_to_land;
    let configured_anim = object.deploying_anim.as_deref();
    let object_has_deploying_anim = configured_anim.is_some() || !object.deploying_anims.is_empty();
    let active = if deploying {
        leaf.deploy_begin_active()
    } else {
        leaf.deploy_reverse_active()
    } != 0;
    let retained = entity.deploy_anim();
    // Phobos applies `Ammo.AddOnDeploy` only when this visit completed the
    // requested transition, after the native Updater has written 6E0.
    let mut deployment_changed = false;
    // The same hook raises InAir only for a `DeployToLand=` type.
    if deploying && !entity.landing_for_deploy() && height > 0 && (!rules.ares() || deploy_to_land)
    {
        substrate
            .entities
            .get_mut(id)
            .expect("same Unit")
            .request_landing_for_deploy();
    }
    if active && let Some(anim_id) = retained {
        let anim = substrate
            .anims
            .get(anim_id)
            .ok_or("Unit retained an expired deployment animation")?;
        let config = rules
            .art()
            .anim_runtime_config(interner.resolve(anim.type_id()))
            .ok_or("retained deployment animation type is unbound")?;
        // Original ADD/SUB wrap before a signed comparison. Owner Stage
        // increments positively even for the separately reversed Anim.
        let threshold = config
            .start
            .wrapping_add(config.end)
            .wrapping_sub(if deploying { 1 } else { 2 });
        let (entity, stage) = substrate
            .entities
            .get_mut_with_stage(id)
            .expect("same Unit");
        if stage.value() >= threshold {
            entity.mission_leaf.set_unit_deployed(u8::from(deploying));
            deployment_changed = true;
            if deploying {
                entity.mission_leaf.set_unit_deploy_begin_active(0);
            } else {
                entity.mission_leaf.set_unit_deploy_reverse_active(0);
                //739D4F..739D62: animated completion passes even Empty
                //through a fresh Map lookup and the concrete Unit setter.
                if deploy_to_land {
                    let (rx, ry) = techno_nearby_location(
                        playfield_bounds,
                        playfield_size_height,
                        &substrate.occupancy,
                        &substrate.raw_cell_occupation,
                        &substrate.entities,
                        &*interner,
                        &*terrain_objects,
                        map.zone_grid.as_ref(),
                        map.path_grid.as_deref(),
                        map.resolved_terrain.as_ref(),
                        map.overlay_grid.as_ref(),
                        session.binary_frame(),
                        id,
                        Some(id),
                        rules,
                    )
                    .unwrap_or((0, 0));
                    if let Some(terrain) = map.resolved_terrain.as_ref() {
                        terrain.native_cell_identity((rx, ry));
                    }
                    crate::sim::mission::authority::leave_destination_represented(
                        &substrate.entities,
                        &mut substrate.call_follow_ups,
                        &substrate.voxel_anims,
                        &*interner,
                        &*terrain_objects,
                        session,
                        alliances,
                        houses,
                        map.resolved_terrain.as_ref(),
                        map.overlay_grid.as_ref(),
                        id,
                        Some(NavTargetRef::cell(rx as u16, ry as u16)),
                        rules,
                        false,
                    )
                    .map_err(|error| error.to_string())?;
                }
            }
        }
    } else if !deploying
        || !substrate
            .entities
            .get(id)
            .expect("same Unit")
            .landing_for_deploy()
    {
        let anim_name = if object.deploying_anims.is_empty() {
            configured_anim
        } else {
            let facing = substrate
                .entities
                .body_facing_current(id, session.binary_frame())
                .unwrap_or_default();
            deploying_anim_for_facing(object, facing)
        };
        // A type with `DeployDir=` but no deploying animation still turns
        // before it deploys (Phobos `UnitClass_SimpleDeployer_Deploy`, hook
        // 0x739AC0). Ares only gates types that carry a deploying animation.
        let turns =
            deploying && (anim_name.is_some() || (rules.phobos() && object.deploy_dir.is_some()));
        let turning = turns
            && simple_deploy_turning(
                &mut substrate.entities,
                &*interner,
                houses,
                session.binary_frame(),
                id,
                rules,
            );
        if turning {
            // Hold the transition open while the unit turns, so its Unload
            // visit keeps returning to this updater. The stock Ares path only
            // turns types that already start a deploying animation.
            substrate
                .entities
                .get_mut(id)
                .expect("same Unit")
                .mission_leaf
                .set_unit_deploy_begin_active(1);
        } else {
            if let Some(name) = anim_name {
                let anim_id = if let Some(anim_id) = retained {
                    anim_id
                } else {
                    start_unit_deploy_anim(
                        object_placement_scope.depth(),
                        &mut *substrate,
                        &mut *interner,
                        &mut *terrain_objects,
                        ore_growth_config,
                        &mut *ore_growth_state,
                        session,
                        &mut *rng,
                        &mut *native_unique_ids_slot,
                        &mut *lifecycle_test_events,
                        &mut *sounds,
                        &mut *projectiles,
                        &mut map.resolved_terrain,
                        &map.shared_cell_dummy,
                        &mut map.overlay_grid,
                        &mut map.smudge_grid,
                        &mut *dirty_cells,
                        &mut *alpha_shapes,
                        id,
                        name,
                        !deploying && object.deploying_anim_reverse_for_undeploy,
                        rules,
                        Some(&*houses),
                    )?
                };
                let anim = substrate
                    .anims
                    .get(anim_id)
                    .ok_or("deployment animation missing after construction")?;
                let config = rules
                    .art()
                    .anim_runtime_config(interner.resolve(anim.type_id()))
                    .ok_or("deployment animation type is unbound")?;
                let (start, rate) = (config.start, i32::from(config.rate_logic_frames));
                let (entity, stage) = substrate
                    .entities
                    .get_mut_with_stage(id)
                    .expect("same Unit");
                stage.restart(start, session.binary_frame() as i32, rate);
                if deploying {
                    entity.mission_leaf.set_unit_deploy_begin_active(1);
                } else {
                    entity.mission_leaf.set_unit_deploy_reverse_active(1);
                }
            } else if !(deploying && object_has_deploying_anim) {
                let entity = substrate.entities.get_mut(id).expect("same Unit");
                entity.mission_leaf.set_unit_deployed(u8::from(deploying));
                if deploying {
                    entity.mission_leaf.set_unit_deploy_begin_active(0);
                } else {
                    entity.mission_leaf.set_unit_deploy_reverse_active(0);
                }
                deployment_changed = true;
            }
        }
    }
    // Undeploy739E56..739E6C: IsDisguised41C010 then ClearDisguise746720.
    // The latter's radar invalidation callback changes no simulation state.
    if !deploying
        && let Some(disguise) = substrate
            .entities
            .get_mut(id)
            .and_then(|e| e.existing_disguise_mut())
        && disguise.is_disguised()
    {
        disguise.clear_unit();
    }
    if deployment_changed {
        apply_deploy_ammo_change(&mut *substrate, &*interner, rules, session, id, deploying);
    }
    // The native updaters request these sounds on every admitted visit,
    // independently of whether this call finished or merely waited.
    Simulation::emit_deploy_action_sound(
        &mut *interner,
        &*substrate,
        map.resolved_terrain.as_ref(),
        &mut *sounds,
        id,
        if deploying { 27 } else { 31 },
        rules,
    )
}

/// Phobos `UnitExt::HandleOnDeployAmmoChange` (`src/Ext/Unit/Body.cpp`), called
/// by the full SimpleDeployer replacements at `0x739AC0`/`0x739CD0` when a
/// deploy or undeploy completes. `Convert.Deploy` supplies the cap only while
/// Ares can perform the conversion; the original type's `Ammo=` otherwise.
/// A changed count starts the native `StartReloading` clock
/// (`TechnoClass::StartReloading @ 0x006FB080`).
fn apply_deploy_ammo_change(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    rules: &RuleSet,
    session: &ScenarioSession,
    id: u64,
    deploying: bool,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let delta = rules.ammo_add_on_deploy_for(object);
    if delta == 0 {
        return;
    }
    let maximum = if deploying && rules.ares_form() {
        object
            .techno_combat()
            .convert_deploy()
            .and_then(|target| rules.object_in_category(target.category, &target.id))
            // Phobos uses maxAmmoOverride only when it is >= 0; a converted
            // type's negative Ammo= falls back to the current type.
            .filter(|target| target.ammo >= 0)
            .map_or(object.ammo, |target| target.ammo)
    } else {
        object.ammo
    };
    let now = session.binary_frame() as i32;
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    if entity
        .ammo_mut()
        .is_some_and(|ammo| ammo.change_for_deploy(delta, maximum))
    {
        crate::sim::transport_reloaders::start_reloading_ammo_with_shared(
            &mut substrate.entities,
            interner,
            rules,
            id,
            now,
        );
    }
}

/// Phobos `UnitClass_SimpleDeployer_Deploy` (hook 0x739AC0) direction gate,
/// replacing the Ares `UnitClass_SimpleDeploy_Facing` hook (1004C2D0, hook
/// 0x739B8A). A Phobos type uses its own `DeployDir=` (`-1` disables it),
/// otherwise `[AudioVisual] DeployDir` only when the type has a deploying
/// animation; `DeployingAnim.AllowAnyDirection=` removes the restriction.
/// True while it turns.
fn simple_deploy_turning(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    if !rules.phobos() && !rules.ares_form() {
        return false;
    }
    let frame = binary_frame;
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let dir = if rules.phobos() {
        let has_deploying_anim =
            object.deploying_anim.is_some() || !object.deploying_anims.is_empty();
        match object.deploy_dir {
            Some(dir) if dir < 0 => None,
            Some(dir) => Some((dir as u16) & 7),
            // `AllowAnyDirection` removes the inherited animation-facing
            // restriction only; an explicit `DeployDir` still turns. It is a
            // ground-unit key, so a `DeployToLand` lander keeps its facing.
            None if object.deploying_anim_allow_any_direction && !object.deploy_to_land => None,
            None if has_deploying_anim && rules.general.deploy_dir >= 0 => {
                Some(((rules.general.deploy_dir >> 5) as u16) & 7)
            }
            None => None,
        }
    } else {
        Some(object.techno_combat().movement().deploy_dir().map_or_else(
            || ((((rules.general.deploy_dir as u16) >> 4) + 1) >> 1) & 7,
            u16::from,
        ))
    };
    let Some(dir) = dir else {
        return false;
    };
    let Some(body_facing) = entities.body_facing(id) else {
        return false;
    };
    let current = body_facing.current(frame);
    if (((current >> 12) + 1) >> 1) & 7 == dir {
        return false;
    }
    let moving = crate::sim::movement::motion_query::is_moving_now(
        entity,
        body_facing,
        crate::sim::movement::SpeedRules::new(rules, interner, houses),
        frame,
    );
    if !moving && let Some((entity, body_facing)) = entities.get_mut_with_body_facing(id) {
        crate::sim::movement::locomotor_do_turn(entity, body_facing, dir << 13, frame);
    }
    true
}

/// Phobos `GeneralUtils::GetItemForDirection`: a list of 2^n (`n >= 3`)
/// directional animation types indexes by `DirStruct`; fewer than eight
/// entries use the first item.
fn deploying_anim_for_facing(
    object: &crate::rules::object_type::ObjectType,
    raw: u16,
) -> Option<&str> {
    let items = &object.deploying_anims;
    if items.is_empty() {
        return object.deploying_anim.as_deref();
    }
    let index = deploying_anim_index(items.len(), raw);
    items.get(index).map(String::as_str)
}

/// `GetItemForDirection` index: fewer than eight entries use the first;
/// otherwise `2^floor(log2(n))` slots from the 16-bit facing.
fn deploying_anim_index(count: usize, raw: u16) -> usize {
    let bits_to = count.ilog2();
    if !(3..=16).contains(&bits_to) {
        return 0;
    }
    let offset = 1u32 << (bits_to - 3);
    let mask_out = (1u32 << bits_to) - 1;
    (((((u32::from(raw) & 0xFFFF) >> (16 - bits_to - 1)) + 1) >> 1) + offset) as usize
        & mask_out as usize
}

fn start_unit_deploy_anim(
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
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    name: &str,
    reverse: bool,
    rules: &RuleSet,
    houses: Option<&crate::sim::houses::Houses>,
) -> Result<u64, String> {
    let (entity, status) = substrate
        .entities
        .get_with_status(id)
        .ok_or("deployment animation owner retired")?;
    let position = &entity.position;
    let coord = crate::sim::movement::ground_pose::object_location(
        entity,
        status.on_bridge(),
        resolved_terrain.as_ref(),
    );
    // GetRemapColour705D70 freezes the owner's current/disguised palette
    // at this producer, rather than following later owner/disguise changes.
    let remap_house = entity
        .active_disguise()
        .and_then(|state| state.house())
        .unwrap_or(entity.owner());
    let (rx, ry, sx, sy, z) = (
        position.rx(),
        position.ry(),
        position.sub_x(),
        position.sub_y(),
        position.z(),
    );
    let type_name = interner.intern(name);
    let descriptor = AnimClassSpawnDescriptor {
        draw_flags: 0x600,
        reverse,
        owner: Some(id),
        ..AnimClassSpawnDescriptor::new(type_name, rx, ry, sx, sy, z)
    };
    let anim = spawn_anim_at_world(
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
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        AnimWorldCoord {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        },
        houses,
    )
    .map_err(|error| error.to_string())?;
    substrate
        .entities
        .get_mut(id)
        .expect("same Unit")
        .retain_deploy_anim(anim);
    substrate.anims.set_anim_house_remap(anim, remap_house);
    Ok(anim)
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "unit_simple_deploy_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "unit_simple_deploy_retail_tests.rs"]
mod retail_tests;
