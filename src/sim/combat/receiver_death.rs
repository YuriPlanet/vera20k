//! A techno's death in the receiver: the death chain `TechnoClass::ReceiveDamage
//! @ 0x00701900` runs from `0x00702050`, then the concrete classes' work after it
//! returns (InfantryClass, UnitClass and BuildingClass ReceiveDamage at `0x00517FA0`,
//! `0x00737C90` and `0x00442230`).

use super::*;
use crate::sim::ares_rubble::ares_destroy_into_rubble;
use crate::sim::ares_tiberium::ares_spill_tiberium;
use crate::sim::ares_tiberium::ares_tiberium_remains;
use crate::sim::attach_effect::{attach_effect_death_detonations, revenge_weapon_detonations};
use crate::sim::combat::unit_damage_response::drop_unit_cargo_crate;
use crate::sim::world::begin_ship_sinking;

pub(crate) struct DeathCue<'r> {
    choices: &'r [String],
    replacement: Option<Option<&'r str>>,
}

impl<'r> DeathCue<'r> {
    /// Warhead overrides replace or silence the selected cue after its draw.
    pub(crate) fn select(self, rng: &mut SimRng) -> Option<&'r str> {
        let selected = select_death_sound(self.choices, rng)?;
        self.replacement.unwrap_or(Some(selected))
    }
}

impl DeathEffects {
    /// Play each cue before selecting the next so playback keeps its RNG order.
    pub(crate) fn sound_cues<'r>(
        session: &ScenarioSession,
        houses: &Houses,
        owner: InternedId,
        obj: &'r ObjectType,
        warhead: Option<&'r WarheadType>,
    ) -> [DeathCue<'r>; 2] {
        let combat = warhead.and_then(WarheadType::ares_combat);
        [
            DeathCue {
                choices: if house_is_human_player(session, houses, owner) {
                    &obj.voice_die
                } else {
                    &[]
                },
                replacement: combat.and_then(|c| c.voice_die_override()),
            },
            DeathCue {
                choices: &obj.die_sounds,
                replacement: combat.and_then(|c| c.die_sound_override()),
            },
        ]
    }
}

