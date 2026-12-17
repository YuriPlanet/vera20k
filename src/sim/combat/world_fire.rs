//! World-owned synchronous FireAt execution: fire admission, emission and
//! bookkeeping for each firer's own visit. The receivers it reaches stay in
//! `world_receiver`.

use super::world_receiver::{
    ReceiverRun, callbacks_enabled, commit_area_with_dispatch, commit_smudges, fog_enabled_in,
    sound_enabled_in,
};
#[cfg(any(test, feature = "test-support"))]
use super::world_receiver::{commit_projectile_detonations_inline, radiation_enabled};
use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::attach_effect::record_phobos_attach_firing;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::gattling::unit_fire_update_tail;
use crate::sim::combat::parallel_fire::omni_fire_turn;
use crate::sim::combat::parasite::finish_limbo_launch;
use crate::sim::combat::parasite::prepare_limbo_launch;
use crate::sim::deploy::packed_map_cell;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::ext_modules::ModuleEvent;
use crate::sim::ext_modules::module_target_before;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::limpet::limpet_fire_at;
use crate::sim::movement::foot_stop_driver;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_action::infantry_fire_refused_action;
use crate::sim::movement::jumpjet_movement::jumpjet_flight::{STATE_GROUND, STATE_TRANSLATE};
use crate::sim::movement::scatter_target_cell_from;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
#[cfg(all(test, tests_sim_combat_d_z))]
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::ares_prism_shot_damage_add;
use crate::sim::world::commit_fired_wave;
use crate::sim::world::fog_viewers;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::human_player_client_set;
use crate::sim::world::note_disguise_blink_started;
use crate::sim::world::owner_is_human;
use crate::sim::world::reveal_area;
use crate::sim::world::sight_height_grid;
use crate::sim::world::sight_reveal_config;
use crate::sim::world::techno_ai_cloak::emit_configured_cloak_sound;
use crate::sim::world::{FrameEffects, Simulation};

#[path = "aircraft_release.rs"]
mod aircraft_release;

/// FireAt6FF4CC..6FF647 has one exclusive effect ladder. Sonic's earlier
/// Wave creation is independent; these flags select the later alternative.
/// Retail's only `IsRadEruption=` key, on `RadEruptionWeapon`, is `no`, so
/// `RadiationEruption` ([`super::radiation_beam::erupted`]) needs a map or
/// mod that sets it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FireAtEffect {
    None,
    Laser,
    ElectricBolt,
    RadiationBeam,
    RadiationEruption,
    MagneticWave,
}

pub(crate) fn fire_at_effect(weapon: &crate::rules::weapon_type::WeaponType) -> FireAtEffect {
    if weapon.is_laser {
        FireAtEffect::Laser
    } else if weapon.is_electric_bolt {
        FireAtEffect::ElectricBolt
    } else if weapon.is_rad_beam {
        FireAtEffect::RadiationBeam
    } else if weapon.is_rad_eruption {
        FireAtEffect::RadiationEruption
    } else if weapon.is_mag_beam {
        FireAtEffect::MagneticWave
    } else {
        FireAtEffect::None
    }
}

/// How far one fire routine got.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct FireReach {
    /// The GetFireError code the class acted on, when the routine reached
    /// GetFireError at all.
    pub(super) code: Option<fire_error::FireError>,
    /// An infantryman's Stage matched his fire frame (`0x005209AF`): the
    /// routine's tail ([`infantry_fire_tail`]) follows whether the shot fired
    /// or was refused.
    pub(super) infantry_fire_frame: bool,
    /// The hull turn a turretless Unit's FACING refusal asked for
    /// (`0x0073701C`), which its Facing_Update applies first.
    pub(super) hull_destination: Option<u16>,
}

pub(super) fn resolve_attacker_fire(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    snap: &AttackerSnapshot,
    fog_enabled: bool,
    binary_frame: u32,
    has_active_wave: bool,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) -> FireReach {
    let mut reach = FireReach::default();
    if let Some(shot) = admit_attacker_fire(
        world,
        rules,
        snap,
        fog_enabled,
        binary_frame,
        has_active_wave,
        &mut reach,
        out,
        effects,
    ) {
        emit_admitted_fire(
            world,
            rules,
            shot,
            binary_frame,
            out,
            overlay_registry,
            effects,
            true,
        );
    }
    reach
}

/// `TechnoClass::Fire`'s per-shot report (`0x006FF349..0x006FF38F`, every
/// class, buildings included): none for an empty `Report=` (a signed count
/// test) or an `IsGattling=` type, whose report is its stage loop
/// (`combat::gattling`); otherwise `Report[(u16)+0x3C8 % Count]`, the low
/// word of the constructor's Scenario draw picking the item (an unsigned
/// `div`). Native rows: `tools/spatial_oracle/building_gattling.json`
/// (`report_gate`).
pub fn per_shot_report(
    weapon: &crate::rules::weapon_type::WeaponType,
    is_gattling: bool,
    sequence: u16,
) -> Option<&str> {
    let count = weapon.report_count();
    if count <= 0 || is_gattling {
        return None;
    }
    weapon.report_item(usize::from(sequence) % count as usize)
}

