//! The entry stages of one entity's ReceiveDamage before Object's health
//! commit: target setup, building prelude, early exits, warhead prefixes,
//! Phobos shield and the damage modifiers that resolve the defended hit.

use super::*;

use crate::sim::combat::receiver_call::{
    ReceiverDamage, ResolvedReceiveDamage, apply_building_receive_prelude,
    prepare_infantry_receiver, resolve_receive_damage_with_input,
};
use crate::sim::combat::receiver_health::PsychedelicTransition;
use crate::sim::shield::ShieldWorld;

/// The target, warhead and debug-adjusted event shared by the receiver stages.
pub(super) struct ReceiverTarget<'a> {
    pub(super) event: EntityDamageEvent,
    pub(super) target_id: u64,
    pub(super) attacker_id: u64,
    pub(super) target_category: Option<EntityCategory>,
    pub(super) target_is_structure: bool,
    pub(super) receiver_warhead: Option<&'a WarheadType>,
    pub(super) nonprovocative: bool,
}

/// Resolve the call's debug-adjusted event, target columns and warhead, and
/// remember a selected human unit before the receiver can mutate it.
pub(super) fn resolve_receiver_target<'r>(
    entities: &EntityStore,
    session: &ScenarioSession,
    debug_tools: &crate::sim::world::gated::DebugTools,
    houses: &Houses,
    interner: &crate::sim::intern::StringInterner,
    selected_units: &mut Vec<u64>,
    event: EntityDamageEvent,
    debug_damage_active: bool,
    rules: &'r RuleSet,
) -> Option<ReceiverTarget<'r>> {
    let event = if debug_damage_active {
        let Some(adjusted) =
            crate::sim::cheats::debug_damage_event(entities, session, debug_tools, houses, event)
        else {
            return None;
        };
        adjusted
    } else {
        event
    };
    let target_id = event.target_id;
    let attacker_id = event.attacker_id;
    let target_category = entities.category_of(target_id);
    let target_is_structure = target_category.is_some_and(|c| c.is_structure());
    // Every copy of the event below keeps this warhead (the heads only
    // rewrite its damage), and the rules entry a name resolves to never
    // changes during the call, so the call resolves it once.
    let receiver_warhead = interner.warhead_type(event.warhead_ref, rules);
    let nonprovocative =
        rules.phobos() && receiver_warhead.is_some_and(|warhead| warhead.nonprovocative());
    entity_phases::remember_selected_unit(selected_units, entities, session, houses, target_id);
    Some(ReceiverTarget {
        event,
        target_id,
        attacker_id,
        target_category,
        target_is_structure,
        receiver_warhead,
        nonprovocative,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BuildingPreludeOutcome {
    ReturnZero,
    Respond,
    Continue,
}

/// Run the BuildingClass wrapper that precedes Techno's receiver for a
/// structure target; `Respond` asks the caller to run `respond_to_base_attack`.
pub(super) fn building_prelude(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    house_alliances: &HouseAlliances,
    houses: &mut Houses,
    target: &ReceiverTarget<'_>,
    rules: &RuleSet,
    current_tick: u64,
) -> BuildingPreludeOutcome {
    if !target.target_is_structure {
        return BuildingPreludeOutcome::Continue;
    }
    match apply_building_receive_prelude(
        &target.event,
        entities,
        rules,
        interner,
        house_alliances,
        houses,
        current_tick,
    ) {
        BuildingReceivePrelude::ReturnZero => BuildingPreludeOutcome::ReturnZero,
        BuildingReceivePrelude::Respond => {
            entity_phases::note_building_attacker(
                entities,
                houses,
                target.target_id,
                target.attacker_id,
            );
            BuildingPreludeOutcome::Respond
        }
        BuildingReceivePrelude::Continue => BuildingPreludeOutcome::Continue,
    }
}

/// The immutable-by-call building facts captured before health callbacks can
/// change the target type or clear its radio contacts.
pub(super) struct ReceiverEntry {
    pub(super) building_foundation: Option<crate::rules::foundation::Foundation>,
    pub(super) building_contacts: Option<Vec<u64>>,
}

/// Capture the building prelude facts and enforce the war-factory and
/// Firestorm gates; `None` exits the receiver before the Techno body.
pub(super) fn enter_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    super_weapons: &mut crate::sim::superweapon::SuperWeapons,
    firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    binary_frame: u32,
    target: &ReceiverTarget<'_>,
    rules: &RuleSet,
    callbacks_enabled: bool,
) -> Option<ReceiverEntry> {
    let target_id = target.target_id;
    // Capture building footprint before the complete receiver in case
    // callbacks change the type; defer cell allocation until hit-fire.
    let building_foundation = target
        .target_is_structure
        .then(|| entities.get_if_object_alive(target_id))
        .flatten()
        .and_then(|target| interner.object_type(target.type_ref(), rules))
        .map(|kind| kind.foundation.clone());
    if entity_phases::sheltered_in_war_factory(occupancy, entities, interner, &target.event, rules)
        || (rules.ares()
            && target.target_is_structure
            && entity_phases::firestorm_wall_absorbs(
                entities,
                interner,
                super_weapons,
                firestorm,
                binary_frame,
                &target.event,
                rules,
            ))
    {
        return None;
    }
    // Snapshot building radio contacts before health callbacks can clear them.
    let building_contacts = if target.target_is_structure && callbacks_enabled {
        entities
            .get(target_id)
            .map(|target| target.seldom.radio_contacts.iter_live().collect::<Vec<_>>())
    } else {
        None
    };
    Some(ReceiverEntry {
        building_foundation,
        building_contacts,
    })
}

/// The fields the infantry head and Webby prefix may read or write.
pub(super) struct InfantryWebCtx<'a> {
    pub(super) playfield_bounds: Option<PlayfieldBounds>,
    pub(super) playfield_size_height: Option<i32>,
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a TerrainObjectStore,
    pub(super) session: &'a ScenarioSession,
    pub(super) debug_tools: &'a crate::sim::world::gated::DebugTools,
    pub(super) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(super) fog: &'a FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) team_script_vm: &'a dyn TeamRoster,
    pub(super) houses: &'a Houses,
    pub(super) map: &'a WorldMap,
    pub(super) ares_firestorm: &'a crate::sim::ares_firestorm::FirestormHouses,
    pub(super) trigger_runtime: &'a TriggerRuntime,
}

