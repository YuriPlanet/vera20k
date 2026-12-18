//! Phobos warhead critical hits and the per-target warhead pass that carries
//! them.
//!
//! Native identity: `WarheadTypeExt::Detonate`'s per-target prefix and pass
//! (`src/Ext/WarheadType/Detonate.cpp:156..199`), `DetonateOnOneUnit`
//! (`201..275`), `GetCritChance`/`ApplyCrit` (`525..608`, `735..778`), called
//! from the `BulletClass_Detonate @ 0x46920B` and `MapClass_DamageArea
//! @ 0x489286` hooks. The pass runs before the native area damage, so a hit
//! it kills is already gone when the main warhead dispatches.
//!
//! RESIDUALS:
//! - Ordinary impacts still use the damage receiver order after shrapnel.
//!   The air and cell filters can therefore differ from special impacts.
//! - Special impacts use the default distance rules. The optional
//!   `CellSpread.Cylinder` setting is still unsupported.
//! - Of `PossibleCellSpreadDetonate`'s members VERA reads only the
//!   AttachEffect lists and shield modifiers. A warhead that sets only an unread member
//!   (`RemoveDisguise`, `Convert.*`, `ReturnWarhead`, `Taunt`, ...)
//!   skips the two buffer draws native makes per detonation, shifting the
//!   scenario stream; the members' own effects are not ported.
//! - `Detonate`'s earlier per-house arms (`CreateGap`, `Reveal`,
//!   `TransactMoney`, `SpawnsCrate.Types`' `RandomDouble`, `LaunchSW`) and
//!   `InterceptBullets` are not ported; a warhead with `SpawnsCrate.Types`
//!   misses one draw before this prefix.
//! - `Crit.Warhead`'s full detonation creates a projectile with no
//!   `Projectile=` type, so the default bullet type's `Cluster` is not read.
//! - `Crit.ExtraDamage.ApplyFirepowerMult` reads the owner's live multiplier;
//!   native uses the bullet's firepower captured at launch.
//! - Crit animations set the owner house but no invoker (VERA stores no anim
//!   invoker on this branch).
//! - `Crit.SuppressWhenIntercepted` is read but VERA tracks no intercepted
//!   bullet, so the bullet's `false` value never suppresses.
//! - `ApplyPerTargetEffectsOnDetonate=no`: native skips this prefix and runs
//!   `DetonateOnOneUnit` from `TechnoClass::ReceiveDamage` for every target
//!   that receives non-zero damage, with the attacker's house. VERA keeps the
//!   pass here on the same targets with per-target dice and no prefix draws,
//!   so the targets and the order against the receivers differ.