fn admit_attacker_fire<'r>(
    world: &mut Simulation,
    rules: &'r RuleSet,
    snap: &AttackerSnapshot,
    fog_enabled: bool,
    binary_frame: u32,
    has_active_wave: bool,
    reach: &mut FireReach,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) -> Option<AdmittedFire<'r>> {
    let sound_enabled = sound_enabled_in(&world.receiver_fixture);
    let delayed_building_slot = match snap.building_shot {
        Some(super::BuildingShot::Delayed { slot, .. }) => Some(slot),
        _ => None,
    };
    let mission_building_weapon = match snap.building_shot {
        Some(super::BuildingShot::Mission { weapon, .. }) => Some(weapon),
        _ => None,
    };
    let obj =
        match world
            .interner
            .object_type_in_category(snap.type_id, snap.category.into(), rules)
        {
            Some(o) => o,
            None => {
                if delayed_building_slot.is_none() {
                    out.remove_attack.push(snap.stable_id);
                }
                return None;
            }
        };

    // Stock Sonic weapons occupy index 0, and native FireAt tests that
    // WeaponType before resolving the target. Preserve that whole-call gate
    // so a stale/missing target cannot retarget or clear the order while the
    // owner's exact Wave link remains live. GetFireError's T37/T46 (the live
    // Wave on either slot) keep the same protection for other layouts.
    if snap.category == EntityCategory::Unit
        && has_active_wave
        && combat_weapon::weapon_for_index(obj, snap.veterancy, 0)
            .and_then(|record| record.weapon(rules))
            .is_some_and(|weapon| weapon.is_sonic)
    {
        return None;
    }

    // Check if target is alive and get its data.
    // For structures, target_coords returns the foundation center instead
    // of the NW corner.
    // For Cell targets (force-fire on terrain), synthesize the data:
    // cell-center coords, "always alive" (hp 1: cells don't despawn), and the
    // attacker's own type as the target type.
    let target_data: Option<(u16, u16, SimFixed, SimFixed, i32, InternedId)> = match snap.target {
        TargetKind::Entity(target_id) => world
            .substrate
            .entities
            .get_with_core(target_id)
            .map(|(t, core)| {
                let (trx, try_, tsx, tsy) = target_coords(t);
                (trx, try_, tsx, tsy, core.health().current(), t.type_ref())
            })
            .or_else(|| {
                // FireAt6FDDAE..6FDDC0 retains the actual Object pointer;
                // Terrain's +48 is Object5F65A0, owned by the shared resolver.
                // Read its actual Terrain type/Health, without a Techno shell.
                let target = world.terrain_objects.objects().get(&target_id)?;
                let (rx, ry, sx, sy) = resolve_target_coords(
                    &snap.target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.map.resolved_terrain.as_ref(),
                )?;
                Some((rx, ry, sx, sy, target.health(), target.type_ref()))
            }),
        TargetKind::Cell(..) => resolve_target_coords(
            &snap.target,
            &world.substrate.entities,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
        )
        .map(|(trx, try_, tsx, tsy)| (trx, try_, tsx, tsy, 1i32, snap.type_id)),
    };

    let (target_rx, target_ry, target_sub_x, target_sub_y, target_type_ref) = match target_data {
        Some((rx, ry, sx, sy, hp, type_ref)) if hp > 0 => (rx, ry, sx, sy, type_ref),
        _ => {
            if delayed_building_slot.is_some() {
                return None;
            }
            // Pointer expiry clears a dead target natively before any fire
            // routine runs; only a kill that skips the broadcast reaches here.
            out.remove_attack.push(snap.stable_id);
            return None;
        }
    };

    // Weapon selection, none of which asks legality (GetFireError below, or
    // the building's own visit, does): a delayed building shot resolves the
    // slot it saved while arming, a building's Mission_Attack shot the weapon
    // its visit requested (the selected index, or an upgrade's fixed 0/1;
    // [`super::BuildingShot::Mission`]), and everything
    // else runs the native selection ladder (`What_Weapon_Should_I_Use`
    // `0x006F3330`). Each index resolves through GetWeapon
    // ([`combat_weapon::resolve_weapon_index`]), so an occupied building fires
    // its firing occupant's weapon (`0x004526F0`).
    // The decision Phase 3 made for this shooter side by side with the
    // others, while it still holds (`parallel_fire::FireAnswers`).
    let (decided, mut prepared_shot) = if delayed_building_slot.is_none()
        && mission_building_weapon.is_none()
        && matches!(
            snap.category,
            EntityCategory::Unit | EntityCategory::Infantry
        ) {
        match world.fire_answers.take_with_prepared(
            &world.substrate.entities,
            snap.stable_id,
            snap.target,
        ) {
            Some((answer, prepared)) => (Some(answer), prepared),
            None => (None, None),
        }
    } else {
        (None, None)
    };
    // Phobos `OmniFire.TurnToTarget=`: Phase 3 aimed a stationary OmniFire
    // shooter at its target; apply that aim before this visit fires.
    if let Some(answer) = decided {
        let binary_frame = world.session.binary_frame();
        if let Some(facing) = answer.jumpjet_facing
            && let Some(locomotor) = world
                .substrate
                .entities
                .get_mut(snap.stable_id)
                .and_then(|entity| entity.locomotor.as_mut())
        {
            locomotor.aim_jumpjet_facing(facing, binary_frame);
        }
        if let Some(facing) = answer.body_facing
            && let Some(body_facing) = world.substrate.entities.body_facing_mut(snap.stable_id)
        {
            body_facing.set(facing, binary_frame);
        }
    }
    let (firer_slot, firer) = world.substrate.entities.get_in_hot_slot(snap.stable_id)?;
    let firer_mission = world.substrate.entities.mission_at(firer_slot);
    let is_garrison = snap.garrison.is_some();
    let infantry_fire = snap.category == EntityCategory::Infantry;
    // Only the infantry arms read the sequences.
    let sequences = if infantry_fire {
        world
            .interner
            .animation_sequence_in_category(snap.type_id, snap.category.into(), rules)
    } else {
        None
    };
    let (mut weapon_index, mut selected) = if let Some(saved_slot) = delayed_building_slot {
        let index = saved_slot.index();
        let selected = combat_weapon::resolve_weapon_index_against(
            rules,
            firer,
            obj,
            index,
            &world.substrate.entities,
            &world.interner,
            Some(snap.target),
        )?;
        (selected.index, Some(selected))
    } else if let Some(weapon) = mission_building_weapon {
        (
            weapon,
            combat_weapon::resolve_weapon_index_against(
                rules,
                firer,
                obj,
                weapon,
                &world.substrate.entities,
                &world.interner,
                Some(snap.target),
            ),
        )
    } else if let Some(answer) = decided {
        // Debug builds choose again, apart from the shared Dummy so that they
        // run as release builds do, and check the choice matches and writes
        // no Dummy word, as Phase 3's did not.
        #[cfg(debug_assertions)]
        {
            let choose = || {
                combat_weapon::select_weapon_against(
                    rules,
                    firer,
                    obj,
                    &combat_weapon::attacker_facts(firer, firer_mission, obj),
                    Some(&snap.target),
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.map.overlay_grid.as_ref(),
                    world.session.binary_frame(),
                    &world.interner,
                    world.map.resolved_terrain.as_ref(),
                    fog_enabled.then_some(&world.house_alliances),
                )
                .map(|(index, _)| index)
            };
            let (index, touched) = match world.map.resolved_terrain.as_ref() {
                Some(terrain) => {
                    let (index, _, touched) = terrain.shared_cell_dummy().detached_touches(choose);
                    (index, touched)
                }
                None => (choose(), false),
            };
            debug_assert_eq!(
                index,
                Some(answer.weapon_index),
                "the weapon Phase 3 chose for {} no longer holds",
                snap.stable_id
            );
            debug_assert!(
                !touched,
                "the weapon choice for {} now writes the Dummy",
                snap.stable_id
            );
        }
        (
            answer.weapon_index,
            combat_weapon::resolve_weapon_index_against(
                rules,
                firer,
                obj,
                answer.weapon_index,
                &world.substrate.entities,
                &world.interner,
                Some(snap.target),
            ),
        )
    } else {
        let select = || {
            combat_weapon::select_weapon_against(
                rules,
                firer,
                obj,
                &combat_weapon::attacker_facts(firer, firer_mission, obj),
                Some(&snap.target),
                &world.substrate.entities,
                &world.terrain_objects,
                world.map.overlay_grid.as_ref(),
                world.session.binary_frame(),
                &world.interner,
                world.map.resolved_terrain.as_ref(),
                fog_enabled.then_some(&world.house_alliances),
            )
        };
        // A latched infantryman goes on only on its weapon's fire frame
        // (below), which reads of the choice only whether it is the primary.
        // On a frame neither slot fires, the choice is skipped when it can
        // neither fail nor stamp the shared Dummy, so the turn ends as it
        // would after it (VERA-only order).
        if infantry_fire
            && firer.mission_leaf.foot_firing_sequence_latch() != 0
            && {
                let prone = firer
                    .infantry
                    .as_ref()
                    .is_some_and(|infantry| infantry.is_prone());
                let stage = world
                    .substrate
                    .entities
                    .stage(snap.stable_id)
                    .map_or(0, |s| s.value());
                stage != infantry_fire_frame(obj, sequences, 0, prone)
                    && stage != infantry_fire_frame(obj, sequences, 1, prone)
            }
            && skips_latched_choice(selection_is_quiet(
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                rules,
                snap.target,
            ))
        {
            // Debug builds make the skipped choice apart from the shared
            // Dummy, and check that it finds a weapon and stamps nothing.
            debug_assert!(
                match world.map.resolved_terrain.as_ref() {
                    Some(terrain) => {
                        let (found, stamped) = terrain
                            .shared_cell_dummy()
                            .detached_stamps(|| select().is_some());
                        found && !stamped
                    }
                    None => select().is_some(),
                },
                "a skipped weapon choice fails or stamps the Dummy"
            );
            return None;
        }
        let Some((index, selected)) = select() else {
            out.remove_attack.push(snap.stable_id);
            return None;
        };
        (index, selected)
    };

    let firing_at_entry = infantry_fire
        && world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|entity| entity.mission_leaf.foot_firing_sequence_latch() != 0);
    if firing_at_entry {
        let (slot, entity) = world.substrate.entities.get_in_hot_slot(snap.stable_id)?;
        let prone = entity
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.is_prone());
        //5206DE skips the first GetFireError.5209AF asks the second only
        // at exact equality, including signed/out-of-range retained stages.
        if world.substrate.entities.stage_at(slot).value()
            != infantry_fire_frame(obj, sequences, weapon_index, prone)
        {
            return None;
        }
        reach.infantry_fire_frame = true;
    }

    // `GetFireError` (vt+0x3C0, `fire_error`) with `SelectWeapon(Target)` and
    // the range check, asked where each class's fire routine asks it:
    // `UnitClass::Fire_At_Target @ 0x00736E3A`, `InfantryClass::
    // Fire_At_Target @ 0x005206F3` (`0x005209DE` on the fire frame) and
    // `AircraftClass::Mission_Attack @ 0x0041832E`. Each routine then acts on
    // the code as below. A building shoots only a FireAt its own visit asked
    // for this frame (`techno_ai::building_missions`): Mission_Attack's FireAt
    // arm, whose GetFireError (`0x0044B00F`) answered OK, or
    // ProcessDelayedFire's expiry, whose GetFireError (`0x00450476`) did;
    // neither is asked again.
    let subject = |world: &Simulation,
                   answer: &mut dyn FnMut(&fire_error_world::FireSubject<'_>)| {
        if let Some(firer) = world.substrate.entities.get(snap.stable_id) {
            answer(&fire_error_world::FireSubject {
                occupancy: &world.substrate.occupancy,
                entities: &world.substrate.entities,
                bombs: &world.bombs,
                voxel_anims: &world.substrate.voxel_anims,
                interner: &world.interner,
                terrain_objects: &world.terrain_objects,
                session: &world.session,
                alliances: &world.house_alliances,
                active_wave_links: &world.active_wave_links,
                houses: &world.houses,
                terrain: world.map.resolved_terrain.as_ref(),
                overlays: world.map.overlay_grid.as_ref(),
                power_states: &world.power_states,
                rules,
                fog: fog_enabled.then(|| world.fog.fire_view(&world.house_alliances)),
                firer,
                obj,
                target: Some(snap.target),
                weapon_index,
            });
        }
    };
    let code = if snap.category == EntityCategory::Structure {
        snap.building_shot?;
        fire_error::FireError::Ok
    } else if let Some(answer) = decided {
        // Debug builds ask again, apart from the shared Dummy, and check the
        // answer matches and writes no Dummy word.
        #[cfg(debug_assertions)]
        {
            let ask = || {
                let mut code = None;
                subject(&*world, &mut |s| code = Some(s.fire_error(true)));
                code
            };
            let (code, touched) = match world.map.resolved_terrain.as_ref() {
                Some(terrain) => {
                    let (code, _, touched) = terrain.shared_cell_dummy().detached_touches(ask);
                    (code, touched)
                }
                None => (ask(), false),
            };
            debug_assert_eq!(
                code,
                Some(answer.code),
                "the fire code Phase 3 found for {} no longer holds",
                snap.stable_id
            );
            debug_assert!(
                !touched,
                "the fire code for {} now writes the Dummy",
                snap.stable_id
            );
        }
        answer.code
    } else {
        let mut code = None;
        subject(&*world, &mut |s| code = Some(s.fire_error(true)));
        code?
    };
    // Firestorm 2.0 `UnitClass::Firing_AI` 0x0064E770 (`0x0064E7C3..
    // 0x0064E870`), after Can_Fire: a vehicle whose selected weapon webs and
    // whose target is an infantryman still freshly webbed drops him
    // (Assign_Target(NULL), vt+0x2F8), takes Guard (vt+0x158) and does not
    // fire this turn; its CANT goes to no case of the switch. Neither Infantry
    // nor Building firing has the test.
    if snap.category == EntityCategory::Unit
        && let Some(web) = selected
            .as_ref()
            .and_then(|selected| selected.warhead.webby())
        && let TargetKind::Entity(target_id) = snap.target
        && world
            .substrate
            .entities
            .get(target_id)
            .is_some_and(|target| target.web_outlasts_quarter(binary_frame as i32, web.duration))
    {
        let _ = world.assign_target_represented(snap.stable_id, None, rules, effects);
        let _ = world.mission_queue_exact(
            snap.stable_id,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
            0,
            world.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        world.fire_answers.note_visit_cross_write();
        return None;
    }
    // DirectionToTarget, a pure read, asked only by the arms below that turn
    // toward the target (VERA-only order, results unchanged).
    let direction = || {
        crate::sim::movement::turret::facing_toward_lepton(
            snap.pos_rx,
            snap.pos_ry,
            snap.sub_x,
            snap.sub_y,
            target_rx,
            target_ry,
            target_sub_x,
            target_sub_y,
        )
    };
    // Wasm module `FireAllowed` (veto) on a shot the class would fire: a
    // refusal answers Rearm, as `DisableWeapons` does (`ext_modules::control`).
    let code = if code == fire_error::FireError::Ok
        && crate::sim::ext_modules::fire_allowed_ask(
            &world.trigger_runtime,
            &world.substrate.entities,
            rules,
            snap.stable_id,
            snap.target,
            weapon_index,
            selected.as_ref().map(|weapon| weapon.weapon_id),
        )
        .is_some_and(|ask| world.decide(rules, ask).refuses())
    {
        fire_error::FireError::Rearm
    } else {
        code
    };
    // Phobos `UnitClass_UpdateFiring_OmniFireTurnToTarget @ 0x00736E6E` runs
    // for this visit even when Phase 3's answer was dropped, so ask it here
    // before the OK/REARM arm fires.
    if snap.category == EntityCategory::Unit
        && matches!(
            code,
            fire_error::FireError::Ok | fire_error::FireError::Rearm
        )
    {
        let turn = world
            .substrate
            .entities
            .get_in_hot_slot(snap.stable_id)
            .and_then(|(slot, firer)| {
                omni_fire_turn(
                    firer,
                    world.substrate.entities.body_facing_at(slot),
                    world.substrate.entities.mission_at(slot),
                    obj,
                    selected.as_ref(),
                    rules,
                    crate::sim::movement::SpeedRules::new(rules, &world.interner, &world.houses),
                    world.session.binary_frame(),
                    code,
                    (target_rx, target_ry, target_sub_x, target_sub_y),
                )
            });
        if let Some((jumpjet, facing)) = turn
            && !rules.fixed_vehicle_for(obj)
        {
            let binary_frame = world.session.binary_frame();
            if jumpjet {
                if let Some(locomotor) = world
                    .substrate
                    .entities
                    .get_mut(snap.stable_id)
                    .and_then(|entity| entity.locomotor.as_mut())
                {
                    locomotor.aim_jumpjet_facing(facing, binary_frame);
                }
            } else if let Some(body_facing) =
                world.substrate.entities.body_facing_mut(snap.stable_id)
            {
                body_facing.set(facing, binary_frame);
            }
        }
    }
    match snap.category {
        // The table at `0x00737148`.
        EntityCategory::Unit => match code {
            // Case 2 (`0x00736F78..0x0073701C`): a turret first sets its aim
            // directly, before Facing_Update and without its +6AF gate.
            // Homing projectiles can reach FACING while that latch is set.
            // A turretless vehicle
            // (`UnitType+0xE11`, which ReadINI sets to !`Turret=` at
            // `0x00747759`) with no NavCom (`+0x5A4`, `0x00736FB6`) whose
            // locomotor's Is_Moving (ILocomotion+0x10, `0x00736FE1`) is false
            // turns its hull toward the target at its own `ROT=` (`0x00737004`)
            // and copies the hull's destination into the turret slot
            // (`0x0073701C`). A pending order is neither.
            fire_error::FireError::Facing => {
                let dir = direction();
                if let Some(firer) = world.substrate.entities.get_mut(snap.stable_id) {
                    // `Turret && !HasTurret` is every `Turret=yes` unit:
                    // ReadINI sets `HasTurret = !Turret` at 0x00747759.
                    if obj.has_turret {
                        // Set_Desired(+3A0)736FAC retains ROT and +6AF. Apply
                        // it now so Facing_Update samples this new arc.
                        if let Some(barrel) = firer.barrel_facing.as_mut() {
                            barrel.set(dir, binary_frame);
                        }
                    } else {
                        let jumpjet_phase = firer
                            .locomotor
                            .as_ref()
                            .and_then(|locomotor| locomotor.jumpjet_runtime())
                            .map(|runtime| runtime.phase());
                        // Phobos `UnitClass_RotationAI_DisallowMoving @
                        // 0x00736B60`: a fixed Vehicle's hull and locomotion
                        // facing stand still. Its turret, handled above, still
                        // aims.
                        if !rules.fixed_vehicle_for(obj)
                            && let Some(phase) = jumpjet_phase
                        {
                            // Native B36's Jumpjet arm writes LocomotionFacing
                            // off Cruising, SecondaryFacing always, and
                            // PrimaryFacing when Grounded.
                            if phase != STATE_TRANSLATE {
                                if let Some(locomotor) = firer.locomotor.as_mut() {
                                    locomotor.aim_jumpjet_facing(dir, binary_frame);
                                }
                                if phase == STATE_GROUND {
                                    reach.hull_destination = Some(dir);
                                }
                                if let Some(barrel) = firer.barrel_facing.as_mut() {
                                    barrel.set(dir, binary_frame);
                                }
                            }
                        } else if firer.navigation.nav_com().is_none()
                            && crate::sim::movement::motion_query::is_moving(firer) != Some(true)
                        {
                            // The ordinary turretless arm writes body and
                            // secondary only while stationary with no
                            // destination (`0x0073701C`).
                            reach.hull_destination = Some(dir);
                            if let Some(barrel) = firer.barrel_facing.as_mut() {
                                barrel.set(dir, binary_frame);
                            }
                        }
                    }
                }
            }
            // Case 5 (`0x00736E7E`).
            fire_error::FireError::Illegal => {
                if heal_weapon_drops_target(
                    &world.substrate.entities,
                    &world.interner,
                    rules,
                    selected.as_ref().map(|selected| selected.weapon),
                    snap.target,
                    EntityCategory::Unit,
                ) {
                    out.remove_attack.push(snap.stable_id);
                }
            }
            // Case 9 (`0x00737023`): surface only in range (`CanFireAt
            // 0x006F77B0`).
            fire_error::FireError::Cloaked => {
                let mut in_range = false;
                subject(&*world, &mut |s| in_range = s.in_range());
                if in_range {
                    uncloak_to_fire(
                        &world.session,
                        &mut world.substrate,
                        &mut world.sound_events,
                        rules,
                        obj,
                        snap.stable_id,
                        sound_enabled,
                    );
                    world.fire_answers.note_visit_cross_write();
                }
            }
            // Case 6: a CANT shot clears a spawner's targets.
            fire_error::FireError::Cant => {
                crate::sim::spawn_manager::clear_all_spawn_targets(
                    world,
                    snap.stable_id,
                    rules,
                    effects,
                );
                world.fire_answers.note_visit_cross_write();
            }
            _ => {}
        },
        EntityCategory::Infantry => {
            if firing_at_entry {
                if code != fire_error::FireError::Ok {
                    world
                        .substrate
                        .entities
                        .get_mut(snap.stable_id)?
                        .mission_leaf
                        .set_foot_firing_sequence(0);
                    infantry_fire_refused_action(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        world.object_placement_scope_depth(),
                        &mut world.substrate,
                        &mut world.interner,
                        &world.terrain_objects,
                        &world.session,
                        &world.debug_tools,
                        &mut world.scenario_rng,
                        &world.fog,
                        &world.house_alliances,
                        &mut world.lifecycle_test_events,
                        &mut world.sound_events,
                        &*world.team_script_vm,
                        &world.houses,
                        world.map.zone_grid.as_ref(),
                        &world.map.path_grid,
                        &world.map.resolved_terrain,
                        &world.map.shared_cell_dummy,
                        world.map.overlay_grid.as_ref(),
                        &world.ares_firestorm,
                        &world.trigger_runtime,
                        snap.stable_id,
                        rules,
                    );
                    world.apply_call_follow_ups(rules, effects);
                }
            } else {
                match code {
                    fire_error::FireError::Illegal => {
                        if heal_weapon_drops_target(
                            &world.substrate.entities,
                            &world.interner,
                            rules,
                            selected.as_ref().map(|selected| selected.weapon),
                            snap.target,
                            EntityCategory::Infantry,
                        ) {
                            out.remove_attack.push(snap.stable_id);
                        }
                    }
                    fire_error::FireError::Cloaked => {
                        // Ares 3.0 InfantryClass_UpdateFiringState_Uncloak
                        // (1005CDD0, hook 0x52070F): as the Unit's case 9,
                        // only in range (`CanFireAt 0x006F77B0`).
                        let mut in_range = !rules.ares();
                        if !in_range {
                            subject(&*world, &mut |s| in_range = s.in_range());
                        }
                        if in_range {
                            uncloak_to_fire(
                                &world.session,
                                &mut world.substrate,
                                &mut world.sound_events,
                                rules,
                                obj,
                                snap.stable_id,
                                sound_enabled,
                            );
                            world.fire_answers.note_visit_cross_write();
                        }
                    }
                    _ => {}
                }
            }
        }
        // A delayed shot is dropped on any refusal (`0x004504D7`); an ordinary
        // one's codes were acted on by Mission_Attack (`0x0044B728`).
        EntityCategory::Structure => {}
        // An aircraft fires only in Mission_Attack's strike states, which act
        // on their codes in `aircraft_release`.
        EntityCategory::Aircraft => {}
    }
    reach.code = Some(code);
    if code != fire_error::FireError::Ok {
        return None;
    }
    if infantry_fire && !firing_at_entry {
        prepared_shot = None;
        let actor = world.substrate.entities.get(snap.stable_id)?;
        let was_prone = actor
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.is_prone());
        let was_deploy_doing = actor.infantry_deploy_doing();
        let had_navcom = actor.navigation.nav_com().is_some();
        let fire_fly =
            obj.jumpjet && crate::sim::movement::infantry_action::uses_jumpjet_locomotor(actor);
        let requested = if fire_fly {
            crate::sim::movement::infantry_action::DO_FIRE_FLY
        } else {
            infantry_fire_action(sequences, weapon_index, was_prone, was_deploy_doing)
        };
        //5208FE may refuse unchanged/noninterruptible/absent actions.520912
        // raises+68D regardless of AL; the retained Doing/Stage still decides
        // when this attempt can discharge.
        // gamemd Infantry::Fire_At_Target52083E..520884 checks retained
        // Doing40/41 before selecting a new ground firing action. FireFly
        // precedes this ladder. The direct restart changes only Stage+F8.
        if !fire_fly
            && actor.airstrike_link().is_some()
            && actor
                .mission_leaf
                .as_infantry()
                .is_some_and(|leaf| matches!(leaf.doing(), 40 | 41))
        {
            world
                .substrate
                .entities
                .set_native_stage_value(snap.stable_id, 0);
        } else {
            let answer = infantry_do_action(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &*world.team_script_vm,
                &world.houses,
                world.map.zone_grid.as_ref(),
                &world.map.path_grid,
                &world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                world.map.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                snap.stable_id,
                requested,
                false,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
            if let Err(cause) = answer {
                log::debug!("infantry {} firing Do_Action: {cause}", snap.stable_id);
            }
        }
        let (actor, body_facing) = world
            .substrate
            .entities
            .get_mut_with_body_facing(snap.stable_id)?;
        actor.mission_leaf.set_foot_firing_sequence(1);
        body_facing.snap(direction(), binary_frame);
        let target_is_navcom = actor.navigation.nav_com() == Some(snap.target.into());
        if target_is_navcom {
            //52093C/520946: shared FootStop4DF0D0 then the concrete+500
            // receiver. That receiver owns any DoAction/Walk Stop callback.
            actor.navigation.stop_moving();
            let answer = foot_stop_driver(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &*world.team_script_vm,
                &world.houses,
                world.map.zone_grid.as_ref(),
                &world.map.path_grid,
                &world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                world.map.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                snap.stable_id,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
            if let Err(cause) = answer {
                log::debug!("infantry {} firing Stop_Driver: {cause}", snap.stable_id);
            }
        }
        let (slot, actor) = world.substrate.entities.get_in_hot_slot(snap.stable_id)?;
        let prone = actor
            .infantry
            .as_ref()
            .is_some_and(|infantry| infantry.is_prone());
        if world.substrate.entities.stage_at(slot).value()
            != infantry_fire_frame(obj, sequences, weapon_index, prone)
        {
            return None;
        }
        reach.infantry_fire_frame = true;
        // Re-check live target/weapon/legality after the firing action and
        // facing snap. When the first FireAnswer held, no stop-driver ran, the
        // infantryman has no NavCom, target/prone/deploy stance are unchanged,
        // and the new sequence is not a death sequence, the decision still holds.
        let target = world.substrate.entities.attack_target_at(slot).target();
        let post_doing = actor
            .mission_leaf
            .as_infantry()
            .map_or(-1, |leaf| leaf.doing());
        let reuse_frame0_ok = decided.is_some()
            && selected.is_some()
            && !target_is_navcom
            && !had_navcom
            && actor.navigation.nav_com().is_none()
            && target == Some(snap.target)
            && prone == was_prone
            && actor.infantry_deploy_doing() == was_deploy_doing
            && !matches!(post_doing, 0xB..=0xF | 0x14 | 0x15 | 0x22..=0x24);
        let code = if reuse_frame0_ok {
            #[cfg(debug_assertions)]
            {
                let check = || {
                    let (idx2, _) = combat_weapon::select_weapon_against(
                        rules,
                        actor,
                        obj,
                        &combat_weapon::attacker_facts(
                            actor,
                            world.substrate.entities.mission_at(slot),
                            obj,
                        ),
                        target.as_ref(),
                        &world.substrate.entities,
                        &world.terrain_objects,
                        world.map.overlay_grid.as_ref(),
                        world.session.binary_frame(),
                        &world.interner,
                        world.map.resolved_terrain.as_ref(),
                        fog_enabled.then_some(&world.house_alliances),
                    )?;
                    let code2 = fire_error_world::FireSubject {
                        occupancy: &world.substrate.occupancy,
                        entities: &world.substrate.entities,
                        bombs: &world.bombs,
                        voxel_anims: &world.substrate.voxel_anims,
                        interner: &world.interner,
                        terrain_objects: &world.terrain_objects,
                        session: &world.session,
                        alliances: &world.house_alliances,
                        active_wave_links: &world.active_wave_links,
                        houses: &world.houses,
                        terrain: world.map.resolved_terrain.as_ref(),
                        overlays: world.map.overlay_grid.as_ref(),
                        power_states: &world.power_states,
                        rules,
                        fog: fog_enabled.then(|| world.fog.fire_view(&world.house_alliances)),
                        firer: actor,
                        obj,
                        target,
                        weapon_index: idx2,
                    }
                    .fire_error(true);
                    Some((idx2, code2))
                };
                let checked = match world.map.resolved_terrain.as_ref() {
                    Some(terrain) => terrain.shared_cell_dummy().detached_touches(check).0,
                    None => check(),
                };
                debug_assert_eq!(
                    checked,
                    Some((weapon_index, fire_error::FireError::Ok)),
                    "frame-0 infantry post-action fire check diverged for {}",
                    snap.stable_id
                );
            }
            fire_error::FireError::Ok
        } else {
            (weapon_index, selected) = combat_weapon::select_weapon_against(
                rules,
                actor,
                obj,
                &combat_weapon::attacker_facts(
                    actor,
                    world.substrate.entities.mission_at(slot),
                    obj,
                ),
                target.as_ref(),
                &world.substrate.entities,
                &world.terrain_objects,
                world.map.overlay_grid.as_ref(),
                world.session.binary_frame(),
                &world.interner,
                world.map.resolved_terrain.as_ref(),
                fog_enabled.then_some(&world.house_alliances),
            )?;
            fire_error_world::FireSubject {
                occupancy: &world.substrate.occupancy,
                entities: &world.substrate.entities,
                bombs: &world.bombs,
                voxel_anims: &world.substrate.voxel_anims,
                interner: &world.interner,
                terrain_objects: &world.terrain_objects,
                session: &world.session,
                alliances: &world.house_alliances,
                active_wave_links: &world.active_wave_links,
                houses: &world.houses,
                terrain: world.map.resolved_terrain.as_ref(),
                overlays: world.map.overlay_grid.as_ref(),
                power_states: &world.power_states,
                rules,
                fog: fog_enabled.then(|| world.fog.fire_view(&world.house_alliances)),
                firer: actor,
                obj,
                target,
                weapon_index,
            }
            .fire_error(true)
        };
        reach.code = Some(code);
        if code != fire_error::FireError::Ok {
            world
                .substrate
                .entities
                .get_mut(snap.stable_id)?
                .mission_leaf
                .set_foot_firing_sequence(0);
            infantry_fire_refused_action(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &*world.team_script_vm,
                &world.houses,
                world.map.zone_grid.as_ref(),
                &world.map.path_grid,
                &world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                world.map.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                snap.stable_id,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
            return None;
        }
    }
    // Keep emission's FLH/heading/prone snapshot in the native post-action
    // window. Other classes retain their existing caller-owned snapshot.
    let firing_snapshot;
    let snap = if infantry_fire {
        let (slot, actor) = world.substrate.entities.get_in_hot_slot(snap.stable_id)?;
        let hot = world.substrate.entities.hot_at(slot);
        firing_snapshot = build_attacker_snapshot(
            actor,
            hot.body_facing(),
            hot.mission(),
            hot.attack_target().target()?,
            snap.garrison,
        );
        &firing_snapshot
    } else {
        snap
    };
    let selected = selected?;
    let (target_coords, target_type_ref) = if infantry_fire {
        match snap.target {
            TargetKind::Entity(id) => {
                let coords = resolve_target_coords(
                    &snap.target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.map.resolved_terrain.as_ref(),
                )?;
                let type_ref = world
                    .substrate
                    .entities
                    .get(id)
                    .map(|target| target.type_ref())
                    .or_else(|| {
                        world
                            .terrain_objects
                            .objects()
                            .get(&id)
                            .map(|target| target.type_ref())
                    })?;
                (coords, type_ref)
            }
            TargetKind::Cell(..) => (
                resolve_target_coords(
                    &snap.target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.map.resolved_terrain.as_ref(),
                )?,
                snap.type_id,
            ),
        }
    } else {
        (
            (target_rx, target_ry, target_sub_x, target_sub_y),
            target_type_ref,
        )
    };

    if let Some(prepared) = prepared_shot {
        world.fire_answers.park_prepared(snap.stable_id, prepared);
    }
    Some(AdmittedFire {
        snap: *snap,
        attacker_override: None,
        obj,
        selected,
        target_coords,
        target_type_ref,
        is_garrison,
    })
}

/// A unit whose turn still reaches the firing update: alive, and not warped
/// out. `UnitClass::AI` returns first on vt+0x1D4, BeingWarpedOut `+0x270`
/// (`0x007362FB..0x0073635A`), which a Temporal chain and the teleport's
/// warp-out both set, and gates the update on IsAlive (`+0x90`,
/// `0x007365BB`), so a crashing Unit's wreck still reaches it at Health 0.
#[inline]
pub(crate) fn unit_reaches_fire_update_entity(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    health: super::Health,
) -> bool {
    entity.category() == EntityCategory::Unit
        && entity.is_ai_alive_with(status, health)
        && !status.is_warped_out()
}

pub(crate) fn unit_reaches_fire_update(entities: &EntityStore, id: u64) -> bool {
    entities.get_with_core(id).is_some_and(|(entity, core)| {
        unit_reaches_fire_update_entity(entity, core.status(), core.health())
    })
}

#[inline]
pub(crate) fn unit_fire_visit_admitted_entity(
    entity: &GameEntity,
    status: crate::sim::entity_store::HotStatus,
    health: super::Health,
) -> bool {
    unit_reaches_fire_update_entity(entity, status, health)
        && !(entity.passenger_role().is_inside_transport()
            && !entity.passenger_role().in_open_transport())
}

/// Whether a Unit's fire visit runs at all: it reaches the firing update
/// ([`unit_reaches_fire_update`]) and is not shut inside a transport; an
/// open-topped transport's rider fires.
pub(crate) fn unit_fire_visit_admitted(entities: &EntityStore, id: u64) -> bool {
    entities.get_with_core(id).is_some_and(|(entity, core)| {
        unit_fire_visit_admitted_entity(entity, core.status(), core.health())
    })
}

/// The rest of an admitted Unit's fire visit after `Fire_At_Target`: the
/// firing update's tail ([`crate::sim::combat::gattling::unit_fire_update_tail`]) while the
/// Unit still reaches it, then Unit7365E8 Facing_Update. `fire_error` is the
/// code `Fire_At_Target` acted on, none without a target; `fire_hull` the
/// hull destination its facing refusal asked for.
fn unit_fire_tail(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut crate::sim::rng::SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    id: u64,
    fire_error: Option<fire_error::FireError>,
    fire_hull: Option<u16>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if unit_reaches_fire_update(&*entities, id) {
        unit_fire_update_tail(
            entities,
            interner,
            session,
            main_rng,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            id,
            fire_error.map_or(
                gattling::UnitFireOutcome::NoTarget,
                gattling::UnitFireOutcome::Code,
            ),
            rules,
            effects,
        );
    }
    if let Some((slot, entity)) = entities.get_in_hot_slot(id) {
        let binary_frame = session.binary_frame();
        let mut facing = UnitFacingUpdate::from_facing_update(
            id,
            crate::sim::movement::turret::facing_update_at_slot(
                slot,
                entity,
                &*entities,
                terrain_objects,
                terrain,
                rules,
                interner,
                binary_frame,
            ),
        );
        if fire_hull.is_some() {
            facing.hull_destination = fire_hull;
        }
        crate::sim::world::unit_post::apply_unit_facing(
            &mut *entities,
            std::slice::from_ref(&facing),
            rules,
            interner,
            binary_frame,
        );
    }
}

/// An Infantryman's fire visit without a TarCom (`0x00520AD2`): the raw
/// firing latch clears.
fn infantry_fire_without_target(entities: &mut EntityStore, id: u64) {
    if let Some(actor) = entities.get_mut_if(id, |actor| {
        actor.mission_leaf.foot_firing_sequence_latch() != 0
    }) {
        actor.mission_leaf.set_foot_firing_sequence(0);
    }
}

/// The whole of a Unit's or an Infantryman's fire visit that cannot fire: a
/// Unit the visit does not admit does nothing, one that holds no target runs
/// its tail ([`unit_fire_tail`]), and an Infantryman without a TarCom clears
/// his latch. Answers true for those. A visit that holds a target, or of
/// another kind, is left untouched and answers false: [`visit_fire`] takes it.
pub(crate) fn visit_without_target(
    entity_store: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    main_rng: &mut crate::sim::rng::SimRng,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    visit: &FireVisit,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let holds_target = |entities: &EntityStore, id: u64| {
        entities
            .attack_target(id)
            .is_some_and(|attack_target| shot_target(attack_target, None).is_some())
    };
    match *visit {
        FireVisit::UnitTarget(id) => {
            if unit_fire_visit_admitted(&*entity_store, id) {
                if holds_target(&*entity_store, id) {
                    return false;
                }
                unit_fire_tail(
                    entity_store,
                    interner,
                    terrain_objects,
                    session,
                    main_rng,
                    fog,
                    alliances,
                    sounds,
                    houses,
                    terrain,
                    super_weapons,
                    id,
                    None,
                    None,
                    rules,
                    effects,
                );
            }
            true
        }
        FireVisit::InfantryTarget(id) => {
            if holds_target(&*entity_store, id) {
                return false;
            }
            infantry_fire_without_target(&mut *entity_store, id);
            true
        }
        FireVisit::Building { .. }
        | FireVisit::Direct { .. }
        | FireVisit::CustomWeapon { .. }
        | FireVisit::AircraftStrike(_) => false,
    }
}

/// `Fire_At_Target`'s ILLEGAL arm (Unit `0x00736E7E`, Infantry `0x00520721`):
/// a healing weapon (`0x006F3970` of the selected slot, Damage + AmbientDamage
/// below zero) keeps only a damaged target of the firer's own class (health
/// ratio below `Rules+0x16F8`, 1.0; a NaN ratio keeps); any other target is
/// dropped. Every other weapon keeps it for `TechnoClass::AI`'s 16-frame
/// check.
pub(crate) fn heal_weapon_drops_target(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    weapon: Option<&WeaponType>,
    target: TargetKind,
    class: EntityCategory,
) -> bool {
    if weapon.is_none_or(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage) >= 0) {
        return false;
    }
    let TargetKind::Entity(id) = target else {
        return true;
    };
    // Ares 3.0 InfantryClass_UpdateFiringState_Heal (1004E420, hook
    // 0x520731) and UnitClass_UpdateFiringState_Heal (1004E6E0, hook
    // 0x736E8E) keep any damaged Techno, of either class.
    let Some((target, core)) = entities
        .get_with_core(id)
        .filter(|(target, _)| rules.ares() || target.category() == class)
    else {
        return true;
    };
    let strength = interner
        .object_type(target.type_ref(), rules)
        .map_or(0, |object| object.strength);
    // The infantry hook's IsDamagedTechno asks `ratio < 1.0`, so 0/0 drops
    // there; the unit hook's `ratio >= 1.0` keeps it, as the stock test does.
    if rules.ares() && class == EntityCategory::Infantry {
        return core.health().compare_ratio(strength, 1.0)
            != crate::util::native_x87::MaskedX87Ordering::Less;
    }
    core.health().is_full(strength)
}

/// StartUncloaking (vt+0x45C) from a building's Mission_Attack CLOAKED arm
/// (`0x0044B284`).
pub(crate) fn start_uncloaking_to_fire(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    rules: &RuleSet,
    id: u64,
) {
    let sound_enabled = sound_enabled_in(receiver_fixture);
    let Some(obj) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    uncloak_to_fire(
        session,
        &mut *substrate,
        &mut *sounds,
        rules,
        obj,
        id,
        sound_enabled,
    );
}

/// `TechnoClass::Uncloak` (vt+0x45C, `0x007036C0`) with its sound, each
/// class's CLOAKED (9) arm.
fn uncloak_to_fire(
    session: &ScenarioSession,
    substrate: &mut ObjectSubstrate,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    obj: &ObjectType,
    id: u64,
    sound_enabled: bool,
) {
    let binary_frame = session.binary_frame();
    // `UnitClass::Fire_At_Target @ 0x00736DF0` case 9 invokes virtual
    // `StartUncloaking +0x45C @ 0x007036C0` after rechecking CanFireAt.
    let start = substrate.update_cloak(id, |cloak| {
        cloak.start_uncloaking(
            binary_frame as i32,
            obj.cloaking_speed,
            obj.cloaking_stages(rules.general.cloaking_stages),
            false,
        )
    });
    if start.is_some_and(|result| result.play_sound) && sound_enabled {
        emit_configured_cloak_sound(substrate, sound_events, id, rules, Some(obj), true);
    }
}

/// Call-local result of admission and fire-action work.
/// This is call-local data, never a saved permission to fire on a later frame.
/// Native Mission_Attack418403 checks legality once before its burst loop;
/// separating emission lets the aircraft caller reselect from live state
/// without repeating admission for every FireAt call.
pub(super) struct AdmittedFire<'a> {
    pub(super) snap: AttackerSnapshot,
    /// `AttachFire::FireCustomWeapon`'s `pAttacker`: the bullet's Construct
    /// owner when it differs from `snap.stable_id` (the firing object).
    pub(super) attacker_override: Option<u64>,
    pub(super) obj: &'a ObjectType,
    pub(super) selected: combat_weapon::SelectedWeapon<'a>,
    pub(super) target_coords: (u16, u16, SimFixed, SimFixed),
    pub(super) target_type_ref: InternedId,
    pub(super) is_garrison: bool,
}

