//! ObjectClass falling: parachutes and dropped bombs share one state owner.
//!
//! As in gamemd, a falling object's height is its Location Z
//! (`position.exact_z_leptons`). `ObjectClass::AI`'s falling block moves it
//! ([`advance_fall`](crate::sim::world::Simulation::advance_fall)):
//! - each frame the Z moves by the FallRate: `Location.Z = GetZ() + FallRate`
//! - an attached Anim's retained Object+84 flag selects integer DEC, capped
//!   by `Rules.ParachuteMaxFallRate` (default `-3`); a new Object starts at 0
//! - the fall grounds when GetHeight is at most 0, and SetHeight(0) puts the
//!   object on the ground or deck
//! - the infantry keeps its base locomotor and body sequence during descent
//!
//! Free fall uses trunc(FallRate - 1.4), capped by NoParachuteMaxFallRate.
//! Landing retains the rate and attached-Anim/bomb bytes. The last normal
//! Anim detach clears +84; a later fall then uses free-fall acceleration.
//! A grounded bomb enters the synchronous C4 receiver with its current Health
//! and both force flags.
//!
//! ## Dependency rules
//! - Part of sim/ — depends on sim/game_entity, sim/entity_store, sim/locomotor.
//! - sim/ NEVER depends on render/, ui/, audio/, net/.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone, SpeedType};
use crate::rules::terrain_rules::LandType;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::set_anim_owner_object;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::CellPassabilityArgs;
use crate::sim::cell_rect::CellRef;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::check_cell_passability;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::retain_anim_cell_light;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::WorldMap;
use crate::sim::world::entity_display_layer;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::mark_entity_put_leaving_discovery;
use crate::sim::world::lifecycle::unmark_entity_remove;

/// Begin parachute descent for an entity at world Z `drop_z` (leptons).
/// Returns `true` on success.
///
/// `ObjectClass::Paradrop @ 0x005F5940` raises the falling byte (`+0x8D`,
/// `0x005F5965`) and places the object at the drop coordinate: Unlimbo
/// (`vt+0xD8`), then SetLocation (`vt+0x1B4`, `0x005F5A50`). It preserves
/// the FallRate; only a new Object starts at 0. The caller's subsequent Anim
/// attachment owns the +84 acceleration flag.
///
/// The caller positions the entity's XY. Reveal keeps this Z as the Unlimbo
/// coordinate's.
pub fn begin_parachute_descent(entities: &mut EntityStore, entity_id: u64, drop_z: i32) -> bool {
    let Some(entity) = entities.get_mut(entity_id) else {
        return false;
    };

    entity.begin_parachute_fall(drop_z);
    true
}

/// Leptons the canopy is constructed above the falling object
/// (`ADD EDI, 0x4B` at `0x005F5AAA`).
const PARACHUTE_ANIM_Z_LIFT_LEPTONS: i32 = 0x4B;

/// `AnimClass` draw flags of the canopy (`PUSH 0x600`, `0x005F5ACF`).
const PARACHUTE_ANIM_DRAW_FLAGS: u32 = 0x600;

