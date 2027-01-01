//! The post-health stages of one entity's ReceiveDamage: DamageText, reflect,
//! House anger, result-one feedback, Ares aftermath, cloak/smoke, retaliation,
//! death and the concrete building and Foot tails.

use super::*;

use crate::sim::combat::receiver_health::ReceiverHealthCommit;

/// The read-only world fields Kratos `DamageText` may observe.
pub(super) struct DamageTextCtx<'a> {
    pub(super) session: &'a ScenarioSession,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) houses: &'a Houses,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) fog: &'a FogState,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) entities: &'a EntityStore,
    pub(super) sound_events: &'a FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) super_weapons: &'a crate::sim::superweapon::SuperWeapons,
}

/// Kratos `TechnoExt::DamageText::OnReceiveDamageEnd` (`0x701DFF`): observe
/// the committed damage before the reflective path and House anger.
pub(super) fn damage_text(
    ctx: DamageTextCtx<'_>,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
    receiver_warhead: Option<&WarheadType>,
    current_tick: u64,
    rules: &RuleSet,
) {
    // The hook only observes the committed damage; `SkipDrawDamageText`
    // filters live in the notice emitter.
    if let Some(damage) = health.object_packet
        && receiver_warhead.is_some()
    {
        crate::sim::combat::damage_text::emit_after_damage(
            crate::sim::world::client_world(
                ctx.session,
                ctx.interner,
                ctx.houses,
                ctx.house_alliances,
                ctx.fog,
                ctx.resolved_terrain,
                ctx.entities,
                ctx.sound_events,
                ctx.super_weapons,
            ),
            rules,
            run.effects(),
            event.target_id,
            damage,
            event.warhead_ref,
            health.state == damage::DamageState::Dead,
            current_tick as u32 as i32,
        );
    }
}

/// The fields Phobos reflect bookkeeping may read or write after the owner
/// reflects the hit.
pub(super) struct ReflectBookkeepingCtx<'a> {
    pub(super) entities: &'a mut EntityStore,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) houses: &'a Houses,
}

/// Count the reflected hit for `DiscardOn=ReceivedDamage` without reflecting
/// again.
pub(super) fn record_reflected_attach_damage(
    ctx: &mut ReflectBookkeepingCtx<'_>,
    event: &EntityDamageEvent,
    target_id: u64,
    rules: &RuleSet,
) {
    let source_house = entity_phases::source_house(&ctx.entities, event);
    crate::sim::attach_effect::record_phobos_attach_damage(
        &mut *ctx.entities,
        ctx.interner,
        ctx.house_alliances,
        ctx.houses,
        target_id,
        source_house,
        rules,
    );
}

/// The fields the House anger update and PostMortem restore may touch.
pub(super) struct AngerPostMortemCtx<'a> {
    pub(super) houses: &'a mut Houses,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) entities: &'a mut EntityStore,
}

/// Techno `0x701E68`: apply the deferred immediate live-owner House anger
/// update after DamageText and Phobos reflect.
pub(super) fn apply_house_threat_update(
    ctx: &mut AngerPostMortemCtx<'_>,
    death: &mut DeathEffects,
    health: &mut ReceiverHealthCommit,
    target_id: u64,
    rules: &RuleSet,
) {
    let house_threat_delta = crate::sim::combat::receiver_health::apply_house_threat(
        &mut *ctx.houses,
        ctx.house_alliances,
        ctx.interner,
        ctx.session,
        ctx.resolved_terrain,
        rules,
        health.house_threat_pending.take(),
    );
    let _ = house_threat_delta;
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = death;
    #[cfg(any(test, feature = "test-support"))]
    if let Some(delta) = house_threat_delta {
        death
            .receiver_stage_trace
            .push(crate::sim::combat::ReceiverStageTrace::HouseThreat { target_id, delta });
    }
}

/// PostMortem's restore after House anger and Kratos hit/death callbacks.
/// Returns false when PostMortem exits the receiver.
pub(super) fn restore_postmortem(
    ctx: &mut AngerPostMortemCtx<'_>,
    death: &mut DeathEffects,
    health: &mut ReceiverHealthCommit,
    target_id: u64,
    current_tick: u64,
) -> bool {
    let _ = &mut *ctx.houses;
    let _ = &mut *ctx.entities;
    if let Some(duration_frames) = health.postmortem_candidate {
        entity_phases::restore_post_mortem(
            &mut *ctx.entities,
            target_id,
            current_tick as u32 as i32,
            duration_frames,
        );
        #[cfg(any(test, feature = "test-support"))]
        death
            .receiver_stage_trace
            .push(crate::sim::combat::ReceiverStageTrace::PostMortem { target_id });
        return false;
    }
    true
}