/// Object `id`'s GetCoords (`vt+0x48`,
/// [`crate::sim::movement::ground_pose::object_get_coords`]) as a projectile
/// coordinate.
pub(super) fn object_get_coords(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> Option<ProjectileCoord> {
    let coord = crate::sim::movement::ground_pose::target_get_coords(
        TargetKind::Entity(id),
        entities,
        voxel_anims,
        terrain_objects,
        terrain
            .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
            .as_ref(),
    )?;
    Some(ProjectileCoord::new(coord.x, coord.y, coord.z))
}

/// `TechnoClass::ReceiveDamage @ 0x00702A58..0x00702B2F`, after
/// `ShouldRetaliate` agreed: the retaliation is issued only when the source is
/// in range of the weapon selected against it (vt+0x3A8, `0x00702A69`), or
/// the owner is a computer (`0x00702A7D`), or the source stands within the
/// victim's sight: `ftol(Sqrt_Approx(dx² + dy² + dz²))` between the two
/// GetCoords at most `(Sight + 0.5) * 256` (`0x00702A8A..0x00702B2C`). A
/// player's unit therefore does not charge an out-of-sight V3 or Grand Cannon.
pub(super) fn retaliation_reaches(
    occupancy: &OccupancyGrid,
    entity_store: &EntityStore,
    bombs: &crate::sim::bomb::BombList,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    victim_id: u64,
    source_id: u64,
) -> bool {
    let entities = entity_store;
    let (Some(victim), Some(source)) = (entities.get(victim_id), entities.get(source_id)) else {
        return false;
    };
    let (Some(victim_type), Some(source_type)) = (
        interner.object_type(victim.type_ref(), rules),
        interner.object_type(source.type_ref(), rules),
    ) else {
        return false;
    };
    // Original702A69 asks CanFireAt(vt+3A8), including the shared wall
    // query, before the human Sight fallback at702A7D..702B2C.
    let in_range = super::fire_error_world::FireSubject {
        occupancy,
        entities: entity_store,
        bombs,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        fog: Some(fog.fire_view(alliances)),
        firer: victim,
        obj: victim_type,
        target: Some(TargetKind::Entity(source_id)),
        weapon_index: combat_targeting::retaliation_weapon_index(
            entity_store,
            interner,
            alliances,
            terrain,
            session.binary_frame(),
            rules,
            victim,
            victim_type,
            source,
            source_type,
        ),
    }
    .in_range();
    let human = owner_is_human(session, houses, victim.owner());
    if in_range || !human {
        return true;
    }
    let (Some(from), Some(to)) = (
        object_get_coords(
            entity_store,
            voxel_anims,
            terrain_objects,
            terrain,
            victim_id,
        ),
        object_get_coords(
            entity_store,
            voxel_anims,
            terrain_objects,
            terrain,
            source_id,
        ),
    ) else {
        return false;
    };
    let distance =
        crate::util::native_x87::distance_3d_leptons([to.x, to.y, to.z], [from.x, from.y, from.z]);
    // (Sight + 0.5) * 256 >= distance, exactly: 2 * distance <= (2 * Sight + 1) * 256.
    2 * i64::from(distance) <= (2 * i64::from(victim_type.sight) + 1) * 256
}

/// Where `TechnoClass::FireAt @ 0x006FDD50` launches from: `[ESP+0x44]`, which
/// the bullet launch (`BulletClass::Fire`, vt+0x1F0 at `0x006FF014`), the
/// report (`0x006FF38F`) and the muzzle anim (`0x006FF3C2`) all read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FireAtLaunchSource {
    /// The fire coordinate (muzzle offset), replaced for a `Dropping=`
    /// projectile by the firer's body coordinate.
    pub(crate) coord: ProjectileCoord,
    /// `coord.y` minus the Y of the object coordinate the fire coordinate's
    /// offset was added to, used for building muzzle-anim vertical adjustment.
    pub(crate) offset_y: i32,
}

/// Precomputed standard-projectile shot parameters evaluated on a Phase 3
/// parallel worker alongside `FireError::Ok`, eliminating redundant serial
/// `fire_coordinate`, damage-stage, launch-aim, ballistic-launch, and
/// string-interner lookups during `emit_admitted_fire`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PreparedShot {
    pub(crate) target_kind: TargetKind,
    pub(crate) weapon_index: i32,
    pub(crate) pos_rx: u16,
    pub(crate) pos_ry: u16,
    pub(crate) sub_x: SimFixed,
    pub(crate) sub_y: SimFixed,
    pub(crate) veterancy: u16,
    pub(crate) burst_index: i32,
    pub(crate) fire: super::fire_coord::FireCoordinate,
    pub(crate) launch_source: FireAtLaunchSource,
    pub(crate) base_damage: i32,
    pub(crate) phobos_firepower: crate::util::native_x87::NativeF64Bits,
    pub(crate) alternate_single_burst: bool,
    pub(crate) impact: ProjectileCoord,
    pub(crate) projectile_target: crate::sim::projectile::ProjectileTarget,
    pub(crate) launch: Option<(crate::sim::projectile::ProjectileVelocity, i32)>,
    pub(crate) target_on_bridge: bool,
    pub(crate) same_rof_weapon: bool,
    pub(crate) in_open_transport: bool,
    pub(crate) weapon_interned: Option<InternedId>,
    pub(crate) warhead_interned: Option<InternedId>,
    pub(crate) projectile_interned: Option<InternedId>,
    pub(crate) report_sound_interned: Option<InternedId>,
    pub(crate) has_report_sound: bool,
    pub(crate) muzzle_anim_interned: Option<InternedId>,
    pub(crate) has_muzzle_anim: bool,
}

impl PreparedShot {
    #[inline]
    fn matches_snap(&self, snap: &AttackerSnapshot, weapon_index: i32, burst_index: i32) -> bool {
        self.target_kind == snap.target
            && self.weapon_index == weapon_index
            && self.pos_rx == snap.pos_rx
            && self.pos_ry == snap.pos_ry
            && self.sub_x == snap.sub_x
            && self.sub_y == snap.sub_y
            && self.veterancy == snap.veterancy
            && self.burst_index == burst_index
            && snap.garrison.is_none()
            && snap.building_shot.is_none()
    }
}

/// Read-only Phase 3 worker precomputation of a standard projectile shot.
/// Returns `None` for exotic weapons (suicide, spawner, drain, disk laser,
/// area fire, sonic, particle-system weapons, railguns, limbo launch,
/// limpet, attach-effect, radial fire, or scatter-drawing projectiles) or
/// non-live targets.
#[allow(clippy::too_many_arguments)]
pub(super) fn try_prepare_shot(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    dummy: &crate::map::resolved_terrain::SharedCellDummy,
    rules: &RuleSet,
    slot: crate::sim::entity_store::EntitySlot,
    firer: &GameEntity,
    obj: &ObjectType,
    mission: crate::sim::mission::MissionCom,
    target: TargetKind,
    target_coords: (u16, u16, SimFixed, SimFixed),
    target_status: crate::sim::entity_store::HotStatus,
    selected: &combat_weapon::SelectedWeapon<'_>,
) -> Option<PreparedShot> {
    if !matches!(
        firer.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) || selected.air_garrison.is_some()
        || !target_status.is_object_alive()
        || target_status.in_limbo()
    {
        return None;
    }
    let weapon = selected.weapon;
    if weapon.suicide
        || weapon.spawner
        || weapon.drain_weapon
        || weapon.disk_laser
        || weapon.area_fire
        || weapon.is_sonic
        || weapon.use_fire_particles
        || weapon.is_railgun
        || weapon.use_spark_particles
        || weapon.limbo_launch
        || !weapon.attach_effect.is_empty()
        || selected.warhead.limpet_factor != 0
        || (rules.ares() && weapon.ares_visuals.is_detached_railgun)
        || obj.radial_fire_segments > 0
    {
        return None;
    }
    let delivery = classify_projectile_delivery(weapon, rules);
    if delivery.launch_scatter_is_flak.is_some() {
        return None;
    }
    let binary_frame = session.binary_frame();
    let body_facing = entities.body_facing_at(slot);
    let snap = build_attacker_snapshot(firer, body_facing, mission, target, None);
    let burst_index = firer.seldom.weapon_burst.index();
    let tarcom = fireat_tarcom(entities, &snap);
    let fire = super::fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &super::fire_coord::FireSource {
            tar_com: tarcom,
            ..super::fire_coord::FireSource::from(&snap)
        },
        obj,
        selected.index,
        burst_index,
        crate::rules::flh::Flh::default(),
    );
    let launch_source = fireat_launch_source(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        rules,
        &snap,
        &fire,
        weapon,
    );
    let bunker = firer
        .bunker
        .link()
        .installed_in()
        .and_then(|id| entities.get(id))
        .and_then(|building| interner.object_type(building.type_ref(), rules));
    let damage_stages = fire_damage_stages(
        entities,
        houses,
        rules,
        &snap,
        obj,
        false,
        session.extra_upgrade_crates(),
        bunker,
    );
    let base_damage =
        damage::attacker::fire_damage(weapon.damage, weapon.fire_damage_zeroed(), &damage_stages);
    let phobos_firepower = phobos_firepower_multiplier(&damage_stages);
    let weapon_record =
        combat_weapon::get_weapon_record(firer, obj, selected.index, entities, rules, interner);
    let alternate_single_burst = rules.alternates_single_burst_unit_sides()
        && snap.category == EntityCategory::Unit
        && weapon.burst == 1
        && weapon_record
            .as_ref()
            .is_some_and(|record| record.flh.lateral != 0);
    let same_rof_weapon = weapon_record.as_ref().is_some_and(|record| {
        record.air_garrison.is_none()
            && record
                .weapon(rules)
                .is_some_and(|w| std::ptr::eq(w, weapon))
    });

    let (target_rx, target_ry, target_sub_x, target_sub_y) = target_coords;
    let impact_world_z_leptons = attack_world_z_leptons(target, entities, terrain_objects, terrain);
    let impact = ProjectileCoord::new(
        i32::from(target_rx) * 256 + target_sub_x.to_num::<i32>(),
        i32::from(target_ry) * 256 + target_sub_y.to_num::<i32>(),
        impact_world_z_leptons,
    );
    let projectile_target =
        crate::sim::combat::target_projectile_target(target, terrain_objects, terrain);
    let effect_target = super::fire_coord::effect_target_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        dummy,
        rules,
        projectile_target,
    )
    .unwrap_or(impact);
    let launch_geometry = fireat_launch_aim(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        terrain,
        rules,
        &snap,
        weapon,
        launch_source.coord,
        effect_target,
        tarcom,
    );
    let origin = launch_source.coord;
    let aim = launch_geometry.aim;
    let delta = ProjectileCoord::new(aim.x - origin.x, aim.y - origin.y, aim.z - origin.z);
    let projectile_type = rules.weapon_projectile(weapon);
    let raw_source = ProjectileCoord::new(
        i32::from(snap.pos_rx) * 256 + snap.sub_x.to_num::<i32>(),
        i32::from(snap.pos_ry) * 256 + snap.sub_y.to_num::<i32>(),
        fire.source_z,
    );
    let body_heading = body_facing.current(binary_frame);
    let directed_heading = projectile_type
        .filter(|projectile| projectile.dropping || projectile.rot != 0)
        .map(|_| match snap.category {
            EntityCategory::Unit if obj.has_turret => firer
                .barrel_facing
                .as_ref()
                .map_or(0, |facing| facing.current(binary_frame)),
            EntityCategory::Unit | EntityCategory::Infantry => body_heading,
            _ => body_heading,
        });
    let target_location = |t: TargetKind| -> Option<ProjectileCoord> {
        match t {
            TargetKind::Entity(id) => {
                object_get_coords(entities, voxel_anims, terrain_objects, terrain, id)
            }
            TargetKind::Cell(rx, ry) => {
                use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
                let cell = get_cellclass_fallback(terrain, i32::from(rx), i32::from(ry));
                let (x, y, level, slope) = match cell {
                    CellRef::Real(cell) => (
                        i32::from(cell.rx as i16),
                        i32::from(cell.ry as i16),
                        cell.level,
                        cell.slope_type,
                    ),
                    CellRef::Dummy { cell } => {
                        let cell = cell.snapshot();
                        (
                            cell.coord.0,
                            cell.coord.1,
                            cell.level as u8,
                            cell.slope_type,
                        )
                    }
                };
                let x = x * 256 + 128;
                let y = y * 256 + 128;
                Some(ProjectileCoord::new(
                    x,
                    y,
                    crate::util::lepton::ground_height_leptons(level, slope, x, y)
                        .expect("target cell slope"),
                ))
            }
        }
    };
    let current_target_coord = (delivery.ballistic && !weapon.lobber)
        .then(|| tarcom.and_then(target_location))
        .flatten();
    let pivot_z = if snap.category == EntityCategory::Infantry {
        fire.coord.z
    } else {
        raw_source.z
    };
    let voxel = projectile_type.is_some_and(|projectile| projectile.voxel);
    let building_pitch_height = (!delivery.ballistic && !voxel && delta.z.wrapping_abs() > 200)
        .then_some(tarcom)
        .flatten()
        .and_then(|t| match t {
            TargetKind::Entity(id) => entities.get(id),
            TargetKind::Cell(_, _) => None,
        })
        .filter(|t| t.category() == EntityCategory::Structure)
        .and_then(|t| interner.object_type(t.type_ref(), rules))
        .map(|target_type| {
            rules
                .building_launch_height(target_type)
                .wrapping_mul(200)
                .wrapping_sub(pivot_z)
        });
    let voxel_downward = (!delivery.ballistic && voxel)
        .then(|| target_location(target).map(|coord| coord.z < raw_source.z));
    if !delivery.ballistic && voxel && voxel_downward == Some(None) {
        return None;
    }
    let voxel_downward = voxel_downward.flatten();
    use crate::sim::projectile::launch::{FireAtLaunch, fireat_launch, high_arc_root};
    let launch = fireat_launch(FireAtLaunch {
        radial_segments: obj.radial_fire_segments,
        radial_index: 0,
        body_heading,
        delta,
        speed: launch_geometry.speed,
        vertical: delivery.vertical.is_some(),
        homing: delivery.guidance.is_some(),
        heading: directed_heading,
        arcing: delivery.ballistic,
        gravity: crate::sim::projectile::projectile_gravity(
            rules.general.gravity,
            delivery.collision.gravity(),
            delivery.collision.floater,
        ),
        high_root: high_arc_root(weapon.lobber, raw_source, current_target_coord),
        voxel_downward,
        building_pitch_height,
    })
    .map(|res| (res.velocity, res.speed));

    let target_on_bridge =
        super::projectile_delivery::target_on_bridge(entities, projectile_target);
    let in_open_transport = firer.passenger_role().in_open_transport();
    let report_name = per_shot_report(weapon, obj.is_gattling, firer.techno_ctor_random_word());
    let muzzle_name = super::fire_coord::muzzle_anim_name(
        weapon,
        fire.aim_facing16,
        false,
        in_open_transport,
        rules.ares(),
        rules.ra2(),
    );
    Some(PreparedShot {
        target_kind: target,
        weapon_index: selected.index,
        pos_rx: snap.pos_rx,
        pos_ry: snap.pos_ry,
        sub_x: snap.sub_x,
        sub_y: snap.sub_y,
        veterancy: snap.veterancy,
        burst_index,
        fire,
        launch_source,
        base_damage,
        phobos_firepower,
        alternate_single_burst,
        impact,
        projectile_target,
        launch,
        target_on_bridge,
        same_rof_weapon,
        in_open_transport,
        weapon_interned: interner.get(selected.weapon_id),
        warhead_interned: interner.get(&selected.warhead.id),
        projectile_interned: projectile_type.and_then(|kind| interner.get(&kind.id)),
        report_sound_interned: report_name.and_then(|name| interner.get(name)),
        has_report_sound: report_name.is_some(),
        muzzle_anim_interned: muzzle_name.and_then(|name| interner.get(name)),
        has_muzzle_anim: muzzle_name.is_some(),
    })
}

fn fireat_launch_source(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    fire: &super::fire_coord::FireCoordinate,
    weapon: &crate::rules::weapon_type::WeaponType,
) -> FireAtLaunchSource {
    let dropping = rules
        .weapon_projectile(weapon)
        .is_some_and(|projectile| projectile.dropping);
    match object_get_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        snap.stable_id,
    )
    .filter(|_| dropping)
    {
        Some(coord) => FireAtLaunchSource {
            coord,
            offset_y: fire.offset_y + (coord.y - fire.coord.y),
        },
        None => FireAtLaunchSource {
            coord: fire.coord,
            offset_y: fire.offset_y,
        },
    }
}

/// What a shot's delta aims at and how fast it launches.
struct FireAtLaunchAim {
    /// The delta's endpoint (`0x006FE62F` -> `0x0070BCB0`): the current
    /// target's vt+0x58 coordinate, led along its facing when it is a moving
    /// UnitClass (`launch::lead_aim`).
    aim: ProjectileCoord,
    /// `WeaponTypeClass::GetSpeed` (`0x006FE53A`) at FireAt's distance from
    /// the launch source to the target coordinate (`0x006FE4F6..0x006FE537`).
    speed: i32,
}

/// `TechnoClass::FireAt`'s aim and launch speed for the shot `snap` fires
/// with `weapon` from `source` at `target_coord` (the target's unled
/// vt+0x58/vt+0xA4 coordinate). Native execution of the numeric leaves:
/// `tools/projectile_oracle/fireat_speed.py`. The aim (`0x0070BCB0`) reads
/// the call-local TarCom authority independently of FireAt's argument. The
/// argument's coordinate supplies only the launch-speed distance here
/// (`0x006FE1DA..0x006FE218`, `0x006FE53A`).
fn fireat_launch_aim(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &crate::rules::weapon_type::WeaponType,
    source: ProjectileCoord,
    target_coord: ProjectileCoord,
    tarcom: Option<TargetKind>,
) -> FireAtLaunchAim {
    use crate::sim::projectile::launch::{
        LaunchSpeedProjectile, fireat_launch_distance, weapon_launch_speed,
    };
    let speed_projectile = |weapon: &crate::rules::weapon_type::WeaponType| {
        rules
            .weapon_projectile(weapon)
            .map(|projectile| LaunchSpeedProjectile {
                rot: projectile.rot,
                floater: projectile.floater,
                gravity: projectile.gravity(rules.phobos()),
            })
    };
    let speed = weapon_launch_speed(
        weapon.speed,
        speed_projectile(weapon),
        rules.general.gravity,
        fireat_launch_distance(source, target_coord, session.map_exceeds_original_size()),
    );
    FireAtLaunchAim {
        aim: super::aim_coord::led_target_coordinate(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            houses,
            terrain,
            session.binary_frame(),
            rules,
            snap.stable_id,
            tarcom,
        ),
        speed,
    }
}

/// `TechnoClass::FireAt`'s damage build (`damage::attacker::fire_damage`)
/// for the shot `snap` fires with `weapon`. The firer's own rank and type
/// decide the FIREPOWER stage; for a garrison shot that is the building,
/// exactly as native's `this` is.
///
/// House+188 comes from the shared SetDifficulty owner (6FE33D); Techno+160
/// is the firer's live firepower_multiplier, raised by the Firepower crate.
///
/// A passenger of an `OpenTopped=` transport (retail: `[BFRT]`) fires with
/// `+0x82` set (`PerCellProcess 0x0051A45E`/`0x0073A75D` ->
/// `SetInOpenTransport 0x00710470`), which takes the open-topped stage.
///
/// With VERA's Extra Upgrade Crates (`occupant_crates`), a garrison shot
/// also carries the firing occupant's Firepower crate; gamemd reads the
/// building's alone.
fn fire_damage_stages(
    entities: &EntityStore,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    is_garrison: bool,
    occupant_crates: bool,
    bunker: Option<&ObjectType>,
) -> damage::attacker::FireDamageStages {
    let firer = entities.get(snap.stable_id);
    let mut stages = firepower_stages(
        firer,
        houses,
        rules,
        Some(obj),
        self::veterancy::rank_from_u16(snap.veterancy),
        is_garrison,
        bunker,
    );
    if occupant_crates
        && is_garrison
        && let Some(occupant) = firer
            .and_then(|building| {
                super::combat_weapon::occupant_id_at(
                    building,
                    obj,
                    snap.garrison.map(|crew| crew.fire_index),
                )
            })
            .and_then(|id| entities.get(id))
        && occupant.seldom.crate_multipliers.crate_firepower()
            != crate::util::native_x87::NativeF64Bits::ONE
    {
        let value = f64::from_bits(stages.unit_firepower.bits())
            * f64::from_bits(occupant.seldom.crate_multipliers.crate_firepower().bits());
        stages.unit_firepower = crate::util::native_x87::NativeF64Bits::from_bits(value.to_bits());
    }
    stages
}

/// The firepower stages shared by FireAt's damage build and Phobos'
/// Bullet-init capture. `obj` is absent only when the bullet-init caller
/// cannot resolve the owner's type, which skips the rank stage.
fn firepower_stages(
    firer: Option<&crate::sim::game_entity::GameEntity>,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    obj: Option<&ObjectType>,
    rank: self::veterancy::VeterancyRank,
    is_garrison: bool,
    bunker: Option<&ObjectType>,
) -> damage::attacker::FireDamageStages {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
    let f32_bits = |value: f32| NativeF32Bits::from_bits(value.to_bits());
    let multipliers = &rules.garrison_rules;
    damage::attacker::FireDamageStages {
        house_firepower: firer
            .and_then(|firer| houses.get(&firer.owner()))
            .map_or(NativeF64Bits::ONE, |house| house.firepower_bias()),
        unit_firepower: firer.map_or(NativeF64Bits::ONE, |firer| firer.firepower_multiplier()),
        rank_firepower: obj
            .filter(|obj| {
                self::veterancy::has_weapon_ability(
                    rank,
                    obj,
                    crate::rules::object_type::Ability::Firepower,
                )
            })
            .map(|_| NativeF64Bits::from_bits(rules.general.veteran_combat.to_bits())),
        // `vt+0x400`: BuildingClass `0x00458DD0`, CanBeOccupied &&
        // CanOccupyFire && an occupant for FireAt; Phobos' Bullet-init
        // helper applies the same type flags without requiring an occupant.
        // Original RA2 has no OccupyDamageMultiplier: the garrison gun deals
        // its plain WeaponType damage. YR applies the global multiplier.
        occupied: (!rules.ra2() && is_garrison).then(|| {
            let multiplier = if rules.phobos() {
                obj.and_then(ObjectType::occupy_damage_multiplier)
                    .unwrap_or(multipliers.occupy_damage_multiplier)
            } else {
                multipliers.occupy_damage_multiplier
            };
            f32_bits(multiplier)
        }),
        // `+0x2E4` on a non-building: a unit installed in a Tank Bunker.
        bunkered: firer
            .filter(|firer| firer.category() != EntityCategory::Structure)
            .and_then(|firer| firer.bunker.link().installed_in())
            .map(|_| {
                let multiplier = if rules.phobos() {
                    bunker
                        .and_then(ObjectType::bunker_damage_multiplier)
                        .unwrap_or(multipliers.bunker_damage_multiplier)
                } else {
                    multipliers.bunker_damage_multiplier
                };
                f32_bits(multiplier)
            }),
        open_topped: firer
            .filter(|firer| firer.passenger_role().in_open_transport())
            .map(|_| f32_bits(multipliers.open_topped_damage_multiplier)),
        // Phobos' AttachEffect product with the Wasm module modifiers.
        ae_firepower: firer.map_or(1.0, |firer| firer.effect_firepower_multiplier()),
    }
}

#[cfg(test)]
fn fireat_damage(
    entities: &EntityStore,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    weapon: &crate::rules::weapon_type::WeaponType,
    is_garrison: bool,
) -> i32 {
    let stages = fire_damage_stages(entities, houses, rules, snap, obj, is_garrison, false, None);
    damage::attacker::fire_damage(weapon.damage, weapon.fire_damage_zeroed(), &stages)
}

#[cfg(test)]
fn fireat_damage_with_bunker(
    entities: &EntityStore,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    weapon: &crate::rules::weapon_type::WeaponType,
    bunker: &ObjectType,
) -> i32 {
    let stages = fire_damage_stages(
        entities,
        houses,
        rules,
        snap,
        obj,
        false,
        false,
        Some(bunker),
    );
    damage::attacker::fire_damage(weapon.damage, weapon.fire_damage_zeroed(), &stages)
}

/// Phobos `BulletExt`'s construction-time `TechnoExt::GetCurrentFirepowerMultiplier`:
/// unit (Techno+160, including Ares attachment), House, veteran FIREPOWER,
/// then the occupied/bunker/open-topped stages, in the hook's order.
pub(crate) fn phobos_firepower_multiplier(
    stages: &damage::attacker::FireDamageStages,
) -> crate::util::native_x87::NativeF64Bits {
    use crate::util::native_x87::MaskedX87Chop53 as X;
    let mut value = X::load_f64(stages.unit_firepower);
    value = X::mul(value, X::load_f64(stages.house_firepower));
    value = X::mul(
        value,
        X::load_f64(crate::util::native_x87::NativeF64Bits::from_bits(
            stages.ae_firepower.to_bits(),
        )),
    );
    if let Some(rank) = stages.rank_firepower {
        value = X::mul(value, X::load_f64(rank));
    }
    for multiplier in [stages.occupied, stages.bunkered, stages.open_topped]
        .into_iter()
        .flatten()
    {
        value = X::mul(value, X::load_f32(multiplier));
    }
    X::store_f64_masked_chop(value)
}