/// `foot_already_lost` stops after the Techno part
/// ([`entity_phases::foot_already_lost`]).
pub(crate) fn handle_death(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    dead_entities: &[u64],
    damage_events: &[EntityDamageEvent],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    building_contacts: Option<&[u64]>,
    foot_already_lost: bool,
) -> DeathEffects {
    debug_assert!(
        dead_entities.len() <= 1,
        "ReceiveDamage enters one concrete fatal postlude at a time"
    );
    // These lists become the returned `DeathEffects`' fields by move; an
    // empty one allocates nothing.
    let mut death_sounds: Vec<(SoundName, crate::sim::anim_class::AnimWorldCoord)> = Vec::new();
    let mut explosion_effects: Vec<ExplosionEffect> = Vec::new();
    let mut voxel_debris: Vec<crate::sim::voxel_anim::VoxelDebrisSpawn> = Vec::new();
    let mut under_attack_events: Vec<UnderAttackEvent> = Vec::new();
    // What the death weapon and the bomb set off, after this arm's own effects.
    let mut blast_effects = DeathEffects::default();
    // Each death's plan, at the arm's entry (`super::death_plan`): the
    // engine's own, or a Wasm module's `FatalDamage` answer.
    let mut plans: Vec<(u64, super::super::death_plan::DeathPlan)> = Vec::new();
    for &dead_id in dead_entities {
        // Native702035 re-enters this branch for an already-zero receiver.
        // Keep unique diagnostic IDs, without suppressing receiver effects.
        if !run.handled_deaths.contains(&dead_id) {
            run.handled_deaths.push(dead_id);
        }
        let Some((native, ask)) = super::super::death_plan::death_plan(
            &world.substrate.entities,
            &world.interner,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.trigger_runtime,
            rules,
            dead_id,
            damage_events,
        ) else {
            continue;
        };
        let answer = ask.and_then(|ask| world.decide(rules, ask).answer);
        let plan = super::super::death_plan::decided_death_plan(native, rules, answer);
        plans.push((dead_id, plan));
        let dead_info = world
            .substrate
            .entities
            .get_with_status(dead_id)
            .map(|(e, status)| {
                let location = crate::sim::movement::ground_pose::object_location(
                    e,
                    status.on_bridge(),
                    world.map.resolved_terrain.as_ref(),
                );
                (e.type_ref(), location, e.owner(), e.category())
            });
        if dead_info
            .as_ref()
            .is_some_and(|(_, _, _, category)| *category == EntityCategory::Structure)
        {
            world.record_structure_left();
        }

        if let Some((type_id, location, owner, _category)) = dead_info {
            // Phobos `TechnoClass_ReceiveDamage_AttachEffectExpireWeapon`
            // (`0x702050`): effects with `ExpireWeapon.TriggerOn=death` fire
            // before the native death arm frees slaves and before the death
            // weapon.
            if callbacks_enabled(&world.receiver_fixture) {
                let detonations = attach_effect_death_detonations(
                    &world.substrate.entities,
                    &mut world.interner,
                    world.map.resolved_terrain.as_ref(),
                    dead_id,
                    rules,
                );
                world.commit_projectile_detonations(
                    rules,
                    overlay_registry,
                    &detonations,
                    run.effects(),
                );
            }
            // `0x00702050..0x00702065`: the death arm first frees a master's
            // slaves to the killing hit's source (FreeSlaves, no house).
            if callbacks_enabled(&world.receiver_fixture) {
                let fatal = damage_events
                    .iter()
                    .rfind(|event| event.target_id == dead_id);
                let killer = fatal
                    .map(|event| event.attacker_id)
                    .filter(|&attacker| attacker != RAD_NO_ATTACKER);
                // FreeSlaves asks the house only without a killer.
                let house = fatal
                    .filter(|_| rules.credits_freed_slaves())
                    .and_then(|event| event.source_house);
                world.free_slaves(
                    dead_id,
                    killer,
                    house,
                    rules,
                    overlay_registry,
                    run.effects(),
                );
            }
            // `0x00702112`: the death arm frees a controller's captives before
            // its death sounds (their fate draws precede the debris draws).
            if callbacks_enabled(&world.receiver_fixture) {
                world.free_all_captures(dead_id, rules, overlay_registry, run.effects());
            }
            if let Some(obj) = world.interner.object_type(type_id, rules) {
                let warhead = if rules.ares() {
                    damage_events
                        .iter()
                        .rfind(|event| event.target_id == dead_id)
                        .and_then(|event| world.interner.warhead_type(event.warhead_ref, rules))
                } else {
                    None
                };
                for cue in
                    DeathEffects::sound_cues(&world.session, &world.houses, owner, obj, warhead)
                {
                    let Some(sound) = cue.select(&mut world.main_rng) else {
                        continue;
                    };
                    let sound = rules.sound_name(sound);
                    if !callbacks_enabled(&world.receiver_fixture) {
                        death_sounds.push((sound, location.into()));
                    } else if sound_enabled_in(&world.receiver_fixture) {
                        world
                            .sound_events
                            .emit(SimSoundEvent::voc_at_world_coord(sound, location.into()));
                        run.effects().flush_sound(|| world.client_world(), rules);
                    }
                }
                // Numeric receiver fixtures retain their explicit packet
                // seam. Production's global cue belongs to441779 below.
                #[cfg(test)]
                if !callbacks_enabled(&world.receiver_fixture)
                    && _category.is_structure()
                    && obj.die_sounds.is_empty()
                    && let Some(sound) = rules
                        .general
                        .building_die_sound
                        .as_deref()
                        .filter(|name| !name.is_empty())
                {
                    death_sounds.push((rules.sound_name(sound), location.into()));
                }
                // Ares 3.0 1004AEC0 (hook 0x702200), between the death sounds
                // and the Stun: TiberiumSpill.
                if rules.ares() && callbacks_enabled(&world.receiver_fixture) {
                    ares_spill_tiberium(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        world.object_placement_scope_depth(),
                        &mut world.substrate,
                        &mut world.interner,
                        &mut world.terrain_objects,
                        &world.ore_growth_config,
                        &mut world.ore_growth_state,
                        &world.session,
                        &world.debug_tools,
                        &mut world.scenario_rng,
                        &mut world.native_unique_ids,
                        &mut world.load_objects,
                        &mut world.lifecycle_test_events,
                        &mut world.sound_events,
                        &mut world.lighting_sources,
                        &mut world.projectiles,
                        &world.houses,
                        &mut world.map,
                        &mut world.dirty_cells,
                        &mut world.alpha_shapes,
                        dead_id,
                        rules,
                    );
                }
                // 0x00702206..0x00702210: RADIO OVER_OUT to every contact and
                // the Stun, between the death sounds and the debris.
                if callbacks_enabled(&world.receiver_fixture) {
                    world.stun(
                        dead_id,
                        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
                    );
                }
                // Ares 3.0 1004B050 (hook 0x702216): the plan's TiberiumRemains.
                if plan.tiberium_remains && callbacks_enabled(&world.receiver_fixture) {
                    ares_tiberium_remains(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        world.object_placement_scope_depth(),
                        &mut world.substrate,
                        &mut world.interner,
                        &mut world.terrain_objects,
                        &world.ore_growth_config,
                        &mut world.ore_growth_state,
                        &world.session,
                        &world.debug_tools,
                        &mut world.scenario_rng,
                        &mut world.native_unique_ids,
                        &mut world.load_objects,
                        &mut world.lifecycle_test_events,
                        &mut world.sound_events,
                        &mut world.lighting_sources,
                        &mut world.projectiles,
                        &world.houses,
                        &mut world.map,
                        &mut world.dirty_cells,
                        &mut world.alpha_shapes,
                        dead_id,
                        rules,
                    );
                }
                // 0x00702216..0x00702228: then the Fire system link is released.
                if let Some(dead) = world.substrate.entities.get_mut(dead_id) {
                    dead.release_fire_particle_system();
                }
                // gamemd-derived: the debris block of
                // `TechnoClass::ReceiveDamage @ 0x00701900`
                // (`0x00702281`..`0x0070256C`). It sits BELOW the two death
                // sound draws in the same destruction arm and ABOVE
                // `UnitClass::Death_Explosion`, which `UnitClass::ReceiveDamage
                // @ 0x00737C90` only calls after this function has returned 4 —
                // so it lands here, between the sounds and the `Explosion=` /
                // `DestroyAnim=` draws below.
                // The pieces start from the dying object's GetCoords
                // (`vtable+0x48` at `0x007024FC`): a building's foundation
                // centre (`BuildingClass::GetCoords @ 0x00447AC0`).
                let center = world
                    .substrate
                    .entities
                    .get(dead_id)
                    .map_or((0, 0), |entity| {
                        let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
                        (x, y)
                    });
                // Phobos `0x702299` returns early for a techno whose
                // `Transporter` is set; the passenger relation is that field in
                // VERA, transports and garrisons alike.
                let transported =
                    world.substrate.entities.get(dead_id).is_some_and(|entity| {
                        entity.passenger_role().inside_transport_id().is_some()
                    });
                // Techno702232..70227B jumps to 0x702672 for a low dropped
                // bomb over water, past the debris, KillPassengers and the
                // death weapon; ordinary water deaths still run them. The
                // plan carries that test.
                if plan.debris {
                    world.death_animations(rules).throw_debris_for_death(
                        obj,
                        owner,
                        glam::IVec3::new(center.0, center.1, location.z),
                        &mut voxel_debris,
                        &mut explosion_effects,
                        transported,
                    );
                }
                // An exploding object's passengers die with it
                // (`0x00702603..0x00702667`, FootClass::KillPassengers' loop
                // inlined, credited to the killing hit's source) before its
                // death weapon. A unit that does not explode lets them escape
                // after this arm (`finish_concrete_death`). The plan holds
                // the gate (`death_arm_explodes`, read at the arm's entry);
                // Phobos `Explodes.KillPassengers=false` (hook `0x702603`)
                // skips only this loop, leaving the death weapon to run.
                let explodes = plan.explode;
                if explodes
                    && obj.explodes_kill_passengers(rules)
                    && callbacks_enabled(&world.receiver_fixture)
                {
                    let attacker =
                        killing_attacker(&world.substrate.entities, damage_events, dead_id);
                    crate::sim::world::kill_passengers(
                        &mut world.substrate.call_follow_ups,
                        dead_id,
                        attacker,
                        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
                    );
                    world.apply_call_follow_ups(rules, run.effects());
                }
                // `Fire_Death_Weapon(0)` (`0x0070266D`): its bullet
                // detonates here, inside this ReceiveDamage, through the
                // DetonateAtCoord every bullet takes. An IvanBomb warhead (the
                // Crazy Ivan's own bomber) plants a bomb on the dying object
                // instead of damaging (`0x00469343`), which goes off below.
                // Ares TechnoClass_ReceiveDamage_SuppressDeathWeapon (hook
                // 0x702669) skips only this Fire_Death_Weapon call; the plan
                // carries it, and a module's weapon in place of the type's.
                if explodes
                    && plan.death_weapon
                    && let Some(detonation) = {
                        // Kratos `TechnoClass_Fire_DeathWeapon_OverrideWeapon`
                        // (`0x70D6B4`) replaces the death weapon before the
                        // native payload selector runs.
                        let weapon_override = world
                            .kratos_override_weapon(dead_id, -1, true, rules)
                            .or_else(|| plan.weapon(rules));
                        super::super::death_weapon_detonation(
                            &mut world.interner,
                            &world.substrate,
                            &world.map.resolved_terrain,
                            dead_id,
                            rules,
                            weapon_override,
                        )
                    }
                {
                    let commit =
                        commit_projectiles(world, run, &[detonation], rules, overlay_registry);
                    under_attack_events.extend(commit.under_attack_events);
                    blast_effects.append(commit.effects);
                }
            }
            // Phobos `TechnoClass_ReceiveDamage_RevengeWeapon` (`0x702672`):
            // after the death weapon, the victim type's `RevengeWeapon=` and
            // effect-granted revenge weapons fire at the killing source, if
            // one exists; the killer warhead's `SuppressRevengeWeapons=` can
            // filter them.
            if callbacks_enabled(&world.receiver_fixture)
                && let Some(attacker_id) =
                    killing_attacker(&world.substrate.entities, damage_events, dead_id)
            {
                let killer_warhead = damage_events
                    .iter()
                    .rfind(|event| event.target_id == dead_id)
                    .and_then(|event| world.interner.warhead_type(event.warhead_ref, rules));
                let detonations = revenge_weapon_detonations(
                    &world.substrate.entities,
                    &mut world.interner,
                    &world.houses,
                    &world.house_alliances,
                    world.map.resolved_terrain.as_ref(),
                    dead_id,
                    attacker_id,
                    killer_warhead,
                    rules,
                );
                world.commit_projectile_detonations(
                    rules,
                    overlay_registry,
                    &detonations,
                    run.effects(),
                );
            }
            // `0x0070267F`: after its death weapon, the bomb it carries goes
            // off (`BombClass::Detonate @ 0x00438720`).
            if let Some(effects) = world.bomb_detonate_in_run(
                run,
                dead_id,
                rules,
                overlay_registry,
                &mut under_attack_events,
            ) {
                blast_effects.append(effects);
            }
        }
    }

    let mut effects = DeathEffects {
        explosion_effects,
        voxel_debris,
        death_sounds,
        under_attack_events,
        ..DeathEffects::default()
    };
    effects.append(blast_effects);
    if foot_already_lost {
        return effects;
    }

    // Concrete receivers resume after Techno's nested DeathWeapon. Read the
    // retained entity's current state at that boundary.
    for &dead_id in dead_entities {
        // Building442425 returns from Techno701900 before dispatching
        // NowDead4 to4424A2/442511. Its saved-contact RUN_AWAY/C4 loop follows
        // Destroy's BREAK/expiry and Techno's sounds, Stun, debris and nested
        // death weapon; Building DestructionEffects442665 follows it.
        // Techno702035 also forces result4 on an admitted Health0 re-entry. A
        // nested effect that cleared ObjectAlive skips the concrete wrapper
        // at44242C, and PostMortem never reaches this result4 continuation.
        let Some((entity, status)) = world.substrate.entities.get_with_status(dead_id) else {
            continue;
        };
        let Some(&(_, plan)) = plans.iter().find(|(id, _)| *id == dead_id) else {
            continue;
        };
        let category = entity.category();
        if category.is_structure() && !status.is_object_alive() {
            continue;
        }
        let bunker_occupant = entity.bunker.occupant();
        // The admitted Building wrapper does not re-test Alive after its
        // synchronous contacts:442601 continues through442625..442665.
        if callbacks_enabled(&world.receiver_fixture)
            && let Some(contacts) = building_contacts
            && category.is_structure()
        {
            // `0x004424A2..0x004424EA`: a bunkered vehicle (+0x2E4) leaves the
            // saved contacts (first match) and is released (`0x004593A0`)
            // before the loop at `0x00442511`, so it never takes the C4.
            let contacts = match bunker_occupant {
                Some(tank) => {
                    let mut saved = contacts.to_vec();
                    if let Some(index) = saved.iter().position(|&id| id == tank) {
                        saved.remove(index);
                    }
                    crate::sim::docking::bunker_link::release_sell_destroy(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        &mut world.substrate,
                        &world.interner,
                        &world.terrain_objects,
                        &world.house_alliances,
                        &mut world.lifecycle_test_events,
                        &world.houses,
                        &world.map.path_grid,
                        &world.map.resolved_terrain,
                        &world.map.shared_cell_dummy,
                        world.map.overlay_grid.as_ref(),
                        world.map.zone_grid.as_ref(),
                        &world.ares_tunnels,
                        world.session.binary_frame(),
                        dead_id,
                        rules,
                    );
                    world.apply_call_follow_ups(rules, run.effects());
                    std::borrow::Cow::Owned(saved)
                }
                None => std::borrow::Cow::Borrowed(contacts),
            };
            // Ares BuildingClass_ReceiveDamage_PrismForward (10016950, hook
            // 0x4424EF), after the bunker release and before the captives go
            // free: the building leaves its Prism network.
            if rules.ares() {
                world
                    .substrate
                    .ares_prism_remove_from_network(dead_id, true);
            }
            let (nested, pings) =
                world.building_now_dead_contacts(dead_id, &contacts, rules, overlay_registry, run);
            effects.append(nested);
            effects.under_attack_events.extend(pings);
        }
        finish_concrete_death(
            world,
            dead_id,
            plan,
            run.selected_units.contains(&dead_id),
            damage_events,
            rules,
            overlay_registry,
            &mut effects,
            run.effects(),
        );
    }

    effects
}