/// The fields result 1's damage/feedback voices may read or write.
pub(super) struct DamageFeedbackCtx<'a> {
    pub(super) entities: &'a EntityStore,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) houses: &'a Houses,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) fog: &'a FogState,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) super_weapons: &'a crate::sim::superweapon::SuperWeapons,
    pub(super) main_rng: &'a mut crate::sim::rng::SimRng,
}

/// Result 1's damage/feedback voices and the protected-Techno predicate. The
/// orchestrator runs `respond_to_base_attack` and drains follow-ups when it
/// returns true.
#[allow(clippy::too_many_arguments)]
pub(super) fn damage_feedback_and_protected_response(
    ctx: &mut DamageFeedbackCtx<'_>,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
    nonprovocative: bool,
    sound_enabled: bool,
    rules: &RuleSet,
) -> bool {
    let target_id = event.target_id;
    let attacker_id = event.attacker_id;
    // Techno701900 result1 (switch table702D24 entry 1) selects
    // 702713..7027A9: two distinct Voc750E20 retained-coordinate requests
    // at direct Location+9C. The arm's own tail7027AE (only reached from
    // 702775) holds the protected-Techno call7027E9 before common7027F7.
    // Each request reaches the existing synchronous sound boundary before
    // later receiver consequences can spend Main.
    // The exact-zero override70202E takes the death arm instead, and the
    // Psychedelic arm returns its result 1 before this tail.
    let result_one_arm = health.state == damage::DamageState::Damaged
        && !health.entered_techno_death
        && !health.psychedelic;
    let protected_techno_response = result_one_arm
        && !nonprovocative
        && attacker_id != RAD_NO_ATTACKER
        && entity_phases::protected_techno_responds(
            ctx.entities,
            ctx.interner,
            ctx.session,
            ctx.houses,
            rules,
            target_id,
        );
    if result_one_arm
        && sound_enabled
        && let Some(sound) =
            entity_phases::damage_sound(ctx.entities, ctx.interner, rules, target_id)
    {
        for _ in 0..2 {
            ctx.sound_events.emit(sound.clone());
            let client = crate::sim::world::client_world(
                ctx.session,
                ctx.interner,
                ctx.houses,
                ctx.house_alliances,
                ctx.fog,
                ctx.resolved_terrain,
                ctx.entities,
                &*ctx.sound_events,
                ctx.super_weapons,
            );
            run.effects().flush_sound(|| client, rules);
        }
    }

    // Yellow-damage feedback voice chance on human-owned units.
    if health.state == damage::DamageState::Yellow
        && let Some(sound) = entity_phases::yellow_voice_feedback(
            ctx.entities,
            ctx.interner,
            ctx.session,
            ctx.houses,
            &mut *ctx.main_rng,
            ctx.resolved_terrain,
            rules,
            target_id,
        )
        && sound_enabled
    {
        ctx.sound_events.emit(sound);
    }

    protected_techno_response
}

/// The fields the installed Ares receiver aftermath may read or write.
pub(super) struct AresAftermathCtx<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) houses: &'a Houses,
    pub(super) map: &'a WorldMap,
}

/// Installed Ares702819 ->1004AB50 receiver aftermath, after the protected
/// response and before Uncloak. The orchestrator drains follow-ups.
#[allow(clippy::too_many_arguments)]
pub(super) fn ares_aftermath(
    ctx: &mut AresAftermathCtx<'_>,
    event: &EntityDamageEvent,
    health_state: damage::DamageState,
    ares_initially_positive: bool,
    current_damage: i32,
    rules: &RuleSet,
    overlay_registry_present: bool,
) {
    // The early701914 hook records the sign before defenses; callbacks may
    // alter a pointed damage field before the aftermath reads it again.
    crate::sim::vehicle_theft::ares_driver_kill_aftermath(
        &mut *ctx.substrate,
        ctx.interner,
        ctx.session,
        &mut *ctx.scenario_rng,
        ctx.fog,
        ctx.house_alliances,
        ctx.houses,
        ctx.map,
        event,
        health_state,
        ares_initially_positive,
        current_damage,
        rules,
        overlay_registry_present,
    );
}

