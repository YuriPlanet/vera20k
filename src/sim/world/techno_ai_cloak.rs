//! Stock Techno cloak producer after the Techno AI's managers and healing.

use crate::map::entities::EntityCategory;
use crate::rules::object_type::Ability;
use crate::rules::ruleset::RuleSet;
use crate::sim::cloak_disguise::BuildingFadeEdge;
use crate::sim::combat::TargetKind;
use crate::sim::combat::veterancy::{has_weapon_ability, rank_from_u16};
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::util::direction::DIRECTION_DELTAS;

use super::{FrameEffects, Simulation, UninitContext};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::bomb::BombList;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::in_range::techno_can_fire_at_target_with_world;
use crate::sim::combat::phobos_multiweapon::WeaponSelectionWorld;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::construct_natural_particle_system;
use crate::sim::particles::spawn::delete_natural_particle_system;
use crate::sim::power_system::PowerStates;
use crate::sim::production::production_spawn::is_weapons_factory;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::lifecycle::LifecycleOutput;
use crate::sim::world::lifecycle::shared_owned_by_current_house;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::world_commands::object_deselect;

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct SensorCloakReevaluation {
    pub(crate) cloak_transitioned: bool,
    pub(crate) reassigned_targeters: Vec<u64>,
}

/// `HasStealthAbility`: the live `+0x3D2` byte; Phobos'
/// `TechnoClass_IsReadyToCloak_Wrapper` / `ShouldNotCloak_Wrapper` OR the
/// active effects' `Cloakable` into it, with Wasm module `Cloakable`
/// modifiers composed on (`ext_modules::modifiers`).
fn has_stealth_ability(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {
    entity.cloak_ability_active(crate::sim::cloak_disguise::type_seeds_stealth(
        entity.category(),
        object,
        ares,
    )) || entity.effect_cloakable()
}

/// `FootClass::IsCloakable @ 0x004DBDA0` (vtable +0x288) while Ares plays:
/// HasStealthAbility unless a `CloakStop=` type is moving, which
/// FootClass_IsCloakable_CloakStop (Ares.dll 10048250) asks ILocomotion+10,
/// not stock +80. `None` for a Foot without a locomotor, an invalid native
/// state.
pub(crate) fn ares_foot_is_cloakable(
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> Option<bool> {
    Some(
        has_stealth_ability(entity, object, ares)
            && !(object.cloak_stop && crate::sim::movement::motion_query::is_moving(entity)?),
    )
}

fn stock_cloak_tick_facts(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &Houses,
    bombs: Option<&BombList>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> Option<crate::sim::cloak_disguise::CloakTickFacts> {
    let (slot, entity) = entities.get_in_hot_slot(id)?;
    // Foot vtables (Unit7F5C70, Infantry7EB058, Aircraft7E22A4) all
    // dispatch +410 to CloakingTick6FB740; the Building's +410 (454DB0) asks
    // CanAutoCloak and ShouldUncloak through its own +2A0/+2A4 overrides.
    if !matches!(
        entity.category(),
        EntityCategory::Unit
            | EntityCategory::Infantry
            | EntityCategory::Aircraft
            | EntityCategory::Structure
    ) || entities.cloak(id).is_none()
    {
        return None;
    }
    let is_building = entity.category().is_structure();
    let object = interner.object_type(entity.type_ref(), rules)?;
    let rank_cloak = has_weapon_ability(entity.veterancy.rank_kind(), object, Ability::Cloak);
    let intrinsic_cloak = has_stealth_ability(entity, object, rules.ares());
    let status = entities.status_at(slot);
    // vt+0x1D4 / vt+0x1D8 (`0x0070C5B0` / `0x0070C5C0`, reading
    // `TechnoClass+0x270`/`+0x271`): a Chrono teleport or a Temporal warp.
    let chrono_active = status.is_warped_out() || entity.is_warping_in();
    // `FootClass::IsCloakable @ 0x004DBDA0` (vtable +0x288) =
    // `HasStealthAbility() && !(CloakStop(+0xC93) && locomotor->Is_Moving_Now())`,
    // the locomotor's ILocomotion+0x80 at `0x004DBDDD`, asked only under
    // CloakStop.
    // The Building's +288 (`0x0070C5A0`) is the raw +3D2 byte alone.
    let is_cloakable = if rules.ares() {
        if is_building {
            intrinsic_cloak
        } else {
            ares_foot_is_cloakable(entity, object, rules.ares())?
        }
    } else {
        intrinsic_cloak
            && !(object.cloak_stop
                && !is_building
                && crate::sim::movement::motion_query::is_moving_now(
                    entity,
                    entities.body_facing_at(slot),
                    crate::sim::movement::SpeedRules::new(rules, interner, houses),
                    session.binary_frame(),
                ))
    };

    // The gate the state-0 head of `CloakingTick @ 0x006FB757..0x006FB7F7`
    // actually applies, read from the disassembly:
    //   IsCloakable(+0x288) && !vt+0x37C && !vt+0x380 && !vt+0x1D4 && !vt+0x1D8,
    //   or, failing that, the current rank's CLOAK ability.
    //
    // CORRECTION: VERA used to put "holds an attack target" in this head gate.
    // Native has no such term here — the target test lives in `CanAutoCloak`
    // step 4 below, as `Target(+0x2B4) != 0 && CanFireAtTarget(vt+0x3AC)`.
    // vt+0x37C is `IsUnderEMP` (`GameEntity::is_under_emp`: EMP, or a
    // Unit's running `DeathFrames=` counter), and
    // vt+0x1D4/+0x1D8 are the chrono warp-in/warp-out flags.
    //
    // Original active-YR producer reachability remains unproven: the
    // dormant TS EMPulse body alone does not establish an original scenario
    // caller. Ares's Bullet hook is a separate, established producer.
    // Firestorm 2.0 `Cloaking_AI` 0x0062EFA0 (`0x0062EFC7`) and vt+0x240
    // `0x0062F4A0` (`0x0062F523`) ask Is_Immobilized here, which also holds
    // a webbed infantryman (`0x004D5B10`).
    let emp_active = entity.is_immobilized(
        session.binary_frame() as i32,
        entities.unit_death_counter_at(slot),
    );
    let paralyzed = entities
        .parasite_at(slot)
        .is_paralyzed(session.binary_frame());
    // Ares ShouldNotCloak10043A40 applies the same blockers to rank cloak
    // and raw ability, and rejects parachutes and deactivated self-cloakers.
    let active_cloak = if rules.ares() {
        // ShouldNotCloak10043A97 falls back to the generator-cell test at
        //10043B04 when driverless; it does not reject generator cloak.
        (is_cloakable || rank_cloak)
            && !status.is_offline()
            && !entity.driver_killed()
            && ares_self_cloak_condition_holds(
                entities,
                interner,
                power_states,
                session.binary_frame(),
                id,
                object,
                rules,
            )
    } else {
        is_cloakable || intrinsic_cloak || rank_cloak
    };
    // CloakDisallowed10043A40 also refuses while the SonarTimer runs.
    let sonar_active = rules.ares()
        && entity.seldom.ares.sonar_timer.start_frame() != -1
        && entity
            .seldom
            .ares
            .sonar_timer
            .remaining(session.binary_frame() as i32)
            > 0;
    let ares_admission = !rules.ares()
        || (object.cloak_allowed()
            && entity.parachute_animation().is_none()
            && !emp_active
            && !paralyzed
            && !chrono_active
            && !sonar_active);
    let state_zero_head_allows = if rules.ares() {
        ares_admission && active_cloak
    } else {
        is_cloakable && !emp_active && !paralyzed && !chrono_active || rank_cloak
    };

    // CloakingTick's pre-CanAuto destination exclusion is Contact_With_Whom(0)
    // resolving to a WeaponsFactory building (naval-yard repair contact), not
    // an arbitrary movement destination.
    let destination_is_weapons_factory = entity
        .seldom
        .radio_contacts
        .slot(0)
        .is_some_and(|contact| is_weapons_factory(entities, interner, contact, rules));
    let current_frame = session.binary_frame() as i32;
    let cloak_state = entities.cloak(id).map_or(0, |cloak| cloak.state());
    let cloak_progress = entities.cloak(id).map_or(0, |cloak| cloak.depth());

    // `CellClass::IsVisibleToHouse @ 0x004870B0` is the CloakedByHouses bit,
    // NOT cell visibility — see `FogState::is_cloaked_by_house`. It is only
    // ever set by a `CloakGenerator=yes` building's field, and stock YR has
    // none, so this reads false in every ordinary skirmish. VERA previously
    // substituted `fog.is_cell_visible(owner, ...)` here, which is true for an
    // owner standing on its own cell — inverting both gates below.
    let cloaked_by_own_house = !fog.cloaked_by_houses().is_empty()
        && super::lifecycle::object_get_coords_cell(entity)
            .is_some_and(|(x, y)| owner_cloak_field_bit(fog, houses, entity.owner(), x, y));
    // Ares CloakDisallowed10043A40's passive arm: a generator ignores an
    // object above `[General]CloakHeight` (HoverHeight when unset). This
    // replaces stock CanAutoCloak's `GetHeight() < 1` gate below.
    let cloaked_by_own_house = if rules.ares() {
        cloaked_by_own_house
            && crate::sim::movement::air_movement::current_fly_height(
                entity,
                status.on_bridge(),
                terrain,
            ) <= rules
                .ares_cloak_power()
                .cloak_height(rules.general.hover_height)
    } else {
        cloaked_by_own_house
    };

    // TechnoClass::CanAutoCloak @006FBDC0 reads raw Techno+3D2:
    // the type seed and permanent crate grant share this capability owner.
    // Native also ORs raw +0x3D2 independently of vt+0x288: CloakStop can
    // suppress the moving Foot virtual without removing its retained ability.
    //
    // Phobos: a weapon with `DecloakToFire=no` keeps its firer in sight neither
    // while it reloads (`0x006FCFE0`) nor while its target is in range
    // (`0x006F7792`). The reload gate reads `CanCloakDuringRearm`, which
    // `rearm_after_fire` records from the weapon that fired; the range gate
    // asks the weapon selected against the current target at the live Gattling
    // stage, as `CanFireAt6F77B0` does.
    let target = entities.attack_target_of(id);
    let selection_world = bombs.map(|bombs| WeaponSelectionWorld {
        houses,
        bombs,
        occupancy: Some(occupancy),
    });
    let fires_cloaked = || {
        use crate::sim::combat::combat_weapon;
        rules.phobos()
            && crate::sim::combat::phobos_multiweapon::select_weapon_against_with_world(
                rules,
                entity,
                object,
                &combat_weapon::attacker_facts_with_gattling_stage(
                    entity,
                    entities.mission_at(slot),
                    object,
                    entities.gattling_at(slot).stage(),
                ),
                target.as_ref(),
                entities,
                terrain_objects,
                overlays,
                session.binary_frame(),
                interner,
                terrain,
                Some(alliances),
                selection_world.as_ref(),
            )
            .and_then(|(index, _)| {
                combat_weapon::get_weapon_against(
                    entity, object, index, entities, rules, interner, target,
                )
            })
            .is_some_and(|weapon| !weapon.decloak_to_fire)
    };
    let can_auto_cloak = ares_admission && (active_cloak || cloaked_by_own_house)
        // 2. already fully cloaked.
        && cloak_state != 2
        // 3. ROF rearm countdown at +0x2EC/+0x2F4. Preserve native lazy order:
        // it rejects before the retained-target weapon/range query.
        // Ares CloakAllowed10043990 asks recloak before weapon rearm.
        && (!rules.ares()
            || entities
                .cloak(id)
                .is_some_and(|cloak| cloak.recloak_delay().expired(current_frame)))
        && (entities
            .rearm_timer(id)
            .is_none_or(|timer| timer.timer().expired(current_frame))
            || (rules.phobos() && entity.can_cloak_during_rearm()))
        // 4. `Target(+0x2B4) != 0 && CanFireAtTarget(vt+0x3AC)`.
        //    6FBEF4..6FBF01 calls the canonical selected-weapon/InRange owner
        //    (6F7780), not GetFireError. An ordinary Attack retains a distant
        //    target and must still permit cloak entry.
        //    Consumed original controls: tools/spatial_oracle/cloak_target_gate.
        && (!target.is_some_and(|target| {
            techno_can_fire_at_target_with_world(
                occupancy,
                entities,
                interner,
                terrain_objects,
                alliances,
                terrain,
                overlays,
                session.binary_frame(),
                id,
                target,
                rules,
                registry,
                selection_world.as_ref(),
            )
        }) || fires_cloaked())
        // CanAutoCloak @006FBDC0 (6FBF0A..6FBF1C) exempts Buildings (WhatAmI
        // 6) from this progress gate; the three Foot categories use it.
        && (is_building || cloak_progress == 0)
        // 6. CloakDelay countdown at +0x240/+0x248, after the range query.
        && entities
            .cloak(id)
            .is_some_and(|cloak| cloak.recloak_delay().expired(current_frame))
        // 7. `+0x2B0 && Foot && +0x6AD` (`0x006FBF57..0x006FBF7D`): an
        //    object a Magnetron holds aloft (`sim::locomotor_lift`). This
        //    producer admits Foot categories only, so the Foot test holds.
        && !(entity.lift().source().is_some() && entity.lift().swap_active())
        // 8. `GetHeight() < 1`. Ares CloakAllowed10043990 has no height
        //    gate; the passive arm above applies CloakHeight instead.
        && (rules.ares()
            || crate::sim::movement::air_movement::current_fly_height(
                entity,
                status.on_bridge(),
                terrain,
            ) < 1)
        // `IsReadyToCloak_Wrapper`: a ready object still refuses while any
        // active effect forces a decloak.
        && !entity.effect_force_decloak()
        // A scanner at the foundation blocks both ordinary cloak and field entry.
        && (!is_building
            || !enemy_sensor_by_foundation(occupancy, entities, interner, terrain, id, rules));

    // `TechnoClass::ShouldUncloak @ 0x006FBC90`:
    //   if ((IsCloakable() || +0x3D2) && !EMP && !vt+0x380 && !WarpIn && !WarpOut)
    //       return 0;
    //   if (rank CLOAK) return 0;
    //   return IsVisibleToHouse(myCell, myOwner) ? 0 : 1;
    // The tail therefore returns 1 in stock YR, so the predicate reduces to
    // "the object can no longer sustain its cloak" — EMP, paralysis, chrono
    // warp, or a lost stealth ability. Neither this body
    // nor CloakingTick's head reads the Unit deployment flags.
    // The `|| +0x3D2` disjunct is the raw stealth byte;
    // Type seed and crate grant both survive moving with CloakStop.
    let should_uncloak = if rules.ares() {
        !ares_admission || !(active_cloak || cloaked_by_own_house)
    } else {
        if ((is_cloakable || intrinsic_cloak) && !emp_active && !paralyzed && !chrono_active)
            || rank_cloak
        {
            false
        } else {
            !cloaked_by_own_house
        }
    };
    // `ShouldNotBeCloaked_Wrapper`: a passing object still reports
    // should-uncloak while an active effect forces the decloak.
    let should_uncloak = should_uncloak || entity.effect_force_decloak();
    Some(crate::sim::cloak_disguise::CloakTickFacts::new(
        current_frame,
        // CloakingTick6FB7FD..6FB823 applies this contact exclusion before
        // CanAutoCloak in state zero; the sensor callback has no such gate.
        state_zero_head_allows && !destination_is_weapons_factory,
        can_auto_cloak,
        should_uncloak,
        health_strictly_above_condition_red(
            entities.health_at(slot),
            object.strength,
            rules.general.condition_red,
        ),
        object.cloaking_speed,
        rules.general.cloak_delay_frames,
        object.cloaking_stages(rules.general.cloaking_stages),
        object.invisible || (is_building && object.invisible_in_game),
        shared_owned_by_current_house(session, entity),
        is_building,
    ))
}

/// The cell scan `BuildingClass::CanCloak @ 0x00457770` (vt+0x2A0) and
/// `BuildingClass::ShouldUncloak @ 0x004578C0` (vt+0x2A4) share: over the
/// foundation and a one-cell ring around it (X outer, then Y, each from -1
/// to the width or height past the Location's cell, vt+0x1B8), the cell's
/// nearest object (`CellClass::Find_Nearest_Object @ 0x0047C3D0` from
/// (0, 0), ground list) — or, where that is this building, the cell's first
/// infantry (`CellClass::GetInfantry @ 0x0047EC40`, ground list) — of another
/// owner whose type has `Sensors=` (`+0xC9D`). The owner test is a raw
/// inequality, so an ally's sensor counts.
fn enemy_sensor_by_foundation(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::map::resolved_terrain::NativeCellQuery;
    let Some(building) = entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return false;
    };
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let owner = building.owner();
    let (width, height) = crate::sim::ai_base_site::foundation_size(object);
    let (rx, ry) = (building.position.rx() as i16, building.position.ry() as i16);
    let query = NativeCellQuery::canonical(terrain);
    for dx in -1..=width {
        for dy in -1..=height {
            let cell = query.lookup((rx.wrapping_add(dx as i16), ry.wrapping_add(dy as i16)));
            // The shared fallback Cell has no registered object list.
            if matches!(cell, NativeCellIdentity::Dummy) {
                continue;
            }
            let (x, y) = query.coord(cell);
            let (x, y) = (x as u16, y as u16);
            let found =
                match nearest_cell_object(occupancy, entities, (x, y), MovementLayer::Ground, None)
                {
                    Some(nearest) if nearest == id => occupancy.first_category_on_layer(
                        x,
                        y,
                        MovementLayer::Ground,
                        EntityCategory::Infantry,
                        entities,
                    ),
                    found => found,
                };
            let senses = found
                .and_then(|other| entities.get(other))
                .filter(|other| other.owner() != owner)
                .and_then(|other| interner.object_type(other.type_ref(), rules))
                .is_some_and(|other| other.sensors);
            if senses {
                return true;
            }
        }
    }
    false
}

/// `BuildingClass::UpdateCloak @ 0x00454DB0`, the Building's vt+0x410 that
/// TechnoClass::AI_Update reaches at `0x006FA946`, for a building with a cloak
/// ability (a Cloak crate's grant, as no retail building is `Cloakable=`).
/// One fade stage per visit ([`CloakRuntime::step_building_fade`]); then a
/// fully cloaked building with [`enemy_sensor_by_foundation`] or Techno
/// ShouldUncloak starts uncloaking, and an uncloaked one whose CanAutoCloak
/// passes with no such sensor starts cloaking, each with `CloakSound`.
/// Unlike CloakingTick there is no ConditionRed draw and no completion
/// Detach/Scatter. The 1 -> 2 edge deletes the building's
/// `NaturalParticleSystem=` (`+0x30C`) and the 3 -> 0 edge rebuilds it.
///
/// [`CloakRuntime::step_building_fade`]: crate::sim::cloak_disguise::CloakRuntime::step_building_fade
fn tick_building_cloak(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some((edge, state)) = sim
        .substrate
        .entities
        .update_cloak(id, |cloak| (cloak.step_building_fade(), cloak.state()))
    else {
        return;
    };
    // Wasm module `Cloaked` / `Decloaked` at the fade's edges.
    if let Some(edge) = edge {
        let event = ModuleEvent::cloak_edge(id, edge == BuildingFadeEdge::Cloaked);
        sim.raise_module_event(rules, effects, event);
    }
    match edge {
        // 0x00454E7F..0x00454E9E: the system goes through its vt+0x20 with 1.
        Some(BuildingFadeEdge::Cloaked) => {
            delete_natural_particle_system(
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                id,
            );
            sim.apply_call_follow_ups(rules, effects);
        }
        // 0x00454F29..0x00454F6C: with no system and a NaturalParticleLocation=
        // other than the zero coordinate (0x0089C848), Unlimbo's constructor
        // runs again. A type with a system at the zero offset gets it at
        // Unlimbo, loses it here on cloaking and never gets it back.
        // Residual: native does not test Type+0x764 here, and its
        // constructor would dereference a NULL type; VERA builds nothing.
        Some(BuildingFadeEdge::Uncloaked)
            if sim.substrate.entities.get(id).is_some_and(|entity| {
                entity.building.natural_particle_system.system().is_none()
                    && sim
                        .interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.natural_particle_location != glam::IVec3::ZERO)
            }) =>
        {
            construct_natural_particle_system(
                &mut sim.substrate,
                &sim.interner,
                &mut sim.terrain_objects,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.projectiles,
                &sim.map.resolved_terrain,
                &mut sim.alpha_shapes,
                id,
                rules,
            );
        }
        _ => {}
    }
    if !matches!(state, 0 | 2) {
        return;
    }
    let Some(facts) = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        Some(&sim.bombs),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
        registry,
    ) else {
        return;
    };
    let now = facts.current_frame;
    if state == 2 {
        // 0x00455012..0x0045502F: vt+0x2A4, then vt+0x45C(0) (7036C0).
        if !facts.should_uncloak
            && !enemy_sensor_by_foundation(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.interner,
                sim.map.resolved_terrain.as_ref(),
                id,
                rules,
            )
        {
            return;
        }
        let start = sim.substrate.entities.update_cloak(id, |cloak| {
            cloak.start_uncloaking(now, facts.cloaking_speed, facts.cloaking_stages(), false)
        });
        if start.is_some_and(|start| start.play_sound) {
            emit_cloak_transition_sound(
                &sim.substrate,
                &sim.interner,
                &mut sim.sound_events,
                id,
                rules,
                true,
            );
        }
        return;
    }
    if !facts.can_auto_cloak {
        return;
    }
    let start = sim.substrate.entities.update_cloak(id, |cloak| {
        cloak.start_cloaking(now, facts.cloaking_speed, false)
    });
    if start.is_some_and(|start| start.transitioned) {
        start_cloaking_detach(sim, id, rules, effects);
    }
    if start.is_some_and(|start| start.play_sound) {
        emit_cloak_transition_sound(
            &sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            id,
            rules,
            false,
        );
    }
}