impl crate::sim::world::Simulation {
    /// ObjectAI5F3F11..5F405B inside MissionAI, before mission dispatch and
    /// the locomotor. The landing callback precedes canopy wind-down and the
    /// forced C4 receiver. No fall-specific RNG, timer or detach calls occur;
    /// the synchronous production receiver owns all ordinary death effects.
    pub(crate) fn object_ai_fall(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<bool, crate::sim::world::FrameAdvanceError> {
        if self
            .substrate
            .entities
            .get(id)
            .is_none_or(|e| !e.is_falling_down())
        {
            return Ok(false);
        }
        let old_layer = entity_display_layer(
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        let landed = advance_fall(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            rules.general.parachute_max_fall_rate,
            rules,
            effects,
        );
        if landed {
            self.per_cell_process(id, super::PerCellReason::Arrival, rules, registry, effects)?;
            Self::wind_down_parachute_anim(&mut self.substrate, id);
            //5F3FA4..5F3FFA: PerCell can Limbo the object. The landing
            // frame updates and retains FallRate only after that callback.
            if let Some((entity, status)) = self.substrate.entities.get_mut_with_status(id)
                && !status.in_limbo()
            {
                entity.advance_fall_rate(
                    rules.general.parachute_max_fall_rate,
                    rules.general.no_parachute_max_fall_rate,
                    self.interner
                        .try_resolve(entity.type_ref())
                        .and_then(|_| self.interner.object_type(entity.type_ref(), rules)),
                    rules.ares(),
                    rules.ares_form(),
                );
            }
        }
        if self.substrate.entities.in_limbo(id) {
            self.substrate.display.remove(id);
            return Ok(landed);
        }
        let new_layer = entity_display_layer(
            &self.substrate.entities,
            &self.interner,
            self.map.resolved_terrain.as_ref(),
            id,
            rules,
        );
        if old_layer != new_layer
            && let Some(layer) = new_layer
        {
            //5F4001..5F400E: resubmit only when the live layer changed.
            // This ObjectClass::AI landing edge is not one of Phobos's
            // Jumpjet/Fly `DisplayClass::Submit` wrapper call sites, so it
            // does not resubmit attached anims itself.
            Self::submit_entity_display_layer(&mut self.substrate, id, layer);
        }
        // Phobos `Hooks.cpp` 1031-1032: the landing hook always reads and clears
        // `OnParachuted`, before the IsABomb test.
        let on_parachuted = landed
            && self
                .substrate
                .entities
                .get_mut(id)
                .is_some_and(|entity| entity.take_on_parachuted());
        if let Some((
            health,
            type_ref,
            rx,
            ry,
            emp_remaining,
            is_infantry,
            is_unit,
            source,
            locomotor_powered,
            hover_locomotor,
        )) = self
            .substrate
            .entities
            .get_with_core(id)
            .filter(|(e, core)| {
                !core.status().in_limbo()
                    && !e.is_falling_down()
                    && e.was_dropped_as_bomb()
                    && core.health().current() > 0
            })
            .map(|(e, core)| {
                (
                    core.health().current(),
                    e.type_ref(),
                    e.position.rx(),
                    e.position.ry(),
                    e.emp_remaining(),
                    e.infantry.is_some(),
                    e.category().is_unit(),
                    crate::sim::movement::foot_coordinate::current_coordinate(e),
                    e.locomotor
                        .as_ref()
                        .is_some_and(|loco| loco.is_powered()),
                    e.locomotor
                        .as_ref()
                        .is_some_and(|loco| loco.active_kind() == LocomotorKind::Hover),
                )
            })
        {
            // The custom landing is Phobos' hook: with the switch off no
            // type resolves here and the stock arm below deals current Health.
            let object_type = self
                .interner
                .object_type(type_ref, rules)
                .filter(|_| rules.phobos());
            let custom = object_type.is_some();
            let hover_drownable = object_type
                .as_ref()
                .is_some_and(|object| rules.hover_drownable_for(object));
            let object_type = object_type.map(|object_type| {
                (
                    object_type.speed_type,
                    object_type.movement_zone,
                    object_type.phobos_falling_down_damage,
                    object_type.phobos_falling_down_damage_water,
                    object_type.phobos_falling_down_allow_emp,
                    object_type.strength,
                )
            });
            let landing_cell = object_type.map(|(speed_type, movement_zone, ..)| {
                falling_landing_cell_state(
                    &self.map,
                    &self.substrate.raw_cell_occupation,
                    rx,
                    ry,
                    speed_type,
                    movement_zone,
                )
            });
            let in_water = landing_cell.is_some_and(|cell| cell.in_water);
            let blocked = landing_cell.is_some_and(|cell| cell.blocked);
            // Phobos `HoverDrownable`: a Hover unit dropped as a bomb into
            // water clears IsABomb immediately; it drowns when the type/global
            // switch is on and otherwise survives, without the landing tail.
            // Phobos skips this only for the Hover locomotor's own shutdown
            // flag (`HoverLocomotionClass` 0x514C07), not a SpeedType match.
            let hover_shutdown = rules.phobos()
                && is_unit
                && !locomotor_powered
                && hover_locomotor
                && in_water;
            let mut skip_cleanup = false;
            let damage = if let Some((_, _, land_ratio, water_ratio, allow_emp, strength)) =
                object_type
            {
                if hover_shutdown {
                    if hover_drownable { health } else { 0 }
                } else if blocked {
                    // A landing cell the unit cannot enter is a crash death,
                    // even for an `OnParachuted` type-change fall. Phobos
                    // returns before `IsABomb=false` and the landing cleanup.
                    skip_cleanup = true;
                    health
                } else if on_parachuted {
                    // Phobos wraps the whole custom block in `if (!onParachuted)`;
                    // the untouched damage value is zero.
                    0
                } else if !allow_emp.unwrap_or(rules.combat_damage.phobos_falling_down_allow_emp)
                    && emp_remaining > 0
                {
                    // Phobos `FallingDownDamage.AllowEMP=no`: an EMP-locked
                    // bomb keeps the stock all-current-Health death.
                    skip_cleanup = true;
                    health
                } else {
                    let ratio = if in_water {
                        water_ratio
                            .or(rules.combat_damage.phobos_falling_down_damage_water)
                            .or(land_ratio)
                            .unwrap_or(rules.combat_damage.phobos_falling_down_damage)
                    } else {
                        land_ratio.unwrap_or(rules.combat_damage.phobos_falling_down_damage)
                    };
                    falling_damage_from_ratio(ratio, health, strength)
                }
            } else {
                // Stock 0x5F402B copies current Health, not Strength.
                health
            };
            if damage > 0 {
                let c4 = self.interner.intern(&rules.bridge_warheads.c4_name);
                let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
                    id,
                    damage,
                    0,
                    crate::sim::combat::RAD_NO_ATTACKER,
                    None,
                    c4,
                    crate::sim::combat::ReceiverCallFlags {
                        ignore_defenses: true,
                        // Phobos `Hooks.cpp` passes `false` for the sixth
                        // argument on every custom landing hit; the stock
                        // landing hit keeps gamemd's `true`.
                        arg6: !custom,
                    },
                );
                self.commit_direct_damage_receiver(rules, registry, hit, effects);
            }
            if hover_shutdown {
                if let Some(entity) = self.substrate.entities.get_mut(id) {
                    entity.clear_dropped_as_bomb();
                }
                return Ok(landed);
            }
            if skip_cleanup {
                // Hooks.cpp returns to `SkipGameCode` right after the crash or
                // EMP hit: no `IsABomb=false`, no landed Infantry/Unit tail.
                return Ok(landed);
            }
            // Phobos `Hooks.cpp` 1095-1130: `damage == 0` or a hit that leaves
            // the object alive runs the landing cleanup.
            let alive = self
                .substrate
                .entities
                .core_of(id)
                .is_some_and(|core| !core.status().in_limbo() && core.health().current() > 0);
            if custom && alive {
                let (doing, layer) = self
                    .substrate
                    .entities
                    .get_mut_with_status(id)
                    .filter(|(_, status)| !status.in_limbo())
                    .map(|(entity, _)| {
                        entity.clear_dropped_as_bomb();
                        let doing = if is_infantry {
                            entity.mission_leaf.set_infantry_pending_deploy(0);
                            entity
                                .mission_leaf
                                .as_infantry()
                                .map_or(-1, |leaf| leaf.doing())
                        } else {
                            -1
                        };
                        (doing, entity.movement_layer_or_ground())
                    })
                    .unwrap_or((-1, crate::sim::movement::locomotor::MovementLayer::Ground));
                if is_infantry {
                    // Phobos `Hooks.cpp` 1101-1114: `ShouldDeploy=false`, then
                    // `PlayAnim(Swim)` in water unless already swimming, or
                    // `PlayAnim(Ready)` on land unless already guarding.
                    if in_water {
                        if doing != super::infantry_action::DO_SWIM {
                            self.infantry_do_action(
                                id,
                                super::infantry_action::DO_SWIM,
                                true,
                                rules,
                            )
                            .map_err(|error| {
                                crate::sim::world::FrameAdvanceError::new(
                                    self.session.tick(),
                                    self.session.binary_frame(),
                                    id,
                                    error,
                                )
                            })?;
                        }
                    } else if doing != super::infantry_action::DO_GUARD {
                        self.infantry_do_action(id, super::infantry_action::DO_READY, true, rules)
                            .map_err(|error| {
                                crate::sim::world::FrameAdvanceError::new(
                                    self.session.tick(),
                                    self.session.binary_frame(),
                                    id,
                                    error,
                                )
                            })?;
                    }
                    // Phobos `Hooks.cpp` 1116-1126: only an infantry that is not
                    // the tail of the landing cell's list scatters.
                    let is_tail = self
                        .substrate
                        .occupancy
                        .get(rx, ry)
                        .map(|cell| cell.snapshot_layer(layer))
                        .is_some_and(|occupants| occupants.last().is_some_and(|&tail| tail == id));
                    if !is_tail {
                        self.infantry_scatter_from(
                            id,
                            (source.x, source.y),
                            crate::sim::movement::ScatterFlags::new(true, false),
                            rules,
                            registry,
                            effects,
                        )
                        .map_err(|error| {
                            crate::sim::world::FrameAdvanceError::new(
                                self.session.tick(),
                                self.session.binary_frame(),
                                id,
                                error,
                            )
                        })?;
                    }
                } else if is_unit {
                    // Phobos `Hooks.cpp` 1127-1130: `UpdatePosition(During)`.
                    // Run the common Unit tail without arrival-only arms.
                    self.per_cell_process(
                        id,
                        super::PerCellReason::During,
                        rules,
                        registry,
                        effects,
                    )?;
                }
            }
        }
        Ok(landed)
    }
}

/// The landing cell facts Phobos `Hooks.cpp` 1072-1078 and
/// `Foot/Body.cpp` 772-785 read: the deck flag selects the water arm, and an
/// impassable cell turns a bomb into a crash death.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FallingLandingCell {
    pub on_bridge: bool,
    pub in_water: bool,
    pub blocked: bool,
}