/// The fields the native-slot damage uncloak and enemy-hit latch may touch.
pub(super) struct UncloakLatchCtx<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
}

/// The native-slot damage uncloak and enemy-hit latch after Ares aftermath.
#[allow(clippy::too_many_arguments)]
pub(super) fn uncloak_and_latch(
    ctx: &mut UncloakLatchCtx<'_>,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
    receiver_warhead: Option<&WarheadType>,
    current_tick: u64,
    sound_enabled: bool,
    rules: &RuleSet,
) {
    let target_id = event.target_id;
    // `0x0070281D`, in its native slot: after the `ToProtect` response
    // (`0x007027E9`); Object's Kill/Destroy have already returned. The
    // `StartUncloaking(0)` argument is zero, so it owns one positional
    // `[AudioVisual] CloakSound`.
    if health.uncloak_after_damage
        && entity_phases::uncloaks_when_hit(
            &ctx.substrate.entities,
            rules,
            receiver_warhead,
            health.state,
            target_id,
        )
    {
        super::receiver_helpers::start_uncloaking_for_damage(
            &mut *ctx.substrate,
            ctx.interner,
            &mut *ctx.sound_events,
            target_id,
            rules,
            current_tick,
            sound_enabled,
        );
    }
    if health.latch_hostile_hit {
        entity_phases::latch_enemy_hit(&mut ctx.substrate.entities, target_id);
    }
}

/// The fields the surviving-Techno damage smoke postlude may touch.
pub(super) struct DamageSmokeCtx<'a> {
    pub(super) receiver_fixture: &'a crate::sim::world::gated::ReceiverFixture,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(super) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) effect_anims: &'a EffectAnims,
    pub(super) map: &'a WorldMap,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
}

/// Surviving Techno ReceiveDamage postlude: maintain or stop damage smoke
/// before healing exits and before Infantry scatter/retaliation.
pub(super) fn maintain_damage_smoke(
    ctx: &mut DamageSmokeCtx<'_>,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
    rules: &RuleSet,
) {
    if let Some(state) = health.smoke_maintenance
        && super::receiver_fixture_gates::callbacks_enabled(ctx.receiver_fixture)
        && entity_phases::damage_smoke_is_due(&ctx.substrate, event.target_id, state)
    {
        crate::sim::particles::spawn::maintain_damage_smoke_after_receive(
            &mut *ctx.substrate,
            &mut *ctx.interner,
            &mut *ctx.terrain_objects,
            &mut *ctx.scenario_rng,
            &mut *ctx.native_unique_ids,
            &mut *ctx.lifecycle_test_events,
            &mut *ctx.projectiles,
            ctx.effect_anims,
            &ctx.map.resolved_terrain,
            &ctx.map.shared_cell_dummy,
            &mut *ctx.alpha_shapes,
            event.target_id,
            state,
            rules,
        );
    }
}

/// The read-only fields `ShouldRetaliate`, `Retaliate` and native target
/// selection may observe.
pub(super) struct RetaliationAskCtx<'a> {
    pub(super) substrate: &'a ObjectSubstrate,
    pub(super) bombs: &'a crate::sim::bomb::BombList,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) active_wave_links: &'a crate::sim::wave::ActiveWaveLinks,
    pub(super) team_script_vm: &'a dyn TeamRoster,
    pub(super) houses: &'a Houses,
    pub(super) map: &'a WorldMap,
    pub(super) power_states: &'a crate::sim::power_system::PowerStates,
    pub(super) trigger_runtime: &'a TriggerRuntime,
}

/// The native/Phobos `ShouldRetaliate` answer and optional Wasm decision
/// request the orchestrator must ask.
pub(super) struct RetaliationRequest {
    pub(super) attacker_id: u64,
    pub(super) native: bool,
    pub(super) ask: Option<crate::sim::ext_state::DecideAsk<'static>>,
}