/// Concrete receiver work after shared Techno death effects return.
/// Evidence: Infantry517FA0, Unit737C90 and Building442230 base-call order.
/// `selected_by_player` is the dying unit's human-player selection on
/// receiver entry ([`ReceiverRun::selected_units`]), which the kill's Destroy
/// callback has since cleared.
fn finish_concrete_death(
    world: &mut Simulation,
    dead_id: u64,
    plan: super::super::death_plan::DeathPlan,
    selected_by_player: bool,
    damage_events: &[EntityDamageEvent],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut DeathEffects,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some((slot, entity)) = world.substrate.entities.get_in_hot_slot(dead_id) else {
        return;
    };
    let category = entity.category();
    let (type_id, owner, rx, ry, has_animation) = (
        entity.type_ref(),
        entity.owner(),
        entity.position.rx(),
        entity.position.ry(),
        world.substrate.entities.animation_at(slot).is_some(),
    );
    // Phobos `0x737D57`: a `Crashable=` unit killed while a Magnetron holds
    // it is no longer lifted, so its impact crashes it. gamemd keeps `+0x6AD`,
    // and its Jumpjet lands and hands over to the hull's own locomotor with
    // Health 0. Phobos plays this as a vanilla fix; `fixes_original_bugs`
    // takes the same branch.
    if category.is_unit()
        && rules.releases_lift_on_crashable_death()
        && world
            .object_type(type_id, rules)
            .is_some_and(|object| object.crashable)
        && let Some(lift) = world
            .substrate
            .entities
            .get_mut(dead_id)
            .and_then(|unit| unit.lift_if_stored_mut())
    {
        lift.clear_swap();
    }
    let mut concrete_smudge_plans = Vec::new();
    // Ares TechnoClass_ReceiveDamage_SuppressUnitLost (1004B020, hook
    // 0x702050) marks the victim of a `UnitLost.Suppress=yes` kill;
    // FootClass_Destroyed (10049080) and BuildingClass_Destroyed_UnitLost
    // (10013F10) then stay silent: the plan's announcement bit. The unit-lost
    // announcement takes its Ares form when the Rules were read the Ares way.
    let ares_form = rules.ares_form();
    let unit_lost_suppressed = !plan.announce;
    // `UnitClass::ReceiveDamage` `0x00737DA7..0x00737DDD`: an art
    // `DeathFrames=` type defers its death to its count (`world::death_frames`),
    // and only the hit that starts the count announces the loss.
    let deferred_death = defer_unit_death(
        &mut world.substrate.entities,
        &world.interner,
        dead_id,
        rules,
    );
    if let Some(obj) = world
        .interner
        .object_type(type_id, rules)
        .filter(|_| deferred_death != Some(false))
    {
        // `TechnoClass::Death_Announcement @ 0x004D98C0` runs at the
        // Aircraft/Infantry/Unit `ReceiveDamage` kill sites (vtable
        // `+0x3B8`; stock `BuildingClass::ReceiveDamage` makes no such call)
        // and skips `Spawned=` types at `0x004D98DD`. Its owner gate
        // (`0x0050B6F0`) and the `CreateRadarEvent(7)` dedupe (`0x004D98FE`)
        // need the house table and radar queue, which the world owns.
        if !unit_lost_suppressed
            && let Some(event) =
                death_announcement_event(obj, type_id, category, rx, ry, owner, ares_form)
        {
            effects.unit_lost_events.push(event);
        }
    }
    // Look up the warhead that dealt the killing blow for InfDeath
    // selection below. The AnimList anim + smudge are emitted at
    // the per-shot fire site (and at the death-AoE loop), not here.
    let killing_warhead = damage_events
        .iter()
        .rfind(|event| event.target_id == dead_id)
        .and_then(|event| {
            world
                .interner
                .warhead_type(event.warhead_ref, rules)
                .map(|wh| (wh, event.damage))
        });
    // The killing call's concrete receiver booleans, as the plan has them:
    // IgnoreDefenses (arg5) becomes the building's NoSurvivor and kills a
    // unit's passengers, arg6 gates the vehicle crew.
    let ignore_defenses = !plan.survivors;
    // Ares's survivor release (`0x100464C0`) reads only IgnoreDefenses.
    let prevent_crew_escape =
        !plan.crew || killing_warhead.is_some_and(|(warhead, _)| warhead.prevent_crew_escape);
    let prevent_passenger_escape =
        killing_warhead.is_some_and(|(warhead, _)| warhead.prevent_passenger_escape);
    let prevent_occupant_escape =
        killing_warhead.is_some_and(|(warhead, _)| warhead.prevent_occupant_escape);

    // BuildingClass runs DestructionEffects/SpawnSurvivors only after
    // TechnoClass's synchronous death weapon has returned. Capture the
    // immutable plan now; placement and all RNG stay at that postlude.
    if category.is_structure() {
        // Building442625..44264C follows the completed Techno death arm
        // and NowDead contact callbacks, before DestructionEffects442665.
        if callbacks_enabled(&world.receiver_fixture) {
            world.apply_fatal_lifecycle_stage(
                rules,
                FatalLifecycleStage::BeforeBuildingDestruction,
                dead_id,
                category,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            );
        }
        concrete_smudge_plans.push(ConcreteDeathSmudgePlan::Building);
    }

    // `UnitClass::Death_Explosion @ 0x00738680` unless the unit sinks
    // (`0x00737DE2`), and the Aircraft death arm (`0x0041661F`); the killing
    // detonation's own impact anim follows its receivers. Infantry play none:
    // every `Explosion=` reader is a Unit, Aircraft or Building body
    // (`get_xrefs_to 0x00738680`; the `type+0x73C` operand scan), and
    // infantry death anims come from `InfDeath`/`DeathAnims`.
    match category {
        // The deferred death jumps past all three (`0x00737DDD`).
        EntityCategory::Unit if deferred_death.is_some() => {}
        EntityCategory::Unit => {
            if unit_sinks_on_death(
                &world.substrate.entities,
                &world.interner,
                world.map.resolved_terrain.as_ref(),
                rules,
                dead_id,
            ) {
                begin_ship_sinking(
                    &mut world.substrate.entities,
                    &mut world.substrate.call_follow_ups,
                    dead_id,
                );
                world.apply_call_follow_ups(rules, frame_effects);
            } else if !world
                .death_animations(rules)
                .unit_dropped_bomb_water_splash(dead_id, &mut effects.explosion_effects)
            {
                // Phobos `UnitClass_TakeDamage_Destroy` passes
                // `pAttacker ? pAttacker->Owner : receiveDamageArgs.SourceHouse`
                // to `ProcessDestroyAnims`.
                let killer_house =
                    killing_attacker(&world.substrate.entities, damage_events, dead_id)
                        .and_then(|id| {
                            world
                                .substrate
                                .entities
                                .get(id)
                                .map(crate::sim::game_entity::GameEntity::owner)
                        })
                        .or_else(|| {
                            damage_events
                                .iter()
                                .rfind(|event| event.target_id == dead_id)
                                .and_then(|event| event.source_house)
                        });
                world.unit_death_explosion(
                    rules,
                    dead_id,
                    killer_house,
                    &mut effects.explosion_effects,
                    overlay_registry,
                    frame_effects,
                );
            }
        }
        EntityCategory::Aircraft => world
            .death_animations(rules)
            .aircraft_death_explosion(dead_id, &mut effects.explosion_effects),
        _ => {}
    }
    // `UnitClass::ReceiveDamage` then lifts the dying unit off its cell
    // (vt+0x124 Mark(UP) at `0x00737F7A`) before its passengers and crew
    // leave. The UnInit that follows finds it already unmarked. Mark leaves
    // the AircraftTracker alone: a falling Jumpjet wreck stays in it until its
    // impact (`0x0054D075`), any other dying unit until its UnInit.
    let crashable = category.is_unit()
        && world
            .object_type(type_id, rules)
            .is_some_and(|object| object.crashable);
    if category.is_unit() && callbacks_enabled(&world.receiver_fixture) {
        world.foot_mark_remove(dead_id, rules, overlay_registry);
        let dying = crate::sim::crew_survival::DyingTransport {
            attacker: killing_attacker(&world.substrate.entities, damage_events, dead_id),
            ignore_defenses,
            selected_by_player,
        };
        // Phobos `PreventPassengerEscape`: a killing hit with this warhead
        // kills the transport's passengers instead of releasing them.
        if prevent_passenger_escape {
            crate::sim::world::kill_passengers(
                &mut world.substrate.call_follow_ups,
                dead_id,
                dying.attacker,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            );
            world.apply_call_follow_ups(rules, frame_effects);
        }
        if rules.ares() {
            // Phobos `UnitClass_ReceiveDamage_Cargo_SyncOwner` (`0x737F80`,
            // `Ext/Techno/Hooks.Transport.cpp:124-145`) precedes Ares'
            // survivor hook (`100464C0`); restore recorded passenger owners
            // before any open-topped clear or crew/passenger release.
            world.revert_sync_owner_passengers(dead_id, rules, overlay_registry, frame_effects);
            world.release_ares_vehicle_survivors(
                rules,
                overlay_registry,
                dead_id,
                dying,
                frame_effects,
            );
        } else {
            world.release_dying_unit_passengers(
                rules,
                overlay_registry,
                dead_id,
                dying,
                frame_effects,
            );
            world.spawn_vehicle_crew(
                rules,
                overlay_registry,
                dead_id,
                prevent_crew_escape,
                selected_by_player,
                frame_effects,
            );
        }
        drop_unit_cargo_crate(
            world.playfield_bounds(),
            world.playfield_size_height(),
            &mut world.substrate,
            &mut world.interner,
            &mut world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &world.session,
            &world.debug_tools,
            &mut world.object_placement_scope,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &mut world.load_objects,
            &mut world.lifecycle_test_events,
            &mut world.sound_events,
            &mut world.lighting_sources,
            &mut world.projectiles,
            &world.houses,
            &mut world.map,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            dead_id,
            rules,
            overlay_registry,
        );
    }

    // InfantryClass::ReceiveDamage reads the killing call's InfDeath off its
    // warhead argument with no null test (`0x00518362..0x00518369`).
    // commit_entity hands every production kill that call's record, whose
    // warhead its receiver resolved (a record it cannot resolve does no
    // damage). Only a receiver fixture without one falls back, to the
    // constructor's InfDeath.
    // The plan holds it (`DeathPlan::inf_death`), a module's choice or this.
    let inf_death = plan.inf_death;
    if category.is_infantry() {
        // `InfantryClass::ReceiveDamage` on result 4 (`0x00518077..0x0051808E`):
        // a dying slave leaves its master's node (RemoveSlave).
        Simulation::remove_slave(&world.session, &mut world.substrate, dead_id);
        // `0x00518093..0x005180E2`: a dying rider whose `Transporter`
        // (`+0x11C`) is a Unit whose type has `Gunner=yes` (`GetType()->+0x805`)
        // calls that Unit's RemoveGunner (vtable `+0x4D8`, `0x007464E0`).
        // Retail reaches it only for a rider that can take damage while its
        // Transporter is set, i.e. in an `OpenTopped=` transport, and the only
        // such Unit, BFRT, has no `Gunner=`.
        if let Some(transporter) = world
            .substrate
            .entities
            .get(dead_id)
            .and_then(|entity| entity.passenger_role().transporter())
        {
            remove_gunner(
                &mut world.substrate,
                &world.interner,
                &world.session,
                &mut world.scenario_rng,
                &mut world.houses,
                &mut world.power_states,
                rules,
                transporter,
                Some(dead_id),
            );
        }
        // The house InfDeath 8 and 9 give their anim (`0x0051887B`,
        // `0x00518A96`): the source's owner (`+0x21C`), else the house
        // argument.
        let anim_house = killing_attacker(&world.substrate.entities, damage_events, dead_id)
            .and_then(|attacker| world.substrate.entities.get(attacker))
            .map(|attacker| attacker.owner())
            .or_else(|| {
                damage_events
                    .iter()
                    .rfind(|event| event.target_id == dead_id)
                    .and_then(|event| event.source_house)
            });
        let inf_death_anim = if rules.ares() {
            killing_warhead
                .as_ref()
                .and_then(|(wh, _)| wh.ares_combat())
                .and_then(|combat| combat.inf_death_anim())
        } else {
            None
        };
        let postlude = world.begin_infantry_receiver_death(
            dead_id,
            inf_death,
            anim_house,
            inf_death_anim,
            killing_warhead
                .as_ref()
                .map(|(wh, _)| wh.not_human_death_sequence)
                .unwrap_or(-1),
            rules,
            frame_effects,
        );
        concrete_smudge_plans.push(ConcreteDeathSmudgePlan::Infantry(postlude));
        effects.despawned_ids.push(dead_id);
    } else if has_animation
        && deferred_death.is_none()
        && !world
            .substrate
            .entities
            .get(dead_id)
            .is_some_and(|entity| entity.sinking().is_active())
    {
        // Non-Infantry SHP lifetime remains on its existing, VERA-only path.
        // Natively only InfantryClass::ReceiveDamage reads InfDeath; this
        // corpse borrows the infantry table's Die1/Die2 arms.
        if let Some((status, animation)) = world.substrate.entities.death_sprite_mut(dead_id) {
            status.death_mut().begin();
            if let (Some(sequence), Some(anim)) = (
                crate::sim::world::InfantryDeathSequence::for_inf_death(inf_death),
                animation,
            ) {
                anim.switch_to(sequence.animation());
            }
        }
        // VERA-only death sequence: native's UnInit would Limbo the object
        // here, whose ReReveal (`0x006F6B16`) takes its sight off the maps.
        // An aircraft's corpse defers that UnInit to the sequence's end (a
        // Unit's receiver runs it next), so its sight leaves now.
        world.release_object_sight_with_context(
            dead_id,
            crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
        );
        // The corpse stays in the store for its death animation; the death
        // arm's OVER_OUT to every contact (`stun`) already
        // released its dock slots.
        effects.despawned_ids.push(dead_id);
    } else if category.is_aircraft() && callbacks_enabled(&world.receiver_fixture) {
        if rules.ares() {
            //41668B ->10048C50 reads the live selected byte here (unlike
            //Unit's entry snapshot), then calls shared survivors100464C0.
            let selected = world.substrate.entities.is_selected(dead_id)
                && world
                    .substrate
                    .entities
                    .owner_of(dead_id)
                    .is_some_and(|owner| owner_is_human(&world.session, &world.houses, owner));
            let dying = crate::sim::crew_survival::DyingTransport {
                attacker: killing_attacker(&world.substrate.entities, damage_events, dead_id),
                ignore_defenses,
                selected_by_player: selected,
            };
            world.release_ares_vehicle_survivors(
                rules,
                overlay_registry,
                dead_id,
                dying,
                frame_effects,
            );
        }
        let may_crash = !rules.ares()
            || world
                .substrate
                .entities
                .get(dead_id)
                .and_then(|aircraft| entity_object_type(&world.interner, aircraft, rules))
                .is_none_or(|object| object.aircraft_crashable_override() != Some(false));
        //10048CB5..10048CDB skips the original Crash only for an explicit
        //Crashable=no; absence still takes Aircraft416694's original call.
        if !may_crash
            || !world.foot_crash(
                dead_id,
                killing_attacker(&world.substrate.entities, damage_events, dead_id),
                rules,
                frame_effects,
            )
        {
            // AircraftClass::ReceiveDamage4166A3 UnInits a refused Crash
            // before returning. A later area receiver's passenger placement
            // must see its cell cleared, rather than wait for batch delivery.
            world.uninit_with_context(
                dead_id,
                crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
            );
        }
        // `AircraftClass::ReceiveDamage` (`0x00416694..0x004166A3`): an
        // airborne aircraft crashes instead of its UnInit. It stays alive and
        // represented, with Health 0, until its fall's impact.
        effects.despawned_ids.push(dead_id);
    } else if crashable
        && callbacks_enabled(&world.receiver_fixture)
        && world.foot_crash(dead_id, None, rules, frame_effects)
    {
        // `UnitClass::ReceiveDamage` (`0x00738457..0x00738475`): an airborne
        // `Crashable=` unit crashes (`Crash(0)`, no attacker) instead of its
        // UnInit, and falls to its impact (a Jumpjet: `jumpjet_crash_impact`)
        // or the end of its death count.
        effects.despawned_ids.push(dead_id);
    } else if category.is_unit()
        && !crashable
        && world
            .substrate
            .entities
            .get(dead_id)
            .is_some_and(|entity| entity.sinking().is_active())
    {
        // Unit738493 checks +3CD after Mark(UP), passenger/crew handling and
        // Crashable; a Crashable type its Crash refused is UnInit even when
        // sinking (`0x0073847F`). A sinking hull retains Alive and its
        // Logic/display slot.
        effects.despawned_ids.push(dead_id);
    } else {
        // A building's UnInit waits for its DestructionEffects below.
        if !category.is_structure() {
            effects.immediate_uninit_ids.push(dead_id);
        }
        effects.despawned_ids.push(dead_id);
    }
    // The receiver owns the recursion boundary; each concrete owner consumes
    // its captured postlude here without moving constructor/smudge RNG earlier.
    for plan in concrete_smudge_plans {
        match plan {
            ConcreteDeathSmudgePlan::Infantry(postlude) => {
                let uninit = callbacks_enabled(&world.receiver_fixture).then(|| {
                    crate::sim::world::UninitContext::new(rules).with_effects(frame_effects)
                });
                postlude.commit(world, rules, effects, uninit);
            }
            ConcreteDeathSmudgePlan::Building => {
                // Phobos `PreventOccupantEscape`: kill the building's garrison
                // in place before DestructionEffects can eject its occupants.
                if prevent_occupant_escape {
                    let attacker =
                        killing_attacker(&world.substrate.entities, damage_events, dead_id);
                    crate::sim::passenger::garrison_eject::kill_building_occupants(
                        world,
                        dead_id,
                        attacker,
                        crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                    );
                }
                // DestructionEffects (`0x004415F0`): the building's own anims,
                // centre mark, death fuse and NoSurvivor, then SpawnSurvivors
                // (`0x00441F1B`), which interleaves each foundation cell's
                // survivor roll with that cell's own mark.
                let deferred = &mut effects.smudge_spawn_requests;
                world.building_destruction_effects(
                    rules,
                    dead_id,
                    ignore_defenses,
                    &mut effects.explosion_effects,
                    |world, request| {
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
                            vec![request],
                            deferred,
                        );
                        world.apply_call_follow_ups(
                            rules,
                            &mut crate::sim::world::FrameEffects::default(),
                        );
                    },
                    frame_effects,
                );
                if callbacks_enabled(&world.receiver_fixture) {
                    // Ares 3.0 10017160 (hook 0x441F12): after NoSurvivor,
                    // before SpawnSurvivors, the building turns into its
                    // Rubble.Destroyed.
                    if rules.ares() {
                        ares_destroy_into_rubble(
                            &world.substrate.entities,
                            &mut world.substrate.call_follow_ups,
                            &world.interner,
                            dead_id,
                            rules,
                            overlay_registry.is_some(),
                        );
                        world.apply_call_follow_ups(rules, frame_effects);
                    }
                    let deferred = &mut effects.smudge_spawn_requests;
                    world.spawn_building_survivors(
                        rules,
                        overlay_registry,
                        dead_id,
                        |world, (cell_rx, cell_ry)| {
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
                                vec![SmudgeSpawnRequest::BuildingSurvivor { cell_rx, cell_ry }],
                                deferred,
                            );
                            world.apply_call_follow_ups(
                                rules,
                                &mut crate::sim::world::FrameEffects::default(),
                            );
                        },
                        frame_effects,
                    );
                    // DestructionEffects441F1B completes SpawnSurvivors
                    // before441F27 kills any cargo still attached. Garrison
                    // occupants use their independent vector at44263B above.
                    let attacker =
                        killing_attacker(&world.substrate.entities, damage_events, dead_id);
                    crate::sim::world::kill_passengers(
                        &mut world.substrate.call_follow_ups,
                        dead_id,
                        attacker,
                        crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
                    );
                    world.apply_call_follow_ups(rules, frame_effects);
                    // Ares 3.0 10017130 (hook 0x441F2C): the Foots on the
                    // foundation leave the rubble.
                    if rules.ares() {
                        world.ares_kick_out_of_rubble(
                            dead_id,
                            rules,
                            overlay_registry,
                            frame_effects,
                        );
                    }
                }
                // Ares 3.0 10014520 (hook 0x44266B): after DestructionEffects
                // the building runs Destroyed(Attacker) (vt+0x3B8, Death_
                // Announcement 0x0044D760), which stock ReceiveDamage skips.
                if ares_form {
                    let attacker =
                        killing_attacker(&world.substrate.entities, damage_events, dead_id);
                    building_death_announcement(
                        &world.substrate.entities,
                        &world.substrate.voxel_anims,
                        &mut world.interner,
                        &world.terrain_objects,
                        &world.session,
                        &mut world.trigger_effects,
                        &mut world.sound_events,
                        &world.houses,
                        world.map.resolved_terrain.as_ref(),
                        dead_id,
                        attacker.is_some(),
                        unit_lost_suppressed,
                        rules,
                    );
                }
            }
        }
    }
    // Case 4 UnInits a building only while the fuse DestructionEffects armed
    // has time left (`0x0044266B..0x00442690`).
    let frame = world.session.binary_frame() as i32;
    if category.is_structure()
        && world
            .substrate
            .entities
            .get(dead_id)
            .is_some_and(|building| building.building.pending_c4_detonation.has_time_left(frame))
    {
        effects.immediate_uninit_ids.push(dead_id);
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "receiver_death_lift_tests.rs"]
mod lift_tests;