/// What the Webby prefix leaves for the orchestrator: the prepared event, or
/// an exit that must drain follow-ups and/or point the caller damage at 0.
pub(super) enum InfantryWebOutcome {
    Continue {
        event: EntityDamageEvent,
        drain_follow_ups: bool,
    },
    Webbed,
    ZeroDamage,
}

/// InfantryClass's receiver head and Webby warhead prefix: web infantry and
/// zero damage before defenses.
pub(super) fn prepare_infantry_web(
    ctx: InfantryWebCtx<'_>,
    target: &ReceiverTarget<'_>,
    rules: &RuleSet,
) -> InfantryWebOutcome {
    let prepared_event = if target.target_category.is_some_and(|c| c.is_infantry()) {
        prepare_infantry_receiver(
            &target.event,
            &ctx.substrate.entities,
            rules,
            &ctx.interner,
            ctx.map.resolved_terrain.as_ref(),
        )
    } else {
        target.event
    };
    // Webby warheads web infantry and zero damage before defenses.
    if let Some(web) = target
        .receiver_warhead
        .and_then(|warhead| warhead.webby())
        .copied()
    {
        let webbed = infantry_take_web(
            ctx.playfield_bounds,
            ctx.playfield_size_height,
            ctx.object_placement_scope_depth,
            ctx.substrate,
            ctx.interner,
            ctx.terrain_objects,
            ctx.session,
            ctx.debug_tools,
            ctx.scenario_rng,
            ctx.fog,
            ctx.house_alliances,
            ctx.lifecycle_test_events,
            ctx.sound_events,
            ctx.team_script_vm,
            ctx.houses,
            ctx.map.zone_grid.as_ref(),
            &ctx.map.path_grid,
            &ctx.map.resolved_terrain,
            &ctx.map.shared_cell_dummy,
            ctx.map.overlay_grid.as_ref(),
            ctx.ares_firestorm,
            ctx.trigger_runtime,
            target.target_id,
            &web,
            rules,
        );
        if webbed {
            return InfantryWebOutcome::Webbed;
        }
        if prepared_event.damage == 0 {
            return InfantryWebOutcome::ZeroDamage;
        }
        return InfantryWebOutcome::Continue {
            event: prepared_event,
            drain_follow_ups: true,
        };
    }
    InfantryWebOutcome::Continue {
        event: prepared_event,
        drain_follow_ups: false,
    }
}

/// The fields the Foot parasite prefix may read or write.
pub(super) struct ParasiteCtx<'a> {
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) binary_frame: u32,
    pub(super) voxel_type_damage: &'a mut crate::sim::voxel_anim::VoxelTypeDamage,
}