use super::combat_aoe::AreaDamageReceiver;
use super::effects::DeathEffects;
use super::receiver_call::EntityDamageEvent;
use super::world_receiver::{
    ReceiverRun, apply_area_damage_in_run, commit_entities, commit_projectiles,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::phobos_crit::{AffectedTarget, PhobosAbilityFlags};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::combat::veterancy::{VeterancyRank, has_weapon_ability};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::gated::LifecycleTestEvents;

/// The per-detonation crit state `WarheadTypeExt::Detonate` sets before its
/// per-target pass: the firer's chance once, and the dice buffer the whole
/// detonation shares unless `Crit.ApplyChancePerTarget` is set.
pub(crate) struct CritRoll {
    chance: f64,
    buffer: f64,
    per_target: bool,
}

pub(super) fn at_impact(rules: &RuleSet, warhead: &WarheadType) -> bool {
    warhead
        .apply_per_target_effects_on_detonate
        .unwrap_or_else(|| rules.crit_globals().apply_per_target_effects_on_detonate())
}

/// `WarheadTypeExt::Detonate`'s per-target prefix and pass
/// (`Detonate.cpp:156..199`): `Crit_CurrentChance = GetCritChance(owner)`;
/// when the warhead has a per-target effect or a chance, the crit and
/// `ReturnWarhead` buffers and `Crit.ActiveChanceAnims`; then
/// `DetonateOnOneUnit` on every collected receiver of a cell-spread warhead,
/// or on `intended_target` (the bullet's target, or `DamageAreaTarget`) within
/// 64 leptons of `impact`. `source_house` is the hook's house; a direct
/// `DamageArea` without one takes the owner's (`0x489286`). Returns
/// `Crit_Active`, which the damage-animation selection reads.
pub(crate) fn detonate(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_id: u64,
    source_house: Option<InternedId>,
    impact: ProjectileCoord,
    intended_target: Option<u64>,
    receivers: Option<&[AreaDamageReceiver]>,
    effects: &mut DeathEffects,
) -> bool {
    if !rules.phobos() {
        return false;
    }
    let crit = &warhead.crit;
    let globals = rules.crit_globals();
    let house = source_house.or_else(|| {
        world
            .substrate
            .entities
            .get(source_id)
            .map(|source| source.owner())
    });
    let chance = get_crit_chance(
        &world.substrate.entities,
        &world.interner,
        rules,
        warhead,
        source_id,
    );
    // `PossibleCellSpreadDetonate` (`WarheadType/Body.cpp:495..516`), of which
    // VERA reads the AttachEffect lists, the PenetratesTransport level and the
    // shield attach/remove/break/respawn/self-healing members.
    let attach = !warhead.attach_effect.is_empty();
    let shield_modifiers = warhead.shield.has_per_target_modifier();
    if !(attach || chance > 0.0 || shield_modifiers) {
        return false;
    }
    let on_detonate = at_impact(rules, warhead);
    let mut roll = CritRoll {
        chance,
        buffer: 0.0,
        per_target: true,
    };
    if on_detonate {
        roll.per_target = crit.apply_chance_per_target(globals);
        if !roll.per_target {
            roll.buffer = world.scenario_rng.random_double();
        }
        // `ReturnWarhead_RandomBuffer`: drawn for every such detonation, read
        // only by the unported `ApplyReturnWarhead`.
        if !crit.return_warhead_apply_chance_per_target(globals) {
            world.scenario_rng.random_double();
        }
        // One random pick per detonation, even when every target later fails a
        // gate: `CreateRandomAnim` draws before it constructs.
        if !crit.active_chance_anims().is_empty() && chance > 0.0 {
            let index = world.scenario_rng.next_range_i32_inclusive(
                0,
                i32::try_from(crit.active_chance_anims().len() - 1)
                    .expect("native anim count fits i32"),
            );
            let name = &crit.active_chance_anims()[index as usize];
            spawn_anim_at_world_coord(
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
                &mut world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                &mut world.map.overlay_grid,
                &mut world.map.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                name,
                impact,
                source_id,
                house,
            );
        }
    }
    let invoker = (source_id != 0).then_some(source_id);
    let mut active = false;
    // A special impact has no ordinary damage receivers. Collect its
    // spread independently, keeping the ordinary hit order unchanged.
    let targets = if receivers.is_none() && warhead.cell_spread_f64 > 0.0 {
        super::phobos_airburst::cell_spread_technos(
            &world.substrate.occupancy,
            &world.substrate.entities,
            &world.interner,
            &world.terrain_objects,
            &world.session,
            world.map.resolved_terrain.as_ref(),
            rules,
            impact,
            warhead.cell_spread_f64,
            false,
        )
    } else {
        detonation_targets(
            &world.substrate.entities,
            world.map.resolved_terrain.as_ref(),
            warhead,
            impact,
            intended_target,
            receivers.unwrap_or_default(),
        )
    };
    for target_id in targets {
        if !can_detonate_on(
            &world.substrate.entities,
            &world.interner,
            &world.session,
            &world.house_alliances,
            &world.houses,
            world.map.resolved_terrain.as_ref(),
            rules,
            warhead,
            house,
            target_id,
            invoker,
        ) {
            continue;
        }
        // `DetonateOnOneUnit`'s `ApplyShieldModifiers(pTarget)`
        // (`Detonate.cpp:240`): after the PenetratesTransport arm and before
        // the attach-effect and crit blocks, so the receiver's damage hits
        // the removed, replaced or reconfigured shield.
        let shield_shots = {
            let scope_depth = world.object_placement_scope_depth();
            let mut shield_world = crate::sim::shield::ShieldWorld {
                object_placement_scope_depth: scope_depth,
                substrate: &mut world.substrate,
                interner: &mut world.interner,
                terrain_objects: &mut world.terrain_objects,
                ore_growth_config: &world.ore_growth_config,
                ore_growth_state: &mut world.ore_growth_state,
                houses: &world.houses,
                house_alliances: &world.house_alliances,
                session: &world.session,
                rng: &mut world.scenario_rng,
                native_unique_ids: &mut world.native_unique_ids,
                lifecycle_test_events: &mut world.lifecycle_test_events,
                sounds: &mut world.sound_events,
                projectiles: &mut world.projectiles,
                resolved_terrain: &mut world.map.resolved_terrain,
                shared_cell_dummy: &world.map.shared_cell_dummy,
                overlay_grid: &mut world.map.overlay_grid,
                smudge_grid_slot: &mut world.map.smudge_grid,
                dirty_cells: &mut world.dirty_cells,
                alpha_shapes: &mut world.alpha_shapes,
                fog: &mut world.fog,
                expiry_listeners: &mut world.expiry_listeners,
                power_states: &world.power_states,
            };
            crate::sim::shield::apply_shield_modifiers(&mut shield_world, rules, warhead, target_id)
        };
        if !shield_shots.is_empty() {
            // `FireWeaponAtSelf`'s `WeaponTypeExt::DetonateAt` shot: the break
            // weapon detonates on the shield owner inside the per-target pass,
            // committed through this run.
            let detonations = crate::sim::shield::shield_break_detonations(
                &mut world.interner,
                shield_shots,
                rules,
            );
            let commit = commit_projectiles(world, run, &detonations, rules, overlay_registry);
            effects.append(commit.effects);
            effects
                .under_attack_events
                .extend(commit.under_attack_events);
        }
        if attach {
            let detonations = crate::sim::attach_effect::apply_warhead_attach_effects(
                target_id,
                warhead_ref,
                invoker,
                house,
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
            world.commit_attach_effect_detonations(
                &detonations,
                rules,
                overlay_registry,
                run.effects(),
            );
        }
        if chance > 0.0
            && crit_admits(
                &mut world.scenario_rng,
                &world.substrate.entities,
                &world.interner,
                &world.houses,
                &world.house_alliances,
                world.map.resolved_terrain.as_ref(),
                &run.crit_warheads,
                rules,
                warhead,
                warhead_ref,
                house,
                &roll,
                target_id,
            )
        {
            // `InApplyCrit` is set while the crit applies.
            run.crit_warheads.push(warhead_ref);
            let applied = crit_effects(
                world,
                run,
                rules,
                overlay_registry,
                warhead,
                warhead_ref,
                source_id,
                house,
                target_id,
                effects,
            );
            run.crit_warheads.pop();
            if applied {
                active = true;
            }
        }
    }
    active
}

/// `DetonateOnOneUnit`'s target gate (`Detonate.cpp:203..207`): a live,
/// placed, non-sinking target not being warped out, then
/// `WarheadTypeExt::CanTargetHouse` and `CanAffectTarget`.
fn can_detonate_on(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    warhead: &WarheadType,
    house: Option<InternedId>,
    target_id: u64,
    invoker: Option<u64>,
) -> bool {
    let Some((target, core)) = entities.get_with_core(target_id) else {
        return false;
    };
    let status = core.status();
    if status.in_limbo()
        || !status.is_object_alive()
        || !core.is_alive()
        || target.sinking().is_active()
        || status.is_warped_out()
    {
        return false;
    }
    if !crate::sim::shield::can_target_house(
        warhead,
        house,
        target.owner(),
        interner,
        alliances,
        houses,
    ) {
        return false;
    }
    if !super::warhead_triggers_allow(
        warhead,
        target,
        core.health(),
        interner.object_type(target.type_ref(), rules),
        invoker,
        rules.phobos_globals.ignore_invoker_state,
    ) {
        return false;
    }
    can_affect_target(interner, session, terrain, rules, warhead, target, status)
}

/// `WarheadTypeExt::CanAffectTarget` (`WarheadType/Body.cpp:37..57`) past
/// the trigger checks. With `EffectsRequireVerses`, the
/// `AffectsAir`/`AffectsGround` split on `IsInAir` (`0x005F6B90`) and a
/// non-zero `GetWarheadVersusArmor`. Under Ares that is the raw Verses;
/// without it `GetTotalDamage(100, WH, armor, 0) / 100`.
fn can_affect_target(
    interner: &StringInterner,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    warhead: &WarheadType,
    target: &crate::sim::game_entity::GameEntity,
    target_status: crate::sim::entity_store::HotStatus,
) -> bool {
    if !warhead.effects_require_verses {
        return true;
    }
    let in_air = crate::sim::movement::air_movement::is_high_flying(
        target,
        target_status,
        terrain,
        Some((rules, interner)),
    );
    if (in_air && !warhead.affects_air) || (!in_air && !warhead.affects_ground) {
        return false;
    }
    let Some(target_type) = interner.object_type(target.type_ref(), rules) else {
        return false;
    };
    let armor = crate::sim::shield::warhead_versus_armor(target, rules, warhead, target_type);
    let verses = warhead.interaction(armor).multiplier();
    if rules.ares() {
        f64::from_bits(verses.bits()) != 0.0
    } else {
        super::damage::kernel::apply_warhead_damage(
            100,
            warhead.cell_spread_f64,
            warhead.percent_at_max_f64,
            verses,
            0,
            session.no_damage(),
            rules.combat_damage.max_damage,
        ) != 0
    }
}

/// `WarheadTypeExt::GetCritChance` (`Detonate.cpp:745..791`): zero for a
/// warhead that cannot crit, else its `Crit.Chance`, the `CRITCHANCE` rank
/// ability's `VeteranCritChance` and the AttachEffect fold. The owner's
/// Wasm module `CritMultiplier` and `CritExtraChance` modifiers
/// (`ext_modules::modifiers`) join that fold as one more effect for every
/// warhead: the multiplier on the chance, the extra beside the effects'.
fn get_crit_chance(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    warhead: &WarheadType,
    owner_id: u64,
) -> f64 {
    if !warhead.crit.can_crit() {
        return 0.0;
    }
    let mut chance = warhead.crit.chance();
    if owner_id == 0 {
        return chance;
    }
    let Some(owner) = entities.get(owner_id) else {
        return chance;
    };
    let Some(object) = interner.object_type(owner.type_ref(), rules) else {
        return chance;
    };
    let rank = owner.veterancy.rank_kind();
    if has_phobos_ability(rank, object, PhobosAbilityFlags::CRIT_CHANCE) {
        let veteran = object
            .veteran_crit_chance()
            .unwrap_or(rules.crit_globals().veteran_crit_chance());
        chance *= veteran.max(0.0);
    }
    // Phobos `GetCritChance`'s AttachEffect fold: every active effect whose
    // block is more than the identity multiplies the chance and adds its
    // extra chance, gated by the Allow/Disallow warhead lists.
    let module = owner.module_crit_terms();
    if !owner.phobos_stat_multipliers().has_crit_modifiers {
        return match module {
            None => chance,
            Some((multiplier, extra)) => chance * multiplier + extra,
        };
    }
    let effects = rules.attach_effect_types().types();
    let mut extra_chance = 0.0;
    for (_, effect) in owner.phobos_attach_effects().active_effects(effects) {
        if !effect.has_crit_modifiers() {
            continue;
        }
        if !effect.crit_allow_warheads.is_empty()
            && !effect
                .crit_allow_warheads
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&warhead.id))
        {
            continue;
        }
        if effect
            .crit_disallow_warheads
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&warhead.id))
        {
            continue;
        }
        chance *= effect.crit_multiplier.max(0.0);
        extra_chance += effect.crit_extra_chance;
    }
    match module {
        None => chance + extra_chance,
        Some((multiplier, extra)) => chance * multiplier + (extra_chance + extra),
    }
}