/// Phobos 0x5F4021: `onBridge` is the landing cell's deck, not the
/// object's retained OnBridge byte (the deck is already gone in a bridge
/// collapse). A missing map cell is clear and dry.
pub(crate) fn falling_landing_cell_state(
    map: &WorldMap,
    raw_cell_occupation: &RawCellOccupationGrid,
    rx: u16,
    ry: u16,
    speed_type: SpeedType,
    movement_zone: MovementZone,
) -> FallingLandingCell {
    let cell = map
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(rx, ry));
    let on_bridge = cell.is_some_and(|cell| cell.has_bridge_deck);
    let in_water = !on_bridge
        && cell
            .and_then(|cell| LandType::from_index(cell.land_type))
            .is_some_and(|land| matches!(land, LandType::Water | LandType::Beach));
    let blocked = cell.is_some_and(|cell| {
        !check_cell_passability(
            &CellRef::Real(cell),
            CellPassabilityArgs {
                speed_type,
                ignore_infantry: true,
                ignore_vehicles: true,
                zone: None,
                movement_zone,
                level: None,
                is_bridge: on_bridge,
            },
            &crate::sim::cell_rect::cell_passability_map(
                raw_cell_occupation,
                map.zone_grid.as_ref(),
                map.resolved_terrain.as_ref(),
                map.overlay_grid.as_ref(),
            ),
        )
        .admits()
    });
    FallingLandingCell {
        on_bridge,
        in_water,
        blocked,
    }
}