/// What the parasite prefix leaves for follow-up owner calls.
pub(super) enum ParasiteOutcome {
    None,
    Healed,
    Sonic { eater: u64 },
}

/// Foot's synchronous parasite prefix before Techno reads the caller-owned
/// damage field.
pub(super) fn parasite_prefix(
    ctx: &mut ParasiteCtx<'_>,
    event: &EntityDamageEvent,
    target_category: Option<EntityCategory>,
    rules: &RuleSet,
    caller_damage: &mut ReceiverDamage,
) -> ParasiteOutcome {
    caller_damage.write(ctx.voxel_type_damage, rules, event.damage);
    let parasite_hit = target_category
        .is_some_and(EntityCategory::is_foot)
        .then(|| {
            foot_damage_parasite_prefix(
                &mut ctx.substrate.entities,
                &mut ctx.substrate.call_follow_ups,
                ctx.interner,
                ctx.binary_frame,
                event,
                rules,
            )
        })
        .flatten();
    match parasite_hit {
        None => ParasiteOutcome::None,
        Some(ParasiteHit::Healed) => ParasiteOutcome::Healed,
        Some(ParasiteHit::Sonic { eater }) => ParasiteOutcome::Sonic { eater },
    }
}

/// Foot's synchronous parasite exit can re-enter damage and mutate the same
/// caller-owned field. Techno reads its current pointed value.
pub(super) fn read_parasite_event(
    event: &EntityDamageEvent,
    caller_damage: &ReceiverDamage,
    voxel_type_damage: &crate::sim::voxel_anim::VoxelTypeDamage,
    rules: &RuleSet,
) -> EntityDamageEvent {
    let mut receiver_event = *event;
    receiver_event.damage = caller_damage.read(voxel_type_damage, rules);
    receiver_event
}

/// Phobos `TechnoClass_ReceiveDamage` trigger refusal before the shield stage.
pub(super) fn apply_receive_trigger_refusal(
    entities: &EntityStore,
    houses: &Houses,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    receiver_warhead: Option<&WarheadType>,
    target_id: u64,
    attacker_id: u64,
    event: &mut EntityDamageEvent,
) -> bool {
    // Phobos `TechnoClass_ReceiveDamage_Shield` (`0x701900`,
    // `Ext/Techno/Hooks.ReceiveDamage.cpp:16..34`): every direct
    // ReceiveDamage checks the warhead triggers before its body. A refusal
    // zeroes `args->Damage` and returns from the hook, so the shield block
    // is skipped and native's `0x7019D8` floor still applies one point
    // unless IgnoreDefenses skips that path.
    let refused = rules.phobos()
        && receiver_warhead.is_some_and(|warhead| {
            entity_phases::receive_trigger_refuses(
                interner,
                houses,
                entities,
                rules,
                warhead,
                target_id,
                attacker_id,
            )
        });
    if refused {
        event.damage = 0;
    }
    refused
}

/// The fields the Firestorm heal limpet clear may read or write.
pub(super) struct HealLimpetCtx<'a> {
    pub(super) playfield_bounds: Option<PlayfieldBounds>,
    pub(super) playfield_size_height: Option<i32>,
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) fog: &'a mut FogState,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) houses: &'a mut Houses,
    pub(super) reveal_viewers: &'a crate::sim::vision::RevealViewers,
    pub(super) path_grid: &'a Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    pub(super) resolved_terrain: Option<&'a ResolvedTerrainGrid>,
    pub(super) dirty_cells: &'a mut DirtyCells,
    pub(super) power_states: &'a mut PowerStates,
    pub(super) trigger_runtime: &'a TriggerRuntime,
}

/// Firestorm 2.0 `TechnoClass::Take_Damage @ 0x006325A0` opens with a heal
/// taking every Tiberian Sun limpet off (`sim::limpet`).
pub(super) fn clear_limpets_on_heal(
    ctx: &mut HealLimpetCtx<'_>,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    rules: &RuleSet,
) {
    if event.damage < 0 {
        clear_limpets(
            ctx.playfield_bounds,
            ctx.playfield_size_height,
            ctx.object_placement_scope_depth,
            &ctx.substrate.occupancy,
            &mut ctx.substrate.entities,
            &mut ctx.substrate.discovery_follow_ups,
            ctx.interner,
            ctx.session,
            ctx.fog,
            ctx.house_alliances,
            ctx.houses,
            ctx.reveal_viewers,
            ctx.path_grid,
            ctx.resolved_terrain,
            ctx.dirty_cells,
            ctx.power_states,
            ctx.trigger_runtime,
            event.target_id,
            rules,
            run.effects(),
        );
    }
}