fn has_phobos_ability(rank: VeterancyRank, object: &ObjectType, slot: usize) -> bool {
    match rank {
        VeterancyRank::Rookie => false,
        VeterancyRank::Veteran => object.phobos_abilities().has(slot, false),
        VeterancyRank::Elite => object.phobos_abilities().has(slot, true),
    }
}

/// Whether one `ApplyCrit` goes through: dice, then the
/// immunity/health/house/cell/techno gates in native order. The caller
/// applies an admitted crit's animations and damage ([`crit_effects`]) with
/// `warhead_ref` among `applying`, the warheads whose crit is being applied.
fn crit_admits(
    rng: &mut SimRng,
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    applying: &[InternedId],
    rules: &RuleSet,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_house: Option<InternedId>,
    roll: &CritRoll,
    target_id: u64,
) -> bool {
    // `InApplyCrit`: a crit whose own damage detonates this same warhead
    // cannot crit again while the outer apply is running.
    if applying.contains(&warhead_ref) {
        return false;
    }
    let crit = &warhead.crit;
    // `ApplyChancePerTarget || !ApplyPerTargetEffectsOnDetonate` picks a fresh
    // draw; the shared buffer otherwise.
    let dice = if roll.per_target {
        rng.random_double()
    } else {
        roll.buffer
    };
    if roll.chance < dice {
        return false;
    }
    let Some((target, target_core)) = entities.get_with_core(target_id) else {
        return false;
    };
    let target_object = interner.object_type(target.type_ref(), rules);
    if target_object.is_some_and(|object| object.immune_to_crit()) {
        return false;
    }
    if target_object.is_some_and(|object| {
        has_phobos_ability(
            target.veterancy.rank_kind(),
            object,
            PhobosAbilityFlags::CRIT_IMMUNE,
        )
    }) {
        return false;
    }
    if target.seldom.shield.as_ref().is_some_and(|state| {
        state.is_active()
            && rules
                .shield_type(state.type_name())
                .is_some_and(|ty| ty.immune_to_crit())
    }) {
        return false;
    }
    let strength = target_object.map_or(0, |object| object.strength);
    if !super::health_in_threshold(
        target_core.health().current(),
        strength,
        crit.affects_above_percent(),
        crit.affects_below_percent(),
    ) {
        return false;
    }
    if let Some(source) = source_house {
        let target_owner = target.owner();
        if !super::can_target_house(
            crit.affects_house(),
            source,
            target_owner,
            houses,
            alliances,
            interner,
        ) {
            return false;
        }
    }
    let land = terrain.and_then(|terrain| {
        terrain
            .cell(target.position.rx(), target.position.ry())
            .and_then(|cell| LandType::from_index(cell.land_type))
    });
    // `explicitEmptyCells = false`, no bridge consideration.
    if !cell_eligible(land, crit.affects_target(), None, false) {
        return false;
    }
    let is_strange_building = target.category() == EntityCategory::Structure
        && target_object.is_some_and(|object| object.is_1x1_with_undeploy());
    techno_eligible(
        target.category(),
        is_strange_building,
        crit.affects_target(),
    )
}