/// `CellClass::IsVisibleToHouse @ 0x004870B0` for the object's own owner — the
/// `CloakedByHouses` bit read by `ShouldUncloak @ 0x006FBDA2`, `CanAutoCloak @
/// 0x006FBE90` and the vt+0x420 hook at `0x006F4F46`. Only a
/// `CloakGenerator=yes` building's field expand/contract writes it
/// (`world::cloak_generator`), and no
/// stock YR building carries the key — so this is constantly false in an
/// ordinary skirmish, exactly as in gamemd.
///
/// The bit is the owner's House array index (`HouseClass+0x30`). The AI asks
/// it of every object, so an owner the House array lacks (a test fixture's)
/// answers false rather than tripping the base-reservation lookup's assertion.
fn owner_cloak_field_bit(
    fog: &FogState,
    houses: &Houses,
    owner: InternedId,
    rx: u16,
    ry: u16,
) -> bool {
    houses
        .index_of(owner)
        .and_then(|index| u8::try_from(index).ok())
        .is_some_and(|index| fog.is_cloaked_by_house(index, rx, ry))
}

fn sensor_targeters_in_native_dispatch_order(
    entities: &EntityStore,
    fog: &FogState,
    cloaker_id: u64,
) -> Vec<u64> {
    let Some(cloaker) = entities.get(cloaker_id) else {
        return Vec::new();
    };
    let cloaker_owner = cloaker.owner();

    // TechnoClass+0x420 @ 0x006F4EB0 reverse-scans g_TechnoClass_Array,
    // appends admitted targeters, then reverse-dispatches the saved vector.
    // The two reversals produce forward Techno construction order. VERA's
    // stable object IDs are monotonic construction IDs, so the EntityStore's
    // ordered Techno walk is the same order without copying the native arrays.
    entities
        .iter_sorted()
        .filter_map(|(targeter_id, targeter)| {
            if entities.attack_target_of(targeter_id) != Some(TargetKind::Entity(cloaker_id)) {
                return None;
            }
            (targeter.owner() == cloaker_owner
                || fog.senses_object_for_house(targeter.owner(), cloaker))
            .then_some(targeter_id)
        })
        .collect()
}