/// Resolve the retaliation source, trace the native answer and build the Wasm
/// `Retaliate` request without running the decider.
pub(super) fn retaliation_request(
    ctx: &RetaliationAskCtx<'_>,
    death: &mut DeathEffects,
    event: &EntityDamageEvent,
    initial_attacker_id: u64,
    nonprovocative: bool,
    rules: &RuleSet,
) -> RetaliationRequest {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = death;
    let target_id = event.target_id;
    let attacker_id =
        entity_phases::retaliation_source(&ctx.substrate.entities, rules, initial_attacker_id);
    if attacker_id == RAD_NO_ATTACKER {
        return RetaliationRequest {
            attacker_id,
            native: false,
            ask: None,
        };
    }
    #[cfg(any(test, feature = "test-support"))]
    death
        .receiver_stage_trace
        .push(crate::sim::combat::ReceiverStageTrace::ShouldRetaliate { target_id });
    // Phobos `Nonprovocative` hook `0x708B0B` makes the native
    // ShouldRetaliate answer false; a wasm `Retaliate` module can
    // still override that native answer as usual.
    let native = !nonprovocative
        && !ctx.substrate.entities.get(target_id).is_some_and(|e| {
            crate::sim::commander_bridge::raid_controls_fire(
                e, ctx.interner, ctx.houses, rules, ctx.team_script_vm,
            )
        })
        && crate::sim::combat::combat_targeting::should_retaliate_from_substrate(
            ctx.substrate,
            ctx.bombs,
            ctx.interner,
            ctx.terrain_objects,
            ctx.session,
            ctx.fog,
            ctx.house_alliances,
            ctx.active_wave_links,
            ctx.team_script_vm,
            ctx.houses,
            ctx.map,
            ctx.power_states,
            rules,
            target_id,
            attacker_id,
        );
    // Wasm module `Retaliate` (`ext_modules::control`).
    let ask = crate::sim::ext_modules::retaliate_ask(
        ctx.trigger_runtime,
        ctx.interner,
        rules,
        target_id,
        attacker_id,
        event.warhead_ref,
        native,
    );
    RetaliationRequest {
        attacker_id,
        native,
        ask,
    }
}

/// The fields native/Wasm retaliation target selection may mutate.
pub(super) struct RetaliationActionCtx<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) bombs: &'a crate::sim::bomb::BombList,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) active_wave_links: &'a crate::sim::wave::ActiveWaveLinks,
    pub(super) houses: &'a Houses,
    pub(super) map: &'a WorldMap,
    pub(super) power_states: &'a crate::sim::power_system::PowerStates,
}

/// Resolve whether the hit queues native `Override_Mission` retaliation or a
/// Slave Miner return-fire assignment.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_retaliation_action(
    ctx: &mut RetaliationActionCtx<'_>,
    target_id: u64,
    attacker_id: u64,
    retaliates: bool,
    wasm_vetoed: bool,
    rules: &RuleSet,
) -> crate::sim::combat::combat_targeting::RetaliationAction {
    crate::sim::combat::combat_targeting::resolve_retaliation_action(
        &mut *ctx.substrate,
        ctx.bombs,
        ctx.interner,
        ctx.terrain_objects,
        ctx.session,
        ctx.fog,
        ctx.house_alliances,
        ctx.active_wave_links,
        ctx.houses,
        ctx.map,
        ctx.power_states,
        rules,
        target_id,
        attacker_id,
        retaliates,
        wasm_vetoed,
    )
}

/// The fields the post-retaliation scatter tail may touch.
pub(super) struct ScatterCtx<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) houses: &'a Houses,
}

/// The receiver's scatter consequence after retaliation; the orchestrator
/// drains follow-ups in the same position.
pub(super) fn receive_damage_scatter_stage(
    ctx: &mut ScatterCtx<'_>,
    target_id: u64,
    retaliation: DamageRetaliation,
    rules: &RuleSet,
) {
    let substrate = &mut *ctx.substrate;
    if let Err(cause) = receive_damage_scatter(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        ctx.interner,
        ctx.session,
        ctx.houses,
        target_id,
        retaliation,
        rules,
    ) {
        log::debug!("damaged {target_id} did not scatter: {cause}");
    }
}

/// The fields the NPatch C4 alarm may read or write.
pub(super) struct C4AlarmCtx<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) houses: &'a Houses,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) super_weapons: &'a crate::sim::superweapon::SuperWeapons,
}