/// An admitted crit's animations and damage.
fn crit_effects(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_id: u64,
    source_house: Option<InternedId>,
    target_id: u64,
    effects: &mut DeathEffects,
) -> bool {
    let crit = &warhead.crit;
    let globals = rules.crit_globals();
    let Some((target, target_status)) = world.substrate.entities.get_with_status(target_id) else {
        return false;
    };
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        target,
        target_status.on_bridge(),
        world.map.resolved_terrain.as_ref(),
    );
    let anim_coord = crate::sim::anim_class::AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };
    let owner_house = source_house.or_else(|| {
        world
            .substrate
            .entities
            .get(source_id)
            .map(|source| source.owner())
    });

    // `Crit.AnimList` at the affected target; the detonation's damage
    // animation only takes the list when `Crit.AnimOnAffectedTargets` is off.
    if crit.anim_on_affected_targets(globals) && !crit.anim_list().is_empty() {
        if crit.anim_list_create_all() {
            for name in crit.anim_list() {
                spawn_anim_at_coord(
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
                    &mut world.map.resolved_terrain,
                    &world.map.shared_cell_dummy,
                    &mut world.map.overlay_grid,
                    &mut world.map.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    name,
                    anim_coord,
                    source_id,
                    owner_house,
                    Some(&world.houses),
                );
            }
        } else {
            // `EMEffect || Crit_AnimList_PickRandom` selects a random entry;
            // otherwise index 0.
            let index = if warhead.em_effect || crit.anim_list_pick_random() {
                world.scenario_rng.next_range_i32_inclusive(
                    0,
                    i32::try_from(crit.anim_list().len() - 1).expect("native anim count fits i32"),
                )
            } else {
                0
            };
            let name = &crit.anim_list()[index as usize];
            spawn_anim_at_coord(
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
                &mut world.map.resolved_terrain,
                &world.map.shared_cell_dummy,
                &mut world.map.overlay_grid,
                &mut world.map.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                name,
                anim_coord,
                source_id,
                owner_house,
                Some(&world.houses),
            );
        }
    }

    let mut damage = crit.extra_damage();
    if crit.extra_damage_apply_firepower_mult(globals)
        && let Some(owner) = world.substrate.entities.get(source_id)
    {
        let firepower = current_firepower_multiplier(
            &world.substrate.entities,
            &world.interner,
            &world.houses,
            rules,
            owner,
        );
        damage = crate::sim::attach_effect::scale_i32(damage, firepower);
    }

    match crit
        .warhead()
        .map(|name| (name, crit.warhead_full_detonation()))
    {
        Some((name, true)) => {
            let Some(crit_warhead) = rules.warhead(name) else {
                return true;
            };
            let warhead_ref = world.interner.intern(name);
            let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);
            let detonation = ProjectileDetonation {
                projectile_id: target_id,
                source_id,
                target: ProjectileTarget::Entity(target_id),
                impact,
                payload: ProjectilePayload::new(damage, warhead_ref, None, crit_warhead.bright),
                reason: ProjectileDetonationReason::CritWarhead,
            };
            let commit = commit_projectiles(world, run, &[detonation], rules, overlay_registry);
            effects.append(commit.effects);
            effects
                .under_attack_events
                .extend(commit.under_attack_events);
        }
        Some((name, false)) => {
            let Some(crit_warhead) = rules.warhead(name) else {
                return true;
            };
            // `DamageAreaWithTarget(coords, damage, owner, Crit.Warhead, true,
            // house, target)`: `MapClass::DamageArea` with the crit warhead and
            // affectsTiberium set; the target is the nested pass's
            // `DamageAreaTarget` when the crit warhead does not spread.
            let crit_ref = world.interner.intern(name);
            let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);
            // The pings follow the area's effects in `effects`, so they
            // gather apart first.
            let mut pings = Vec::new();
            let (nested, _crit_active, _area_result) = apply_area_damage_in_run(
                world,
                run,
                rules,
                overlay_registry,
                impact,
                damage,
                crit_warhead,
                true,
                (source_id, source_house, crit_ref),
                Some(target_id),
                &mut pings,
            );
            effects.append(nested);
            effects.under_attack_events.append(&mut pings);
        }
        None => {
            // `pTarget->ReceiveDamage(&damage, 0, warhead, owner, false,
            // false, house)` with the ORIGINAL warhead's id.
            let event =
                EntityDamageEvent::area(target_id, damage, 0, source_id, source_house, warhead_ref);
            let mut pings = Vec::new();
            let nested = commit_entities(
                world,
                run,
                &[event],
                None,
                rules,
                overlay_registry,
                &mut pings,
            );
            effects.append(nested);
            effects.under_attack_events.append(&mut pings);
        }
    }
    true
}