/// `TechnoClass` vtable `+0x420 @ 0x006F4EB0`, the callback every sensor
/// deposit runs over the residents of each covered cell (`AddSensorsAt @
/// 0x004DE7B0` and its three siblings), that the object's cell change runs
/// (`TechnoClass::PerCellTail @ 0x006F50FA`), and that the Techno AI runs
/// for an object on the wrong side of its owner's cloak field
/// ([`cloak_field_ai_step`]).
///
/// Both arms read the Cell of the object's GetCoords (vt+0x48,
/// `0x006F4EC0..0x006F4F03`):
/// * `0x006F4F05..0x006F4F3A` — a fully cloaked object (state 2) whose owner
///   is not the player's (`PlayerPtr`, `0x00A83D4C`, which must be set) is
///   deselected (vt+0x150) unless the player holds a sensor count on that
///   cell (`CellClass::SensorCountForHouse @ 0x004870D0`). So a selected
///   enemy submarine drops out of the player's selection when it finishes
///   diving out of the player's sonar, or when that sonar leaves.
/// * `0x006F4F3A..0x006F5085` — the **cloak-field entry hook**: if
///   `CellClass::IsVisibleToHouse(myCell, myOwner)` (the `CloakedByHouses` bit,
///   `0x004870B0`) AND `CanAutoCloak()`, snapshot the admitted targeters,
///   `StartCloaking(0)` (vt+0x460), then re-`Assign_Target` each saved one.
///   It is left for the world caller ([`cloak_field_entry`]).
///
/// Nothing here ever uncloaks, and the second arm is dormant in stock YR
/// because no building sets `CloakGenerator=`.
///
/// **DRIFT corrected here.** VERA gated the second arm on
/// `fog.is_cell_visible(owner, ...)`, which is true for any owner standing on
/// its own revealed cell — so every sensor add/remove touching a cell force-
/// cloaked an eligible unit there and played `CloakSound`. With six stock
/// `SensorsSight=` types re-depositing on every cell they move through, that
/// fired continuously in naval play. The gate is now the real
/// `CloakedByHouses` bit, so the arm is dormant exactly as in gamemd; the
/// structure stays modelled for a mod that does ship a cloak generator.
pub(crate) fn sensor_reevaluate_stock_cloak(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let Some((owner, cell, fully_cloaked)) = entities.get(id).and_then(|entity| {
        Some((
            entity.owner(),
            super::lifecycle::object_get_coords_cell(entity)?,
            entities.cloak(id).is_some_and(|cloak| cloak.state() == 2),
        ))
    }) else {
        return;
    };
    let player = session.current_house();
    if fully_cloaked
        && player.is_some_and(|player| player != owner)
        && !sensor_visible_to_player(&*entities, session, fog, id)
    {
        object_deselect(&mut *entities, &mut *lifecycle_outputs, id);
    }
    // 6F4F46 checks the field before invoking CanAutoCloak and its range query.
    if owner_cloak_field_bit(fog, houses, owner, cell.0, cell.1) {
        call_follow_ups.push(super::CallFollowUp::CloakFieldEntry {
            id,
            registry: registry.is_some(),
        });
    }
}