/// The shield's contribution to the defended hit and the Ares aftermath's
/// entry-sign snapshot.
pub(super) struct ShieldStage {
    pub(super) ares_initially_positive: bool,
    pub(super) incoming: i32,
    pub(super) remaining_zero: bool,
    /// Phobos `ShieldClass::ResponseAttack`: a positive shield packet from a
    /// provocative warhead still raises the building/harvester warning even
    /// when it leaves zero damage for the native receiver.
    pub(super) response_attack: bool,
    /// Phobos `Hooks.ReceiveDamage.cpp:166-167`: a shield stage returning a
    /// non-negative remainder raises attached-tag event 600 on the victim.
    pub(super) raise_shield_broken: bool,
    /// `Some` when `BreakShield` queued shots; the orchestrator commits them
    /// through its receiver run in the same position.
    pub(super) break_detonations: Option<Vec<crate::sim::projectile::ProjectileDetonation>>,
}

/// The fields the Phobos shield pre-damage stage may read or write.
pub(super) struct ShieldCtx<'a> {
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) ore_growth_config: &'a OreGrowthConfig,
    pub(super) ore_growth_state: &'a mut OreGrowthState,
    pub(super) houses: &'a Houses,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) session: &'a ScenarioSession,
    pub(super) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(super) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) map: &'a mut WorldMap,
    pub(super) dirty_cells: &'a mut DirtyCells,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
    pub(super) fog: &'a mut FogState,
    pub(super) expiry_listeners: &'a mut ExpiryListeners,
    pub(super) power_states: &'a PowerStates,
    pub(super) combat_light_requests: &'a mut FrameChannel<crate::sim::combat::CombatLightRequest>,
    pub(super) voxel_type_damage: &'a mut crate::sim::voxel_anim::VoxelTypeDamage,
}

/// Phobos `TechnoClass_ReceiveDamage @ 0x701900+0x6`: shield damage,
/// shield-triggered uncloak and `BreakShield` detonation resolution before
/// the native Techno body. The orchestrator commits the returned detonations.
#[allow(clippy::too_many_arguments)]
pub(super) fn apply_shield(
    ctx: &mut ShieldCtx<'_>,
    event: &EntityDamageEvent,
    receiver_warhead: Option<&WarheadType>,
    receive_trigger_refused: bool,
    current_tick: u64,
    sound_enabled: bool,
    rules: &RuleSet,
    caller_damage: &mut ReceiverDamage,
) -> ShieldStage {
    let target_id = event.target_id;
    // Phobos `TechnoClass_ReceiveDamage @ 0x701900+0x6` runs the shield
    // before gamemd's receiver body and replaces `args->Damage` with the
    // surviving damage. The stage owns the mutation here, before the
    // otherwise-immutable resolver is entered.
    let shield_divisors = (!receive_trigger_refused
        && !event.receiver_flags.ignore_defenses
        && receiver_warhead.is_some())
    .then(|| {
        entity_phases::shield_divisors(
            &ctx.substrate.entities,
            ctx.interner,
            ctx.houses,
            rules,
            target_id,
        )
    })
    .flatten();
    let mut shield_receipt = if let Some(divisors) = shield_divisors {
        let input = event.damage;
        let scope_depth = ctx.object_placement_scope_depth;
        let mut shield_world = ShieldWorld {
            object_placement_scope_depth: scope_depth,
            substrate: &mut *ctx.substrate,
            interner: &mut *ctx.interner,
            terrain_objects: &mut *ctx.terrain_objects,
            ore_growth_config: ctx.ore_growth_config,
            ore_growth_state: &mut *ctx.ore_growth_state,
            houses: ctx.houses,
            house_alliances: ctx.house_alliances,
            session: ctx.session,
            rng: &mut *ctx.scenario_rng,
            native_unique_ids: &mut *ctx.native_unique_ids,
            lifecycle_test_events: &mut *ctx.lifecycle_test_events,
            sounds: &mut *ctx.sound_events,
            projectiles: &mut *ctx.projectiles,
            resolved_terrain: &mut ctx.map.resolved_terrain,
            shared_cell_dummy: &ctx.map.shared_cell_dummy,
            overlay_grid: &mut ctx.map.overlay_grid,
            smudge_grid_slot: &mut ctx.map.smudge_grid,
            dirty_cells: &mut *ctx.dirty_cells,
            alpha_shapes: &mut *ctx.alpha_shapes,
            fog: &mut *ctx.fog,
            expiry_listeners: &mut *ctx.expiry_listeners,
            power_states: ctx.power_states,
        };
        crate::sim::shield::pre_receive_damage(
            &mut shield_world,
            &mut *ctx.combat_light_requests,
            rules,
            event,
            input,
            &divisors,
        )
    } else {
        None
    };
    if let Some(receipt) = &shield_receipt {
        caller_damage.write(ctx.voxel_type_damage, rules, receipt.remaining);
    }
    if shield_receipt
        .as_ref()
        .is_some_and(|receipt| receipt.shield_damage_positive)
        && rules.phobos()
        && receiver_warhead.is_some_and(|warhead| rules.decloak_damaged_targets_for(warhead))
    {
        // Phobos `ShieldClass::ReceiveDamage` (`ShieldClass.cpp:249..255`)
        // uncloaks the target before the native receiver body runs, so a
        // shield absorbed hit still surfaces it. The later native-slot
        // call rejects the already-uncloaking state.
        super::receiver_helpers::start_uncloaking_for_damage(
            ctx.substrate,
            ctx.interner,
            ctx.sound_events,
            target_id,
            rules,
            current_tick,
            sound_enabled,
        );
    }

    let break_detonations = shield_receipt
        .as_ref()
        .is_some_and(|receipt| !receipt.break_shots.is_empty())
        .then(|| {
            // `BreakShield`'s `TechnoExt::FireWeaponAtSelf`
            // (`ShieldClass.cpp:858..859` -> `WeaponTypeExt::DetonateAt`):
            // the break weapon detonates on the shield owner inside the
            // receive stage, before the native receiver body.
            let shots = std::mem::take(
                &mut shield_receipt
                    .as_mut()
                    .expect("the outer test holds a receipt")
                    .break_shots,
            );
            crate::sim::shield::shield_break_detonations(ctx.interner, shots, rules)
        });

    let ares_initially_positive = shield_receipt
        .as_ref()
        .map_or(event.damage > 0, |receipt| receipt.remaining > 0);
    let incoming = shield_receipt
        .as_ref()
        .map_or(event.damage, |receipt| receipt.remaining);
    let remaining_zero = shield_receipt
        .as_ref()
        .is_some_and(|receipt| receipt.remaining == 0);
    let response_attack = rules.phobos()
        && shield_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.shield_damage_positive)
        && receiver_warhead.is_none_or(|warhead| !warhead.nonprovocative());
    ShieldStage {
        ares_initially_positive,
        incoming,
        remaining_zero,
        response_attack,
        raise_shield_broken: rules.phobos()
            && shield_receipt
                .as_ref()
                .is_some_and(|receipt| receipt.remaining >= 0),
        break_detonations,
    }
}