/// Phobos `BulletExt::InitializeState` (`0x466556`) through
/// `TechnoExt::GetCurrentFirepowerMultiplier`: the multiplier a newly
/// constructed Bullet captures from its Owner Techno. FireAt overwrites the
/// payload at launch, so its already-set value wins.
pub(crate) fn bullet_init_firepower_multiplier(
    interner: &crate::sim::intern::StringInterner,
    substrate: &crate::sim::world::ObjectSubstrate,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    source_id: u64,
) -> Option<crate::util::native_x87::NativeF64Bits> {
    let firer = substrate.entities.get(source_id)?;
    let object = interner.object_type(firer.type_ref(), rules);
    // Phobos' helper applies the occupancy multiplier from the building
    // type's flags, not from whether an occupant is present.
    let occupied = firer.category() == EntityCategory::Structure
        && object.is_some_and(|object| {
            object.can_be_occupied && object.can_occupy_fire && object.max_number_occupants > 0
        });
    let bunker = (firer.category() != EntityCategory::Structure)
        .then(|| {
            firer
                .bunker
                .link()
                .installed_in()
                .and_then(|id| substrate.entities.get(id))
                .and_then(|building| interner.object_type(building.type_ref(), rules))
        })
        .flatten();
    let stages = firepower_stages(
        Some(firer),
        houses,
        rules,
        object,
        firer.veterancy.rank_kind(),
        occupied,
        bunker,
    );
    Some(phobos_firepower_multiplier(&stages))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FireDisclosurePath {
    Shot,
    Spawner,
}

/// FireAt6FDE73..6FDF5A /6FF66C..6FF73D. Both routes share the
/// victim's Map5673A0(radius3, final0) and its shifted-XYZ border6.
/// Spawner's fresh-XYZ border4 also runs when the victim/weapon leaf gates
/// fail on an Object target; normal fire requires those gates for both calls.
/// A target that is no Object leaves both tails before either. Each human map
/// represents that client's PlayerPtr; computer Houses have no client shroud.
/// On each client the victim leaf asks IsHumanPlayer (`0x0050B6F0`) of the
/// victim's House with that client's PlayerPtr
/// ([`Simulation::human_player_client_set`]), and Map5673A0's House gate
/// (`0x0056756A..0x005675D0`) writes that client's map for its own House or,
/// under `AllyReveal=`, an ally ([`crate::sim::vision::reveal_admits`]): a
/// shot at a campaign PlayerControl ally reveals its attacker on the
/// player's map.
fn reveal_on_fire(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut crate::sim::vision::FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    firer_id: u64,
    target: TargetKind,
    enabled: bool,
    path: FireDisclosurePath,
) -> bool {
    let TargetKind::Entity(target_id) = target else {
        return false;
    };
    let victim = if let Some(target) = entities.get(target_id) {
        Some(target.owner())
    } else if terrain_objects.objects().contains_key(&target_id) {
        None
    } else {
        return false;
    };
    let admission = victim
        .filter(|_| enabled)
        .map(|victim| human_player_client_set(session, &*houses, reveal_viewers, victim));
    let admitted = admission.as_deref().unwrap_or_default();
    let clients;
    let viewers = match path {
        FireDisclosurePath::Spawner => {
            clients = fog_viewers(session, &*houses, reveal_viewers);
            &clients[..]
        }
        FireDisclosurePath::Shot if admitted.is_empty() => return false,
        FireDisclosurePath::Shot => admitted,
    };
    let mut revealed_any = false;
    let mut context = crate::sim::world::UninitContext::new(rules);
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let heights = sight_height_grid(&*fog, path_grid_slot, resolved_terrain.as_ref(), &config);
    let uses_local_discovery = !session.execution_topology().is_lockstep()
        && session.rule_policy().uses_campaign_discovery();
    for &house in viewers {
        let _seat =
            crate::sim::world::seat_map_walk(session, &*houses, resolved_terrain.as_ref(), house);
        let Some((firer, firer_status)) = entities.get_with_status(firer_id) else {
            return revealed_any;
        };
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            firer,
            firer_status.on_bridge(),
            resolved_terrain.as_ref(),
        );
        let owned = firer.owner() == house;
        let discovered = !uses_local_discovery
            || (session.current_house() == Some(house)
                && firer.seldom.discovery.discovered_by_current_house());
        if owned || discovered {
            if owned && firer.category() == EntityCategory::Aircraft {
                continue;
            }
            let shrouded = match resolved_terrain.as_ref() {
                Some(terrain) => {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                    crate::sim::vision::coordinate_is_shrouded(&cells, coord, &|cell| {
                        Ok(match cell {
                            crate::map::cell_index::NativeCellIdentity::Real(index) => {
                                let cell = &terrain.cells()[index];
                                fog.is_cell_revealed(house, cell.rx, cell.ry)
                            }
                            crate::map::cell_index::NativeCellIdentity::Dummy => false,
                        })
                    })
                    .unwrap_or(false)
                }
                None => !fog.is_cell_revealed(house, firer.position.rx(), firer.position.ry()),
            };
            if !shrouded {
                continue;
            }
        }
        let origin = ((coord.x / 256) as u16, (coord.y / 256) as u16, coord.z);
        if admitted.contains(&house)
            && let Some(victim) = victim
            && crate::sim::vision::reveal_admits(alliances, victim, house, &config, interner)
        {
            revealed_any = true;
            let local_origin = reveal_area(
                object_placement_scope_depth,
                occupancy,
                entities,
                discovery_follow_ups,
                interner,
                session,
                fog,
                houses,
                resolved_terrain.as_ref(),
                dirty_cells,
                power_states,
                triggers,
                &[house],
                (origin.0, origin.1),
                origin.2,
                3,
                Some(&heights),
                false,
                &config,
                context.reborrow(),
                crate::sim::vision::MapRevealProjection::Fire,
                Some(house),
            );
            if let Some(local_origin) = local_origin {
                Simulation::refresh_sight_border(
                    &mut *fog,
                    resolved_terrain,
                    house,
                    local_origin,
                    config.area_border_radius(3),
                    context.reborrow(),
                );
            }
        }
        Simulation::refresh_sight_border(
            &mut *fog,
            resolved_terrain,
            house,
            origin,
            4,
            context.reborrow(),
        );
    }
    revealed_any
}

/// `TechnoClass::GetROF` (vt+0x318) for a shot: of the weapon GetWeapon
/// answers (a garrison's next occupant's), at the stepped burst index. The rank
/// and class are the firer's (a garrison shot reads the building's). FireAt
/// created the Fire, Spark and Railgun systems just before
/// (`0x006FF15F..0x006FF26E`); GetROF reads the actual +304, +308 and +314
/// links, including a retained earlier system.
#[cfg(test)]
fn fireat_get_rof(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rof_weapon: Option<&WeaponType>,
    next_index: i32,
) -> i32 {
    fireat_get_rof_for_occupant(
        scenario_rng,
        substrate,
        interner,
        houses,
        rules,
        snap,
        obj,
        rof_weapon,
        next_index,
        None,
    )
}

fn fireat_get_rof_for_occupant(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rof_weapon: Option<&WeaponType>,
    next_index: i32,
    rof_occupant: Option<i32>,
) -> i32 {
    let live = substrate
        .entities
        .get(snap.stable_id)
        .map(|firer| firer.live_particles())
        .unwrap_or_default();
    snapshot_get_rof_for_occupant(
        scenario_rng,
        substrate,
        interner,
        houses,
        rules,
        snap,
        obj,
        rof_weapon,
        live,
        next_index,
        rof_occupant,
    )
}

/// `TechnoClass::GetROF` (vt+0x318) of the object `snap` describes, for
/// `rof_weapon` at `burst_index` with the `live` particle systems it holds:
/// FireAt's shot ([`fireat_get_rof_for_occupant`]) and the C4 plant's `GetROF(1)`
/// (`sim::c4_plant`), also the receiving gunner's GetROF7/0
/// (`sim::passenger`).
pub(crate) fn snapshot_get_rof(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rof_weapon: Option<&WeaponType>,
    live: super::rof::LiveParticles,
    burst_index: i32,
) -> i32 {
    snapshot_get_rof_for_occupant(
        scenario_rng,
        substrate,
        interner,
        houses,
        rules,
        snap,
        obj,
        rof_weapon,
        live,
        burst_index,
        None,
    )
}

fn snapshot_get_rof_for_occupant(
    scenario_rng: &mut SimRng,
    substrate: &ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    rof_weapon: Option<&WeaponType>,
    live: super::rof::LiveParticles,
    burst_index: i32,
    rof_occupant: Option<i32>,
) -> i32 {
    let firer = substrate.entities.get(snap.stable_id);
    let bunker = firer
        .filter(|entity| entity.category() != EntityCategory::Structure)
        .and_then(|entity| entity.bunker.link().installed_in())
        .and_then(|id| substrate.entities.get(id))
        .and_then(|building| interner.object_type(building.type_ref(), rules));
    super::rof::get_rof(
        &super::rof::RofQuery {
            npatch: rules.npatch_fixes(),
            // GetROF6FCFA9: a Building with more than one round returns1
            // before weapon queries and the ordinary ROF variation draw.
            building_ammo: firer
                .filter(|entity| entity.category() == EntityCategory::Structure)
                .and_then(|entity| entity.ammo())
                .map(|ammo| ammo.current()),
            weapon: rof_weapon,
            live,
            burst_index,
            unit_burst_delays: (snap.category == EntityCategory::Unit).then_some(obj.burst_delays),
            house_rof: houses
                .get(&snap.owner)
                .map_or(crate::util::native_x87::NativeF64Bits::ONE, |house| {
                    house.rof_bias()
                }),
            // With the Wasm module `ROFMultiplier` modifiers composed on.
            // VERA's Extra Upgrade Crates: times the Rate of Fire crates'
            // factor, exactly 1.0 without one; an occupied building fires
            // through its occupant, whose crates count.
            ae_rof: firer.map_or(1.0, |entity| {
                let upgraded = super::combat_weapon::occupant_id_at(entity, obj, rof_occupant)
                    .and_then(|id| substrate.entities.get(id))
                    .unwrap_or(entity);
                entity.effect_rof_multiplier() * upgraded.seldom.crate_multipliers.rof_factor()
            }),
            // None describes the unpatched kernel, so a game without Ares
            // keeps the stock building-ammo shortcut and no FMUL.
            attached_rof: rules.ares().then(|| {
                firer.map_or(crate::util::native_x87::NativeF64Bits::ONE, |entity| {
                    entity.attached_rof_multiplier()
                })
            }),
            // Phobos `TechnoClass_RearmDelay_ROF` (`0x006FD0B5`): a Phobos game
            // always supplies the resolved range (the global default `{0, 2}`
            // included), so the hook's own `RandomRanged` draw replaces the
            // stock jitter while `0x006FD0B0`'s draw stays spent.
            rof_random_delay: rules.phobos().then(|| {
                rof_weapon
                    .and_then(|weapon| weapon.rof_random_delay)
                    .unwrap_or(rules.general.rof_random_delay)
            }),
            rof_ability: self::veterancy::has_weapon_ability(
                self::veterancy::rank_from_u16(snap.veterancy),
                obj,
                crate::rules::object_type::Ability::Rof,
            ),
            veteran_rof: rules.general.veteran_rof,
            // `TechnoClass::GetROF` divides the occupied building's ROF by
            // its occupant count in BOTH game.exe (RA2) and gamemd.exe (YR):
            // that signed IDIV is the sole mechanism that makes a full
            // garrison fire faster than a single occupant. RA2 differs only
            // in WHICH gun fires (the building's own Primary, see
            // get_weapon_record), not in how the garrison ROF is scaled.
            // Suppressing the divisor under -ra2 left every garrison firing
            // at a lone occupant's cadence regardless of how many troops
            // were inside. OccupyROFMultiplier= is a YR/Ares rule absent from
            // retail RA2, so keep its RA2 value at identity (1.0).
            occupants: snap.garrison.as_ref().map(|gs| gs.occupant_count),
            bunkered: snap.category != EntityCategory::Structure
                && firer.is_some_and(|firer| {
                    matches!(
                        firer.bunker.link(),
                        crate::sim::docking::bunker_link::BunkerLink::Installed(_)
                    )
                }),
            occupy_rof_multiplier: if rules.phobos() {
                obj.occupy_rof_multiplier()
                    .unwrap_or(rules.garrison_rules.occupy_rof_multiplier)
            } else {
                rules.garrison_rules.occupy_rof_multiplier
            },
            bunker_rof_multiplier: if rules.phobos() {
                // Phobos divides only by a positive value. The stock
                // bunker calculation accepts any nonzero divisor.
                bunker
                    .and_then(ObjectType::bunker_rof_multiplier)
                    .unwrap_or(rules.garrison_rules.bunker_rof_multiplier)
                    .max(0.0)
            } else {
                rules.garrison_rules.bunker_rof_multiplier
            },
        },
        scenario_rng,
    )
}

/// Existing FireAt delivery and bookkeeping, shared by the world receiver.
/// The caller still owns legality, fire-action timing and inline damage commit.
/// Answers the bullet `TechnoClass::FireAt @ 0x006FDD50` returns: the one
/// launched, or `None` where it returns NULL (Suicide, a refused sonic shot, the
/// spawner, drain and DiskLaser arms, and a launch with no solution).
/// FireAt's Fire and Spark arms (`0x006FF15F..0x006FF1A7`,
/// `0x006FF1AD..0x006FF1F5`) construct the weapon's AttachedParticleSystem
/// alike (`0x0062DC50`): from the retained launch source toward the target,
/// owned by the firer, with no House.
/// `0x006FF190` pushes `[ebx+0x11C]`, where `ebx` is the `GetWeapon`
/// (vtable `+0x3F8`) result's WeaponType: that is `AttachedParticleSystem=`
/// (`+0x11C`, `0x0077290B`), the constructor's type argument, not the
/// firer's TechnoClass Transporter. The constructor's fourth argument is the
/// firer (`esi`), which VERA passes as the owner; vera20k#3838's Transporter
/// entry for this site is a base-register misread.
fn fireat_attached_system(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    weapon: &WeaponType,
    snap: &AttackerSnapshot,
    launch: glam::IVec3,
) -> Option<u64> {
    let type_id = rules.ps_type_id_by_name(weapon.attached_particle_system.as_deref()?)?;
    spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        terrain,
        smudge_grid,
        alpha_shapes,
        type_id,
        launch,
        Some(snap.target),
        Some(snap.stable_id),
        glam::IVec3::ZERO,
        None,
        rules,
    )
}

pub(super) fn emit_admitted_fire(
    world: &mut Simulation,
    rules: &RuleSet,
    shot: AdmittedFire<'_>,
    binary_frame: u32,
    out: &mut CombatEmit,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    apply_override_weapon: bool,
) -> Option<u64> {
    emit_admitted_fire_with_launch(
        world,
        rules,
        shot,
        binary_frame,
        out,
        overlay_registry,
        effects,
        apply_override_weapon,
        None,
        None,
    )
}

/// Kratos `AttachFire::FireCustomWeapon` reaches `BulletClass::MoveTo`
/// directly, launching every `Burst` shot in the same frame instead of the
/// stock burst queue. `RadialFire` gives each shot a fanned velocity around
/// the firing facing; without it all shots share the aim direction.
#[derive(Clone, Copy)]
struct KratosCustomBurst {
    count: i32,
    start: i32,
    end: i32,
    radial: bool,
    radial_angle: i32,
    radial_z: bool,
    facing: u16,
}

/// One-shot override for a queued `AttachFire::SimulateBurst` release: the
/// absolute burst index for `RadialFire` and the FLH Y mirror sign.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KratosCustomBurstShot {
    pub index: i32,
    pub flip_y: i32,
}