/// The cloak-field entry hook of the sensor callback `0x006F4EB0`
/// (`0x006F4F3A..0x006F5085`), which [`sensor_reevaluate_stock_cloak`] leaves
/// for its world caller ([`CallFollowUp::CloakFieldEntry`](super::CallFollowUp)):
/// with the `CloakedByHouses` bit on the object's cell and `CanAutoCloak()`,
/// snapshot the admitted targeters, `StartCloaking(0)` (vt+0x460), then
/// re-`Assign_Target` each saved one.
///
/// Sim-scale deviation (notes wait for the world caller): each resident's
/// entry applies when the call that walked its cell returns to its first
/// world caller, not between the walk's cells: after the sensor walk, and
/// for an Ares sensor array that DisableStuff updates at its head (hook
/// `0x004524A3`, [`set_building_stuff_enabled`]) after the rest of
/// DisableStuff (`0x00452480`: its light, gap and anim writes). A caller that
/// walks twice (a remove, then an add) applies the first walk's entries
/// before the second, except the PerCell refresh
/// ([`crate::sim::sensor_lifecycle::refresh_unit_sensor_at_per_cell`],
/// `0x004D8611`) and the airborne Jumpjet cell-change refresh
/// ([`crate::sim::sensor_lifecycle::refresh_airborne_sensor_at_cell_change`]),
/// whose remove walk's entries apply after their add walk. An entry reads its own
/// object, its cell's bit and counts and its targeters. Dormant in stock
/// YR: only a `CloakGenerator=` building writes the `CloakedByHouses`
/// plane (`world::cloak_generator`), and no stock building sets it.
///
/// [`set_building_stuff_enabled`]: crate::sim::building_art_admission::set_building_stuff_enabled
pub(super) fn cloak_field_entry(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> SensorCloakReevaluation {
    let Some((owner, cell)) = sim.substrate.entities.get(id).and_then(|entity| {
        Some((
            entity.owner(),
            super::lifecycle::object_get_coords_cell(entity)?,
        ))
    }) else {
        return SensorCloakReevaluation::default();
    };
    if !owner_cloak_field_bit(&sim.fog, &sim.houses, owner, cell.0, cell.1) {
        return SensorCloakReevaluation::default();
    }
    // Allocate the cloak state of an ordinary unit only once a field reaches it.
    let frame = sim.session.binary_frame() as i32;
    sim.substrate.entities.install_cloak_state(id, frame, false);
    let Some(facts) = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        Some(&sim.bombs),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
        registry,
    ) else {
        return SensorCloakReevaluation::default();
    };
    if !facts.can_auto_cloak {
        return SensorCloakReevaluation::default();
    }
    // Snapshot before StartCloaking, its positional sound, or any targeter
    // mutation. This is the DynamicVector transaction in 0x006F4EB0.
    let reassigned_targeters =
        sensor_targeters_in_native_dispatch_order(&sim.substrate.entities, &sim.fog, id);
    let start = sim.substrate.entities.update_cloak(id, |cloak| {
        // Virtual `StartCloaking +0x460 @ 0x00703770` from the active
        // sensor-count resident callback `0x006F4EB0`, argument zero.
        cloak.start_cloaking(facts.current_frame, facts.cloaking_speed, false)
    });
    if start.is_some_and(|start| start.transitioned) {
        start_cloaking_detach(sim, id, rules, &mut FrameEffects::default());
    }
    if start.is_some_and(|start| start.play_sound) {
        emit_cloak_transition_sound(
            &sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            id,
            rules,
            false,
        );
    }
    for &targeter_id in &reassigned_targeters {
        let _ = sim.assign_target_represented(
            targeter_id,
            Some(TargetKind::Entity(id)),
            rules,
            &mut FrameEffects::default(),
        );
    }
    SensorCloakReevaluation {
        cloak_transitioned: start.is_some_and(|start| start.transitioned),
        reassigned_targeters,
    }
}