/// NPatch C4 alarm before the death postlude. Returns true when the alarm ran
/// and the orchestrator must drain follow-ups.
pub(super) fn building_c4_alarm_stage(
    ctx: &mut C4AlarmCtx<'_>,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
    rules: &RuleSet,
) -> bool {
    if !rules.npatch_fixes()
        || !health.fatal_category.is_structure()
        || event.warhead_ref != ctx.interner.intern(&rules.bridge_warheads.c4_name)
    {
        return false;
    }
    let substrate = &mut *ctx.substrate;
    crate::sim::world::building_c4_alarm(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        ctx.interner,
        ctx.terrain_objects,
        ctx.session,
        ctx.fog,
        ctx.house_alliances,
        &mut *ctx.sound_events,
        ctx.houses,
        ctx.resolved_terrain,
        ctx.super_weapons,
        event.target_id,
        rules,
        run.effects(),
    );
    true
}

/// The fields the dying unit's bunker release may read or write.
pub(super) struct BunkerReleaseCtx<'a> {
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut crate::sim::intern::StringInterner,
    pub(super) building_upgrade_art_names: &'a BuildingUpgradeArtNames,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) ore_growth_config: &'a OreGrowthConfig,
    pub(super) ore_growth_state: &'a mut OreGrowthState,
    pub(super) session: &'a ScenarioSession,
    pub(super) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(super) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(super) fog: &'a mut FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) waves: &'a mut WaveStore,
    pub(super) bunker_wall_events: &'a mut crate::sim::world::gated::BunkerWallEvents,
    pub(super) houses: &'a Houses,
    pub(super) expiry_listeners: &'a mut ExpiryListeners,
    pub(super) map: &'a mut WorldMap,
    pub(super) dirty_cells: &'a mut DirtyCells,
    pub(super) power_states: &'a crate::sim::power_system::PowerStates,
    pub(super) ares_tunnels: &'a crate::sim::ares_tunnel::AresTunnels,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
}

/// `0x00737D97`: release a dying unit's bunker link at the kill instant.
pub(super) fn bunker_release_on_death(
    ctx: &mut BunkerReleaseCtx<'_>,
    event: &EntityDamageEvent,
    fatal_category: EntityCategory,
    rules: &RuleSet,
) {
    if fatal_category.is_unit()
        && let Some(bunker) =
            entity_phases::dying_unit_bunker(&ctx.substrate.entities, event.target_id)
    {
        crate::sim::docking::bunker_link::clear_bunker(
            ctx.object_placement_scope_depth,
            &mut *ctx.substrate,
            &mut *ctx.interner,
            ctx.building_upgrade_art_names,
            &mut *ctx.terrain_objects,
            ctx.ore_growth_config,
            &mut *ctx.ore_growth_state,
            ctx.session,
            &mut *ctx.scenario_rng,
            &mut *ctx.native_unique_ids,
            &mut *ctx.fog,
            ctx.house_alliances,
            &mut *ctx.lifecycle_test_events,
            &mut *ctx.sound_events,
            &mut *ctx.projectiles,
            &mut *ctx.waves,
            &mut *ctx.bunker_wall_events,
            ctx.houses,
            &mut *ctx.expiry_listeners,
            &mut *ctx.map,
            &mut *ctx.dirty_cells,
            ctx.power_states,
            ctx.ares_tunnels,
            &mut *ctx.alpha_shapes,
            bunker,
            rules,
        );
    }
}

/// The read-only fields the death postlude decision may inspect.
pub(super) struct DeathPostludeCtx<'a> {
    pub(super) entities: &'a EntityStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) receiver_fixture: &'a crate::sim::world::gated::ReceiverFixture,
}

/// What the orchestrator must run after `handle_death`.
pub(super) struct DeathPostludePlan {
    pub(super) apply_fatal: bool,
    pub(super) retain_dead: bool,
}

/// Decide whether the fatal lifecycle stage and the nested immediate-uninit
/// filter run for this death.
pub(super) fn death_postlude_plan(
    ctx: &DeathPostludeCtx<'_>,
    target_id: u64,
    fatal_category: EntityCategory,
) -> DeathPostludePlan {
    if !matches!(
        fatal_category,
        EntityCategory::Unit | EntityCategory::Structure
    ) {
        return DeathPostludePlan {
            apply_fatal: false,
            retain_dead: false,
        };
    }
    // A building that outlives the blow had its bunker released ahead of the
    // saved-contact loop in `handle_death`.
    let outlives = fatal_category.is_structure()
        && entity_phases::building_outlives_blow(
            ctx.entities,
            target_id,
            ctx.session.binary_frame(),
        );
    let callbacks = super::callbacks_enabled(ctx.receiver_fixture);
    DeathPostludePlan {
        apply_fatal: callbacks && !outlives,
        retain_dead: callbacks,
    }
}