#[allow(clippy::too_many_arguments)]
fn emit_admitted_fire_with_launch(
    world: &mut Simulation,
    rules: &RuleSet,
    shot: AdmittedFire<'_>,
    binary_frame: u32,
    out: &mut CombatEmit,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    apply_override_weapon: bool,
    launch_override: Option<super::fire_coord::CustomLaunchOverride>,
    kratos_burst: Option<KratosCustomBurst>,
) -> Option<u64> {
    let mut prepared = world.fire_answers.take_parked_prepared(shot.snap.stable_id);
    // Infantry51DF70 clears68D for every direct FireAt caller, including
    // Guard521432 and a launch subsequently refused by Techno6FDD50.
    if shot.snap.category == EntityCategory::Infantry
        && let Some(actor) = world.substrate.entities.get_mut(shot.snap.stable_id)
    {
        actor.mission_leaf.set_foot_firing_sequence(0);
    }
    let AdmittedFire {
        mut snap,
        attacker_override,
        obj,
        mut selected,
        target_coords: (target_rx, target_ry, target_sub_x, target_sub_y),
        target_type_ref,
        is_garrison,
    } = shot;
    if let Some(crew) = selected.air_garrison {
        snap.garrison = Some(crew);
    }
    // Kratos `TechnoClass_Fire_OverrideWeapon` (`0x6FDD61`): before the limbo
    // gate and any launch work, the firer's active OverrideWeapon AE replaces
    // the selected weapon pointer. AttachFire custom weapons never pass
    // through TechnoClass::Fire, so the caller leaves this off for them.
    if apply_override_weapon
        && let Some(override_weapon) =
            world.kratos_override_weapon(snap.stable_id, selected.index, false, rules)
        && let Some(mut replacement) =
            combat_weapon::selected_weapon_from_type(rules, selected.index, override_weapon)
    {
        let weapon_changed = replacement.weapon_id != selected.weapon_id;
        replacement.air_garrison = selected.air_garrison;
        selected = replacement;
        if weapon_changed {
            prepared = None;
        }
    }
    let snap = &snap;
    let weapon = selected.weapon;
    // ObjectCtor5F3B37 sets Abstract flag0x2 (Object, not Foot0x4).
    // FireAt6FDD88..6FDDBE refuses any Object with +81 InLimbo before
    // Suicide or launch work. Cells bypass this gate; missing IDs represent
    // retired Objects. Infantry's pre-base firing-latch clear stays above it.
    if let TargetKind::Entity(id) = snap.target {
        let in_limbo = world
            .substrate
            .entities
            .status(id)
            .map(crate::sim::entity_store::HotStatus::in_limbo)
            .or_else(|| {
                world
                    .terrain_objects
                    .objects()
                    .get(&id)
                    .map(|target| !target.is_live())
            })
            .unwrap_or(true);
        if in_limbo {
            return None;
        }
    }
    // Phobos TechnoClass_FireAt_BeforeTruelyFire (0x6FDDC0): an admitted shot
    // counts towards DiscardOn.Firing.Count, including the branches below
    // that launch no bullet.
    record_phobos_attach_firing(&mut world.substrate.entities, snap.stable_id, rules);
    // Phobos `TechnoClass_FireAt_BeforeTruelyFire` (`Hooks.Firing.cpp:761`):
    // the fired weapon's own AttachEffects list reaches the shot's target
    // after the firing-count hook and before the limpet/suicide branches.
    if let TargetKind::Entity(target) = snap.target
        && !weapon.attach_effect.is_empty()
    {
        let warhead_ref = world.interner.intern(&selected.warhead.id);
        let detonations = crate::sim::attach_effect::apply_weapon_attach_effects(
            target,
            weapon,
            Some(attacker_override.unwrap_or(snap.stable_id)),
            Some(snap.owner),
            Some(warhead_ref),
            rules,
            &mut crate::sim::attach_effect::AttachEffectAnimOwners {
                object_placement_scope_depth: world.object_placement_scope_depth(),
                substrate: &mut world.substrate,
                interner: &mut world.interner,
                building_upgrade_art_names: &world.building_upgrade_art_names,
                terrain_objects: &mut world.terrain_objects,
                ore_growth_config: &world.ore_growth_config,
                ore_growth_state: &mut world.ore_growth_state,
                houses: &world.houses,
                session: &world.session,
                rng: &mut world.scenario_rng,
                native_unique_ids: &mut world.native_unique_ids,
                fog: &mut world.fog,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                sounds: &mut world.sound_events,
                projectiles: &mut world.projectiles,
                waves: &mut world.waves,
                expiry_listeners: &mut world.expiry_listeners,
                resolved_terrain: &mut world.map.resolved_terrain,
                shared_cell_dummy: &world.map.shared_cell_dummy,
                overlay_grid: &mut world.map.overlay_grid,
                smudge_grid_slot: &mut world.map.smudge_grid,
                dirty_cells: &mut world.dirty_cells,
                power_states: &world.power_states,
                alpha_shapes: &mut world.alpha_shapes,
            },
        );
        world.commit_attach_effect_detonations(&detonations, rules, overlay_registry, effects);
        world.fire_answers.note_visit_cross_write();
    }
    // Firestorm 2.0 `TechnoClass::Fire_At @ 0x006301A0` takes a Tiberian Sun
    // limpet shot (`LimpetFactor=`) before any other work, returning NULL
    // (`sim::limpet`). gamemd has no such arm; it is here, past FireAt's
    // limbo gate, so a target in limbo takes no limpet.
    if let TargetKind::Entity(target) = snap.target
        && limpet_fire_at(
            world.playfield_bounds(),
            world.playfield_size_height(),
            world.object_placement_scope_depth(),
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &mut world.substrate.discovery_follow_ups,
            &mut world.substrate.call_follow_ups,
            &world.interner,
            &world.session,
            &mut world.fog,
            &world.house_alliances,
            &mut world.sound_events,
            &mut world.houses,
            &world.reveal_viewers,
            &world.map.path_grid,
            world.map.resolved_terrain.as_ref(),
            &mut world.dirty_cells,
            &mut world.power_states,
            &world.trigger_runtime,
            rules,
            snap.stable_id,
            target,
            weapon,
            effects,
        )
    {
        world.apply_call_follow_ups(rules, effects);
        world.fire_answers.note_visit_cross_write();
        return None;
    }
    if weapon.suicide {
        world.fire_answers.note_visit_cross_write();
        // Techno6FDDC0..6FDE0E: the local packet is type Strength, not
        // current Health or weapon Damage. The real self receiver completes
        // its nested DeathWeapon and class death before FireAt returns NULL;
        // ordinary launch/GetROF/rearm/last-fire work is never reached.
        // Original execution: tools/spatial_oracle/suicide_fire.json.
        let c4 = world.interner.intern(&rules.bridge_warheads.c4_name);
        let event = EntityDamageEvent::direct_receiver(
            snap.stable_id,
            obj.strength,
            0,
            RAD_NO_ATTACKER,
            None,
            c4,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        )
        .with_suicide_self(rules.npatch_fixes());
        world
            .commit_direct_damage_receiver(rules, overlay_registry, event, effects)
            .retain_frame_notifications(&mut out.effects);
        return None;
    }
    if weapon.is_sonic && world.active_wave_id(snap.stable_id).is_some() {
        return None;
    }
    // 6FDE0E..6FDE48: direct FireAt callers also refuse a flagged weapon
    // while the actual Techno+304 Fire, +314 Railgun or +308 Spark system
    // remains retained. GetFireError is not the only admission caller, and a guessed
    // expiry tick is insufficient.
    if world
        .substrate
        .entities
        .get(snap.stable_id)
        .is_some_and(|firer| {
            (weapon.use_fire_particles && firer.seldom.fire_particle_system.system().is_some())
                || (weapon.is_railgun && firer.seldom.railgun_particle_system.system().is_some())
                || (weapon.use_spark_particles
                    && firer.seldom.spark_particle_system.system().is_some())
        })
    {
        return None;
    }

    // Spawner weapon: gamemd's Fire_At short-circuits here. It calls
    // `SpawnManagerClass::SetTarget` and returns NULL — no bullet, no damage,
    // no detonation effects, and no rearm timer write (the rearm write lives
    // further down Fire_At, past this branch). Because the branch returns above
    // the first random draw as well as above bullet allocation, a spawner fire
    // consumes zero scenario-RNG draws natively.
    //
    // GetFireError T35 (`0x006FC606`) has already refused a launch from a
    // bridge-side cell (`IsOnBridge_ForFiring 0x00703B10`), from a paralysed
    // firer, and with no spawn out of regeneration (REARM).
    if weapon.spawner {
        world.fire_answers.note_visit_cross_write();
        let alive = world
            .substrate
            .entities
            .get(snap.stable_id)
            .and_then(|e| e.spawn_manager())
            .map(|m| m.count_alive_spawns())
            .unwrap_or(0);
        if alive > 0 {
            out.spawn_target_updates.push((snap.stable_id, snap.target));
        }
        //6FDF30/4D occurs even though this path returns no Bullet. It adds
        // no Scenario draw, rearm write or detach; SetTarget keeps its owner.
        reveal_on_fire(
            world.playfield_bounds(),
            world.playfield_size_height(),
            world.object_placement_scope_depth(),
            &world.substrate.occupancy,
            &mut world.substrate.entities,
            &mut world.substrate.discovery_follow_ups,
            &world.interner,
            &mut world.terrain_objects,
            &world.session,
            &mut world.fog,
            &world.house_alliances,
            &mut world.houses,
            &world.reveal_viewers,
            &world.map.path_grid,
            &world.map.resolved_terrain,
            &mut world.dirty_cells,
            &mut world.power_states,
            &world.trigger_runtime,
            rules,
            snap.stable_id,
            snap.target,
            weapon.reveal_on_fire,
            FireDisclosurePath::Spawner,
        );
        return None;
    }

    // `TechnoClass::Fire_At @ 0x006FDF5D..0x006FDF9D`: a `DrainWeapon=yes`
    // weapon (`WeaponType+0x142`) against a Techno whose type is
    // `Drainable=yes` (`+0x5EF`, read at `0x006FDF7B`) calls the link
    // installer `0x0070FD70`, then `Assign_Target(NULL)` (`[vtable+0x3C8]`
    // at `0x006FDF97`, applied where the link is installed) and returns NULL
    // — no bullet, no rearm, no report — so the shot below never runs. A
    // DrainWeapon aimed at anything else takes the `0x006FDE03` exit
    // (its identity is UNCHECKED; unreachable in stock, where the selection
    // ladder's arm K only picks the DrainWeapon against a Drainable target).
    if weapon.drain_weapon {
        world.fire_answers.note_visit_cross_write();
        if let TargetKind::Entity(target_id) = snap.target
            && world
                .interner
                .object_type(target_type_ref, rules)
                .is_some_and(|target_obj| target_obj.drainable)
        {
            out.drain_links.push((snap.stable_id, target_id));
        }
        return None;
    }

    // `0x006FE095..0x006FE245`: the target argument and its coordinate. A
    // `SprayAttack=` type (TechnoType `+0x691`) aims at one of eight fixed
    // offsets around itself instead, the first picked by a Scenario draw;
    // retail sets the key on no type, so that branch is dormant and not
    // ported. Otherwise an `AreaFire=` weapon (`+0x150`,
    // `0x006FE140..0x006FE1D8`) fires at the cell under the firer: GetCoords
    // (vt+0x48) XY /256 toward zero, packed to 16 bits, Map `0x005657A0`.
    // That cell's own GetCoords (`0x00486840`: centre XY and ground height,
    // not vt+0x58's bridge deck) becomes the target coordinate, and Map
    // `0x00565730` looks the same cell up again as the new target. Every later
    // step reads these: CreateBullet, the Inviso placement, the beams and
    // RevealOnFire, which a Cell skips (`0x006FF6D4`). TarCom, which GetFLH and
    // the estimate debit read, keeps the victim. Infantry GetFireError refuses
    // an AreaFire shot off its own cell (`0x0051CB08`); a Unit fires it from
    // range, so a Chaos Drone's gas rises around the drone, not the victim. A
    // fixture without terrain has no cell and keeps the victim.
    let area_fire_cell = (weapon.area_fire && combat_weapon::is_not_spray_attack(obj))
        .then(|| {
            object_get_coords(
                &world.substrate.entities,
                &world.substrate.voxel_anims,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                snap.stable_id,
            )
        })
        .flatten()
        .and_then(|coord| packed_map_cell(world.map.resolved_terrain.as_ref(), coord.x, coord.y));
    // The Object local FireAt took at entry (`0x006FDD88..0x006FDDA1`),
    // which the retarget leaves alone; the Inviso OnBridge copy reads it.
    let entry_target = snap.target;
    let area_fire_snap;
    let (snap, (target_rx, target_ry, target_sub_x, target_sub_y)) = match area_fire_cell {
        Some((rx, ry)) => {
            area_fire_snap = AttackerSnapshot {
                target: TargetKind::Cell(rx, ry),
                ..*snap
            };
            (&area_fire_snap, cell_center_coords(rx, ry))
        }
        None => (snap, (target_rx, target_ry, target_sub_x, target_sub_y)),
    };

    let burst = world
        .substrate
        .entities
        .get(snap.stable_id)
        .map(|entity| entity.seldom.weapon_burst)
        .unwrap_or_default();
    let burst_index = burst.index();
    let prepared = prepared.filter(|prep| {
        area_fire_cell.is_none() && prep.matches_snap(snap, selected.index, burst_index)
    });
    #[cfg(debug_assertions)]
    if let Some(prep) = prepared.as_deref() {
        let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
        );
        let live_prep = dummy.detached_touches(|| {
            let (slot, firer) = world.substrate.entities.get_in_hot_slot(snap.stable_id)?;
            let mission = world.substrate.entities.mission_at(slot);
            let target_status = match snap.target {
                TargetKind::Entity(tid) => world.substrate.entities.status(tid)?,
                TargetKind::Cell(..) => return None,
            };
            try_prepare_shot(
                &world.substrate.entities,
                &world.substrate.voxel_anims,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                &world.houses,
                world.map.resolved_terrain.as_ref(),
                &dummy,
                rules,
                slot,
                firer,
                obj,
                mission,
                snap.target,
                (target_rx, target_ry, target_sub_x, target_sub_y),
                target_status,
                &selected,
            )
        });
        if let Some(live) = live_prep.0 {
            debug_assert_eq!(prep.fire, live.fire, "prepared fire_coord diverged");
            debug_assert_eq!(
                prep.launch_source, live.launch_source,
                "prepared launch_source diverged"
            );
            debug_assert_eq!(
                prep.base_damage, live.base_damage,
                "prepared base_damage diverged"
            );
            debug_assert_eq!(prep.impact, live.impact, "prepared impact diverged");
            debug_assert_eq!(prep.launch, live.launch, "prepared launch diverged");
            debug_assert_eq!(
                prep.target_on_bridge, live.target_on_bridge,
                "prepared target_on_bridge diverged"
            );
            debug_assert_eq!(
                prep.alternate_single_burst, live.alternate_single_burst,
                "prepared alternate_single_burst diverged"
            );
        }
    }
    let tarcom = fireat_tarcom(&world.substrate.entities, snap);
    let warhead = selected.warhead;
    struct ShotGeometryHead {
        fire: super::fire_coord::FireCoordinate,
        launch_source: FireAtLaunchSource,
        prism_support_count: i32,
        base_damage: i32,
        phobos_firepower: crate::util::native_x87::NativeF64Bits,
        alternate_single_burst: bool,
    }
    let mut geometry_head = if let Some(prep) = prepared.as_deref() {
        ShotGeometryHead {
            fire: prep.fire,
            launch_source: prep.launch_source,
            prism_support_count: 0,
            base_damage: prep.base_damage,
            phobos_firepower: prep.phobos_firepower,
            alternate_single_burst: prep.alternate_single_burst,
        }
    } else {
        let fire = super::fire_coord::fire_coordinate(
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            world.session.binary_frame(),
            rules,
            &super::fire_coord::FireSource {
                tar_com: tarcom,
                ..super::fire_coord::FireSource::from(snap)
            },
            obj,
            selected.index,
            burst_index,
            crate::rules::flh::Flh::default(),
        );
        let launch_source = fireat_launch_source(
            &world.substrate.entities,
            &world.substrate.voxel_anims,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            rules,
            snap,
            &fire,
            weapon,
        );
        let prism_support_count = world
            .substrate
            .entities
            .get(snap.stable_id)
            .map_or(0, |entity| entity.building.prism_support_count.count());
        let bunker = (snap.category != EntityCategory::Structure)
            .then(|| {
                world
                    .substrate
                    .entities
                    .get(snap.stable_id)
                    .and_then(|firer| firer.bunker.link().installed_in())
                    .and_then(|id| world.substrate.entities.get(id))
                    .and_then(|building| world.interner.object_type(building.type_ref(), rules))
            })
            .flatten();
        let damage_stages = fire_damage_stages(
            &world.substrate.entities,
            &world.houses,
            rules,
            snap,
            obj,
            is_garrison,
            world.session.extra_upgrade_crates(),
            bunker,
        );
        let base_damage = damage::attacker::fire_damage(
            weapon.damage,
            weapon.fire_damage_zeroed(),
            &damage_stages,
        );
        let phobos_firepower = phobos_firepower_multiplier(&damage_stages);
        let alternate_single_burst = rules.alternates_single_burst_unit_sides()
            && snap.category == crate::map::entities::EntityCategory::Unit
            && weapon.burst == 1
            && world
                .substrate
                .entities
                .get(snap.stable_id)
                .and_then(|firer| {
                    combat_weapon::get_weapon_record(
                        firer,
                        obj,
                        selected.index,
                        &world.substrate.entities,
                        rules,
                        &world.interner,
                    )
                })
                .is_some_and(|record| record.flh.lateral != 0);
        ShotGeometryHead {
            fire,
            launch_source,
            prism_support_count,
            base_damage,
            phobos_firepower,
            alternate_single_burst,
        }
    };
    if let Some(launch) = launch_override {
        geometry_head.fire.coord = launch.coord;
        geometry_head.fire.offset_y = launch.offset_y;
        geometry_head.launch_source = fireat_launch_source(
            &world.substrate.entities,
            &world.substrate.voxel_anims,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            rules,
            snap,
            &geometry_head.fire,
            weapon,
        );
    }
    let ShotGeometryHead {
        fire,
        launch_source,
        prism_support_count,
        base_damage,
        phobos_firepower,
        alternate_single_burst,
    } = geometry_head;
    if weapon.disk_laser {
        world.fire_answers.note_visit_cross_write();
        let disk_id = world.construct_disk_laser();
        let rof_record = world
            .substrate
            .entities
            .get(snap.stable_id)
            .and_then(|firer| {
                combat_weapon::get_weapon_record(
                    firer,
                    obj,
                    selected.index,
                    &world.substrate.entities,
                    rules,
                    &world.interner,
                )
            });
        let rof_weapon = rof_record.as_ref().and_then(|record| record.weapon(rules));
        let rof_occupant = rof_record
            .as_ref()
            .and_then(|record| record.air_garrison.map(|crew| crew.fire_index));
        let next_index = burst.next_index();
        let rof = fireat_get_rof_for_occupant(
            &mut world.scenario_rng,
            &world.substrate,
            &world.interner,
            &world.houses,
            rules,
            snap,
            obj,
            rof_weapon,
            next_index,
            rof_occupant,
        );
        if let Some((entity, rearm_timer)) = world
            .substrate
            .entities
            .get_mut_with_rearm_timer(snap.stable_id)
        {
            let charge_turret_delays = weapon.charge_turret_delays(rules.phobos());
            let burst_slot = if weapon.burst > 1 {
                next_index.wrapping_sub(1)
            } else {
                0
            };
            entity.rearm_after_fire(
                rearm_timer,
                binary_frame as i32,
                rof,
                charge_turret_delays,
                burst_slot,
            );
            entity
                .seldom
                .weapon_burst
                .complete_shot(burst::burst_slots_for_shot(
                    weapon.burst,
                    snap.category,
                    rules.npatch_fixes(),
                    alternate_single_burst,
                ));
        }
        let weapon_id = world.interner.intern(selected.weapon_id);
        world.fire_disk_laser(
            disk_id,
            Some(snap.stable_id),
            Some(snap.target),
            Some(weapon_id),
            base_damage,
        );
        return None;
    }
    let ProjectileDelivery {
        collision,
        ballistic,
        vertical,
        launch_scatter_is_flak,
        guidance,
        ..
    } = classify_projectile_delivery(weapon, rules);
    // `CreateBullet @ 0x0046B050` (called at `0x006FE55D`) takes the bullet's
    // unique id (`0x00410230`) before the launch math, so a launch that then
    // fails has still spent one.
    let bullet_id = world.substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut world.native_unique_ids);
    fireat_estimate_debit(
        &mut world.substrate.entities,
        &world.interner,
        &world.session,
        &world.houses,
        rules,
        snap.stable_id,
        tarcom,
        obj,
        weapon,
    );
    let mut planned: Option<Vec<super::fire_plan::PlanBullet>> = None;
    let launched_weapon = {
        let origin = launch_source.coord;
        let projectile_type = rules.weapon_projectile(weapon);
        let (target, frozen_target_position, launch_vel_speed, target_on_bridge) =
            if let Some(prep) = prepared.as_deref() {
                (
                    prep.projectile_target,
                    prep.impact,
                    prep.launch,
                    prep.target_on_bridge,
                )
            } else {
                let impact_world_z_leptons = attack_world_z_leptons(
                    snap.target,
                    &world.substrate.entities,
                    &world.terrain_objects,
                    world.map.resolved_terrain.as_ref(),
                );
                let origin_world_z_leptons = fire.source_z;
                let impact = ProjectileCoord::new(
                    i32::from(target_rx) * 256 + target_sub_x.to_num::<i32>(),
                    i32::from(target_ry) * 256 + target_sub_y.to_num::<i32>(),
                    impact_world_z_leptons,
                );
                let target = crate::sim::combat::target_projectile_target(
                    snap.target,
                    &world.terrain_objects,
                    world.map.resolved_terrain.as_ref(),
                );
                let launch_geometry = fireat_launch_aim(
                    &world.substrate.entities,
                    &world.substrate.voxel_anims,
                    &world.interner,
                    &world.terrain_objects,
                    &world.session,
                    &world.houses,
                    world.map.resolved_terrain.as_ref(),
                    rules,
                    snap,
                    weapon,
                    launch_source.coord,
                    match area_fire_cell {
                        Some((rx, ry)) => crate::sim::projectile::cell_ground_coord(
                            world.map.resolved_terrain.as_ref(),
                            rx,
                            ry,
                        ),
                        None => super::fire_coord::effect_target_coordinate(
                            &world.substrate.entities,
                            &world.interner,
                            &world.terrain_objects,
                            world.map.resolved_terrain.as_ref(),
                            &world.map.shared_cell_dummy,
                            rules,
                            crate::sim::combat::target_projectile_target(
                                snap.target,
                                &world.terrain_objects,
                                world.map.resolved_terrain.as_ref(),
                            ),
                        )
                        .unwrap_or(impact),
                    },
                    tarcom,
                );
                let frozen_target_position = impact;
                let aim = launch_geometry.aim;
                let delta =
                    ProjectileCoord::new(aim.x - origin.x, aim.y - origin.y, aim.z - origin.z);
                let delta = match launch_scatter_is_flak {
                    Some(flak) => {
                        let range = world.substrate.entities.get(snap.stable_id).map_or(
                            weapon.range_leptons,
                            |firer| {
                                combat_weapon::weapon_range(
                                    firer,
                                    obj,
                                    selected.index,
                                    &world.substrate.entities,
                                    rules,
                                    &world.interner,
                                )
                            },
                        );
                        let bounds = crate::sim::projectile::launch::fireat_scatter_bounds(
                            flak,
                            rules.combat_damage.ballistic_scatter,
                        );
                        let bounds = if rules.ares() {
                            projectile_type.map_or(bounds, |kind| {
                                kind.bullet_type_ext.launch_scatter_bounds(
                                    flak,
                                    rules.combat_damage.ballistic_scatter,
                                )
                            })
                        } else {
                            bounds
                        };
                        crate::sim::projectile::launch::fireat_launch_scatter(
                            delta,
                            bounds,
                            range,
                            flak,
                            &mut world.scenario_rng,
                        )
                    }
                    None => delta,
                };
                use crate::sim::projectile::launch::{FireAtLaunch, fireat_launch, high_arc_root};
                let raw_source = ProjectileCoord::new(
                    i32::from(snap.pos_rx) * 256 + snap.sub_x.to_num::<i32>(),
                    i32::from(snap.pos_ry) * 256 + snap.sub_y.to_num::<i32>(),
                    origin_world_z_leptons,
                );
                let current_target = tarcom;
                let target_location = |target: TargetKind| -> Option<ProjectileCoord> {
                    match target {
                        TargetKind::Entity(id) => object_get_coords(
                            &world.substrate.entities,
                            &world.substrate.voxel_anims,
                            &world.terrain_objects,
                            world.map.resolved_terrain.as_ref(),
                            id,
                        ),
                        TargetKind::Cell(rx, ry) => {
                            use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
                            let cell = get_cellclass_fallback(
                                world.map.resolved_terrain.as_ref(),
                                i32::from(rx),
                                i32::from(ry),
                            );
                            let (x, y, level, slope) = match cell {
                                CellRef::Real(cell) => (
                                    i32::from(cell.rx as i16),
                                    i32::from(cell.ry as i16),
                                    cell.level,
                                    cell.slope_type,
                                ),
                                CellRef::Dummy { cell } => {
                                    let cell = cell.snapshot();
                                    (
                                        cell.coord.0,
                                        cell.coord.1,
                                        cell.level as u8,
                                        cell.slope_type,
                                    )
                                }
                            };
                            let x = x * 256 + 128;
                            let y = y * 256 + 128;
                            Some(ProjectileCoord::new(
                                x,
                                y,
                                crate::util::lepton::ground_height_leptons(level, slope, x, y)
                                    .expect("native target cell slope"),
                            ))
                        }
                    }
                };
                let flh_origin_z = fire.coord.z;
                let body_heading = world
                    .substrate
                    .entities
                    .body_facing_current(snap.stable_id, binary_frame)
                    .unwrap_or_else(|| snap.hull_facing.current(binary_frame));
                let directed_heading = projectile_type
                    .filter(|projectile| projectile.dropping || projectile.rot != 0)
                    .map(|_| {
                        let source = world.substrate.entities.get(snap.stable_id);
                        match snap.category {
                            EntityCategory::Unit if obj.has_turret => source
                                .and_then(|source| source.barrel_facing.as_ref())
                                .map_or(0, |facing| facing.current(binary_frame)),
                            EntityCategory::Unit | EntityCategory::Infantry => body_heading,
                            EntityCategory::Aircraft => source
                                .and_then(|source| source.barrel_facing.as_ref())
                                .map_or(0, |facing| facing.current(binary_frame)),
                            EntityCategory::Structure => fire.aim_facing16,
                        }
                    });
                let current_target_coord = (ballistic && !weapon.lobber)
                    .then(|| current_target.and_then(target_location))
                    .flatten();
                let pivot_z = if snap.category == EntityCategory::Infantry {
                    flh_origin_z
                } else {
                    raw_source.z
                };
                let voxel = projectile_type.is_some_and(|projectile| projectile.voxel);
                let building_pitch_height = (!ballistic && !voxel && delta.z.wrapping_abs() > 200)
                    .then_some(current_target)
                    .flatten()
                    .and_then(|target| match target {
                        TargetKind::Entity(id) => world.substrate.entities.get(id),
                        TargetKind::Cell(_, _) => None,
                    })
                    .filter(|target| target.category() == EntityCategory::Structure)
                    .and_then(|target| world.interner.object_type(target.type_ref(), rules))
                    .map(|target_type| {
                        rules
                            .building_launch_height(target_type)
                            .wrapping_mul(200)
                            .wrapping_sub(pivot_z)
                    });
                let voxel_downward = (!ballistic && voxel).then(|| {
                    target_location(snap.target)
                        .expect("live native FireAt target")
                        .z
                        < raw_source.z
                });
                let radial_index =
                    world
                        .substrate
                        .entities
                        .get_mut(snap.stable_id)
                        .map_or(0, |source| {
                            source
                                .seldom
                                .weapon_burst
                                .take_radial_index(obj.radial_fire_segments)
                        });
                let launch = fireat_launch(FireAtLaunch {
                    radial_segments: obj.radial_fire_segments,
                    radial_index,
                    body_heading,
                    delta,
                    speed: launch_geometry.speed,
                    vertical: vertical.is_some(),
                    homing: guidance.is_some(),
                    heading: directed_heading,
                    arcing: ballistic,
                    gravity: crate::sim::projectile::projectile_gravity(
                        rules.general.gravity,
                        collision.gravity(),
                        collision.floater,
                    ),
                    high_root: high_arc_root(weapon.lobber, raw_source, current_target_coord),
                    voxel_downward,
                    building_pitch_height,
                })
                .map(|res| (res.velocity, res.speed));
                let target_on_bridge = super::projectile_delivery::target_on_bridge(
                    &world.substrate.entities,
                    crate::sim::combat::target_projectile_target(
                        entry_target,
                        &world.terrain_objects,
                        world.map.resolved_terrain.as_ref(),
                    ),
                );
                (target, frozen_target_position, launch, target_on_bridge)
            };
        if let Some((velocity, launch_speed)) = launch_vel_speed {
            let damage_multiplier = match snap.building_shot {
                Some(super::BuildingShot::Delayed { .. }) => {
                    world.substrate.take_support_bonus(snap.stable_id, rules)
                }
                _ => ProjectilePayload::UNSCALED,
            };
            let base_damage = match snap.building_shot {
                Some(super::BuildingShot::Delayed { .. }) if rules.ares() => base_damage
                    .wrapping_add(ares_prism_shot_damage_add(
                        &world.substrate.entities,
                        &world.interner,
                        snap.stable_id,
                        rules,
                    )),
                _ => base_damage,
            };
            let (warhead_id, projectile_id, weapon_id) = if let Some(prep) = prepared.as_deref() {
                (
                    prep.warhead_interned
                        .unwrap_or_else(|| world.interner.intern(&warhead.id)),
                    projectile_type.map(|kind| {
                        prep.projectile_interned
                            .unwrap_or_else(|| world.interner.intern(&kind.id))
                    }),
                    prep.weapon_interned
                        .unwrap_or_else(|| world.interner.intern(selected.weapon_id)),
                )
            } else {
                (
                    world.interner.intern(&warhead.id),
                    projectile_type.map(|kind| world.interner.intern(&kind.id)),
                    world.interner.intern(selected.weapon_id),
                )
            };
            let payload =
                ProjectilePayload::new(base_damage, warhead_id, projectile_id, weapon.bright)
                    .with_installed_weapon(Some(weapon_id))
                    .with_damage_multiplier(damage_multiplier);
            let payload = if rules.ares_form() {
                payload.with_ares_range(
                    projectile_type
                        .filter(|kind| kind.ranged)
                        .map(|_| weapon.ares_projectile_range),
                )
            } else {
                payload
            };
            let payload = if rules.phobos() {
                payload.with_firepower_multiplier(phobos_firepower)
            } else {
                payload
            };
            let burst_count = kratos_burst.map_or(1, |burst| burst.count.max(1));
            let start_index = kratos_burst.map_or(0, |burst| burst.start.clamp(0, burst_count - 1));
            let end_index =
                kratos_burst.map_or(1, |burst| burst.end.clamp(start_index + 1, burst_count));
            let mut launched_any = false;
            for burst_index in start_index..end_index {
                let first_shot = burst_index == start_index;
                let (bullet_id, native_unique_id) = if first_shot {
                    (bullet_id, native_unique_id)
                } else {
                    (
                        world.substrate.allocate_stable_id(),
                        next_native_runtime_id(&mut world.native_unique_ids),
                    )
                };
                let velocity = match kratos_burst {
                    Some(burst) if burst.radial => super::fire_coord::kratos_radial_fire_velocity(
                        burst.facing,
                        burst_count,
                        burst.radial_angle,
                        burst.radial_z,
                        burst_index,
                        launch_speed,
                    ),
                    _ => velocity,
                };
                let bullet = super::FiredBullet {
                    native_unique_id,
                    source_id: attacker_override.unwrap_or(snap.stable_id),
                    target,
                    target_position: frozen_target_position,
                    payload,
                    max_speed: weapon.speed,
                    origin,
                    velocity,
                    speed: if guidance.is_some() {
                        crate::sim::projectile::projectile_velocity_magnitude(velocity)
                            .clamp(0.0, f64::from(u16::MAX)) as u16
                    } else {
                        launch_speed.clamp(0, i32::from(u16::MAX)) as u16
                    },
                    target_on_bridge,
                    ares_nuke_sw: None,
                };
                let shot = super::fire_plan::NativeShot {
                    shooter: snap.stable_id,
                    target: snap.target,
                    target_cell: (target_rx, target_ry),
                    slot: selected.module_slot(),
                    weapon,
                    weapon_name: selected.weapon_id,
                    bullet_id,
                    bullet,
                };
                if first_shot {
                    let plan = super::fire_plan::fire_plan_ask(
                        &world.trigger_runtime,
                        &world.interner,
                        rules,
                        &shot,
                    )
                    .and_then(|ask| super::fire_plan::fire_plan(world.decide(rules, ask)));
                    match plan {
                        None => {
                            launched_any |= super::admit_techno_fired_bullet(
                                world, rules, weapon, bullet_id, bullet,
                            );
                        }
                        Some(plan) => {
                            world.fire_answers.note_visit_cross_write();
                            planned = Some(super::fire_plan::launch_fire_plan(
                                world, rules, &shot, &plan,
                            ));
                            launched_any = true;
                        }
                    }
                } else {
                    launched_any |=
                        super::admit_techno_fired_bullet(world, rules, weapon, bullet_id, bullet);
                }
            }
            launched_any.then_some(weapon_id)
        } else {
            None
        }
    };

    // A failed launch resumes at `0x006FF749`, past the rest of the shot
    // (`0x006FF031..0x006FF743`): the occupant advance, recoil, particle
    // systems, the burst step, GetROF and its draws, the rearm, the muzzle
    // anim, Report, the laser/bolt/wave, DecreaseAmmo (`0x006FF656`), the
    // `+0x3BC` 15-frame timer (`0x006FF4B0`), RevealOnFire and the `+0x120`
    // store, so the firer may try again next frame. The tail from
    // `0x006FF749` still runs.
    let Some(weapon_id) = launched_weapon else {
        fireat_tail(world, rules, snap, weapon, None, effects);
        return None;
    };
    // Kratos `FireWeapon` (`Ext/Helper/Weapon.cpp:309..322`): after the shot's
    // effects, the shooter's `AttachEffect::FeedbackAttach` runs the weapon's
    // `Feedback*` groups.
    world.kratos_ae_feedback(snap.stable_id, &weapon.id, rules);
    // Kratos `FireSuperEffect::OnFire` and `ExtraFireEffect::OnFire`: the
    // shot's weapon slot and target drive holder AEs after a successful launch.
    // `AttachFire::FireCustomWeapon` bypasses TechnoClass::Fire, so custom
    // shots do not re-enter ExtraFire.
    world.kratos_ae_on_fire_target(
        snap.stable_id,
        selected.index,
        (snap.pos_rx, snap.pos_ry),
        (target_rx, target_ry),
        snap.target,
        apply_override_weapon,
        rules,
        overlay_registry,
        effects,
    );
    // The bullet the rest of FireAt reads: a plan's first, if any.
    let shot_bullet = match &planned {
        None => Some(bullet_id),
        Some(plan) => plan.first().map(|&(id, _)| id),
    };

    let (report_sound_id, muzzle_anim) = if let Some(prep) = prepared.as_deref() {
        let report_sound_id = if prep.has_report_sound {
            prep.report_sound_interned.or_else(|| {
                let sequence = world
                    .substrate
                    .entities
                    .get(snap.stable_id)
                    .map_or(0, |firer| firer.techno_ctor_random_word());
                per_shot_report(weapon, obj.is_gattling, sequence)
                    .map(|report| world.interner.intern(report))
            })
        } else {
            None
        };
        let muzzle_anim = if prep.has_muzzle_anim {
            prep.muzzle_anim_interned.or_else(|| {
                super::fire_coord::muzzle_anim_name(
                    weapon,
                    fire.aim_facing16,
                    false,
                    prep.in_open_transport,
                    rules.ares(),
                    rules.ra2(),
                )
                .map(|name| world.interner.intern(name))
            })
        } else {
            None
        };
        (report_sound_id, muzzle_anim)
    } else {
        let sequence = world
            .substrate
            .entities
            .get(snap.stable_id)
            .map_or(0, |firer| firer.techno_ctor_random_word());
        let report_sound_id = per_shot_report(weapon, obj.is_gattling, sequence)
            .map(|report| world.interner.intern(report));
        let in_open_transport = world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|firer| firer.passenger_role().in_open_transport());
        let muzzle_anim = super::fire_coord::muzzle_anim_name(
            weapon,
            fire.aim_facing16,
            snap.garrison.is_some(),
            in_open_transport,
            rules.ares(),
            rules.ra2(),
        )
        .map(|name| world.interner.intern(name));
        (report_sound_id, muzzle_anim)
    };
    #[cfg(any(test, feature = "test-support"))]
    let facing = (snap.hull_facing.current(binary_frame) >> 8) as u8;
    out.fire_events.push(SimFireEvent {
        attacker_id: snap.stable_id,
        #[cfg(any(test, feature = "test-support"))]
        weapon_slot: selected.slot,
        weapon_id,
        weapon_index: selected.index,
        #[cfg(any(test, feature = "test-support"))]
        facing,
        #[cfg(any(test, feature = "test-support"))]
        origin_snapshot: FireOriginSnapshot { facing },
        target: snap.target,
        report_sound_id,
        fire_coord: launch_source.coord,
        fire_offset_y: launch_source.offset_y,
        muzzle_anim,
        occupied_building: snap.garrison.is_some(),
        firer_category: snap.category,
    });

    // `TechnoClass::FireAt @ 0x006FF031..0x006FF085`, right after
    // `BulletClass::Fire`: an occupied building advances its firing occupant,
    // `(+0x69C + 1) % occupants`. Everything after reads the new index: the
    // rearm below (`GetROF` at `0x006FF289` takes the building's weapon
    // through `BuildingClass::GetWeapon @ 0x004526F0`, i.e. the NEXT
    // occupant's ROF and Burst) and the shot's own kill credit, since its
    // Inviso bullet detonates later in its own AI (possibly this frame's
    // Logic tail, once its impact/fuse admits it).
    if is_garrison && let Some(building) = world.substrate.entities.get_mut(snap.stable_id) {
        building
            .passenger_role_mut()
            .occupants_mut()
            .advance_fire_index(selected.air_garrison.map(|crew| crew.fire_index));
    }
    // Techno6FF0B7..6FF15B: only a successfully launched shot arms recoil.
    // FireAt6FF0BB dispatches HasTurret; Building4527D0 includes upgrades,
    // while recoil configuration and state still belong to the host.
    if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id) {
        let has_turret = if entity.category() == EntityCategory::Structure {
            entity
                .building_upgrades()
                .has_turret(obj, rules, &world.interner)
        } else {
            obj.has_turret
        };
        // Phobos `TechnoClass_FireAt_TurretRecoil` (`0x6FF0DD`,
        // `Ext/Techno/Hooks.Firing.cpp:820-833`): a weapon whose
        // `TurretRecoil.Suppress=yes` skips the whole recoil arm, leaving the
        // turret and barrel at rest. The shot, rearm and other FireAt tails
        // are unchanged.
        //
        // The same hook replaces the arm for a Phobos game. Its
        // `UnitExt::RecordRecoilData` (`Ext/Unit/Body.cpp:423-460`) is the arm
        // for a ground Unit and zeroes both parts' travel first; the extension
        // documents VehicleType only, and Phobos's non-Unit skip would delete
        // stock building recoil, so non-Units keep the native arm here.
        let phobos = rules.phobos();
        if !weapon.turret_recoil_suppressed(phobos) {
            if phobos && entity.category() == EntityCategory::Unit {
                entity.record_phobos_voxel_recoil(has_turret);
            } else {
                entity.fire_voxel_recoil(has_turret);
            }
        }
    }
    // FireAt6FF15F..6FF1A7: a UseFireParticles weapon with no live +304
    // system builds its AttachedParticleSystem as the Spark arm below does.
    let launch = glam::IVec3::new(
        launch_source.coord.x,
        launch_source.coord.y,
        launch_source.coord.z,
    );
    if weapon.use_fire_particles
        && world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|firer| firer.seldom.fire_particle_system.system().is_none())
    {
        world.fire_answers.note_visit_cross_write();
        let system = fireat_attached_system(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            world.map.resolved_terrain.as_ref(),
            world.map.smudge_grid.as_ref(),
            &mut world.alpha_shapes,
            rules,
            weapon,
            snap,
            launch,
        );
        if let Some(system) = system {
            world
                .substrate
                .particle_systems
                .link_to_owner_fire_slot(system);
        }
        if let Some(firer) = world.substrate.entities.get_mut(snap.stable_id) {
            let note = firer.note_names();
            firer.bind_fire_particle_system(system, note);
        }
    }
    // FireAt6FF1AD..6FF1F5: after successful Bullet::Fire and recoil, before
    // burst/GetROF/rearm. The coordinate is the retained launch-source local
    // [ESP+44], not a later recomputation. Constructor62DC50 owns identity,
    // registration and target derivation; its result owns Techno+308 liveness.
    if weapon.use_spark_particles
        && world
            .substrate
            .entities
            .get(snap.stable_id)
            .is_some_and(|firer| firer.seldom.spark_particle_system.system().is_none())
    {
        world.fire_answers.note_visit_cross_write();
        let system = fireat_attached_system(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            world.map.resolved_terrain.as_ref(),
            world.map.smudge_grid.as_ref(),
            &mut world.alpha_shapes,
            rules,
            weapon,
            snap,
            launch,
        );
        if let Some(firer) = world.substrate.entities.get_mut(snap.stable_id) {
            let note = firer.note_names();
            firer.bind_spark_particle_system(system, note);
        }
    }
    // FireAt6FF1FB..6FF26E: an IsRailgun weapon with no live +314 system runs
    // the line damage from the launch source, then builds the Railgun system
    // from there to the coordinate it returns, with no target and no House.
    // Ares TechnoClass_Fire_DetachedRailgun (Ares.dll 1004D0C0, hook
    // 0x6FF1FB) enters for IsDetachedRailgun regardless of both tests, and
    // DetachedRailgun2 (1004D0F0, hook 0x6FF26E) then skips the +314 store.
    let detached = rules.ares() && weapon.ares_visuals.is_detached_railgun;
    if detached
        || weapon.is_railgun
            && world
                .substrate
                .entities
                .get(snap.stable_id)
                .is_some_and(|firer| firer.seldom.railgun_particle_system.system().is_none())
    {
        world.fire_answers.note_visit_cross_write();
        let end = super::railgun::line_damage(
            world,
            rules,
            overlay_registry,
            effects,
            &mut out.effects,
            snap.stable_id,
            launch_source.coord,
            snap.target,
            weapon,
        );
        let system = weapon
            .attached_particle_system
            .as_deref()
            .and_then(|name| rules.ps_type_id_by_name(name))
            .and_then(|type_id| {
                spawn_particle_system(
                    &mut world.substrate,
                    &world.interner,
                    &mut world.terrain_objects,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    world.map.resolved_terrain.as_ref(),
                    world.map.smudge_grid.as_ref(),
                    &mut world.alpha_shapes,
                    type_id,
                    glam::IVec3::new(
                        launch_source.coord.x,
                        launch_source.coord.y,
                        launch_source.coord.z,
                    ),
                    None,
                    Some(snap.stable_id),
                    glam::IVec3::new(end.x, end.y, end.z),
                    None,
                    rules,
                )
            });
        if !detached && let Some(firer) = world.substrate.entities.get_mut(snap.stable_id) {
            let note = firer.note_names();
            firer.bind_railgun_particle_system(system, note);
        }
    }
    // GetROF (`0x006FCFA0`) reads its weapon through GetWeapon (vt+0x3F8,
    // `0x006FCFCA`), after the advance above. Preserve a missing weapon:
    // `0x006FCFD2..0x006FCFDD` returns 1 without an RNG draw, rather than
    // reusing the weapon just fired (native `techno_rearm.json` null arm).
    let (rof_weapon, rof_occupant) = if prepared.as_deref().is_some_and(|prep| prep.same_rof_weapon)
    {
        (Some(weapon), None)
    } else {
        let rof_record = world
            .substrate
            .entities
            .get(snap.stable_id)
            .and_then(|firer| {
                combat_weapon::get_weapon_record(
                    firer,
                    obj,
                    selected.index,
                    &world.substrate.entities,
                    rules,
                    &world.interner,
                )
            });
        (
            rof_record.as_ref().and_then(|record| record.weapon(rules)),
            rof_record
                .as_ref()
                .and_then(|record| record.air_garrison.map(|crew| crew.fire_index)),
        )
    };

    let next_index = burst.next_index();
    // `CALL [EDX+0x318]` at `0x006FF289`.
    let rof = fireat_get_rof_for_occupant(
        &mut world.scenario_rng,
        &world.substrate,
        &world.interner,
        &world.houses,
        rules,
        snap,
        obj,
        rof_weapon,
        next_index,
        rof_occupant,
    );

    // `0x006FF274..0x006FF2CB`, all on the firer: the burst step around GetROF,
    // then the rearm (`+0x2EC`) with GetROF's value, which a berserk firer
    // (`+0x298`) halves, signed and toward zero (`0x006FF28F..0x006FF29C`).
    // `0x006FF743` stores the frame in `+0x120`, the since-my-last-shot mark
    // `UnitClass::Facing_Update`'s idle dwell and a Gattling building's idle
    // decay (`0x0043FEF5`) read (the constructor at `0x006F2B9C` is its only
    // other writer).
    // The remainder (`0x006FF2C5`) divides by the Burst of the weapon fired,
    // where GetROF's mid-burst test read the (next) weapon GetWeapon answers.
    if let Some((entity, rearm_timer)) = world
        .substrate
        .entities
        .get_mut_with_rearm_timer(snap.stable_id)
    {
        let rearm = if rules.ares() {
            ares_berserk_rearm_frames(
                rof,
                entity.berserk().is_active().then(|| {
                    obj.techno_combat()
                        .combat()
                        .berserk_rof_multiplier(rules.ares_techno_combat().berserk_rof_multiplier())
                }),
            )
        } else {
            fireat_rearm_frames(rof, entity.berserk().is_active())
        };
        let charge_turret_delays = weapon.charge_turret_delays(rules.phobos());
        let burst_slot = if weapon.burst > 1 {
            next_index.wrapping_sub(1)
        } else {
            0
        };
        entity.rearm_after_fire(
            rearm_timer,
            binary_frame as i32,
            rearm,
            charge_turret_delays,
            burst_slot,
        );
        entity
            .seldom
            .weapon_burst
            .complete_shot(burst::burst_slots_for_shot(
                weapon.burst,
                snap.category,
                rules.npatch_fixes(),
                alternate_single_burst,
            ));
    }
    if let Some(last_fire) = world.substrate.entities.last_fire_frame_mut(snap.stable_id) {
        last_fire.record(binary_frame);
    }
    // TechnoClass::FireAt6FF38F calls VocClass::PlayAt7509E0 before the
    // muzzle constructor6FF3C2. Admit through the shared sound owner here:
    // later Bullet AI can submit a death cue competing for the same pool.
    if let Some(report_id) = report_sound_id
        && sound_enabled_in(&world.receiver_fixture)
    {
        world.sound_events.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(world.interner.resolve(report_id)),
            crate::sim::anim_class::AnimWorldCoord {
                x: launch_source.coord.x,
                y: launch_source.coord.y,
                z: launch_source.coord.z,
            },
        ));
        effects.flush_sound(|| world.client_world(), rules);
    }
    // `0x006FF394..0x006FF43F`, after GetROF: the muzzle anim, appended to the
    // Logic vector behind this shot's bullet.
    if let Some(event) = out.fire_events.last() {
        crate::sim::world::damage_consequences::admit_muzzle_anim(
            world.object_placement_scope_depth(),
            &mut world.substrate,
            &mut world.interner,
            &mut world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &world.session,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.waves,
            &world.effect_anims,
            &mut world.map.resolved_terrain,
            &world.map.shared_cell_dummy,
            &mut world.map.overlay_grid,
            &mut world.map.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            rules,
            event,
        );
        // Sonic6FF470 precedes the independent later-effect ladder.
        if weapon.is_sonic && callbacks_enabled(&world.receiver_fixture) {
            world.fire_answers.note_visit_cross_write();
            commit_fired_wave(
                &mut world.substrate,
                &world.bombs,
                &world.interner,
                &mut world.terrain_objects,
                &world.session,
                &mut world.native_unique_ids,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.active_wave_links,
                &world.houses,
                &world.map,
                &world.power_states,
                rules,
                event,
                0,
                selected.index,
            );
            world.apply_call_follow_ups(rules, effects);
        }
    }
    // 6FF4CC..6FF54B: successful FireAt only, after burst advance and before
    // ammo/RevealOnFire. SpawnLaser recomputes its own current GetFLH.
    super::laser::fired(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        &world.session,
        &mut world.lifecycle_outputs,
        world.map.resolved_terrain.as_ref(),
        &world.map.shared_cell_dummy,
        rules,
        snap.stable_id,
        snap.target,
        selected.index,
        weapon,
        prism_support_count,
    );
    if weapon.is_electric_bolt {
        world.fire_answers.note_visit_cross_write();
    }
    super::electric_bolt::fired(
        &mut world.substrate,
        &world.interner,
        &mut world.terrain_objects,
        &mut world.main_rng,
        &mut world.native_unique_ids,
        &world.house_alliances,
        &mut world.lifecycle_outputs,
        &mut world.lifecycle_test_events,
        &mut world.projectiles,
        &mut world.waves,
        &world.effect_anims,
        world.map.resolved_terrain.as_ref(),
        &world.map.shared_cell_dummy,
        world.map.overlay_grid.as_ref(),
        world.map.smudge_grid.as_ref(),
        &mut world.alpha_shapes,
        world.session.binary_frame(),
        rules,
        snap.stable_id,
        snap.target,
        weapon,
    );
    super::radiation_beam::fired(
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        &mut world.lifecycle_outputs,
        world.map.resolved_terrain.as_ref(),
        &world.map.shared_cell_dummy,
        world.session.binary_frame(),
        rules,
        snap.stable_id,
        snap.target,
        weapon,
        selected.index,
    );
    super::radiation_beam::erupted(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        &mut world.main_rng,
        &mut world.lifecycle_outputs,
        world.map.resolved_terrain.as_ref(),
        world.session.binary_frame(),
        rules,
        snap.stable_id,
        weapon,
    );
    // Mag6FF5F5..6FF650 admits at most one linked Wave. The native Unit
    // constructor/update can reverse its endpoints before returning here.
    if fire_at_effect(weapon) == FireAtEffect::MagneticWave
        && world.active_wave_id(snap.stable_id).is_none()
        && callbacks_enabled(&world.receiver_fixture)
        && let Some(event) = out.fire_events.last()
    {
        commit_fired_wave(
            &mut world.substrate,
            &world.bombs,
            &world.interner,
            &mut world.terrain_objects,
            &world.session,
            &mut world.native_unique_ids,
            &world.fog,
            &world.house_alliances,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            &mut world.active_wave_links,
            &world.houses,
            &world.map,
            &world.power_states,
            rules,
            event,
            3,
            selected.index,
        );
        world.apply_call_follow_ups(rules, effects);
        world.fire_answers.note_visit_cross_write();
    }
    // Ares 3.0 TechnoClass_Fire_OtherWaves (10056E60, hook 0x6FF5F5): a
    // weapon past the four earlier effects and without IsMagBeam creates a TS
    // laser wave (type 2 for `Wave.IsBigLaser`, else 1 for `Wave.IsLaser`)
    // through CreateWave, whatever wave the firer links already; the new wave
    // replaces the link (Techno+0x324).
    if rules.ares()
        && fire_at_effect(weapon) == FireAtEffect::None
        && let Some(wave_type) = weapon.ares_visuals.laser_wave_type()
        && callbacks_enabled(&world.receiver_fixture)
        && let Some(event) = out.fire_events.last()
    {
        world.fire_answers.note_visit_cross_write();
        commit_fired_wave(
            &mut world.substrate,
            &world.bombs,
            &world.interner,
            &mut world.terrain_objects,
            &world.session,
            &mut world.native_unique_ids,
            &world.fog,
            &world.house_alliances,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            &mut world.active_wave_links,
            &world.houses,
            &world.map,
            &world.power_states,
            rules,
            event,
            wave_type,
            selected.index,
        );
        world.apply_call_follow_ups(rules, effects);
    }
    // FireAt6FF65A: shared DecreaseAmmo70D670 (+390) debits only signed>0.
    // Aircraft's override is RET41B900; release/dock retain their own writes.
    if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id)
        && entity.category() != EntityCategory::Aircraft
        && let Some(ammo) = entity.ammo_mut()
    {
        ammo.decrease_by(weapon.ammo_cost());
    }
    // Kratos `StandExtHook.cpp:121` (hook `0x006FF66C`, after DecreaseAmmo):
    // a Stand with `UseMasterAmmo=yes` debits one round from its master and
    // restarts the master's reload clock when the master has ammo.
    if rules.kratos()
        && let Some(master_id) = world
            .substrate
            .entities
            .get(snap.stable_id)
            .and_then(|entity| entity.kratos_attach_effects().stand_link.as_ref())
            .filter(|link| link.data.use_master_ammo)
            .map(|link| link.master)
        && crate::sim::kratos_attach_effect::kratos_entity_alive(
            &world.substrate.entities,
            master_id,
        )
        && world
            .substrate
            .entities
            .get(master_id)
            .and_then(|entity| entity.ammo())
            .is_some_and(|ammo| ammo.current() > 0)
    {
        let master_type_ref = world
            .substrate
            .entities
            .get(master_id)
            .map(|entity| entity.type_ref());
        if let Some(entity) = world.substrate.entities.get_mut(master_id)
            && let Some(ammo) = entity.ammo_mut()
        {
            ammo.decrease_by(1);
        }
        if let Some(object) = master_type_ref.and_then(|type_ref| {
            world.interner.object_type(type_ref, rules)
        }) && let Some(entity) = world.substrate.entities.get_mut(master_id)
        {
            entity.start_reloading_ammo(object, binary_frame as i32);
        }
    }
    // `0x006FF66C`, after DecreaseAmmo (`0x006FF656`): RevealOnFire.
    if reveal_on_fire(
        world.playfield_bounds(),
        world.playfield_size_height(),
        world.object_placement_scope_depth(),
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &mut world.substrate.discovery_follow_ups,
        &world.interner,
        &mut world.terrain_objects,
        &world.session,
        &mut world.fog,
        &world.house_alliances,
        &mut world.houses,
        &world.reveal_viewers,
        &world.map.path_grid,
        &world.map.resolved_terrain,
        &mut world.dirty_cells,
        &mut world.power_states,
        &world.trigger_runtime,
        rules,
        snap.stable_id,
        snap.target,
        weapon.reveal_on_fire,
        FireDisclosurePath::Shot,
    ) {
        world.fire_answers.note_visit_cross_write();
    }

    fireat_tail(world, rules, snap, weapon, shot_bullet, effects);
    // Concrete class FireAt suffixes follow the base tail, including
    // LimboLaunch. Ares reload / Infantry panic and Unit's firing counter /
    // Scalable work stay here for ordinary and direct mission FireAt callers.
    if rules.ares()
        && snap.category == EntityCategory::Infantry
        && weapon.ammo_cost() > 0
        && let Some((entity, status)) = world.substrate.entities.get_mut_with_status(snap.stable_id)
        && !status.in_limbo()
        && let Some(live_type) = world.interner.object_type(entity.type_ref(), rules)
        && live_type.ammo > 0
        && entity
            .ammo()
            .is_some_and(|ammo| ammo.current() < live_type.ammo)
    {
        // Installed Ares InfantryClass_Fire_Ammo10047910, gamemd51DF8C:
        // after a returned Bullet, start the shared reload clock. The
        // Weapon Ammo<=0 arm consumes nothing and does not restart it.
        entity.start_reloading_ammo(live_type, binary_frame as i32);
    }
    // Installed Ares 51DF8C returns 0, so this panic follows its reload.
    if snap.category == EntityCategory::Infantry
        && let Some((entity, mut hot)) = world.substrate.entities.hot_slot_mut(snap.stable_id)
        && let Some(live_type) = world.interner.object_type(entity.type_ref(), rules)
        && crate::sim::infantry::apply_empty_magazine_panic(live_type, entity, hot.status())
        && matches!(
            hot.mission().effective().known(),
            Some(crate::sim::mission::MissionType::Attack | crate::sim::mission::MissionType::Hunt)
        )
    {
        // InfantryClass::FireAt @0x0051DF60, retail gamemd.exe:
        //51DFB4..51DFD6 queues Guard(false) after the fear write. No immediate
        // Commence, target clear, RNG draw, timer write or detach belongs here.
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            hot.mission_mut(),
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        );
    }
    if snap.category == EntityCategory::Unit {
        // UnitFireAt7413D3..741401: only a nonnull base Bullet return
        // restarts a finite, non-full automatic magazine. Re-read the live
        // type after the common tail, before the firing counter/scalable.
        if let Some(entity) = world.substrate.entities.get_mut(snap.stable_id)
            && let Some(live_type) = world.interner.object_type(entity.type_ref(), rules)
            && if rules.ares() {
                // Ares UnitClass_Fire_Ammo10047B30 replaces7413D3:
                // positive Weapon Ammo invokes StartReloading directly.
                weapon.ammo_cost() > 0
            } else {
                live_type.ammo > 0
                    && entity
                        .ammo()
                        .is_some_and(|ammo| ammo.current() < live_type.ammo)
                    && !live_type.manual_reload
            }
        {
            entity.start_reloading_ammo(live_type, binary_frame as i32);
        }
        let frames = world
            .interner
            .object_type(snap.type_id, rules)
            .and_then(|object| rules.unit_shp_read_state_of(object))
            .map_or(0, |layout| layout.firing_frames());
        if let Some(counter) = world
            .substrate
            .entities
            .unit_firing_counter_mut(snap.stable_id)
        {
            crate::sim::animation::commit_unit_firing_counter(counter, frames);
        }
        if let Some(shot_bullet) = shot_bullet
            && let Some(kind) = world
                .projectiles
                .get(shot_bullet)
                .and_then(|bullet| bullet.payload().projectile_type())
                .and_then(|type_id| world.interner.projectile_type(type_id, rules))
        {
            world.projectiles.init_scalable(shot_bullet, kind);
        }
    }
    // Fire741340's last step (74143E..741471): a DisguiseWhenStill= Unit
    // (UnitType+0xD32) starts its disguise blink for the weapon's
    // DisguiseFakeBlinkTime= (+0x13C), read by IsClearlyVisibleTo and the
    // computer's disguise detection.
    if snap.category == EntityCategory::Unit
        && obj.disguise_when_still
        && let Some(disguise) = world
            .substrate
            .entities
            .get_mut(snap.stable_id)
            .and_then(|entity| entity.seldom.disguise.as_mut())
    {
        disguise.start_fire_blink(binary_frame, weapon.disguise_fake_blink_time);
        note_disguise_blink_started(&mut world.scan_batch);
    }
    // Wasm module `Fire` on the shooter and `AttackedBy` on the target
    // object (RFC 0001 appendix 4.3): after the shot completes, for a FireAt
    // that launched its bullet.
    let fire = world
        .trigger_runtime
        .module_listens(vera20k_wasm_ext_abi::triggers::EVENT_FIRE);
    let attacked = world
        .trigger_runtime
        .module_listens(vera20k_wasm_ext_abi::triggers::EVENT_ATTACKED_BY);
    if fire || attacked {
        world.fire_answers.note_visit_cross_write();
        let target = match snap.target {
            TargetKind::Entity(id) => id,
            _ => 0,
        };
        if fire {
            let weapon_type = rules.weapon(selected.weapon_id);
            let weapon = rules
                .weapon_index(selected.weapon_id)
                .map_or(-1, |index| index as i32);
            // A weapon, warhead or projectile binding reaches every shooter
            // using it.
            let warhead = weapon_type
                .and_then(|weapon| weapon.warhead.as_deref())
                .and_then(|warhead| rules.warhead_index(warhead))
                .map_or(-1, |index| index as i32);
            let projectile_type = weapon_type
                .and_then(|weapon| weapon.projectile.as_deref())
                .and_then(|projectile| rules.projectile_index(projectile))
                .map_or(-1, |index| index as i32);
            world.raise_module_event(
                rules,
                effects,
                ModuleEvent {
                    other: target,
                    // A plan's bullets have their own `AttackedBy`.
                    projectile: if planned.is_some() { 0 } else { bullet_id },
                    cell: Some((target_rx, target_ry)),
                    value: selected.module_slot(),
                    id: weapon,
                    weapon,
                    warhead,
                    projectile_type,
                    ..ModuleEvent::new(vera20k_wasm_ext_abi::triggers::EVENT_FIRE, snap.stable_id)
                },
            );
        }
        let attacks = match &planned {
            None => vec![(bullet_id, target)],
            Some(plan) => plan.clone(),
        };
        for (projectile, target) in attacks {
            if attacked && target != 0 {
                world.raise_module_event(
                    rules,
                    effects,
                    ModuleEvent {
                        other: snap.stable_id,
                        projectile,
                        value: selected.module_slot(),
                        ..ModuleEvent::new(
                            vera20k_wasm_ext_abi::triggers::EVENT_ATTACKED_BY,
                            target,
                        )
                    },
                );
            }
        }
    }
    Some(shot_bullet.unwrap_or(bullet_id))
}