/// `TechnoClass::IsSensorVisibleToPlayer @ 0x0070D420` (vt+0x328): the
/// player's house (`PlayerPtr`, `0x00A83D4C`) holds a sensor count
/// (`CellClass::SensorCountForHouse @ 0x004870D0`) on the Cell of the
/// object's GetCoords (vt+0x48). False without a player house.
pub(crate) fn sensor_visible_to_player(
    entities: &EntityStore,
    session: &ScenarioSession,
    fog: &FogState,
    id: u64,
) -> bool {
    let Some(player) = session.current_house() else {
        return false;
    };
    entities
        .get(id)
        .and_then(super::lifecycle::object_get_coords_cell)
        .is_some_and(|(rx, ry)| fog.has_sensor_for_house(player, rx, ry))
}

/// `TechnoClass::AI_Update @ 0x006FA95B..0x006FA9D2`, after the spawn
/// manager: an uncloaked object (state 0) inside its owner's cloak field, or
/// a fully cloaked one (state 2) outside it, runs the sensor callback
/// ([`sensor_reevaluate_stock_cloak`]). Both read the `CloakedByHouses` bit
/// (`0x004870B0`) of the Cell of the object's GetCoords for its owner.
///
/// No retail building raises a cloak field, so in skirmish this is every
/// fully cloaked object on every AI visit: its sensor callback deselects it
/// unless the player owns it or senses its cell.
pub(super) fn cloak_field_ai_step(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    houses: &Houses,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    // With stock rules a unit without cloak state never needs a cell lookup.
    let state = match entities.cloak(id) {
        Some(cloak) => cloak.state(),
        None if fog.cloaked_by_houses().is_empty() => return,
        None => 0,
    };
    let Some(cell) = super::lifecycle::object_get_coords_cell(entity) else {
        return;
    };
    let in_field = || owner_cloak_field_bit(fog, houses, entity.owner(), cell.0, cell.1);
    if (state == 0 && in_field()) || (state == 2 && !in_field()) {
        sensor_reevaluate_stock_cloak(
            entities,
            call_follow_ups,
            session,
            fog,
            lifecycle_outputs,
            houses,
            id,
            registry,
        );
    }
}