/// `TechnoExt::GetCurrentFirepowerMultiplier` (`Body.cpp:195..223`):
/// `Techno+0x158`-adjacent `FirepowerMultiplier`, the house bias, the
/// AttachEffect firepower product, the FIREPOWER rank stage, then the Phobos
/// stage: an occupiable firing building's type `OccupyDamageMultiplier=`,
/// else a linked bunker's type `BunkerDamageMultiplier=`, else an open-topped
/// passenger's transport type `OpenTopped.DamageMultiplier=` and the
/// passenger type's `OpenTransport.DamageMultiplier=`. Each per-type key
/// falls back to its `[CombatDamage]` global.
pub(crate) fn current_firepower_multiplier(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
) -> f64 {
    use crate::rules::object_type::Ability;
    use crate::util::native_x87::NativeF64Bits;
    let f64_bits = |bits: NativeF64Bits| f64::from_bits(bits.bits());
    let mut multiplier = f64_bits(entity.firepower_multiplier());
    multiplier *= houses
        .get(&entity.owner())
        .map_or(1.0, |house| f64_bits(house.firepower_bias()));
    multiplier *= entity.phobos_stat_multipliers().firepower;
    let object = interner.object_type(entity.type_ref(), rules);
    if let Some(object) = object {
        if has_weapon_ability(entity.veterancy.rank_kind(), object, Ability::Firepower) {
            multiplier *= rules.general.veteran_combat;
        }
    }
    if !rules.phobos() {
        return multiplier;
    }
    if entity.category() == EntityCategory::Structure {
        if let Some(object) = object
            && object.can_be_occupied
            && object.can_occupy_fire
            && object.max_number_occupants > 0
        {
            multiplier *= f64::from(
                object
                    .occupy_damage_multiplier()
                    .unwrap_or(rules.garrison_rules.occupy_damage_multiplier),
            );
        }
    } else if let Some(bunker_id) = entity.bunker.link().installed_in() {
        if let Some(bunker) = entities.get(bunker_id)
            && let Some(bunker_object) = interner.object_type(bunker.type_ref(), rules)
        {
            multiplier *= f64::from(
                bunker_object
                    .bunker_damage_multiplier()
                    .unwrap_or(rules.garrison_rules.bunker_damage_multiplier),
            );
        }
    } else if entity.passenger_role().in_open_transport()
        && let Some(transport_id) = entity.passenger_role().inside_transport_id()
        && let Some(transport) = entities.get(transport_id)
        && let Some(transport_object) = interner.object_type(transport.type_ref(), rules)
    {
        multiplier *= f64::from(
            transport_object
                .open_topped_damage_multiplier()
                .unwrap_or(rules.garrison_rules.open_topped_damage_multiplier),
        );
        if let Some(object) = object {
            multiplier *= f64::from(
                object
                    .open_transport_damage_multiplier()
                    .unwrap_or(rules.garrison_rules.open_transport_damage_multiplier),
            );
        }
    }
    multiplier
}