/// The fields the live building's damage sound and hit-fire spawn may touch.
pub(super) struct BuildingHitFeedbackCtx<'a> {
    pub(super) playfield_bounds: Option<PlayfieldBounds>,
    pub(super) playfield_size_height: Option<i32>,
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) ore_growth_config: &'a OreGrowthConfig,
    pub(super) ore_growth_state: &'a mut OreGrowthState,
    pub(super) session: &'a ScenarioSession,
    pub(super) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(super) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) map: &'a mut WorldMap,
    pub(super) dirty_cells: &'a mut DirtyCells,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
    pub(super) houses: &'a Houses,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) super_weapons: &'a crate::sim::superweapon::SuperWeapons,
}

/// The live building's Yellow/Red damage sound and hit-fire spawn.
#[allow(clippy::too_many_arguments)]
pub(super) fn building_hit_feedback(
    ctx: &mut BuildingHitFeedbackCtx<'_>,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    receive_state: damage::DamageState,
    sound_enabled: bool,
    building_foundation: Option<&crate::rules::foundation::Foundation>,
    rules: &RuleSet,
) {
    let target_id = event.target_id;
    // Building442425 has returned from the complete Techno receiver,
    // including its retaliation tail, before this live dispatch:
    // alive44242C, results2/3 at442476 and resolved type+538==-1 at4426D2.
    // The global Rules+714 request442706 uses direct Location+9C, not
    // virtual+48/GetCoords. Read here instead of latching admission and
    // coordinates before callbacks. Flush before Building's own response.
    // Result 2's slower particles come ahead of this gate; result 3 enters
    // after it, at 0x004426C8.
    if receive_state == damage::DamageState::Yellow {
        entity_phases::slow_natural_particles(&mut *ctx.substrate, target_id);
    }
    if matches!(
        receive_state,
        damage::DamageState::Yellow | damage::DamageState::Red
    ) && entity_phases::is_live_building(&ctx.substrate.entities, target_id)
    {
        if sound_enabled
            && let Some(sound) = entity_phases::building_damage_sound(
                &ctx.substrate.entities,
                ctx.interner,
                rules,
                target_id,
            )
        {
            ctx.sound_events.emit(sound);
            let client = crate::sim::world::client_world(
                ctx.session,
                ctx.interner,
                ctx.houses,
                ctx.house_alliances,
                ctx.fog,
                ctx.map.resolved_terrain.as_ref(),
                &ctx.substrate.entities,
                &*ctx.sound_events,
                ctx.super_weapons,
            );
            run.effects().flush_sound(|| client, rules);
        }
        if let Some(foundation) = building_foundation {
            super::building_hit_fire::spawn(
                ctx.playfield_bounds,
                ctx.playfield_size_height,
                ctx.object_placement_scope_depth,
                &mut *ctx.substrate,
                &mut *ctx.interner,
                &mut *ctx.terrain_objects,
                ctx.ore_growth_config,
                &mut *ctx.ore_growth_state,
                ctx.session,
                &mut *ctx.scenario_rng,
                &mut *ctx.native_unique_ids,
                &mut *ctx.lifecycle_test_events,
                &mut *ctx.sound_events,
                &mut *ctx.projectiles,
                ctx.map.path_grid.as_deref(),
                &mut ctx.map.resolved_terrain,
                &ctx.map.shared_cell_dummy,
                &mut ctx.map.overlay_grid,
                &mut ctx.map.smudge_grid,
                &mut *ctx.dirty_cells,
                &mut *ctx.alpha_shapes,
                rules,
                target_id,
                event.warhead_ref,
                foundation,
                Some(ctx.houses),
            );
        }
    }
}

/// The read-only fields the team damage report gate may inspect.
pub(super) struct TeamDamageCtx<'a> {
    pub(super) team_script_vm: &'a dyn TeamRoster,
    pub(super) entities: &'a EntityStore,
}