/// The world half of `TechnoClass::StartCloaking @ 0x00703770`, after
/// [`CloakRuntime::start_cloaking`](crate::sim::cloak_disguise::CloakRuntime)
/// accepted the transition:
/// * `Detach_All(false)` (vtable `+0xDC`, [`Simulation::detach_all`]), which
///   native runs before its state writes;
/// * `0x00703819..0x0070383C`: a selected object whose owner is not the
///   player's (`PlayerPtr`) is deselected (vt+0x150). The player's sensors
///   do not keep this one, unlike Detach_All's.
///
/// Detach_All(false)'s announcement reaches `TechnoClass::PointerExpired @
/// 0x007077C0` on every registered object with control 0. It is the SAME
/// native body the UnInit broadcast runs, only with a different control
/// value. A miniature copy would have cleared the receiver's Target and
/// nothing else — no `RandomRanged(4, 8)` re-arm of the `+0x180/+0x188`
/// targeting timer, no NavCom/cargo/manager slot clears, and none of it for
/// the non-targeters `Detach_All` also visits.
///
/// The clause that matters most for cloak: the receiver's `Target(+0x2B4)` is
/// cleared through `Assign_Target(NULL)` unless
///
/// * `allowClear` was cancelled — the receiver's OWN house holds a sensor count
///   on the expiring object's cell (`0x00707994 CALL 0x004870D0`); or
/// * the expiring object has the same owner (`expired->vt+0x3C == my +0x21C`,
///   `0x007079B7..0x007079CB`).
///
/// `FootClass::PointerExpired @ 0x004D9960` then recomputes the SAME Boolean
/// from its own `0x004D9A57 CALL 0x004870D0` and gates the `+0x5A0`/`+0x5A4`
/// NavCom pair on it, so the sensing house keeps its destination too. Together
/// those mean a destroyer whose house covers the diving submarine keeps both
/// firing at it and closing on it, while everyone else loses target and chase
/// the instant the dive begins. Before this landed, VERA kept every attacker
/// locked on until the next passive-scan cadence (~28 frames) re-evaluated.
///
/// `RadioClass::PointerExpired @ 0x0065AAC0` is the counter-example: its slot
/// clear is control-1 only (`0065aaf0 TEST BL,BL / JZ`), so the announcement
/// breaks no radio contact. Only the Foot prelude's OVER_OUT to a contact 0
/// the owner is not allied with does; the diving sub keeps its naval-yard
/// repair and transport links.
///
/// Running this after `CloakRuntime` has written the new state instead of
/// before it is output-equivalent: Detach_All reads the cloaker's cell, its
/// owner, its contacts' owners, the player's sensors and each receiver's
/// house — never the cloak state.
/// `Detach_All(false)` while `TechnoExt::IsDetachingForCloak` holds: Phobos
/// `AnimClass_Detach_Cloak` skips an attached anim whose type sets
/// `DetachOnCloak=no`.
fn detach_all_for_cloak(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let mut exempt = Vec::new();
    if rules.phobos() {
        for anim_id in sim.substrate.anims.attached_anim_ids(id) {
            let keep = sim.substrate.anims.get(anim_id).is_some_and(|anim| {
                let name = sim.interner.resolve(anim.type_id());
                rules
                    .art()
                    .anim_runtime_config(name)
                    .is_some_and(|config| !config.phobos_detach_on_cloak)
            });
            if keep {
                if let Some(anim) = sim.substrate.anims.get_mut(anim_id) {
                    anim.cloak_detach_exempt = true;
                    exempt.push(anim_id);
                }
            }
        }
    }
    sim.detach_all(id, false, UninitContext::new(rules).with_effects(effects));
    for anim_id in exempt {
        if let Some(anim) = sim.substrate.anims.get_mut(anim_id) {
            anim.cloak_detach_exempt = false;
        }
    }
}

#[cfg(test)]
pub(crate) fn detach_all_for_cloak_for_test(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    detach_all_for_cloak(sim, id, rules, effects);
}

fn start_cloaking_detach(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    detach_all_for_cloak(sim, id, rules, effects);
    let player = sim.session.current_house();
    if sim
        .substrate
        .entities
        .get(id)
        .is_some_and(|entity| player != Some(entity.owner()))
    {
        object_deselect(&mut sim.substrate.entities, &mut sim.lifecycle_outputs, id);
    }
}

/// `FootClass::PerCellProcess @ 0x004D85D0`, the cell-enter (`param_2 == 2`)
/// arm at `0x004D8802..0x004D8829` — the ONLY consumer of `Sensors=`
/// (`TechnoTypeClass+0xC9D`) that is live in stock YR:
///
/// ```text
/// if (CloakState(+0x220) == 2)
///   for dir in 0..8 {
///     n = myCell + g_DirectionOffsets[dir];
///     if (!Is_Cell_In_Playfield(n, 1)) continue;
///     o = CellClass::Find_Nearest_Object(n, coord(0,0), 0);
///     if (o && !o->Owner->Is_Ally_ByObject(this)
///           && (oType->Sensors(+0xC9D) || o->HasWeaponAbility(0xC)))
///     { vt+0xFC(); break; }
///   }
/// ```
///
/// The neighbour's House asks about the mover (`0x004D87E8..0x004D87EF`).
///
/// This is the "drive a Destroyer next to a moving submarine and it surfaces"
/// rule. Note what it is NOT: the stationary case is not covered — a Destroyer
/// parking beside a motionless submerged sub never forces it up; only the sub's
/// own cell entry can. What the Destroyer's `SensorsSight=` deposit does instead
/// is make the sub legal to target (the acquisition gate above) without touching
/// its cloak state.
///
/// One substitution, recorded rather than hidden: `HasWeaponAbility(0xC)` is
/// the SENSORS veteran/elite ability. No stock type lists it
/// (`grep 'Abilities=.*SENSORS' ini/rulesmd.ini` is empty), so only the
/// `Sensors=` type flag is consulted here.
pub(crate) fn uncloak_on_sensor_neighbour_after_cell_entry(
    playfield_bounds: Option<PlayfieldBounds>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(mover) = substrate.entities.get(id) else {
        return false;
    };
    if !substrate
        .entities
        .cloak(id)
        .is_some_and(|cloak| cloak.is_fully_cloaked())
    {
        return false;
    }
    let owner = mover.owner();
    let (rx, ry) = (
        i32::from(mover.position.rx()),
        i32::from(mover.position.ry()),
    );

    let mut triggered = false;
    for (dx, dy) in DIRECTION_DELTAS {
        let (nx, ny) = (rx + dx, ry + dy);
        if nx < 0 || ny < 0 {
            continue;
        }
        let (nx, ny) = (nx as u16, ny as u16);
        // Native passes mode 1 — the height-aware `MapClass::IsCellInPlayfield`
        // seam.
        if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(nx), i32::from(ny)),
            playfield_bounds,
            terrain,
        ) {
            continue;
        }
        let Some(nearest) = nearest_cell_object(
            &substrate.occupancy,
            &substrate.entities,
            (nx, ny),
            MovementLayer::Ground,
            None,
        ) else {
            continue;
        };
        let Some(other) = substrate.entities.get(nearest) else {
            continue;
        };
        if crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            other.owner(),
            owner,
        ) {
            continue;
        }
        let detects = interner
            .object_type(other.type_ref(), rules)
            .is_some_and(|object| object.sensors);
        if !detects {
            continue;
        }
        triggered = true;
        break;
    }
    if !triggered {
        return false;
    }
    let (cloaking_speed, cloaking_stages) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map_or((1, rules.general.cloaking_stages), |object| {
            (
                object.cloaking_speed,
                object.cloaking_stages(rules.general.cloaking_stages),
            )
        });
    let now = binary_frame as i32;
    let surfaced = substrate.entities.update_cloak(id, |cloak| {
        // `FootClass::PerCellProcess @ 0x004D8829` invokes the `+0xFC`
        // `StartUncloaking(0)` wrapper (`0x00703850`) when a fully cloaked
        // mover enters a cell one of whose eight neighbours holds a
        // non-allied `Sensors=yes` object.
        cloak.start_uncloaking(now, cloaking_speed, cloaking_stages, false)
    });
    if surfaced.is_some_and(|result| result.play_sound) {
        emit_cloak_transition_sound(&*substrate, interner, sounds, id, rules, true);
    }
    surfaced.is_some_and(|result| result.transitioned)
}