/// Phobos 0x5F408B..0x5F40A0: a negative ratio multiplies the current
/// Health, `0..=1` multiplies the type's `Strength=`, and a value above 1 is
/// already an absolute damage amount. Rust's float-to-int cast truncates
/// toward zero and saturates at the integer bounds, so custom data cannot
/// produce an undefined native conversion.
fn falling_damage_from_ratio(ratio: f64, health: i32, strength: i32) -> i32 {
    let value = if ratio < 0.0 {
        f64::from(health) * -ratio
    } else if ratio <= 1.0 {
        f64::from(strength) * ratio
    } else {
        ratio
    };
    value as i32
}

/// Construct the falling object's canopy.
///
/// gamemd-derived, the virtual `ObjectClass::Paradrop @ 0x005F5940`. It
/// places the object itself (`Unlimbo` through `vtable+0xD8` at
/// `0x005F5A3D`, then the coordinate through `vtable+0x1B4`) and then, at
/// `0x005F5A9D..0x005F5B03`, for anything but a bullet it copies the
/// object's coordinate, adds 75 leptons of Z, constructs
/// `AnimClass(Rules+0xBBC, &coord, delay 0, loopCount 1, drawFlags 0x600,
/// zAdjust 0, reverse 0)`, stores it at `Object+0x88` and makes the object
/// its owner (`AnimClass::SetOwnerObject @ 0x00424B50`), so the canopy
/// rides the descent. `Rules+0xBBC` is `[General] Parachute=`.
///
/// The NPSE hook at the `Parachute=` read (`0x5F5ADD` -> cave
/// `0xC2B0E4`..`0xC2FA8A`) branches the canopy: a type whose `IsBomb=`
/// flag is set takes `Rules+0xBB8` (`BombParachute=`), infantry keeps
/// `Parachute=`, and anything else takes the new `[General]
/// VehicleParachute=` (Rules+0x400) when it is set and `Parachute=`
/// otherwise. VERA has no parachuted bullets and no `IsBomb=` type flag,
/// so the canopy here is the infantry/non-infantry branch; the bomb arms
/// stay native-only (see the module residual).
///
/// VERA keeps no `Object+0x88`: the canopy is found again as the owner's
/// attached anim of the parachute type.
///
/// RESIDUAL: a bullet takes `Rules+0xBB8` (`BombParachute=`) at the
/// uncopied coordinate instead; VERA has no parachuted bullets.
///
/// Native copies the owner's drawer (`vtable+0x1E4`) to Anim+0xD4; the
/// House remap below retains that selection. It also copies the owner's
/// Cell+0x10A light intensity to Anim+0xFC, separately from the instance
/// ZAdjust at+0x100. Publish the read at this producer boundary; the
/// existing lighting owner samples it before later relights.
pub(crate) fn attach_parachute_anim(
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
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &crate::rules::ruleset::RuleSet,
    owner_id: u64,
) -> Option<crate::sim::anim_class::AnimId> {
    let owner = substrate.entities.get(owner_id)?;
    let object = interner.try_resolve(owner.type_ref()).and_then(|_| {
        interner.object_type_in_category(owner.type_ref(), owner.category().into(), rules)
    });
    // Ares 3.0 10047C60 (hook 0x5F5ADD), before the canopy type: an
    // `IsBomb` Foot sets IsABomb (+8F), so it lands as a bomb.
    if rules.ares_form()
        && owner.category().is_foot()
        && object.is_some_and(|object| object.techno_combat().roles().is_bomb())
    {
        substrate.entities.get_mut(owner_id)?.mark_parachuted_bomb();
    }
    let owner = substrate.entities.get(owner_id)?;
    let owner_house = owner.owner();
    let side = houses
        .get(&owner_house)
        .map(|house| house.side_index())
        .unwrap_or(-1);
    let country = houses
        .get(&owner_house)
        .and_then(|house| house.country())
        .map(|country| interner.resolve(country));
    let Some(canopy) = parachute_anim_name(rules, owner, object, side, country) else {
        substrate
            .entities
            .get_mut(owner_id)?
            .clear_parachute_animation();
        return None;
    };
    let type_name = interner.intern(canopy);
    let mut coord = anim_owner_coords(
        &substrate.entities,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        owner_id,
    )?;
    coord.z = coord.z.wrapping_add(PARACHUTE_ANIM_Z_LIFT_LEPTONS);
    let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: PARACHUTE_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        owner: None,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_name, rx, ry, sub_x, sub_y, level,
        )
    };
    match spawn_anim_at_world(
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
        coord,
        Some(houses),
    ) {
        Ok(anim_id) => {
            // Object::Paradrop5F5AF1 publishes +88 before5F5AFE binds
            // the Anim owner. Keep a single held identity, not a type scan.
            substrate
                .entities
                .hold_parachute_animation(owner_id, anim_id)?;
            set_anim_owner_object(
                &mut *substrate,
                &*interner,
                &mut *terrain_objects,
                resolved_terrain.as_ref(),
                anim_id,
                Some(owner_id),
                rules,
            );
            // Native Paradrop calls SetOwnerObject, then GetRemapColour
            // through the owner's vtable and stores that ConvertClass at
            // Anim+0xD4 (`ObjectClass::Paradrop @ 0x005F5940`,
            // `0x005F5AFE..0x005F5B19`). Freeze the same house selection
            // on the attached canopy after construction.
            substrate.anims.set_anim_house_remap(anim_id, owner_house);
            let owner = substrate.entities.get(owner_id)?;
            retain_anim_cell_light(
                &mut *lighting_sources,
                anim_id,
                Some((owner.position.rx(), owner.position.ry())),
            );
            Some(anim_id)
        }
        Err(error) => {
            substrate
                .entities
                .get_mut(owner_id)?
                .clear_parachute_animation();
            // An art type that never bound draws nothing natively either.
            log::debug!("parachute anim did not construct: {error}");
            None
        }
    }
}