/// `TechnoClass::FireAt 0x006FF749..0x006FF939`, which runs after a launched
/// and a failed shot alike: a `LimboLaunch=` weapon takes the firer off the
/// map (`0x006FF7F3`). Its `Parasite=` arm re-fires the launched `bullet`
/// with the firer as its Owner (`0x006FF825`, the tail's one bullet
/// dereference), so a parasite shot is never a failed launch.
///
/// `FireOnce` (`0x006FF8F1..0x006FF929`) then releases a Foot's team
/// mission target and marks its action complete, before the firer's concrete
/// `Assign_Target(NULL)`. It runs after both successful and failed launches.
/// Native execution: `tools/projectile_oracle/fire_once.py`.
///
fn fireat_tail(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    bullet: Option<u64>,
    effects: &mut FrameEffects<'_>,
) {
    if weapon.limbo_launch
        && let Some(launch) = prepare_limbo_launch(
            &mut world.substrate.entities,
            &world.interner,
            &world.session,
            &mut *world.team_script_vm,
            &world.houses,
            snap.stable_id,
            snap.target,
            rules,
        )
    {
        world.fire_answers.note_visit_cross_write();
        world.techno_limbo_with_context(
            snap.stable_id,
            crate::sim::world::UninitContext::new(rules).with_effects(effects),
        );
        finish_limbo_launch(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            &world.houses,
            &world.map,
            &mut world.alpha_shapes,
            snap.stable_id,
            launch,
            weapon,
            bullet,
            rules,
        );
    }
    // FireAt6FF872..6FF8EB uses its explicit argument, on both successful
    // and failed-launch tails. Unit mission Attack(1) bypasses this arm;
    // Buildings take it even on Attack. Keep the real class setter's burst,
    // passive-acquisition and SpawnManager side effects in that owner.
    let distributed = world
        .substrate
        .entities
        .get_with_hot(snap.stable_id)
        .is_some_and(|(entity, hot)| {
            world
                .interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|kind| kind.distributed_fire)
                && (entity.category() == EntityCategory::Structure
                    || hot.mission().current().known()
                        != Some(crate::sim::mission::MissionType::Attack))
        });
    if distributed {
        world
            .substrate
            .entities
            .get_mut(snap.stable_id)
            .unwrap()
            .remember_distributed_fire_target(snap.target);
        world
            .assign_target_represented(snap.stable_id, None, rules, effects)
            .expect("DistributedFire firer retains its concrete target receiver");
    }
    if weapon.fire_once {
        // Native Abstract+0x14 bit 4 admits Foot receivers, not buildings.
        if snap.category != EntityCategory::Structure {
            // Phobos `TechnoClass_FireAt_FireOnce`
            // (`Ext/Techno/Hooks.Firing.cpp:899-911`, hook `0x6FF905`):
            // inside the Foot + non-null team branch, before
            // `TeamClass::Assign_Mission_Target` (`0x006E9050`), an infantry
            // firer marks the next null-target assignment to skip Do_Action.
            let mark_skip_reset = snap.category == EntityCategory::Infantry
                && !weapon.fire_once_reset_sequence(rules.phobos())
                && world.team_script_vm.team_of(snap.stable_id).is_some();
            if mark_skip_reset && let Some(firer) = world.substrate.entities.get_mut(snap.stable_id)
            {
                firer
                    .mission_leaf
                    .arm_infantry_skip_target_change_reset_sequence();
            }
            let playfield_bounds = world.playfield_bounds();
            world.team_script_vm.team_fire_once_complete(
                playfield_bounds,
                &world.substrate.occupancy,
                &mut world.substrate.entities,
                &world.substrate.miners,
                &mut world.substrate.call_follow_ups,
                &world.substrate.voxel_anims,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                &world.house_alliances,
                &world.houses,
                world.map.resolved_terrain.as_ref(),
                world.map.overlay_grid.as_ref(),
                snap.stable_id,
                rules,
            );
            world.apply_call_follow_ups(rules, effects);
        }
        world
            .assign_target_represented(snap.stable_id, None, rules, effects)
            .expect("FireOnce firer retains its concrete target receiver");
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Simulation {
    /// [`fireat_tail`]: the FireOnce release after a launch.
    pub fn fireat_tail_for_test(
        &mut self,
        rules: &RuleSet,
        snap: &AttackerSnapshot,
        weapon: &WeaponType,
        bullet: Option<u64>,
        effects: &mut FrameEffects<'_>,
    ) {
        fireat_tail(self, rules, snap, weapon, bullet, effects);
    }
}

/// What a firer shoots this frame, and its infantry fire latch: a building's
/// request carries the target its visit fired at ([`super::BuildingShot`]);
/// any other firer fires at its live target, the Target (`+0x2B4`) that
/// `UnitClass::Fire_At_Target` (`0x00736DF0`) and an aircraft's Mission_Attack read.
pub(crate) fn shot_target(
    attack_target: super::TarCom,
    building_shot: Option<super::BuildingShot>,
) -> Option<TargetKind> {
    match building_shot {
        Some(shot) => Some(shot.target()),
        None => attack_target.target(),
    }
}

/// FireAt6FE268 GetFLH reads the source's live TarCom, independently of
/// the explicit FireAt target argument (which SprayAttack may replace at
///6FE245). Building calls are synchronous, so no deferred target override is
/// needed. Executed retained/cleared controls: electric_bolt.json.
fn fireat_tarcom(entities: &EntityStore, snap: &AttackerSnapshot) -> Option<TargetKind> {
    entities.attack_target_of(snap.stable_id)
}

/// `TechnoClass::FireAt 0x006FE582..0x006FE622`, right after the bullet is
/// built and before the launch math, so a launch that then fails has debited
/// too. A Foot firer whose locomotor `Is_Moving` (vt `+0x10`) and whose type
/// is not `JumpJet=` (`+0xD94`) marks the bullet (`+0xB4`, read nowhere in the
/// bullet's AI, Fire or Detonate), and a marked bullet skips the debit.
/// Otherwise, unless the BulletType is `Inaccurate=` (`+0x2A2`), a TarCom
/// (`+0x2B4`) that is a Techno has `EstimateDamage(TarCom, weapon)` taken off
/// its retained estimate (`+0x70`). The weapon is the one FireAt just
/// installed on the bullet (`SetWeaponType 0x0046B260`); a shot with no
/// BulletType fires the default Inviso type, which is not Inaccurate.
fn fireat_estimate_debit(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    firer_id: u64,
    tarcom: Option<TargetKind>,
    obj: &ObjectType,
    weapon: &WeaponType,
) {
    let Some(firer) = entities.get(firer_id) else {
        return;
    };
    let foot = matches!(
        firer.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    let marked = foot
        && crate::sim::movement::motion_query::is_moving(firer).unwrap_or(false)
        && !obj.jumpjet;
    let inaccurate = rules
        .weapon_projectile(weapon)
        .is_some_and(|projectile| projectile.inaccurate);
    let Some(TargetKind::Entity(target_id)) = tarcom else {
        return;
    };
    if marked || inaccurate {
        return;
    }
    let estimate = estimated_damage_on(
        &*entities, interner, session, houses, rules, firer_id, target_id, weapon,
    );
    entities.debit_estimated_health(target_id, estimate);
}

/// The rearm duration FireAt stores from GetROF's value: a berserk firer
/// (`TechnoClass+0x298`) halves it, signed and toward zero
/// (`0x006FF28F..0x006FF29C`). Native execution:
/// `tools/spatial_oracle/rearm_timer.py` (`fire` rows).
pub(crate) fn fireat_rearm_frames(get_rof: i32, berserk: bool) -> i32 {
    if berserk { get_rof / 2 } else { get_rof }
}

/// Ares TechnoClass_Fire_BerserkROFMultiplier (Ares.dll 1004A3D0, hook
/// 0x6FF28F) in place of the halving: a berserk firer's GetROF value times
/// its multiplier (`Berserk.ROFMultiplier`, else `[CombatDamage]
/// BerserkROFMultiplier`), x87 under the game's control word, then `_ftol`.
pub(crate) fn ares_berserk_rearm_frames(
    get_rof: i32,
    multiplier: Option<crate::util::native_x87::NativeF64Bits>,
) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X;
    multiplier.map_or(get_rof, |multiplier| {
        X::ftol_i32_low_masked(X::mul(X::load_i32(get_rof), X::load_f64(multiplier)))
    })
}

fn commit_fire_bookkeeping(
    world: &mut Simulation,
    rules: &RuleSet,
    emit: &mut CombatEmit,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let spawn_target_updates = std::mem::take(&mut emit.spawn_target_updates);
    let drain_links = std::mem::take(&mut emit.drain_links);
    // Spawner weapons: hand the fire target to the parent's spawn manager.
    // `SpawnManagerClass::SetTarget` only queues a target that differs from the
    // live one; the manager's own AI pass promotes it.
    for &(parent_id, target) in &spawn_target_updates {
        let note = world
            .substrate
            .entities
            .get_mut(parent_id)
            .map(|parent| parent.note_names());
        if let Some(note) = note {
            world.substrate.update_spawn_manager(parent_id, |manager| {
                manager.queue_target(Some(target), note);
            });
        }
    }
    // Drain weapons: `0x0070FD70` installs the reciprocal
    // `DrainTarget`/`DrainingMe` pair when the drainer sits over the victim.
    // `Fire_At @ 0x006FDF93..0x006FDF97` then calls `[vtable+0x3C8]` =
    // `TechnoClass::Assign_Target @ 0x006FCDB0` with NULL unconditionally
    // (the install's own cell gate does not feed back), which clears the
    // Target (`+0x2B4`), the passive-acquire byte (`+0x50C`), the burst index
    // (`+0x3B8`) and, when a SpawnManager (`+0x2D0`) exists, its target. The
    // disc therefore leaves `Fire_At` with no target and its Attack mission
    // takes the no-target exit into idle mode on its next dispatch. The
    // `+0x304` link the setter also releases is not modelled (identity
    // UNCHECKED; no stock drainer carries a SpawnManager or that link).
    for &(drainer_id, victim_id) in &drain_links {
        // `0x0070FDBD`: a drained Psychic Tower frees its captives; then the
        // drainer leaves its team without idling (`0x0070FE19..0x0070FE32`).
        if crate::sim::credit_income::install_drain_link(
            &mut world.substrate,
            &world.houses,
            &mut world.power_states,
            drainer_id,
            victim_id,
            rules.ares_form(),
        ) {
            world.free_all_captures(victim_id, rules, overlay_registry, effects);
            crate::sim::credit_income::attach_drain_anim(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                &mut world.map.overlay_grid,
                &mut world.map.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                drainer_id,
                rules,
            );
            let placement_scope_depth = world.object_placement_scope_depth();
            crate::sim::teams::leave_team(
                placement_scope_depth,
                &mut world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.session,
                &mut *world.team_script_vm,
                &world.houses,
                &mut world.trigger_runtime,
                drainer_id,
                true,
            );
            world.apply_call_follow_ups(rules, effects);
        }
        let before = module_target_before(
            &world.substrate.entities,
            &world.trigger_runtime,
            drainer_id,
        );
        let target_changed = world
            .substrate
            .entities
            .attack_target_of(drainer_id)
            .is_some();
        let drainer_mission = world.substrate.entities.mission(drainer_id);
        if let (Some(mission), Some((drainer, attack_target, passive_scan))) = (
            drainer_mission,
            world
                .substrate
                .entities
                .get_mut_with_target_and_passive_scan(drainer_id),
        ) {
            represented_assign_target(
                drainer,
                mission,
                attack_target,
                passive_scan,
                None,
                rules.ares_form(),
                rules.keeps_interrupted_burst(),
            );
        }
        if target_changed {
            world.substrate.clear_spawn_manager_target(drainer_id);
        }
        // Wasm module `TargetChanged` (`ext_modules::control`).
        if let Some(event) = ModuleEvent::target_changed(
            &world.trigger_runtime,
            &world.substrate.entities,
            drainer_id,
            before,
        ) {
            world.raise_module_event(rules, effects, event);
        }
    }
}

/// Boundaries of one synchronous FireAt transaction in the event accumulator.
struct FireCommitBoundary {
    damage_start: usize,
    explosion_start: usize,
    smudge_start: usize,
    #[cfg(any(test, feature = "test-support"))]
    fire_event_start: usize,
}

impl FireCommitBoundary {
    fn capture(emit: &CombatEmit) -> Self {
        Self {
            damage_start: emit.damage_events.len(),
            explosion_start: emit.effects.explosion_effects.len(),
            smudge_start: emit.effects.smudge_spawn_requests.len(),
            #[cfg(any(test, feature = "test-support"))]
            fire_event_start: emit.fire_events.len(),
        }
    }

    fn commit(
        self,
        world: &mut Simulation,
        run: &mut ReceiverRun,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        emit: &mut CombatEmit,
        under_attack_events: &mut Vec<UnderAttackEvent>,
    ) {
        // A visit that emitted nothing since the capture hands each step
        // below an empty slice, and none of them writes (VERA-only, results
        // unchanged). The bookkeeping lists are whole: each visit empties them.
        let emitted = emit.damage_events.len() != self.damage_start
            || emit.effects.explosion_effects.len() != self.explosion_start
            || emit.effects.smudge_spawn_requests.len() != self.smudge_start
            || !emit.spawn_target_updates.is_empty()
            || !emit.drain_links.is_empty();
        #[cfg(any(test, feature = "test-support"))]
        let emitted = emitted || emit.fire_events.len() != self.fire_event_start;
        if !emitted {
            return;
        }
        #[cfg(any(test, feature = "test-support"))]
        let fire_event_start = self.fire_event_start;
        let Self {
            damage_start,
            explosion_start,
            smudge_start,
            ..
        } = self;
        let outer_explosion_effects = emit.effects.explosion_effects.split_off(explosion_start);
        let outer_anim_requests = emit.effects.smudge_spawn_requests.split_off(smudge_start);
        let (inline_death, _) = commit_area_with_dispatch(
            world,
            run,
            &emit.damage_events[damage_start..],
            rules,
            overlay_registry,
            under_attack_events,
        );
        emit.effects.append(inline_death);
        emit.effects
            .explosion_effects
            .extend(outer_explosion_effects);
        commit_smudges(
            &mut world.substrate.next_stable_object_id,
            &world.substrate.occupancy,
            &world.substrate.raw_cell_occupation,
            &world.substrate.entities,
            &mut world.substrate.call_follow_ups,
            &world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &world.object_placement_scope,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &world.receiver_fixture,
            &mut world.map,
            &mut world.dirty_cells,
            world.session.binary_frame(),
            rules,
            overlay_registry,
            outer_anim_requests,
            &mut emit.effects.smudge_spawn_requests,
        );
        world.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        commit_fire_bookkeeping(world, rules, emit, overlay_registry, run.effects());
        #[cfg(any(test, feature = "test-support"))]
        for event in &emit.fire_events[fire_event_start..] {
            world.trace_lifecycle_for_test(
                crate::sim::world::LifecycleTestEvent::CombatFireEffectsCommitted {
                    attacker_id: event.attacker_id,
                    scenario_rng_state: world.scenario_rng.state(),
                },
            );
        }
    }
}

/// The frame of the object's own last shot, `TechnoClass+0x120`. The
/// constructor seeds `-100` (`0x006F2B9C`), so a freshly built object is
/// already past the idle-turret dwell on frame 0, and the single other writer
/// in the image is `TechnoClass::Fire_At @ 0x006FF743`, which stores
/// `g_CurrentFrameCounter` ([`Self::record`]). `UnitClass::Facing_Update`
/// gates the idle turret return on `frame - this >= GuardAreaTargetingDelay +
/// 5`, so the dwell is measured from the unit's own last shot, NOT from
/// target loss. BuildingClass::Update starts a Gattling building's idle decay
/// once `frame - this > GuardAreaTargetingDelay + 5` (`0x0043FEE9`).
///
/// Not folded into `world_hash`: its two consumers' results are, so a
/// divergence surfaces one tick later through `barrel_facing` or `gattling`.
pub use vera20k_sim_world::sim::combat::LastFireFrame;

/// Call-local native trigger; no variant stores a future shot.
pub enum FireVisit {
    /// Building44B6D0/450492 already admitted the exact target and slot.
    Building { id: u64, shot: super::BuildingShot },
    /// Unit7365E1 Fire_At_Target then7365E8 Facing_Update.
    UnitTarget(u64),
    /// Infantry51BF59 dispatches Fire_At_Target5206B0, including Stage admission.
    InfantryTarget(u64),
    /// A mission already checked GetFireError and calls FireAt directly.
    Direct {
        id: u64,
        target: TargetKind,
        weapon_index: i32,
    },
    /// Kratos `AttachFire::FireCustomWeapon` (`AttachFire.cpp:15`): fire an
    /// arbitrary weapon section without FireError/ROF/ammo bookkeeping, still
    /// through the normal admitted-fire/projectile path. `check_range` mirrors
    /// `AttachFire.CheckRange` (default false upstream).
    CustomWeapon {
        id: u64,
        target: TargetKind,
        /// Exact world point target for Kratos `AutoWeapon`'s hidden overlay
        /// target (`TargetFLH`); `None` uses `target`'s resolved coords.
        target_point: Option<[i32; 3]>,
        weapon: crate::sim::intern::InternedId,
        weapon_index: i32,
        check_range: bool,
        /// `AttachFire::FireCustomWeapon` takes the firing object and the
        /// attacking object/house separately (`AutoWeapon.ReceiverOwnBullet`
        /// and `AttackFromSpawnOwner`); `None` keeps the firing object and
        /// its own house.
        attacker_override: Option<u64>,
        owner_override: Option<crate::sim::intern::InternedId>,
        /// `AttachFire::FireCustomWeapon` source offset: `None` keeps the
        /// standard `fire_coordinate` for the selected weapon slot.
        launch: Option<super::fire_coord::CustomFireLaunch>,
        /// Set for one queued `AttachFire::SimulateBurst` release.
        kratos_shot: Option<KratosCustomBurstShot>,
    },
    /// Aircraft Mission_Attack's strike states 4..9 (`0x00417FE0`), whose
    /// shots each commit their own receiver transaction.
    AircraftStrike(u64),
}

/// `InfantryClass::Fire_At_Target`'s tail (`0x00520A57..0x00520AC7`), on the
/// fire frame after FireAt and its effects, or after a refused shot's reset
/// (`0x005209FD..0x00520A51`): with a Target, when weapon 0 (GetWeapon(0),
/// `0x00520A68`) is slower (`+0xA8`, signed) than `[CombatDamage] Incoming=`,
/// the Target's cell objects scatter away from the infantryman
/// ([`Simulation::scatter_target_cell_from`]).
fn infantry_fire_tail(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some((slot, actor)) = entities.get_in_hot_slot(id) else {
        return;
    };
    let Some(target) = entities
        .attack_target_at(slot)
        .target()
        .filter(|&target| target_present(Some(target), entities, terrain_objects))
    else {
        return;
    };
    let slow = interner
        .object_type(actor.type_ref(), rules)
        .and_then(|obj| combat_weapon::get_weapon(actor, obj, 0, entities, rules, interner))
        .is_some_and(|weapon| weapon.speed < rules.combat_damage.incoming);
    if !slow {
        return;
    }
    scatter_target_cell_from(
        occupancy,
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        houses,
        resolved_terrain,
        id,
        target,
        rules,
    );
}

/// One inline receiver transaction for both class and mission FireAt callers.
/// All emission remains in the existing emit_admitted_fire owner. The caller
/// first ends a visit that holds no target ([`visit_without_target`]), which
/// emits nothing, before it opens the transaction.
pub(crate) fn visit_fire(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    visit: FireVisit,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    emit: &mut CombatEmit,
    pings: &mut Vec<UnderAttackEvent>,
) {
    if let FireVisit::AircraftStrike(id) = visit {
        // Each FireAt of the strike commits its own transaction, so no outer
        // boundary wraps the visit.
        aircraft_release::visit(world, run, rules, id, emit, pings);
        return;
    }
    let boundary = FireCommitBoundary::capture(emit);
    let remove_start = emit.remove_attack.len();
    let mut unit_tail = None;
    let mut infantry_tail = None;
    let fog_enabled = fog_enabled_in(&world.receiver_fixture);
    match visit {
        FireVisit::Building { id, shot } => {
            let snapshot = world
                .substrate
                .entities
                .get_in_hot_slot(id)
                .map(|(slot, actor)| {
                    let garrison = world
                        .interner
                        .object_type(actor.type_ref(), rules)
                        .filter(|obj| combat_weapon::is_occupied(actor, obj))
                        .map(|_| GarrisonSnapshot {
                            fire_index: actor.passenger_role().occupants().fire_index(),
                            occupant_count: actor.passenger_role().occupants().count(),
                        });
                    AttackerSnapshot {
                        building_shot: Some(shot),
                        ..build_attacker_snapshot(
                            actor,
                            world.substrate.entities.body_facing_at(slot),
                            world.substrate.entities.mission_at(slot),
                            shot.target(),
                            garrison,
                        )
                    }
                });
            if let Some(snapshot) = snapshot {
                resolve_attacker_fire(
                    world,
                    rules,
                    overlay_registry,
                    &snapshot,
                    fog_enabled,
                    world.session.binary_frame(),
                    world.active_wave_id(id).is_some(),
                    emit,
                    run.effects(),
                );
            }
        }
        // An admitted Unit that holds a target: `visit_without_target` took
        // every other Unit visit.
        FireVisit::UnitTarget(id) => {
            if let Some((slot, actor)) = world.substrate.entities.get_in_hot_slot(id)
                && let Some(target) =
                    shot_target(world.substrate.entities.attack_target_at(slot), None)
            {
                let snap = build_attacker_snapshot(
                    actor,
                    world.substrate.entities.body_facing_at(slot),
                    world.substrate.entities.mission_at(slot),
                    target,
                    None,
                );
                let reach = resolve_attacker_fire(
                    world,
                    rules,
                    overlay_registry,
                    &snap,
                    fog_enabled,
                    world.session.binary_frame(),
                    world.active_wave_id(id).is_some(),
                    emit,
                    run.effects(),
                );
                unit_tail = Some((id, reach.code, reach.hull_destination));
            }
        }
        // An Infantryman that holds a target, likewise.
        FireVisit::InfantryTarget(id) => {
            if let Some((slot, actor)) = world.substrate.entities.get_in_hot_slot(id)
                && let Some(target) =
                    shot_target(world.substrate.entities.attack_target_at(slot), None)
            {
                let snap = build_attacker_snapshot(
                    actor,
                    world.substrate.entities.body_facing_at(slot),
                    world.substrate.entities.mission_at(slot),
                    target,
                    None,
                );
                let reach = resolve_attacker_fire(
                    world,
                    rules,
                    overlay_registry,
                    &snap,
                    fog_enabled,
                    world.session.binary_frame(),
                    world.active_wave_id(id).is_some(),
                    emit,
                    run.effects(),
                );
                infantry_tail = reach.infantry_fire_frame.then_some(id);
            }
        }
        FireVisit::Direct {
            id,
            target,
            weapon_index,
        } => {
            // These are the actual FireAt arguments, independently of TarCom.
            // Legality and dispatch cadence belong to the calling mission.
            let shot = world
                .substrate
                .entities
                .get_in_hot_slot(id)
                .and_then(|(slot, actor)| {
                    let obj = world.interner.object_type(actor.type_ref(), rules)?;
                    let selected = combat_weapon::resolve_weapon_index(
                        rules,
                        actor,
                        obj,
                        weapon_index,
                        &world.substrate.entities,
                        &world.interner,
                    )?;
                    let coords = resolve_target_coords(
                        &target,
                        &world.substrate.entities,
                        &world.terrain_objects,
                        world.map.resolved_terrain.as_ref(),
                    )?;
                    let type_ref = match target {
                        TargetKind::Entity(target) => world
                            .substrate
                            .entities
                            .get(target)
                            .map(|target| target.type_ref())
                            .or_else(|| {
                                world
                                    .terrain_objects
                                    .objects()
                                    .get(&target)
                                    .map(|target| target.type_ref())
                            })?,
                        TargetKind::Cell(..) => actor.type_ref(),
                    };
                    Some(AdmittedFire {
                        snap: build_attacker_snapshot(
                            actor,
                            world.substrate.entities.body_facing_at(slot),
                            world.substrate.entities.mission_at(slot),
                            target,
                            None,
                        ),
                        attacker_override: None,
                        obj,
                        selected,
                        target_coords: coords,
                        target_type_ref: type_ref,
                        is_garrison: false,
                    })
                });
            if let Some(shot) = shot {
                emit_admitted_fire(
                    world,
                    rules,
                    shot,
                    world.session.binary_frame(),
                    emit,
                    overlay_registry,
                    run.effects(),
                    true,
                );
            }
        }
        FireVisit::CustomWeapon {
            id,
            target,
            target_point,
            weapon: weapon_id,
            weapon_index,
            check_range,
            attacker_override,
            owner_override,
            launch,
            kratos_shot,
        } => {
            let mut launch = launch;
            let simulate_index = kratos_shot.map(|shot| {
                if let Some(launch) = launch.as_mut() {
                    launch.flh[1] = launch.flh[1].wrapping_mul(shot.flip_y);
                }
                shot.index
            });
            let shot = world
                .substrate
                .entities
                .get_in_hot_slot(id)
                .and_then(|(slot, actor)| {
                    let obj = world.interner.object_type(actor.type_ref(), rules)?;
                    let weapon_name = world.interner.resolve(weapon_id);
                    let weapon = rules.weapon(weapon_name)?;
                    let selected =
                        combat_weapon::selected_weapon_from_type(rules, weapon_index, weapon)?;
                    if check_range {
                        let distance = match target_point {
                            Some(point) => crate::sim::combat::object_distance_to_point(
                                id,
                                point,
                                &world.substrate.entities,
                                &world.terrain_objects,
                                &world.projectiles,
                                world.map.resolved_terrain.as_ref(),
                            ),
                            None => crate::sim::combat::object_distance_to(
                                id,
                                &target,
                                &world.substrate.entities,
                                &world.terrain_objects,
                                &world.projectiles,
                                world.map.resolved_terrain.as_ref(),
                            ),
                        }?;
                        if distance > weapon.range_leptons
                            || distance < weapon.minimum_range_leptons
                        {
                            return None;
                        }
                    }
                    let coords = match target_point {
                        Some(point) => {
                            let rx = point[0].div_euclid(256);
                            let ry = point[1].div_euclid(256);
                            let sx = point[0].rem_euclid(256);
                            let sy = point[1].rem_euclid(256);
                            (
                                rx.clamp(0, i32::from(u16::MAX)) as u16,
                                ry.clamp(0, i32::from(u16::MAX)) as u16,
                                SimFixed::from_num(sx),
                                SimFixed::from_num(sy),
                            )
                        }
                        None => resolve_target_coords(
                            &target,
                            &world.substrate.entities,
                            &world.terrain_objects,
                            world.map.resolved_terrain.as_ref(),
                        )?,
                    };
                    let target_z = target_point.map_or_else(
                        || {
                            attack_world_z_leptons(
                                target,
                                &world.substrate.entities,
                                &world.terrain_objects,
                                world.map.resolved_terrain.as_ref(),
                            )
                        },
                        |point| point[2],
                    );
                    let type_ref = match target {
                        TargetKind::Entity(target) => world
                            .substrate
                            .entities
                            .get(target)
                            .map(|target| target.type_ref())
                            .or_else(|| {
                                world
                                    .terrain_objects
                                    .objects()
                                    .get(&target)
                                    .map(|target| target.type_ref())
                            })?,
                        TargetKind::Cell(..) => actor.type_ref(),
                    };
                    let mut snap = build_attacker_snapshot(
                        actor,
                        world.substrate.entities.body_facing_at(slot),
                        world.substrate.entities.mission_at(slot),
                        target,
                        None,
                    );
                    if let Some(owner) = owner_override {
                        snap.owner = owner;
                    }
                    let launch_override = launch.and_then(|launch| {
                        let target_coord = ProjectileCoord::new(
                            i32::from(coords.0) * 256 + coords.2.to_num::<i32>(),
                            i32::from(coords.1) * 256 + coords.3.to_num::<i32>(),
                            target_z,
                        );
                        let fire_source = super::fire_coord::FireSource::from(&snap);
                        super::fire_coord::kratos_custom_fire_coordinate(
                            &world.substrate.entities,
                            &world.interner,
                            &world.terrain_objects,
                            world.map.resolved_terrain.as_ref(),
                            world.session.binary_frame(),
                            rules,
                            &fire_source,
                            obj,
                            launch,
                            Some(target_coord),
                        )
                    });
                    let attach_fire = &weapon.kratos_attach_effect.attach_fire;
                    let burst = weapon.burst.max(1);
                    let needs_burst =
                        simulate_index.is_some() || (burst > 1 && !attach_fire.simulate_burst);
                    let kratos_burst = needs_burst.then(|| {
                        let frame = world.session.binary_frame();
                        let body_facing = snap.hull_facing.current(frame);
                        let facing = if launch.is_some_and(|launch| launch.is_on_target) {
                            let bx = i32::from(snap.pos_rx) * 256 + snap.sub_x.to_num::<i32>();
                            let by = i32::from(snap.pos_ry) * 256 + snap.sub_y.to_num::<i32>();
                            let tx = i32::from(coords.0) * 256 + coords.2.to_num::<i32>();
                            let ty = i32::from(coords.1) * 256 + coords.3.to_num::<i32>();
                            crate::util::direction_tables::facing16_between([bx, by], [tx, ty])
                        } else if snap.category != EntityCategory::Structure && obj.has_turret {
                            snap.barrel_facing
                                .as_ref()
                                .map_or(body_facing, |barrel| barrel.current(frame))
                        } else {
                            body_facing
                        };
                        let (start, end) = match simulate_index {
                            Some(index) => (index, index + 1),
                            None => (0, burst),
                        };
                        KratosCustomBurst {
                            count: burst,
                            start,
                            end,
                            radial: attach_fire.radial_fire,
                            radial_angle: attach_fire.radial_angle,
                            radial_z: attach_fire.radial_z,
                            facing,
                        }
                    });
                    Some((
                        AdmittedFire {
                            snap,
                            attacker_override,
                            obj,
                            selected,
                            target_coords: coords,
                            target_type_ref: type_ref,
                            is_garrison: false,
                        },
                        launch_override,
                        kratos_burst,
                    ))
                });
            if let Some((shot, launch_override, kratos_burst)) = shot {
                emit_admitted_fire_with_launch(
                    world,
                    rules,
                    shot,
                    world.session.binary_frame(),
                    emit,
                    overlay_registry,
                    run.effects(),
                    false,
                    launch_override,
                    kratos_burst,
                );
            }
        }
        // Visited above, before the boundary.
        FireVisit::AircraftStrike(_) => {}
    }
    boundary.commit(world, run, rules, overlay_registry, emit, pings);
    for removed in emit.remove_attack.drain(remove_start..) {
        world
            .assign_target_represented(removed, None, rules, &mut FrameEffects::default())
            .expect("FireAt target receiver remains retained");
    }
    if let Some(id) = infantry_tail {
        infantry_fire_tail(
            &world.substrate.occupancy,
            &world.substrate.entities,
            &mut world.substrate.call_follow_ups,
            &world.substrate.voxel_anims,
            &world.interner,
            &world.terrain_objects,
            &world.houses,
            &world.map.resolved_terrain,
            id,
            rules,
        );
        world.apply_call_follow_ups(rules, run.effects());
    }
    if let Some((id, fire_error, fire_hull)) = unit_tail {
        unit_fire_tail(
            &mut world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            &mut world.main_rng,
            &world.fog,
            &world.house_alliances,
            &mut world.sound_events,
            &world.houses,
            world.map.resolved_terrain.as_ref(),
            &world.super_weapons,
            id,
            fire_error,
            fire_hull,
            rules,
            run.effects(),
        );
    }
}

/// The receiver fixture's combat pass: supplied detonations, then each Unit
/// and Infantry fire visit in live order. Production fires every class in its
/// own Logic slot and commits each Bullet in its own slot.
#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_combat(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    tick_ms: u32,
    live_order: &[u64],
    fire_suppressed: &BTreeSet<u64>,
    projectile_detonations: &[ProjectileDetonation],
) -> CombatTickResult {
    let sound_enabled = sound_enabled_in(&world.receiver_fixture);
    let binary_frame = world.session.binary_frame();

    if tick_ms == 0 {
        return CombatTickResult {
            fixture_anims: Vec::new(),
            projectile_spawns: Vec::new(),
            consequences: crate::sim::world::damage_consequences::DamageConsequences::ordinary(
                DeathEffects::default(),
                Vec::new(),
                Vec::new(),
                Vec::new(),
            ),
        };
    }

    // Each detonation commits ReceiveDamage and any recursive death weapon
    // before the next detonation or attacker reads wall, target, health, or
    // RNG state.
    let mut emit = CombatEmit::default();
    let mut under_attack_events = Vec::new();
    commit_projectile_detonations_inline(
        world,
        run,
        rules,
        overlay_registry,
        projectile_detonations,
        Vec::new(),
        &mut emit,
        &mut under_attack_events,
    );

    let live_index: std::collections::HashMap<u64, usize> = live_order
        .iter()
        .enumerate()
        .map(|(i, &id)| (id, i))
        .collect();
    let mut visits: Vec<u64> = Vec::new();
    if world.receiver_fixture.is_some() {
        visits.extend(
            world
                .substrate
                .entities
                .iter_with_core()
                .filter(|&(id, actor, core)| {
                    let status = core.status();
                    !fire_suppressed.contains(&id)
                        && matches!(
                            actor.category(),
                            EntityCategory::Unit | EntityCategory::Infantry
                        )
                        && actor.is_ai_alive_with(status, core.health())
                        && !status.in_limbo()
                })
                .map(|(id, _, _)| id),
        );
    }
    visits.sort_by_key(|&id| (live_index.get(&id).copied().unwrap_or(usize::MAX), id));
    for id in visits {
        let actor = world.substrate.entities.get_mut(id).unwrap();
        let visit = if actor.category() == EntityCategory::Unit {
            FireVisit::UnitTarget(id)
        } else {
            if actor.mission_leaf.as_infantry().is_none() {
                actor.mission_leaf = crate::sim::mission::MissionLeafState::for_entity_category(
                    EntityCategory::Infantry,
                );
            }
            FireVisit::InfantryTarget(id)
        };
        // The bookkeeping lists are not sliced; each firing visit empties them.
        if visit_without_target(
            &mut world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            &mut world.main_rng,
            &world.fog,
            &world.house_alliances,
            &mut world.sound_events,
            &world.houses,
            world.map.resolved_terrain.as_ref(),
            &world.super_weapons,
            &visit,
            rules,
            run.effects(),
        ) {
            debug_assert!(emit.spawn_target_updates.is_empty() && emit.drain_links.is_empty());
            continue;
        }
        visit_fire(
            world,
            run,
            visit,
            rules,
            overlay_registry,
            &mut emit,
            &mut under_attack_events,
        );
    }
    // Every projectile, missile and live-order attack receiver has committed.
    // Periodic radiation belongs to each Foot AI, before its locomotor.
    // Destructure back into the named locals for post-fire state updates.
    let CombatEmit {
        mut effects,
        damage_events,
        mut remove_attack,
        fire_events,
        spawn_target_updates: _,
        drain_links: _,
    } = emit;

    // Fixture-supplied detonations can still carry pending site creation.
    // Production Bullet transactions install their sites synchronously through
    // DamageConsequences.
    if radiation_enabled(&world.receiver_fixture) {
        let mut discarded_deltas = Vec::new();
        for det in effects.rad_detonations.drain(..) {
            world.radiation.apply_detonation(
                det,
                binary_frame,
                &world.session.theater(),
                rules,
                world.map.resolved_terrain.as_ref(),
                &mut discarded_deltas,
            );
        }
    }

    // Clear finished attackers' targets.
    remove_attack.sort_unstable();
    remove_attack.dedup();
    for &attacker_id in &remove_attack {
        let _ =
            world.assign_target_represented(attacker_id, None, rules, &mut FrameEffects::default());
    }

    // Push the synchronously selected death sounds to the presentation sink.
    // Infantry, units and buildings UnInit inside their receivers;
    // DamageConsequences UnInits only grounded aircraft and fixture victims.
    if sound_enabled {
        let sink = &mut world.sound_events;
        for (die_id, world) in effects.death_sounds.drain(..) {
            sink.emit(SimSoundEvent::EntityDied {
                die_sound_id: die_id,
                world,
            });
        }
    }

    if !damage_events.is_empty() {
        log::trace!(
            "Combat tick: {} shots fired, {} entities destroyed",
            damage_events.len(),
            run.handled_deaths.len(),
        );
    }

    CombatTickResult {
        fixture_anims: Vec::new(),
        projectile_spawns: Vec::new(),
        consequences: crate::sim::world::damage_consequences::DamageConsequences::ordinary(
            effects,
            under_attack_events,
            run.navigation_changed_cells.clone(),
            fire_events,
        ),
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "house_firepower_tests.rs"]
mod house_firepower_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "reveal_on_fire_tests.rs"]
mod reveal_on_fire_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "latched_choice_tests.rs"]
mod latched_choice_tests;