/// Phobos `ShieldClass::ResponseAttack` (`ShieldClass.cpp:337..357`): the
/// building under-attack line or a harvester's radar/EVA warning when the
/// shield absorbed a provocative packet. The harvester branch reports
/// `GetDestination(pUnit)` (the retained navigation coordinate), not the
/// object's current position. The native `Owner == CurrentPlayer` gate is the
/// human-house test here: the app plays the own warning for the local owner
/// alone, and because the native call runs on the victim's own client only,
/// `BuildingUnderAttack`'s ally line is skipped (`allies: false`).
pub(super) fn shield_response_attack(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    voxel_anims: &crate::sim::voxel_anim::VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    target_id: u64,
) -> Option<crate::sim::combat::UnderAttackEvent> {
    let target = entities.get_if_object_alive(target_id)?;
    if !houses
        .get(&target.owner())
        .is_some_and(|house| house.is_human())
    {
        return None;
    }
    let object = interner.object_type(target.type_ref(), rules)?;
    if target.category().is_structure() {
        // `HouseClass::BuildingUnderAttack @ 0x4F93EB..0x4F93FB` returns
        // before any warning for a 1x1 undeployer.
        if object.is_1x1_with_undeploy() {
            return None;
        }
        let (rx, ry, _, _) = crate::sim::combat::resolve_target_coords(
            &crate::sim::combat::TargetKind::Entity(target_id),
            entities,
            terrain_objects,
            terrain,
        )?;
        return Some(crate::sim::combat::UnderAttackEvent {
            rx,
            ry,
            owner: target.owner(),
            victim_type: target.type_ref(),
            own_alert: true,
            line: crate::sim::combat::UnderAttackLine::House { allies: false },
        });
    }
    if target.category().is_unit() && object.harvester {
        let destination = crate::sim::movement::nav_target_coordinate(
            crate::sim::components::NavTargetRef::object(target_id),
            Some(target_id),
            entities,
            voxel_anims,
            terrain_objects,
            terrain,
            Some((rules, interner)),
        );
        // Keep the warning if no retained navigation coordinate is available.
        let (rx, ry) = destination.map_or((target.position.rx(), target.position.ry()), |coord| {
            (
                crate::util::lepton::lepton_to_cell_packed(coord.x) as u16,
                crate::util::lepton::lepton_to_cell_packed(coord.y) as u16,
            )
        });
        return Some(crate::sim::combat::UnderAttackEvent {
            rx,
            ry,
            owner: target.owner(),
            victim_type: target.type_ref(),
            own_alert: true,
            line: crate::sim::combat::UnderAttackLine::OreMiner,
        });
    }
    None
}