impl crate::sim::world::Simulation {
    /// The landing edge of the canopy.
    ///
    /// gamemd-derived, `ObjectClass::AI @ 0x005F3E70`: when the falling
    /// object's height reaches zero it clears the in-air byte and, if
    /// `Object+0x88` is set, zeroes the anim's remaining-loops byte
    /// (`MOV byte ptr [EAX+0x195], 0` at `0x005F3F9D`). The anim is not
    /// removed: with a count of zero `AnimClass::AI` tests the frame against
    /// the type's end frame (`0x004246E4`) and completes there (`0x0042475A`),
    /// so the canopy plays on from its loop into the rest of its frames and
    /// leaves at the last one. Retail `PARACH.SHP` has 140 frames and loops
    /// 20..39, so that is about a hundred frames of the canopy collapsing on
    /// the landed object.
    pub(crate) fn wind_down_parachute_anim(substrate: &mut ObjectSubstrate, owner_id: u64) {
        // ObjectClass::AI5F3F93..5F3FA4 reads held +88, even after
        // SetOwnerObject detached the canopy or the type's INI changed.
        if let Some(anim_id) = substrate
            .entities
            .get(owner_id)
            .and_then(|owner| owner.parachute_animation())
            && let Some(anim) = substrate.anims.get_mut(anim_id)
        {
            anim.end_loops();
        }
    }
}

/// The canopy a dropped object gets. Without NPatch, or for infantry, use
/// `[General] Parachute=`; other objects with NPatch take the NPSE
/// `[General] VehicleParachute=` when it is set and `Parachute=` otherwise
/// (`ObjectClass::Paradrop`'s hook `0x5F5ADD` -> cave `0xC2B0E4`:
/// `0xC2FA75..0xC2FA8A`). The cave's first arm sends an object whose type
/// has NPSE's `IsBomb=` flag to `BombParachute=` (`0xC2B0FC..0xC2B103`);
/// The NPSE-specific `BombParachute=` selection remains a residual.
fn parachute_anim_name<'r>(
    rules: &'r crate::rules::ruleset::RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    object: Option<&'r crate::rules::object_type::ObjectType>,
    side: i32,
    country: Option<&str>,
) -> Option<&'r str> {
    // ObjectClass_SpawnParachuted_Animation (installed Ares 3.0 DLL10047C60),
    // hook5F5ADD replaces `mov edx,[ecx+0xBBC]`
    // and resumes5F5AE3 with the chosen type in EDX. Foot types take
    // TechnoTypeExt+F0 before Country's GetParachuteAnim1001BBC0.
    if rules.ares()
        && entity.category().is_foot()
        && let Some(canopy) =
            object.and_then(|object| object.techno_combat().presentation().parachute_anim())
    {
        return Some(canopy);
    }
    // `GetParachuteAnim @ 0x1001BBC0` answers the country's own
    // `[Country] Parachute.Anim=` first; a never-set or `none` field is the
    // null pointer there and defers to the side.
    if let Some(country) = country
        && let Some(canopy) = rules.country_parachute_anim(country)
    {
        return Some(canopy);
    }
    // Ares `[Side] Parachute.Anim=` wins over both the stock canopy and the
    // NPSE non-infantry branch; an unset key leaves that existing owner, and
    // `none` falls through to `Find("PARACH")`
    // (`HouseTypeExt::GetParachuteAnim @ 0x1001BBC0`).
    if let Some(override_) = rules.side_parachute_override(side) {
        return Some(override_.unwrap_or("PARACH"));
    }
    let canopy =
        if !rules.npatch() || entity.category().is_infantry() {
            rules.general.parachute_shp.as_deref()
        } else {
            rules
                .general
                .vehicle_parachute
                .as_deref()
                .or(rules.general.parachute_shp.as_deref())
        };
    // Under Ares a house with no side (`0x1001BBD7`), or no canopy from its
    // side and `[General] Parachute=` (`0x1002E0FA`), gets `Find("PARACH")`
    // (`0x1001BC09`) rather than none.
    if rules.ares() && (side < 0 || canopy.is_none()) {
        return Some("PARACH");
    }
    canopy
}