/// The `CloakSound` of `StartCloaking @ 0x00703770` and `StartUncloaking @
/// 0x007036C0` when their suppression argument is zero: `[AudioVisual]
/// CloakSound=` (`Rules+0x6A0`) through `VocClass::PlayAt @ 0x007509E0` at
/// the object's coordinate. Every cloak transition's sound goes through here.
///
/// Ares replaces the Voc ID both transitions load: StartCloaking hook70380A
/// (10048300) uses the type's CloakSound, else the Rules one; StartUncloaking
/// hook70375B (10048450) uses the type's DecloakSound, else `[AudioVisual]
/// DecloakSound`, else the Rules CloakSound. An explicit none is silence.
pub(crate) fn emit_configured_cloak_sound(
    substrate: &ObjectSubstrate,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    id: u64,
    rules: &RuleSet,
    object: Option<&crate::rules::object_type::ObjectType>,
    decloak: bool,
) {
    let general = rules.general.cloak_sound.as_deref();
    let general = if rules.ares() {
        let fallback = if decloak {
            rules
                .general
                .ares_decloak_sound
                .as_ref()
                .map_or(general, |cue| cue.as_deref())
        } else {
            general
        };
        object
            .and_then(|object| object.cloak_sound_override(decloak))
            .unwrap_or(fallback)
    } else {
        general
    };
    let Some(sound_name) = general else {
        return;
    };
    let Some(position) = substrate.entities.get(id).map(|entity| entity.position) else {
        return;
    };
    sound_events.emit(crate::sim::world::SimSoundEvent::cloak_sound(
        rules.sound_name(sound_name),
        &position,
    ));
}

fn health_strictly_above_condition_red(
    health: crate::sim::combat::Health,
    strength: i32,
    condition_red: f64,
) -> bool {
    health.compare_ratio(strength, condition_red)
        == crate::util::native_x87::MaskedX87Ordering::Greater
}

#[cfg(any(test, feature = "test-support"))]
#[cfg(tests_sim_world_techno)]
#[test]
fn original_health_ratio_corpus_populates_cloak_tick_facts() {
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    for row in crate::sim::health_ratio_fixture::rows() {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=SUB\n[SUB]\nStrength={}\nCloakable=yes\n",
            row.input.strength
        )))
        .unwrap();
        rules.general.condition_red = row.input.red();
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("A");
        let type_ref = sim.interner.intern("SUB");
        let (entity, hot) = GameEntity::new_at_frame_zero_for_test(
            1,
            0,
            0,
            0,
            0,
            owner,
            Health::new(row.input.current),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        sim.substrate.entities.insert_with_hot_for_test(entity, hot);
        sim.substrate
            .entities
            .install_cloak_record(1, crate::sim::cloak_disguise::CloakRuntime::new(0));
        let facts = stock_cloak_tick_facts(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.fog,
            &sim.house_alliances,
            &sim.houses,
            Some(&sim.bombs),
            sim.map.resolved_terrain.as_ref(),
            sim.map.overlay_grid.as_ref(),
            &sim.power_states,
            1,
            &rules,
            None,
        )
        .expect("cloakable unit facts");
        assert_eq!(
            facts.health_above_red, row.output.cloak_above_red,
            "{row:?}"
        );
    }
}