/// The fields the defended-hit stage may read or write.
pub(super) struct DefensesCtx<'a> {
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a mut crate::sim::intern::StringInterner,
    pub(super) terrain_objects: &'a mut TerrainObjectStore,
    pub(super) ore_growth_config: &'a OreGrowthConfig,
    pub(super) ore_growth_state: &'a mut OreGrowthState,
    pub(super) session: &'a ScenarioSession,
    pub(super) scenario_rng: &'a mut crate::sim::rng::SimRng,
    pub(super) native_unique_ids: &'a mut Option<NativeUniqueIdCursor>,
    pub(super) house_alliances: &'a HouseAlliances,
    pub(super) lifecycle_test_events: &'a mut LifecycleTestEvents,
    pub(super) sound_events: &'a mut FrameChannel<crate::sim::world::SimSoundEvent>,
    pub(super) projectiles: &'a mut ProjectileStore,
    pub(super) houses: &'a Houses,
    pub(super) map: &'a mut WorldMap,
    pub(super) dirty_cells: &'a mut DirtyCells,
    pub(super) alpha_shapes: &'a mut AlphaShapes,
    pub(super) voxel_type_damage: &'a mut crate::sim::voxel_anim::VoxelTypeDamage,
    pub(super) main_rng: &'a mut crate::sim::rng::SimRng,
}