impl crate::sim::world::Simulation {
    /// `ObjectClass::AI`'s falling block (`0x005F3F11..0x005F3FFA`) for one
    /// object. Answers whether the fall grounded this frame.
    ///
    /// - `Location.Z = GetZ() + FallRate` (`0x005F3F2C..0x005F3F60`). On the
    ///   first frame the FallRate is 0, so the object hangs for a frame.
    /// - A marked object leaves its cell through its own Mark (`vt+0x124` at
    ///   `0x005F3F46`) before that write and marks again after it
    ///   (`0x005F3F58`). A paratrooper's layer is Ground at any height (Foot
    ///   `vt+0x78` = `0x004DB7E0` asks the locomotor; Walk's `0x0075C7E0`
    ///   returns Ground), so every fall frame prepends it to its cell's list
    ///   again and recalculates the cell.
    /// - GetHeight at most 0 (`0x005F3F6A`) grounds it: SetHeight(0)
    ///   (`0x005F3F7A`) puts it on the ground or deck, and the falling byte
    ///   clears (`0x005F3F86`).
    /// - An airborne object updates its retained rate here. On landing,
    ///   `object_ai_fall` first runs PerCell and canopy wind-down, then updates
    ///   the rate unless that callback put the object in Limbo (5F3FA4).
    ///
    /// Native rate controls are executed in drop_as_bomb.json.
    #[cfg(test)]
    pub(crate) fn advance_fall(
        &mut self,
        stable_id: u64,
        max_fall_rate: i32,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        advance_fall(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.map.zone_grid,
            &mut self.map.path_grid,
            &mut self.map.structure_navigation_cells,
            &mut self.map.resolved_terrain,
            self.map.bridge_state.as_ref(),
            &mut self.map.overlay_grid,
            &mut self.map.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            max_fall_rate,
            rules,
            effects,
        )
    }
}

/// `ObjectClass::AI`'s falling block (`0x005F3F11..0x005F3FFA`) for one
/// object. Answers whether the fall grounded this frame.
///
/// - `Location.Z = GetZ() + FallRate` (`0x005F3F2C..0x005F3F60`). On the
///   first frame the FallRate is 0, so the object hangs for a frame.
/// - A marked object leaves its cell through its own Mark (`vt+0x124` at
///   `0x005F3F46`) before that write and marks again after it
///   (`0x005F3F58`). A paratrooper's layer is Ground at any height (Foot
///   `vt+0x78` = `0x004DB7E0` asks the locomotor; Walk's `0x0075C7E0`
///   returns Ground), so every fall frame prepends it to its cell's list
///   again and recalculates the cell.
/// - GetHeight at most 0 (`0x005F3F6A`) grounds it: SetHeight(0)
///   (`0x005F3F7A`) puts it on the ground or deck, and the falling byte
///   clears (`0x005F3F86`).
/// - An airborne object updates its retained rate here. On landing,
///   `object_ai_fall` first runs PerCell and canopy wind-down, then updates
///   the rate unless that callback put the object in Limbo (5F3FA4).
///
/// Native rate controls are executed in drop_as_bomb.json.
pub(crate) fn advance_fall(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    max_fall_rate: i32,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((entity, status)) = substrate.entities.get_with_status(stable_id) else {
        return false;
    };
    let Some(rate) = entity.is_falling_down().then(|| entity.fall_rate()) else {
        return false;
    };
    let z = crate::sim::movement::ground_pose::object_world_z_leptons(
        entity,
        status.on_bridge(),
        resolved_terrain.as_ref(),
    )
    .wrapping_add(rate);
    let marked = status.cell_marked();
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
    if marked {
        unmark_entity_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            session,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            &mut *structure_navigation_cells,
            &mut *resolved_terrain,
            bridge_state,
            &mut *overlay_grid,
            stable_id,
            context.reborrow(),
        );
    }
    if let Some(entity) = substrate.entities.get_mut(stable_id) {
        entity.position.put_z(z);
    }
    if marked {
        mark_entity_put_leaving_discovery(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            bridge_state,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            triggers,
            stable_id,
            context,
        );
    }
    let terrain = resolved_terrain.as_ref();
    let Some((entity, status)) = substrate.entities.get_mut_with_status(stable_id) else {
        return false;
    };
    if crate::sim::movement::air_movement::current_fly_height(entity, status.on_bridge(), terrain)
        > 0
    {
        if !status.in_limbo() {
            entity.advance_fall_rate(
                max_fall_rate,
                rules.general.no_parachute_max_fall_rate,
                interner
                    .try_resolve(entity.type_ref())
                    .and_then(|_| interner.object_type(entity.type_ref(), rules)),
                rules.ares(),
                rules.ares_form(),
            );
        }
        return false;
    }
    // SetHeight(0) (`0x005F3F7A`) runs before the falling byte clears
    // (`0x005F3F86`). Descent does not displace the locomotor, so there
    // is no piggyback to unwind here.
    set_object_height(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        0,
        rules,
        effects,
    );
    let Some(entity) = substrate.entities.get_mut(stable_id) else {
        return true;
    };
    entity.finish_fall();
    true
}