#[path = "latched_choice.rs"]
pub(super) mod latched_choice;
#[cfg(test)]
use latched_choice::{LatchedChoices, count_latched_skips};
use latched_choice::{selection_is_quiet, skips_latched_choice};

/// Infantry52083E..520904: deployment uses actual Doing27..30; secondary
/// action availability is its signed native count, never a discharge-frame
/// comparison. Jumpjet's earlier class arm is resolved by the live caller.
fn infantry_fire_action(
    sequences: Option<&SequenceSet>,
    weapon_index: i32,
    is_prone: bool,
    deploying: bool,
) -> i32 {
    if deploying {
        return 29;
    }
    let has = |action| {
        sequences
            .and_then(|set| set.infantry_action(action))
            .is_some_and(|record| record.frames_per_facing != 0)
    };
    if weapon_index != 0 {
        if is_prone && has(41) {
            return 41;
        }
        if has(40) {
            return 40;
        }
    }
    if is_prone { 8 } else { 4 }
}

/// Infantry52094C..5209A0: signed live type fields; a deployed action does
/// not imply prone. An absent secondary sequence falls back to the matching
/// primary discharge frame, independently of action admission.
pub(crate) fn infantry_fire_frame(
    obj: &ObjectType,
    sequences: Option<&SequenceSet>,
    weapon_index: i32,
    is_prone: bool,
) -> i32 {
    let mut frame = if is_prone {
        obj.fire_prone_frame
    } else {
        obj.fire_up_frame
    };
    if weapon_index != 0 {
        let action = if is_prone { 41 } else { 40 };
        if sequences
            .and_then(|set| set.infantry_action(action))
            .is_some_and(|record| record.frames_per_facing != 0)
        {
            frame = if is_prone {
                obj.secondary_prone_frame
            } else {
                obj.secondary_fire_frame
            };
        }
    }
    frame
}