/// Phobos Unkillable, AttachEffect armor and the native defense kernel after
/// the Wasm `DamageIncoming` decision has been made by the orchestrator.
/// Returns the defended outcome when the receiver body proceeds.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_defenses(
    ctx: &mut DefensesCtx<'_>,
    death: &mut DeathEffects,
    event: &EntityDamageEvent,
    receiver_warhead: Option<&WarheadType>,
    receive_trigger_refused: bool,
    scenario_no_damage: bool,
    current_tick: u64,
    incoming: i32,
    decided_incoming: Option<i32>,
    shield_remaining_zero: bool,
    kratos_zero: bool,
    rules: &RuleSet,
    caller_damage: &mut ReceiverDamage,
) -> Option<ResolvedReceiveDamage> {
    let target_id = event.target_id;
    if let Some(decided) = decided_incoming {
        caller_damage.write(ctx.voxel_type_damage, rules, decided);
    }
    let post_shield_input = decided_incoming.unwrap_or(incoming);
    // Phobos Unkillable clamp runs after the shield and before defenses.
    let unkillable_clamp = rules.phobos()
        && apply_unkillable_clamp(
            &mut ctx.substrate.entities,
            ctx.interner,
            ctx.session,
            ctx.house_alliances,
            ctx.houses,
            target_id,
            event,
            post_shield_input,
            rules,
        );
    if unkillable_clamp {
        caller_damage.write(ctx.voxel_type_damage, rules, 0);
    }
    // Phobos attach-effect armor multipliers apply to positive defended hits.
    let receiver_ae_armor = if !receive_trigger_refused
        && !event.receiver_flags.ignore_defenses
        && post_shield_input >= 0
        && receiver_warhead.is_some()
    {
        if rules.phobos() {
            let source_house = entity_phases::source_house(&ctx.substrate.entities, event);
            Some(attach_effect_armor_multiplier(
                ctx.object_placement_scope_depth,
                &mut *ctx.substrate,
                &mut *ctx.interner,
                &mut *ctx.terrain_objects,
                ctx.ore_growth_config,
                &mut *ctx.ore_growth_state,
                ctx.session,
                &mut *ctx.scenario_rng,
                &mut *ctx.native_unique_ids,
                ctx.house_alliances,
                &mut *ctx.lifecycle_test_events,
                &mut *ctx.sound_events,
                &mut *ctx.projectiles,
                ctx.houses,
                &mut ctx.map.resolved_terrain,
                &mut ctx.map.shared_cell_dummy,
                &mut ctx.map.overlay_grid,
                &mut ctx.map.smudge_grid,
                &mut *ctx.dirty_cells,
                &mut *ctx.alpha_shapes,
                target_id,
                Some(event.warhead_ref),
                source_house,
                rules,
                true,
            ))
        } else {
            Some(1.0)
        }
    } else {
        None
    };
    let receiver_input = if unkillable_clamp {
        0
    } else {
        post_shield_input
    };
    // A module's 0 suppresses the minimum as the shield's does.
    let skip_low_damage_check =
        unkillable_clamp || kratos_zero || decided_incoming == Some(0) || shield_remaining_zero;
    let mut receiver_outcome = resolve_receive_damage_with_input(
        event,
        &ctx.substrate.entities,
        rules,
        ctx.interner,
        ctx.houses,
        ctx.house_alliances,
        scenario_no_damage,
        current_tick,
        ctx.map.resolved_terrain.as_ref(),
        receiver_input,
        skip_low_damage_check,
        receiver_ae_armor,
    );
    // Kratos `CounterEffect` / `AmmoEffect` `OnReceiveDamageReal` hook
    // (`TechnoExtHook.cpp` 0x701DFF, resumes 0x5F546A): the real damage
    // packet is rewritten on `Shield` after consuming the pool.
    if rules.kratos()
        && let Some(warhead) = receiver_warhead
        && let Some(resolved) = receiver_outcome.as_mut()
        && resolved.outcome.apply_object_damage
        && resolved.outcome.hp_delta != 0
    {
        let before = resolved.outcome.hp_delta;
        let after = crate::sim::kratos_attach_effect::apply_damage_reaction(
            &mut ctx.substrate.entities,
            &mut ctx.interner,
            rules,
            target_id,
            before,
            &warhead.id,
        );
        if after != before {
            resolved.outcome.hp_delta = after;
            resolved.outcome.post_object_damage = Some(after);
        }
    }
    // Kratos `Revenge`: real-damage allocation/reflection and triggered AE
    // attachments, queued reflection hits go through the direct damage
    // follow-up path without a source attacker.
    let mut revenge_followups: Vec<crate::sim::kratos_attach_effect::RevengeReflection> =
        Vec::new();
    let mut revenge_shots: Vec<crate::sim::kratos_attach_effect::RevengeShot> = Vec::new();
    if rules.kratos()
        && let Some(warhead) = receiver_warhead
        && let Some(resolved) = receiver_outcome.as_mut()
        && resolved.outcome.apply_object_damage
        && resolved.outcome.hp_delta > 0
    {
        let before = resolved.outcome.hp_delta;
        let health_now = ctx
            .substrate
            .entities
            .health(target_id)
            .map(|health| health.current())
            .unwrap_or(0);
        let lethal = before >= health_now;
        let (after, reflections, shots) = crate::sim::kratos_attach_effect::apply_revenge_on_damage(
            &mut ctx.substrate.entities,
            &mut ctx.interner,
            ctx.scenario_rng,
            rules,
            target_id,
            before,
            &warhead.id,
            event.attacker_id,
            event.receiver_flags.ignore_defenses,
            lethal,
            current_tick,
            ctx.houses,
            ctx.house_alliances,
            ctx.map.resolved_terrain.as_ref(),
            crate::sim::kratos_attach_effect::KratosAeGate {
                houses: Some(ctx.houses),
                frame: current_tick.min(i32::MAX as u64) as i32,
            },
        );
        if after != before {
            resolved.outcome.hp_delta = after;
            resolved.outcome.post_object_damage = Some(after);
        }
        revenge_followups = reflections;
        revenge_shots = shots;
    }
    for reflection in revenge_followups {
        if reflection.damage <= 0 {
            continue;
        }
        let crewed = ctx
            .substrate
            .entities
            .get(reflection.target_id)
            .and_then(|entity| ctx.interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.crewed);
        let warhead_ref = ctx.interner.intern(&rules.bridge_warheads.c4_name);
        let event = EntityDamageEvent::direct_receiver(
            reflection.target_id,
            reflection.damage,
            0,
            RAD_NO_ATTACKER,
            reflection.source_house,
            warhead_ref,
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: crewed,
            },
        );
        ctx.substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::Damage(
                crate::sim::world::DamageNote::Object(event),
            ));
    }
    for shot in revenge_shots {
        ctx.substrate
            .call_follow_ups
            .push(crate::sim::world::CallFollowUp::KratosRevengeFire {
                shooter: shot.shooter_id,
                target: shot.target_id,
                weapon_index: shot.weapon_index,
                custom_weapon: shot.custom_weapon.clone(),
            });
    }
    // Kratos `Vampire` (`OnReceiveDamageEnd`): heals the attacker from the
    // real damage packet after the receiver's damage reaction rewrites it.
    if rules.kratos()
        && let Some(real_damage) = receiver_outcome.as_ref().and_then(|resolved| {
            (resolved.outcome.apply_object_damage && resolved.outcome.hp_delta > 0)
                .then_some(resolved.outcome.hp_delta)
        })
    {
        crate::sim::kratos_attach_effect::apply_vampire_on_damage(
            &mut ctx.substrate.entities,
            &mut ctx.interner,
            rules,
            event.attacker_id,
            target_id,
            real_damage,
            ctx.scenario_rng,
            ctx.houses,
            ctx.house_alliances,
            ctx.map.resolved_terrain.as_ref(),
        );
    }
    // Techno701ADB..701B62 precedes bunker/warhead/Object gates, even
    // when those gates suppress the HP write. It also runs for healing
    // and IgnoreDefenses; only the earlier receiver exits skip it.
    if let Some(damage) = receiver_outcome.and_then(|resolved| resolved.outcome.readiness_damage)
        && let Some(target) = ctx.substrate.entities.get_mut_if_object_alive(target_id)
        && let Some(object) = ctx.interner.object_type(target.type_ref(), rules)
        && target.reduce_ammo_readiness(object, damage)
    {
        crate::sim::transport_reloaders::start_reloading_ammo_with_shared(
            &mut ctx.substrate.entities,
            ctx.interner,
            rules,
            target_id,
            ctx.session.binary_frame() as i32,
        );
    }
    // Techno70196C..701D69 writes its defended/gated/kernel value before
    // team removal and Object's synchronous Tag/Kill/Destroy callbacks.
    if let Some(value) = receiver_outcome.and_then(|resolved| resolved.outcome.post_object_damage) {
        caller_damage.write(ctx.voxel_type_damage, rules, value);
    }
    if let Some(effect) = receiver_outcome.and_then(|resolved| resolved.invulnerability_impact)
        && CombatLightRequest::phobos_flash_chance_passes(
            rules.phobos(),
            receiver_warhead,
            ctx.main_rng,
        )
    {
        death.combat_light_requests.push(effect);
    }
    receiver_outcome
}