#[cfg(all(test, tests_sim_movement))]
mod canopy_tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::Simulation;

    fn fixture() -> (Simulation, RuleSet, u64) {
        fixture_of("[InfantryTypes]\n0=E1\n[General]\nParachute=PARACH\n[E1]\nStrength=125\n")
    }

    /// The same fixture with the NPSE `[General] VehicleParachute=` key, which
    /// turns the per-game NPatch switch on (`rules::npatch_switch`).
    fn fixture_with_vehicle_parachute() -> (Simulation, RuleSet, u64) {
        fixture_of(
            "[InfantryTypes]\n0=E1\n[General]\nParachute=PARACH\n\
             VehicleParachute=VEHCHUTE\n[E1]\nStrength=125\n",
        )
    }

    fn fixture_of(rules_ini: &str) -> (Simulation, RuleSet, u64) {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(rules_ini)).expect("rules");
        let mut art = ArtRegistry::from_ini(&IniFile::from_str(
            "[PARACH]\nRate=900\nLoopStart=2\nLoopEnd=5\nLoopCount=-1\n\
             [VEHCHUTE]\nRate=900\nLoopStart=2\nLoopEnd=5\nLoopCount=-1\n",
        ));
        art.bind_anim_frame_count_for_test("PARACH", 6);
        art.bind_anim_frame_count_for_test("VEHCHUTE", 8);
        // Synthetic fixture supplies ART directly, without native read-admission replay.
        rules.install_art_fixture(art);

        let mut sim = Simulation::new();
        sim.interner = crate::sim::intern::test_interner();
        let id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert(GameEntity::test_default(id, "E1", "Americans", 10, 11));
        sim.substrate
            .entities
            .status_mut_for_test(id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        assert!(begin_parachute_descent(
            &mut sim.substrate.entities,
            id,
            600
        ));
        (sim, rules, id)
    }

    /// `0x005F5A9D..0x005F5B03`: the object's coordinate plus 75 leptons of Z,
    /// the constructor row, then `SetOwnerObject(object)`.
    #[test]
    fn landing_targets_the_held_canopy_and_old_expiry_keeps_its_replacement() {
        let (mut sim, rules, id) = fixture();
        let first = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .unwrap();
        let current = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .unwrap();
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            Some(current)
        );
        Simulation::wind_down_parachute_anim(&mut sim.substrate, id);
        assert_eq!(sim.anim(current).unwrap().runtime().loop_remaining, 0);
        assert_eq!(
            sim.anim(first).unwrap().runtime().loop_remaining,
            u8::MAX,
            "same owner and type do not make the old Anim the held canopy"
        );
        sim.notify_anim_pointer_expired(first);
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            Some(current)
        );
        sim.notify_anim_pointer_expired(current);
        assert_eq!(sim.entities().get(id).unwrap().parachute_animation(), None);
        assert!(
            sim.entities().get(id).unwrap().is_parachuted(),
            "the physical +84 flag is independent of the +88 reference"
        );
    }

    #[test]
    fn canopy_identity_roundtrips_and_reenters_the_expiry_index() {
        let (mut sim, rules, id) = fixture();
        let canopy = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .unwrap();
        // Entity serde is the production snapshot payload. Keep this regression
        // on the new retained field rather than synthetic envelope metadata.
        let bytes = serde_json::to_vec(sim.entities().get(id).unwrap()).unwrap();
        let hot = sim.entities().hot_of(id).unwrap();
        let expected = sim.state_hash();
        sim.notify_anim_pointer_expired(canopy);
        assert_ne!(sim.state_hash(), expected);
        let restored: GameEntity = serde_json::from_slice(&bytes).unwrap();
        sim.substrate
            .entities
            .insert_with_hot_for_test(restored, hot);
        assert_eq!(sim.state_hash(), expected);
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            Some(canopy)
        );
        sim.notify_anim_pointer_expired(canopy);
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            None,
            "the anim-holder index notes a restored entity's held canopy"
        );
    }

    /// `0x005F5A9D..0x005F5B03`: the object's coordinate plus 75 leptons of Z,
    /// the constructor row, then `SetOwnerObject(object)`.
    #[test]
    fn the_canopy_is_built_75_leptons_above_the_falling_object_and_rides_it() {
        let (mut sim, rules, id) = fixture();
        let anim_id = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .expect("canopy");
        let anim = sim.anim(anim_id).unwrap();
        assert_eq!(sim.interner.resolve(anim.type_id()), "PARACH");
        assert_eq!((anim.draw_flags(), anim.z_adjust()), (0x600, 0));
        assert_eq!(anim.owner_entity(), Some(id));
        assert_eq!(
            anim.remap(),
            Some(crate::sim::anim_class::AnimRemap::House(
                sim.entities().get(id).unwrap().owner()
            )),
            "Paradrop copies the owner's ConvertClass to Anim+0xD4"
        );
        assert_eq!(
            anim.world_coord(),
            AnimWorldCoord { x: 0, y: 0, z: 75 },
            "stored owner-relative: only the lift"
        );
        let body = crate::sim::anim_class::anim_owner_coords(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            id,
        )
        .unwrap();
        assert_eq!(body.z, 600, "the object hangs at its drop Z");
        assert_eq!(
            crate::sim::anim_class::anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.map.resolved_terrain.as_ref(),
                anim_id
            ),
            Some(AnimWorldCoord {
                z: body.z + 75,
                ..body
            })
        );

        // A few frames of descent: the canopy comes down with the object.
        for _ in 0..6 {
            sim.advance_fall(
                id,
                -3,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        let lower = crate::sim::anim_class::anim_owner_coords(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            id,
        )
        .unwrap()
        .z;
        assert!(lower < 600);
        assert_eq!(
            crate::sim::anim_class::anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.map.resolved_terrain.as_ref(),
                anim_id
            )
            .unwrap()
            .z,
            lower + 75
        );
        let cell = sim.entities().get(id).unwrap().position;
        assert!(
            matches!(sim.lighting_sources.pending().as_ref(),
            [crate::sim::light_sources::LightingEvent::RetainAnimIntensity {
                anim, cell: Some(sampled),
            }] if *anim == anim_id && *sampled == (cell.rx(), cell.ry())),
            "Paradrop samples once at attachment; descent never resamples"
        );
    }

    /// `0x005F3F9D`: landing zeroes the canopy's remaining loops; it is not
    /// removed, it plays to its loop end and leaves on its own.
    #[test]
    fn landing_winds_the_canopy_down_instead_of_removing_it() {
        let (mut sim, rules, id) = fixture();
        let anim_id = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .expect("canopy");
        assert_eq!(sim.anim(anim_id).unwrap().runtime().loop_remaining, u8::MAX);

        crate::sim::world::Simulation::wind_down_parachute_anim(&mut sim.substrate, id);

        let anim = sim.anim(anim_id).expect("still in the store");
        assert_eq!(anim.runtime().loop_remaining, 0);
        assert!(!anim.runtime().inactive);
        assert_eq!(anim.owner_entity(), Some(id));
    }

    /// Ares `HouseTypeExt::GetParachuteAnim @ 0x1001BBC0`: a Side's explicit
    /// `Parachute.Anim=none` falls back to `PARACH`, not to no canopy.
    #[test]
    fn ares_side_parachute_none_falls_back_to_parach() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
            "[General]\nParachute=OTHER\n[Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n\
             [Fourth]\nParachute.Anim=none\n",
        ))
        .process()
        .expect("side rules");
        let rules = RuleSet::from_processed_rules(&processed).expect("side projection");
        let entity = GameEntity::test_default(1, "E1", "Americans", 10, 11);
        assert_eq!(
            parachute_anim_name(&rules, &entity, None, 3, None),
            Some("PARACH")
        );
        // A house with no side skips `[General] Parachute=`, and an unset
        // side with no `[General] Parachute=` also gets `PARACH`.
        assert_eq!(
            parachute_anim_name(&rules, &entity, None, -1, None),
            Some("PARACH")
        );
        assert_eq!(
            parachute_anim_name(&rules, &entity, None, 0, None),
            Some("OTHER")
        );
        let mut empty = rules.clone();
        empty.general.parachute_shp = None;
        assert_eq!(
            parachute_anim_name(&empty, &entity, None, 0, None),
            Some("PARACH")
        );
    }

    #[test]
    fn no_parachute_type_no_canopy() {
        let (mut sim, mut rules, id) = fixture();
        rules.general.parachute_shp = None;
        assert_eq!(
            attach_parachute_anim(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.lighting_sources,
                &mut sim.projectiles,
                &sim.houses,
                &mut sim.map.resolved_terrain,
                &sim.map.shared_cell_dummy,
                &mut sim.map.overlay_grid,
                &mut sim.map.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                &rules,
                id
            ),
            None
        );
        crate::sim::world::Simulation::wind_down_parachute_anim(&mut sim.substrate, id);
        assert_eq!(sim.substrate.anims.iter().count(), 0);
    }

    /// The production attachment and wind-down honor the per-game switch, even
    /// when a caller supplies an extension name directly on GeneralRules.
    #[test]
    fn vehicle_parachute_selection_and_landing_respect_the_switch() {
        let (mut sim, mut rules, id) = fixture_with_vehicle_parachute();
        assert!(rules.npatch(), "the fixture's key turns NPatch on");
        rules.general.vehicle_parachute = Some("VEHCHUTE".to_string());
        let anim_id = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .expect("canopy");
        assert_eq!(
            sim.interner.resolve(sim.anim(anim_id).unwrap().type_id()),
            "VEHCHUTE"
        );
        crate::sim::world::Simulation::wind_down_parachute_anim(&mut sim.substrate, id);
        assert_eq!(sim.anim(anim_id).unwrap().runtime().loop_remaining, 0);

        // Infantry keeps Parachute next to the vehicle's custom canopy;
        // an unset vehicle pointer falls back to it (NPSE C2FA75/C2F939).
        let infantry = sim.substrate.allocate_stable_id();
        sim.substrate.entities.insert(
            crate::sim::game_entity::GameEntity::test_default_of_category(
                infantry,
                "E1",
                "Americans",
                12,
                10,
                crate::map::entities::EntityCategory::Infantry,
            ),
        );
        sim.substrate
            .entities
            .status_mut_for_test(infantry)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        let anim_id = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            infantry,
        )
        .expect("canopy");
        assert_eq!(
            sim.interner.resolve(sim.anim(anim_id).unwrap().type_id()),
            "PARACH"
        );

        // Without the key the vehicle falls back to `Parachute=`.
        rules.general.vehicle_parachute = None;
        let vehicle_id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert(crate::sim::game_entity::GameEntity::test_default(
                vehicle_id,
                "E1",
                "Americans",
                14,
                10,
            ));
        sim.substrate
            .entities
            .status_mut_for_test(vehicle_id)
            .unwrap()
            .lifecycle_mut_for_test()
            .set_in_limbo_for_test(false);
        let fallback = attach_parachute_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &sim.houses,
            &mut sim.map.resolved_terrain,
            &sim.map.shared_cell_dummy,
            &mut sim.map.overlay_grid,
            &mut sim.map.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            vehicle_id,
        )
        .expect("canopy");
        assert_eq!(
            sim.interner.resolve(sim.anim(fallback).unwrap().type_id()),
            "PARACH"
        );
    }
}