/// `EnumFunctions::IsCellEligible`: the AllCells pair follows the target
/// cell's water flag; any other flag passes as long as it is not empty. A
/// fixture without terrain reads as land. `techno_content` is whether
/// `CellClass::GetContent` is a Techno when the caller passes
/// `explicitEmptyCells = true`, `None` when it does not; `bridge_land` is
/// `considerBridgesLand && ContainsBridge()`, which reads a bridged water cell
/// as land.
pub(crate) fn cell_eligible(
    land: Option<LandType>,
    allowed: AffectedTarget,
    techno_content: Option<bool>,
    bridge_land: bool,
) -> bool {
    if allowed == AffectedTarget::ALL {
        return true;
    }
    if techno_content == Some(false) && !allowed.contains(AffectedTarget::NO_CONTENT) {
        return false;
    }
    if allowed.contains(AffectedTarget::ALL_CELLS) {
        if land == Some(LandType::Water) && !bridge_land {
            allowed.contains(AffectedTarget::WATER)
        } else {
            allowed.contains(AffectedTarget::LAND)
        }
    } else {
        allowed != AffectedTarget::NONE
    }
}

/// `EnumFunctions::IsTechnoEligible` with `considerAircraftSeparately =
/// false`: the content flags split by class, aircraft under the Unit bit,
/// buildings under the Building bit and `IsStrange` buildings under the Unit
/// bit.
pub(crate) fn techno_eligible(
    category: EntityCategory,
    is_strange_building: bool,
    allowed: AffectedTarget,
) -> bool {
    if allowed == AffectedTarget::ALL {
        return true;
    }
    if allowed.contains(AffectedTarget::ALL_CONTENTS) {
        return match category {
            EntityCategory::Infantry => allowed.contains(AffectedTarget::INFANTRY),
            EntityCategory::Unit | EntityCategory::Aircraft => {
                allowed.contains(AffectedTarget::UNIT)
            }
            EntityCategory::Structure => allowed.contains(if is_strange_building {
                AffectedTarget::UNIT
            } else {
                AffectedTarget::BUILDING
            }),
        };
    }
    allowed != AffectedTarget::NONE
}