/// FootClass::ReceiveDamage @ 0x004D7442..0x004D7453: whether a surviving
/// team member reports its non-zero, non-gone result to its team.
pub(super) fn should_report_team_damage(
    ctx: &TeamDamageCtx<'_>,
    event: &EntityDamageEvent,
    receive_state: damage::DamageState,
    nonprovocative: bool,
) -> bool {
    let target_id = event.target_id;
    let attacker_id = event.attacker_id;
    attacker_id != RAD_NO_ATTACKER
        && !nonprovocative
        && !matches!(
            receive_state,
            damage::DamageState::Unaffected | damage::DamageState::AlreadyDead
        )
        && ctx.team_script_vm.team_of(target_id).is_some()
        && ctx
            .entities
            .category_of(target_id)
            .is_some_and(|category| !category.is_structure())
}

/// The read-only fields the Foot survivor tail's entry decision may inspect.
pub(super) struct FootTailStartCtx<'a> {
    pub(super) entities: &'a EntityStore,
    pub(super) team_script_vm: &'a dyn TeamRoster,
}

/// The Foot survivor tail's immutable entry facts.
pub(super) struct FootTailStart {
    pub(super) damage: i32,
    pub(super) attacker_coord: Option<(i32, i32)>,
    pub(super) enter_idle: bool,
}

/// Check the surviving Foot postlude and decide whether `Enter_Idle_Mode`
/// runs before the engineer-hunt assignment.
pub(super) fn foot_tail_start(
    ctx: &FootTailStartCtx<'_>,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
    attacker_id: u64,
    rules: &RuleSet,
) -> Option<FootTailStart> {
    let target_id = event.target_id;
    let (damage, survivor_tail, _hostile_source) = health.positive_postlude?;
    if !survivor_tail
        || !matches!(
            health.state,
            damage::DamageState::Damaged | damage::DamageState::Yellow | damage::DamageState::Red
        )
    {
        return None;
    }
    // The source's Location, read after the Techno tail; a source no
    // longer represented is a null source.
    let attacker_coord = entity_phases::source_location(ctx.entities, attacker_id);
    // A teamless Foot whose mission is harmless takes
    // `Enter_Idle_Mode(0, 1)` (vt+0x484).
    let enter_idle = attacker_coord.is_some()
        && entity_phases::idles_when_hit(ctx.entities, rules, target_id)
        && ctx.team_script_vm.team_of(target_id).is_none();
    Some(FootTailStart {
        damage,
        attacker_coord,
        enter_idle,
    })
}

/// The fields the post-idle Foot tail may read or write before scatter.
pub(super) struct FootTailMidCtx<'a> {
    pub(super) entities: &'a mut EntityStore,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) houses: &'a Houses,
}

/// The Foot tail's scatter request after the idle-mode owner call.
pub(super) struct FootScatterDecision {
    pub(super) is_infantry: bool,
    pub(super) scatter_source: Option<(i32, i32)>,
}

/// Re-read the target after `Enter_Idle_Mode`, queue the engineer hunt and
/// return the Infantry scatter source for the orchestrator's owner call.
pub(super) fn foot_tail_after_idle(
    ctx: &mut FootTailMidCtx<'_>,
    event: &EntityDamageEvent,
    start: &FootTailStart,
    rules: &RuleSet,
) -> FootScatterDecision {
    let target_id = event.target_id;
    let (is_infantry, has_locomotor) =
        ctx.entities
            .get(target_id)
            .map_or((false, false), |target| {
                (
                    target.category().is_infantry(),
                    target.locomotor.is_some(),
                )
            });
    if is_infantry {
        entity_phases::queue_engineer_hunt(
            &mut *ctx.entities,
            ctx.interner,
            ctx.session,
            ctx.houses,
            rules,
            target_id,
        );
    }
    let scatter_source = if is_infantry && has_locomotor {
        start.attacker_coord
    } else {
        None
    };
    FootScatterDecision {
        is_infantry,
        scatter_source,
    }
}

/// The fields the post-scatter Foot fear and ore-miner warning tail may touch.
pub(super) struct FootTailPostCtx<'a> {
    pub(super) entities: &'a mut EntityStore,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) houses: &'a Houses,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) super_weapons: &'a crate::sim::superweapon::SuperWeapons,
}