/// `TechnoClass::EstimateDamage @ 0x006FDB80` for `attacker_id` shooting
/// `target_id` with `weapon` (see [`damage::estimate`]): the target house's
/// category multiplier for the attacker's type, the attacker's
/// `ArmorMultiplier`, the attacker's FIREPOWER, the target's AttachEffect
/// armor product and the target's STRONGER ranks.
///
/// House+188 comes from the shared SetDifficulty owner, as in FireAt's
/// damage build; Techno+160 is the attacker's live firepower_multiplier.
pub(crate) fn estimated_damage_on(
    entity_store: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    attacker_id: u64,
    target_id: u64,
    weapon: &crate::rules::weapon_type::WeaponType,
) -> i32 {
    use crate::rules::object_type::Ability;
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
    let entities = entity_store;
    let (Some(attacker), Some(target)) = (entities.get(attacker_id), entities.get(target_id))
    else {
        return 0;
    };
    let Some(attacker_obj) = interner.object_type(attacker.type_ref(), rules) else {
        return 0;
    };
    let target_obj = interner.object_type(target.type_ref(), rules);
    // By the country's name: a house holds its country as an interned name,
    // not a `CountryIdx`, and the rules key each country's multipliers by
    // name. The probe uppercases on the stack and allocates nothing; an index
    // kept on the house would be a second record of its country to keep in
    // step with the name across a load.
    let house_type_armor = houses.get(&target.owner()).map_or(1.0, |house| {
        rules.country_armor_mult_for_type(interner.resolve(house.house_type_id()), attacker_obj)
    });
    let rank_firepower = super::veterancy::has_weapon_ability(
        attacker.veterancy.rank_kind(),
        attacker_obj,
        Ability::Firepower,
    )
    .then(|| NativeF64Bits::from_bits(rules.general.veteran_combat.to_bits()));
    let rank_armor = target_obj
        .is_some_and(|object| {
            super::veterancy::has_weapon_ability(
                target.veterancy.rank_kind(),
                object,
                Ability::Stronger,
            )
        })
        .then(|| NativeF64Bits::from_bits(rules.general.veteran_armor.to_bits()));
    let warhead = rules.weapon_warhead(weapon);
    damage::estimate::estimated_damage(&damage::estimate::EstimateInputs {
        damage: weapon.damage,
        zeroed: weapon.is_sonic || weapon.use_fire_particles,
        stages: damage::attacker::FireDamageStages {
            house_firepower: houses
                .get(&attacker.owner())
                .map_or(NativeF64Bits::ONE, |house| house.firepower_bias()),
            unit_firepower: attacker.firepower_multiplier(),
            rank_firepower,
            occupied: None,
            bunkered: None,
            open_topped: None,
            ae_firepower: attacker.effect_firepower_multiplier(),
        },
        divisors: damage::DefenceDivisors {
            house_type_armor: NativeF32Bits::from_bits(house_type_armor.to_bits()),
            unit_armor: attacker.armor_multiplier(),
            // Phobos 0x006FDC87 divides by `CalculateArmorMultipliers(pTarget,
            // warhead, pThis->Owner)`: the target's effects, not the firer's.
            // RESIDUAL: this read-only estimate uses the cached unrestricted
            // product. Native also folds each active effect with a restricted
            // `ArmorMultiplier` (chance, house and warhead gates) and draws one
            // `RandomDouble` per such effect off its delay timer (`realHit`
            // false: no timer or HitAnim). A target carrying one is estimated
            // without it, and every target-scan estimate on it skips those
            // Scenario draws, shifting the stream.
            ae_armor: target.with_module_modifiers(
                crate::sim::ext_modules::modifiers::Stat::Armor,
                target.phobos_armor_multiplier(),
            ),
            rank_armor,
        },
        warhead: warhead.map(|warhead| damage::kernel::DamageWarhead {
            cell_spread: warhead.cell_spread_f64,
            percent_at_max: warhead.percent_at_max_f64,
            armor_multiplier: warhead
                .interaction(
                    target_obj.map_or(crate::rules::armor::ArmorId::NONE, |object| {
                        object.armor_id()
                    }),
                )
                .multiplier(),
        }),
        scenario_no_damage: session.no_damage(),
        max_damage: rules.combat_damage.max_damage,
    })
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "welding_native_tests.rs"]
mod welding_native_tests;

/// Ares 3.0 InfantryClass_UpdateFiringState_Heal (1004E420, hook 0x520731):
/// a healing infantryman keeps a damaged vehicle as its target, where the
/// stock ILLEGAL arm keeps infantry only.
#[cfg(all(test, tests_sim_combat_d_z))]
mod ares_heal_drop_tests;