/// `AnimExt::CreateRandomAnim` (`Ext/Anim/Body.cpp:407..432`): one random
/// entry constructed at the coordinates, owned by the firing house.
fn spawn_anim_at_world_coord(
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
    rules: &RuleSet,
    name: &str,
    coord: ProjectileCoord,
    source_id: u64,
    owner_house: Option<InternedId>,
) {
    let world_coord = crate::sim::anim_class::AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };
    spawn_anim_at_coord(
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
        name,
        world_coord,
        source_id,
        owner_house,
        None,
    );
}

fn spawn_anim_at_coord(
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
    rules: &RuleSet,
    name: &str,
    coord: crate::sim::anim_class::AnimWorldCoord,
    source_id: u64,
    owner_house: Option<InternedId>,
    houses: Option<&crate::sim::houses::Houses>,
) {
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let type_name = interner.intern(name);
    let descriptor =
        crate::sim::components::AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z);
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
        houses,
    ) {
        Ok(anim) => {
            if let Some(house) = owner_house {
                substrate.set_anim_owner_house(anim, house);
            }
            // Phobos `WarheadTypeExt::ApplyCrit` sets the critical animation's
            // invoker after the owner house: `SetInvoker(pOwner, pHouse)`.
            // `SetInvoker` retains `pHouse` even when the invoker is null.
            if rules.phobos() {
                let invoker = (source_id != crate::sim::combat::RAD_NO_ATTACKER
                    && substrate.entities.contains(source_id))
                .then_some(source_id);
                substrate.set_anim_invoker(anim, invoker, owner_house);
            }
        }
        Err(error) => log::debug!("crit animation [{name}] did not construct: {error}"),
    }
}

/// Use the ordinary receiver order for spread damage. A direct hit
/// requires the intended target to be within 64 leptons of the impact.
fn detonation_targets(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    warhead: &WarheadType,
    impact: ProjectileCoord,
    intended_target: Option<u64>,
    receivers: &[AreaDamageReceiver],
) -> Vec<u64> {
    if warhead.cell_spread_f64 > 0.0 {
        return receivers
            .iter()
            .filter_map(|receiver| match receiver {
                AreaDamageReceiver::Entity(event) => Some(event.target_id),
                AreaDamageReceiver::Terrain(_) => None,
            })
            .collect();
    }
    intended_target
        .filter(|&id| {
            entities
                .get_with_status(id)
                .is_some_and(|(target, status)| {
                    let coords = crate::sim::movement::ground_pose::object_get_coords(
                        target,
                        status.on_bridge(),
                        terrain,
                    );
                    let dx = i64::from(impact.x) - i64::from(coords.x);
                    let dy = i64::from(impact.y) - i64::from(coords.y);
                    let dz = i64::from(impact.z) - i64::from(coords.z);
                    dx * dx + dy * dy + dz * dz <= 4096
                })
        })
        .into_iter()
        .collect()
}