/// The fields the Psychedelic onset and immediate team removal may touch.
pub(super) struct PsychedelicCtx<'a> {
    pub(super) object_placement_scope_depth: u32,
    pub(super) substrate: &'a mut ObjectSubstrate,
    pub(super) interner: &'a crate::sim::intern::StringInterner,
    pub(super) session: &'a ScenarioSession,
    pub(super) team_script_vm: &'a mut dyn TeamRoster,
    pub(super) houses: &'a Houses,
    pub(super) trigger_runtime: &'a mut TriggerRuntime,
}

/// Psychedelic onset and its immediate team removal before Object commits the
/// hit. Returns the transition and whether the class setter must clear its
/// target and queue Hunt after health commit; the orchestrator drains any
/// follow-ups queued by `leave_team`.
pub(super) fn psychedelic_onset_and_exit(
    ctx: &mut PsychedelicCtx<'_>,
    event: &EntityDamageEvent,
    receiver_outcome: Option<ResolvedReceiveDamage>,
    rules: &RuleSet,
) -> (Option<PsychedelicTransition>, bool) {
    // `0x00701D71..0x00701DB4`: a Psychedelic hit that turns its target
    // berserk takes it out of its team, with its idle order
    // (`0x006EA870`), clears its target (`vt+0x3C8(0)`) and queues Hunt
    // (`vt+0x1E8(0xF, 0)`). The removal runs here, before the receiver's
    // timer and flag writes, which it does not read; the other two follow
    // them, as natively.
    let (psychedelic_transition, starts_berserk) = entity_phases::psychedelic_onset(
        &ctx.substrate.entities,
        ctx.interner,
        rules,
        event,
        receiver_outcome.and_then(|resolved| resolved.outcome.psychedelic_value),
    );
    if starts_berserk {
        crate::sim::teams::leave_team(
            ctx.object_placement_scope_depth,
            &mut ctx.substrate.entities,
            &mut ctx.substrate.call_follow_ups,
            ctx.session,
            ctx.team_script_vm,
            ctx.houses,
            ctx.trigger_runtime,
            event.target_id,
            false,
        );
    }
    (psychedelic_transition, starts_berserk)
}