/// FootClass::ReceiveDamage's fear latch and the malicious-warhead ore-miner
/// under-attack warning after the orchestrator's scatter call.
#[allow(clippy::too_many_arguments)]
pub(super) fn foot_tail_after_scatter(
    ctx: &mut FootTailPostCtx<'_>,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    start: &FootTailStart,
    decision: &FootScatterDecision,
    receiver_warhead: Option<&WarheadType>,
    nonprovocative: bool,
    rules: &RuleSet,
) {
    let target_id = event.target_id;
    if decision.is_infantry {
        entity_phases::frighten_infantry(
            &mut *ctx.entities,
            ctx.interner,
            rules,
            target_id,
            start.damage,
            start.attacker_coord.is_some(),
        );
    }
    // Submit ore-miner under-attack warnings for malicious warheads.
    if !nonprovocative
        && entity_phases::hit_is_malicious(rules, receiver_warhead)
        && let Some(event) =
            entity_phases::ore_miner_warning(&*ctx.entities, ctx.interner, rules, target_id)
    {
        crate::sim::world::submit_under_attack_warning(
            &*ctx.entities,
            ctx.interner,
            ctx.session,
            ctx.fog,
            ctx.house_alliances,
            &mut *ctx.sound_events,
            ctx.houses,
            ctx.resolved_terrain,
            ctx.super_weapons,
            event,
            rules,
            run.effects(),
        );
    }
}

/// The fields the computer-controlled unit damage response may touch.
pub(super) struct UnitDamageResponseCtx<'a> {
    pub(super) playfield_bounds: Option<PlayfieldBounds>,
    pub(super) playfield_size_height: Option<i32>,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) production: &'a crate::sim::production::ProductionState,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) team_script_vm: &'a dyn TeamRoster,
    pub(super) houses: &'a Houses,
    pub(super) map: &'a WorldMap,
    pub(super) ares_tunnels: &'a crate::sim::ares_tunnel::AresTunnels,
}

/// Computer-controlled non-team vehicles charging crushable attackers or
/// returning damaged harvesters to dock. Returns true when the owner call ran
/// so the orchestrator can drain follow-ups.
pub(super) fn computer_unit_damage_response(
    ctx: &mut UnitDamageResponseCtx<'_>,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
    rules: &RuleSet,
) -> bool {
    let target_id = event.target_id;
    let attacker_id = event.attacker_id;
    // Computer-controlled non-team vehicles may charge crushable attackers
    // or return damaged harvesters to dock.
    if health.entered_techno_death
        || attacker_id == RAD_NO_ATTACKER
        || !matches!(
            health.state,
            damage::DamageState::Unaffected
                | damage::DamageState::Damaged
                | damage::DamageState::Yellow
                | damage::DamageState::Red
        )
        || !ctx.substrate.entities.category_of(target_id).is_some_and(|c| c.is_unit())
        || ctx.team_script_vm.team_of(target_id).is_some()
    {
        return false;
    }
    crate::sim::combat::unit_damage_response::unit_damage_response(
        ctx.playfield_bounds,
        ctx.playfield_size_height,
        &mut *ctx.substrate,
        ctx.interner,
        ctx.production,
        ctx.terrain_objects,
        ctx.session,
        ctx.fog,
        ctx.house_alliances,
        &mut *ctx.lifecycle_test_events,
        ctx.team_script_vm,
        ctx.houses,
        ctx.map.zone_grid.as_ref(),
        ctx.map.resolved_terrain.as_ref(),
        ctx.ares_tunnels,
        target_id,
        Some(attacker_id),
        rules,
    );
    true
}

/// The read-only fields the building hit-response gate may inspect.
pub(super) struct BuildingResponseCtx<'a> {
    pub(super) entities: &'a EntityStore,
}

/// BuildingClass::ReceiveDamage's live response after Techno and Foot return.
/// Returns whether the orchestrator must run `building_hit_response`.
pub(super) fn should_run_building_hit_response(
    ctx: &BuildingResponseCtx<'_>,
    event: &EntityDamageEvent,
    health: &ReceiverHealthCommit,
) -> bool {
    let target_id = event.target_id;
    // The result switch's `0x00442905` re-test reads IsAlive (`+0x90`),
    // not Health. A normal killing blow already UnInit-ed above and
    // cleared it; a zero-fuse `Explodes=` or dying-while-Selling building
    // outlives the blow (`building_outlives_blow`) and stays alive at
    // Health 0, so it still enters the block.
    health.state != damage::DamageState::AlreadyDead
        && ctx.entities.category_of(target_id).is_some_and(|c| c.is_structure())
        && ctx.entities.is_object_alive(target_id)
}