/// Whether [`tick_stock_cloak_producer`] has work for `entity`: the cloak
/// virtual ([`cloak_virtual_ticks`]), or a building's cloak field that still
/// grows or shrinks.
pub(crate) fn cloak_producer_ticks(
    entity: &crate::sim::game_entity::GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {
    cloak_virtual_ticks(entity, cloak, object, ares)
        || (object.cloak_generator && entity.building.gap_generator.cloak_field().animating())
}

/// Whether [`tick_stock_cloak_producer`] calls the cloak virtual for
/// `entity`: it can cloak, by its type, a granted ability, its rank or a
/// Phobos stat, or a transition is still running. Native calls CloakingTick
/// even after a temporary ability disappears, so the clock keeps going until
/// its uncloak transition finishes.
fn cloak_virtual_ticks(
    entity: &crate::sim::game_entity::GameEntity,
    cloak: Option<&crate::sim::cloak_disguise::CloakRuntime>,
    object: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {
    entity.cloak_ability_active(crate::sim::cloak_disguise::type_seeds_stealth(
        entity.category(),
        object,
        ares,
    )) || has_weapon_ability(
        rank_from_u16(entity.veterancy.rank()),
        object,
        Ability::Cloak,
    ) || cloak.is_some_and(|cloak| cloak.state() != 0)
        || entity.effect_cloakable()
}

/// The cloak virtual (vt+0x410): `TechnoClass::CloakingTick @ 0x006FB740`
/// for Foot objects, [`tick_building_cloak`] for a Building;
/// the shared caller runs this after mission/targeting, Bomb, SlaveManager,
/// CaptureManager, IsAlive and healing (Techno6FA941..6FA946), before Spawn.
pub(super) fn tick_stock_cloak_producer(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let category = entity.category();
    if !matches!(
        category,
        EntityCategory::Unit
            | EntityCategory::Infantry
            | EntityCategory::Aircraft
            | EntityCategory::Structure
    ) {
        return;
    }
    let Some(object) = sim.interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if category.is_structure() {
        let field_due = object.cloak_generator && object.cloak_radius_in_cells > 0 && {
            let field = entity.building.gap_generator.cloak_field();
            // Older saves remember the power sample but have no field. Start
            // just the missing sweep without replaying other power effects.
            field.animating()
                || (field.radius == 0
                    && entity.building.building_last_operational.is_operational()
                    && entity.building_art.stuff_enabled())
        };
        if cloak_virtual_ticks(
            entity,
            sim.substrate.entities.cloak(id),
            object,
            rules.ares(),
        ) {
            let frame = sim.session.binary_frame() as i32;
            sim.substrate.entities.install_cloak_state(id, frame, false);
            tick_building_cloak(sim, id, rules, registry, effects);
        }
        if field_due
            && crate::sim::world::cloak_generator::step_cloak_field(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.fog,
                &mut sim.lifecycle_outputs,
                &sim.houses,
                &sim.power_states,
                id,
                rules,
                registry,
                crate::sim::world::cloak_generator::FieldVisit::Tick,
            )
        {
            sim.apply_call_follow_ups(rules, effects);
        }
        return;
    }
    if !cloak_virtual_ticks(
        entity,
        sim.substrate.entities.cloak(id),
        object,
        rules.ares(),
    ) {
        return;
    }

    let frame = sim.session.binary_frame() as i32;
    sim.substrate.entities.install_cloak_state(id, frame, false);

    let Some(facts) = stock_cloak_tick_facts(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.fog,
        &sim.house_alliances,
        &sim.houses,
        Some(&sim.bombs),
        sim.map.resolved_terrain.as_ref(),
        sim.map.overlay_grid.as_ref(),
        &sim.power_states,
        id,
        rules,
        registry,
    ) else {
        return;
    };
    let result = sim
        .substrate
        .entities
        .update_cloak(id, |cloak| cloak.tick(facts, &mut sim.scenario_rng));
    if result.is_some_and(|result| result.began_cloaking) {
        start_cloaking_detach(sim, id, rules, effects);
    }
    // Wasm module `Decloaked` once wholly visible again (`Cloaked` follows
    // the cloak completion's own work below).
    if result.is_some_and(|result| result.completed_uncloak) {
        sim.raise_module_event(rules, effects, ModuleEvent::cloak_edge(id, false));
    }
    if result.is_some_and(|result| result.completed_cloak) {
        // The 1 → 2 completion at `0x006FBA98` snapshots the still-admitted
        // targeters (sensed-or-same-owner), runs `Detach_All(false)` again, then
        // re-`Assign_Target`s each saved one in reverse-of-reverse order. The
        // re-assign is a no-op for the pointer itself — `Assign_Target @
        // 0x006FCDB0` returns early on an unchanged target — but it still clears
        // each receiver's passive-acquire provenance byte `+0x50C` first, which
        // `represented_assign_target_admitted` reproduces.
        let retained =
            sensor_targeters_in_native_dispatch_order(&sim.substrate.entities, &sim.fog, id);
        detach_all_for_cloak(sim, id, rules, effects);
        for targeter_id in retained {
            let _ = sim.assign_target_represented(
                targeter_id,
                Some(TargetKind::Entity(id)),
                rules,
                effects,
            );
        }
        // `0x006FBC0B..0x006FBC32`: both completion paths then make a Unit
        // (WhatAmI()==1, `0x006FBC0B..0x006FBC15`) whose owner is not
        // human-controlled (`HouseClass::IsControlledByHuman @ 0x0050B730`)
        // Scatter(null coordinate, forced, not no-kidding), so a computer's
        // freshly cloaked sub, dolphin or squid drifts off. Infantry and
        // Aircraft that a crate or a map's `Cloakable=` cloaks stay where
        // they are (BuildingClass overrides this slot and never gets here).
        // DORMANT: a Unit carrying a CTF flag (`+0x6CC != -1`, `0x006FBADF`)
        // would call StartUncloaking (vt+0xFC, `0x00703850`) instead of the
        // Detach_All above. Skirmish never attaches a flag; the special-flag
        // trace is in `foot_speed.rs`.
        let owner = sim
            .substrate
            .entities
            .get(id)
            .filter(|entity| entity.category().is_unit())
            .map(|entity| entity.owner());
        if owner.is_some_and(|owner| !owner_is_human(&sim.session, &sim.houses, owner)) {
            sim.scatter(
                id,
                None,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            )
            .unwrap_or_else(|cause| panic!("cloak completion Scatter: {cause}"));
        }
    }
    if result.is_some_and(|result| result.completed_cloak) {
        sim.raise_module_event(rules, effects, ModuleEvent::cloak_edge(id, true));
    }
    if let Some(result) = result.filter(|result| result.play_cloak_sound) {
        // CloakingTick's only sounding transitions are StartCloaking(0) from
        // state 0 and StartUncloaking(0) from state 2.
        emit_cloak_transition_sound(
            &sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            id,
            rules,
            !result.began_cloaking,
        );
    }
}

/// [`emit_configured_cloak_sound`] for a represented object's own type.
fn emit_cloak_transition_sound(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    id: u64,
    rules: &RuleSet,
    decloak: bool,
) {
    let object = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules));
    emit_configured_cloak_sound(substrate, &mut *sounds, id, rules, object, decloak);
}

/// Ares CloakDisallowed10043A40's self-cloak conditions after its driver and
/// Deactivated tests: a `Cloakable.Powered=yes` Building needs IsPowerOnline
/// (vt+0x350, the shared4555D0 adapter) and a `Cloakable.Deployed=yes`
/// Infantry needs IsDeployed (vt+0x554, Infantry5228D0: `Deployer=` and a
/// Doing of 27..30). Otherwise only the generator arm can keep it cloaked.
fn ares_self_cloak_condition_holds(
    entities: &EntityStore,
    interner: &StringInterner,
    power_states: &PowerStates,
    binary_frame: u32,
    id: u64,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    if rules.ares() {
        let Some(entity) = entities.get(id) else {
            return false;
        };
        match entity.category() {
            EntityCategory::Structure if object.cloak_power().cloak_powered() => {
                building_operational_state(
                    entities,
                    interner,
                    power_states,
                    binary_frame,
                    id,
                    rules,
                ) == Some(true)
            }
            EntityCategory::Infantry if object.cloak_power().cloak_deployed() => {
                object.deployer && entity.infantry_deploy_doing()
            }
            _ => true,
        }
    } else {
        true
    }
}

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai_cloak_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_ai_cloak_ares_tests.rs"]
mod ares_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_cloak_range_tests.rs"]
mod range_tests;

#[cfg(all(test, tests_sim_world_techno))]
#[path = "techno_cloak_range_oracle_tests.rs"]
mod range_oracle_tests;
