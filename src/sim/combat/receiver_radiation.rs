//! The radiation receivers [`super`] runs: FootClass::AI's cell radiation step
//! and the building radiation step, with the application gate and cell reads
//! they share. Split from `world_receiver.rs` by responsibility; the damage
//! itself still commits through the parent's receivers.

use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::radiation::RadiationState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::gated::ReceiverFixture;

/// Resolve a radiation site's `RadSiteWarhead=`. Phobos reads the name through
/// `Nullable<WarheadTypeClass*>::Read<true>`, whose `FindOrAllocate` gives an
/// unknown non-empty name a constructor-default warhead (`Damage=0`) instead
/// of dropping the site's damage. An empty or `none` name stays null.
fn site_warhead<'a>(rules: &'a RuleSet, name: &str) -> Option<&'a WarheadType> {
    if name.is_empty() {
        return None;
    }
    rules
        .warhead(name)
        .or_else(|| rules.warhead(crate::rules::phobos_radiation::DEFAULT_RADIATION_WARHEAD_ID))
}

/// FootClass::AI `0x004DA554..0x004DA635`: after the whole Techno AI and
/// before locomotor Process, read this Foot's current cell and synchronously
/// enter its concrete ReceiveDamage. Unit/Infantry/Aircraft call Foot at
/// `0x0073647B` / `0x0051BC9F` / `0x00414DA3`; buildings never reach it.
/// Numeric/receiver controls: `tools/spatial_oracle/radiation_damage_boundary`.
///
/// With the Phobos switch on, the cell's per-site levels group by bound
/// radiation type, as native groups `CellExt::RadLevels` by `RadTypeClass*`:
/// each type's sites sort by level descending, the summed level caps at the
/// type's `RadLevelMax`, and each site commits `min(level, remain) ×
/// RadLevelFactor` through the type's own `RadSiteWarhead`. A commit that
/// kills the target ends the whole loop, as native's `ApplyRadiationDamage`
/// returning false does.
pub(crate) fn apply_foot_radiation(
    world: &mut Simulation,
    rules: &RuleSet,
    stable_id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Option<crate::sim::world::damage_consequences::DamageCommitReceipt> {
    if !radiation_enabled(&world.receiver_fixture) {
        return None;
    }
    if !radiation_delay_admits(world.session.binary_frame(), rules) {
        return None;
    }
    let (entity, core) = world.substrate.entities.get_with_core(stable_id)?;
    // NPATCH (#2950, NPExt changelog item 38): an infantryman already at
    // Health 0 is a corpse in his InfDeath=1/2 death sequence; native
    // TechnoClass::ReceiveDamage reports Dead again (0x0070202E), so
    // radiation re-ran the death ladder. The corpse takes no radiation.
    if rules.spares_dead_infantry_from_radiation()
        && entity.category() == EntityCategory::Infantry
        && !core.is_alive()
    {
        return None;
    }
    // Ares 3.0 FootClass_Update_RadImmune (10049490, hook 0x4DA584): the
    // rank's RADIMMUNE skips the whole radiation block.
    let rad_immune = rules.ares()
        && world
            .interner
            .object_type(entity.type_ref(), rules)
            .and_then(|object| object.promotion_abilities())
            .is_some_and(|abilities| abilities.rad_immune(entity.veterancy.raw()));
    let immune_to_radiation = core.mover_facts().immune_to_radiation();
    let status = core.status();
    if !matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    ) || !status.is_object_alive()
        || entity.temporal().chain_head().is_some()
        || entity.module_immune(Radiation, rad_immune || immune_to_radiation)
        || crate::sim::movement::air_movement::is_high_flying(
            entity,
            status,
            world.map.resolved_terrain.as_ref(),
            Some((rules, &world.interner)),
        )
        || status.in_limbo()
    {
        return None;
    }
    let cell = foot_radiation_cell(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        stable_id,
    )?;
    if !rules.phobos() {
        let crate::sim::cell_rect::CellRef::Real(cell) = cell else {
            return None;
        };
        // FootClass::AI @ 0x004DA5EB..0x004DA629 reads the retained
        // Cell487CB0 total once and makes one direct receiver call. Site
        // membership is irrelevant, including residual F0 after site deletion.
        let level = cell_radiation_level(&world.radiation, rules, cell);
        if level <= 0 {
            return None;
        }
        let warhead = rules.radiation_site_warhead()?;
        // Interned here, not at rules load: interned ids are saved and
        // hashed, and take the order of their first use.
        let warhead_id = world.interner.intern(&warhead.id);
        let receiver = EntityDamageEvent::direct_receiver(
            stable_id,
            scale_rad_level(level, rules.radiation.level_factor),
            0,
            RAD_NO_ATTACKER,
            None,
            warhead_id,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: true,
            },
        );
        return Some(world.commit_direct_damage_receiver(
            rules,
            overlay_registry,
            receiver,
            effects,
        ));
    }
    {
        // Group the cell's per-site levels by bound radiation type. A type whose
        // warhead does not resolve contributes nothing, as native's
        // `!GetWarhead()` skip does.
        let mut groups: Vec<(
            std::borrow::Cow<'_, str>,
            crate::rules::phobos_radiation::EffectiveRadiation<'_>,
            Vec<(crate::sim::radiation::RadSiteId, i32)>,
        )> = Vec::new();
        if let crate::sim::cell_rect::CellRef::Real(cell) = cell {
            for (site_id, level) in world.radiation.cell_site_levels((cell.rx, cell.ry)) {
                if level <= 0 {
                    continue;
                }
                let Some(site) = world.radiation.site(site_id) else {
                    continue;
                };
                let effective =
                    crate::rules::phobos_radiation::effective_radiation(rules, site.rad_type());
                if site_warhead(rules, effective.site_warhead).is_none() {
                    continue;
                }
                if !rules.radiation.use_global_rad_application_delay
                    && (effective.application_delay <= 0
                        || !world
                            .session
                            .binary_frame()
                            .is_multiple_of(effective.application_delay as u32))
                {
                    continue;
                }
                let bound = crate::sim::radiation::site_radiation_type_name(rules, site);
                if let Some(group) = groups
                    .iter_mut()
                    .find(|(name, _, _)| name.as_ref() == bound.as_ref())
                {
                    group.2.push((site_id, level));
                } else {
                    groups.push((bound, effective, vec![(site_id, level)]));
                }
            }
        }
        // Foot4DA5FA..4DA60A multiplies the clamped integer by the stored double
        // factor under PC53/chop, then calls Math::ftol before its direct receiver.
        let mut last_receipt = None;
        'groups: for (_, effective, mut sites) in groups {
            // Native stable-sorts each type's sites by level, descending.
            sites.sort_by(|left, right| right.1.cmp(&left.1));
            let mut level_sum = 0_i32;
            for (site_id, level) in sites {
                let remain = effective.level_max.saturating_sub(level_sum);
                let (level, damage) = rad_damage(level, remain, effective.level_factor);
                let Some(warhead) = site_warhead(rules, effective.site_warhead) else {
                    continue;
                };
                let warhead_id = world.interner.intern(&warhead.id);
                // Phobos keeps the round's firing house and invoker on the site
                // when the bound type asks for them (`RadHasOwner`,
                // `RadHasInvoker`); the receiver call then carries them.
                let Some(site) = world.radiation.site(site_id) else {
                    continue;
                };
                let (attacker, source_house) = (
                    site.invoker().unwrap_or(RAD_NO_ATTACKER),
                    site.firing_house(),
                );
                let receipt = apply_radiation_site_damage(
                    world,
                    rules,
                    overlay_registry,
                    stable_id,
                    damage,
                    warhead,
                    warhead_id,
                    attacker,
                    source_house,
                    &effective,
                    effects,
                );
                if receipt.is_some() {
                    last_receipt = receipt;
                }
                if !world.substrate.entities.is_object_alive(stable_id) {
                    break 'groups;
                }
                if level >= remain {
                    break;
                }
                level_sum = level_sum.wrapping_add(level);
            }
        }
        last_receipt
    }
}

/// Commit one site's share of radiation damage to `stable_id`.
///
/// Phobos `RadSiteWarhead.Detonate`: the site detonates its warhead at the
/// target instead of calling the receiver directly. `.Detonate.Full`
/// additionally runs the ordinary detonation tail (the anim and flash
/// `WarheadTypeExt::DetonateAt` reaches through `BulletExt::Detonate`); the
/// plain form is the bare area call that `DamageAreaWithTarget` makes.
fn apply_radiation_site_damage(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    stable_id: u64,
    damage: i32,
    warhead: &WarheadType,
    warhead_id: InternedId,
    attacker: u64,
    source_house: Option<InternedId>,
    effective: &crate::rules::phobos_radiation::EffectiveRadiation<'_>,
    effects: &mut FrameEffects<'_>,
) -> Option<crate::sim::world::damage_consequences::DamageCommitReceipt> {
    if effective.site_warhead_detonate {
        let coord = object_get_coords(
            &world.substrate.entities,
            &world.substrate.voxel_anims,
            &world.terrain_objects,
            world.map.resolved_terrain.as_ref(),
            stable_id,
        )?;
        let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);
        let mut run = ReceiverRun::default().with_effects(effects);
        let mut pings = Vec::new();
        let (death, crit_active, area_result) = apply_area_damage_in_run(
            world,
            &mut run,
            rules,
            overlay_registry,
            impact,
            damage,
            warhead,
            true,
            (attacker, source_house, warhead_id),
            Some(stable_id),
            &mut pings,
        );
        let navigation = run.finish();
        let absorbed =
            world.absorb_noncombat_damage_effects(rules, death, pings, navigation, effects);
        let receipt = AreaDamageApply {
            bridge_state_changed: absorbed.bridge_state_changed,
            crit_active,
            area_result,
        };
        if effective.site_warhead_detonate_full {
            // Phobos `RadSiteExt::ApplyRadiationDamage` calls
            // `WarheadTypeExt::DetonateAt`, which reaches `BulletExt::Detonate`
            // and the complete `BulletClass_Logics_DamageAnimSelected`
            // (`0x469C46`) tail as a fired Bullet. Its default bullet type is
            // not Inviso, the RadInvoker is the owner and RadHouse the firing
            // house; the fake Bullet's DamageArea is the call just made, so its
            // receipt gates the land check and the Iron Curtain substitution
            // exactly as the Bullet path.
            let ignore_water_units = rules.phobos()
                && warhead
                    .phobos_anim
                    .conventional_ignore_units(&rules.phobos_warhead_anim);
            let land = crate::sim::combat::detonation_anim::bullet_land(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                rules,
                impact,
                false,
                receipt.area_result == AreaDamageResult::ReceiverDispatched,
                ignore_water_units,
            );
            let selection = crate::sim::combat::detonation_anim::select_with_context(
                &mut world.interner,
                &mut world.scenario_rng,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                &world.lightning_storm,
                rules,
                warhead,
                damage,
                land,
                impact,
                receipt.crit_active,
            );
            if receipt.area_result == AreaDamageResult::IronCurtain {
                if !rules.general.weapon_nullify_anim.is_empty() {
                    let type_id = world.interner.intern(&rules.general.weapon_nullify_anim);
                    let effect =
                        crate::sim::combat::detonation_anim::placed_effect(type_id, impact);
                    crate::sim::world::damage_consequences::admit_explosion_effect(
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
                        &mut world.houses,
                        &world.effect_anims,
                        &mut world.map.resolved_terrain,
                        &world.map.shared_cell_dummy,
                        &mut world.map.overlay_grid,
                        &mut world.map.smudge_grid,
                        &mut world.dirty_cells,
                        &mut world.alpha_shapes,
                        rules,
                        effect,
                    );
                }
            } else if let Some(selection) = selection {
                let invoker_house = world
                    .substrate
                    .entities
                    .get(attacker)
                    .map(|source| source.owner())
                    .or(source_house);
                let victim_house = world
                    .substrate
                    .entities
                    .get(stable_id)
                    .map(|target| target.owner());
                let playfield_bounds = world.playfield_bounds();
                let playfield_size_height = world.playfield_size_height();
                let (kratos_owner_house, kratos_creator) = if rules.kratos() {
                    let owner_house = source_house.or_else(|| {
                        world
                            .substrate
                            .entities
                            .get(attacker)
                            .map(|source| source.owner())
                    });
                    let creator = (!crate::sim::anim_class::kratos_damage::kratos_techno_dead(
                        &world.substrate.entities,
                        attacker,
                    ))
                    .then_some(attacker);
                    (owner_house, creator)
                } else {
                    (None, None)
                };
                let mut admission =
                    crate::sim::world::damage_consequences::ExplosionAdmissionContext {
                        object_placement_scope_depth: world.object_placement_scope_depth(),
                        substrate: &mut world.substrate,
                        interner: &mut world.interner,
                        terrain_objects: &mut world.terrain_objects,
                        ore_growth_config: &world.ore_growth_config,
                        ore_growth_state: &mut world.ore_growth_state,
                        session: &world.session,
                        rng: &mut world.scenario_rng,
                        native_unique_ids_slot: &mut world.native_unique_ids,
                        lifecycle_test_events: &mut world.lifecycle_test_events,
                        sounds: &mut world.sound_events,
                        projectiles: &mut world.projectiles,
                        warhead_anim_runtime: &mut world.warhead_anim_runtime,
                        waves: &mut world.waves,
                        houses: &mut world.houses,
                        effect_anims: &world.effect_anims,
                        resolved_terrain: &mut world.map.resolved_terrain,
                        shared_cell_dummy: &world.map.shared_cell_dummy,
                        overlay_grid: &mut world.map.overlay_grid,
                        smudge_grid_slot: &mut world.map.smudge_grid,
                        dirty_cells: &mut world.dirty_cells,
                        alpha_shapes: &mut world.alpha_shapes,
                        rules,
                        kratos_owner_house,
                        kratos_creator,
                    };
                let _ = crate::sim::combat::detonation_anim::bullet_effects(
                    playfield_bounds,
                    playfield_size_height,
                    &mut admission,
                    rules,
                    warhead,
                    warhead_id,
                    selection,
                    false,
                    impact,
                    attacker,
                    receipt.crit_active,
                    invoker_house,
                    victim_house,
                );
            }
        }
        return None;
    }
    let receiver = EntityDamageEvent::direct_receiver(
        stable_id,
        damage,
        0,
        attacker,
        source_house,
        warhead_id,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: true,
        },
    );
    // Native calls the concrete receiver directly: Apply_area_damage's
    // marked/positive-health gates must not suppress this Foot call.
    Some(world.commit_direct_damage_receiver(rules, overlay_registry, receiver, effects))
}

/// `min(level, remain) * RadLevelFactor` with the native clamp and masked
/// double-to-int conversions. The Foot loop (`0x004DA5FA`) and the building
/// loop (`0x0043FB23`) scale a cell's summed level the same way.
fn rad_damage(level: i32, remain: i32, factor: f64) -> (i32, i32) {
    let level = level.min(remain);
    (level, scale_rad_level(level, factor))
}

/// FootClass::AI @ 0x004DA5FA..0x004DA60A scales the converted cell
/// level before its direct ReceiveDamage call. Phobos shares this arithmetic.
fn scale_rad_level(level: i32, factor: f64) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};
    X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(level),
        X87::load_f64(NativeF64Bits::from_bits(factor.to_bits())),
    ))
}

/// Phobos `BuildingClass_AI_Radiation @ 0x0043FB23`, the branch that follows
/// the operational edge sample at `0x0043FB20` and runs for every live
/// building each frame: each foundation cell's sites group by bound type,
/// each type clamps its summed level at `RadLevelMax` and applies its
/// `RadLevelFactor` through its own `RadSiteWarhead`. Retail has no such path
/// (Phobos labels it "Too OP"), so a game with the switch off keeps buildings
/// immune.
///
/// `RadBuildingDamageMaxCount` is read and retained: Phobos' hook tests a
/// per-site counter it never increments, so the key has no observable effect
/// there and none here.
pub(crate) fn apply_building_radiation(
    world: &mut Simulation,
    rules: &RuleSet,
    stable_id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Option<crate::sim::world::damage_consequences::DamageCommitReceipt> {
    if !rules.phobos() || !radiation_enabled(&world.receiver_fixture) {
        return None;
    }
    let (origin, foundation, exempt) = {
        let (entity, status) = world.substrate.entities.get_with_status(stable_id)?;
        if entity.category() != EntityCategory::Structure
            || !status.is_object_alive()
            || status.in_limbo()
            || status.is_warped_out()
            || entity.temporal().chain_head().is_some()
            || entity.ai_frozen(status)
        {
            return None;
        }
        let object = world.object_type(entity.type_ref(), rules)?;
        (
            (entity.position.rx(), entity.position.ry()),
            &object.foundation,
            entity.module_immune(Radiation, object.immune_to_radiation),
        )
    };
    if exempt {
        return None;
    }
    let frame = world.session.binary_frame();
    // The shared gate is the building-specific delay; native's `delay == 0`
    // leaves buildings untouched even on a boundary frame.
    if rules.radiation.use_global_rad_application_delay {
        let delay = rules.radiation.application_delay_building;
        if delay <= 0 || !frame.is_multiple_of(delay as u32) {
            return None;
        }
    }
    let mut last_receipt = None;
    'cells: for cell in crate::sim::crew_survival::foundation_cells(origin.0, origin.1, foundation)
    {
        let mut groups: Vec<(
            std::borrow::Cow<'_, str>,
            crate::rules::phobos_radiation::EffectiveRadiation<'_>,
            Vec<(crate::sim::radiation::RadSiteId, i32)>,
        )> = Vec::new();
        for (site_id, level) in world.radiation.cell_site_levels(cell) {
            if level <= 0 {
                continue;
            }
            let Some(site) = world.radiation.site(site_id) else {
                continue;
            };
            let effective =
                crate::rules::phobos_radiation::effective_radiation(rules, site.rad_type());
            if site_warhead(rules, effective.site_warhead).is_none() {
                continue;
            }
            if !rules.radiation.use_global_rad_application_delay {
                let delay = effective.application_delay_building;
                if delay <= 0 || !frame.is_multiple_of(delay as u32) {
                    continue;
                }
            }
            let bound = crate::sim::radiation::site_radiation_type_name(rules, site);
            if let Some(group) = groups
                .iter_mut()
                .find(|(name, _, _)| name.as_ref() == bound.as_ref())
            {
                group.2.push((site_id, level));
            } else {
                groups.push((bound, effective, vec![(site_id, level)]));
            }
        }
        for (_, effective, mut sites) in groups {
            // Native stable-sorts each type's sites by level, descending.
            sites.sort_by(|left, right| right.1.cmp(&left.1));
            let mut level_sum = 0_i32;
            for (site_id, level) in sites {
                let remain = effective.level_max.saturating_sub(level_sum);
                let (level, damage) = rad_damage(level, remain, effective.level_factor);
                let Some(warhead) = site_warhead(rules, effective.site_warhead) else {
                    continue;
                };
                let warhead_id = world.interner.intern(&warhead.id);
                let Some(site) = world.radiation.site(site_id) else {
                    continue;
                };
                let (attacker, source_house) = (
                    site.invoker().unwrap_or(RAD_NO_ATTACKER),
                    site.firing_house(),
                );
                let receipt = apply_radiation_site_damage(
                    world,
                    rules,
                    overlay_registry,
                    stable_id,
                    damage,
                    warhead,
                    warhead_id,
                    attacker,
                    source_house,
                    &effective,
                    effects,
                );
                if receipt.is_some() {
                    last_receipt = receipt;
                }
                if !world.substrate.entities.is_object_alive(stable_id) {
                    break 'cells;
                }
                if level >= remain {
                    break;
                }
                level_sum = level_sum.wrapping_add(level);
            }
        }
    }
    last_receipt
}

/// [`apply_foot_radiation`]'s shared application gate: the frame is a
/// multiple of `[Radiation] RadApplicationDelay=`. Phobos
/// `UseGlobalRadApplicationDelay`: when false, each bound type's own
/// `RadApplicationDelay` gates its sites instead, so the shared gate is
/// skipped entirely (native's `!UseGlobalRadApplicationDelay` arm).
fn radiation_delay_admits(binary_frame: u32, rules: &RuleSet) -> bool {
    let shared = binary_frame.is_multiple_of(rules.radiation.application_delay as u32);
    if rules.phobos() {
        !rules.radiation.use_global_rad_application_delay || shared
    } else {
        shared
    }
}

/// The cell [`apply_foot_radiation`] reads (`0x004DA5EB`): GetCoords ->
/// signed /256 -> packed CellStruct -> Map5657A0, through the canonical cell
/// identity, including stride aliases and dummy stamping.
fn foot_radiation_cell<'w>(
    entities: &'w EntityStore,
    voxel_anims: &'w VoxelAnimStore,
    terrain_objects: &'w TerrainObjectStore,
    terrain: Option<&'w ResolvedTerrainGrid>,
    stable_id: u64,
) -> Option<crate::sim::cell_rect::CellRef<'w>> {
    let coord = object_get_coords(entities, voxel_anims, terrain_objects, terrain, stable_id)?;
    Some(crate::sim::cell_rect::get_cellclass_fallback(
        terrain,
        coord.x / 256,
        coord.y / 256,
    ))
}

/// The retained Cell487CB0 total [`apply_foot_radiation`] reads once
/// (`0x004DA5EB..0x004DA629`); site membership is irrelevant for stock play.
fn cell_radiation_level(
    radiation: &RadiationState,
    rules: &RuleSet,
    cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
) -> i32 {
    radiation.damaging_level((cell.rx, cell.ry), rules.radiation.level_max)
}

/// Whether [`apply_foot_radiation`] would find radiation at `stable_id` on
/// this frame: its application frame, a positive level in its cell, and (for
/// Phobos) a site whose own type passes its gate and resolves a warhead. A
/// sleeping Foot is woken by it (`world::idle_sleep`); the immunity terms it
/// leaves out only wake one that would have ignored it.
pub(crate) fn radiation_reaches_foot(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    receiver_fixture: &ReceiverFixture,
    terrain: Option<&ResolvedTerrainGrid>,
    radiation: &crate::sim::radiation::RadiationState,
    binary_frame: u32,
    rules: &RuleSet,
    stable_id: u64,
) -> bool {
    if !radiation_enabled(receiver_fixture) || !radiation_delay_admits(binary_frame, rules) {
        return false;
    }
    let Some(crate::sim::cell_rect::CellRef::Real(cell)) =
        foot_radiation_cell(entities, voxel_anims, terrain_objects, terrain, stable_id)
    else {
        return false;
    };
    if !rules.phobos() {
        return cell_radiation_level(radiation, rules, cell) > 0;
    }
    radiation
        .cell_site_levels((cell.rx, cell.ry))
        .any(|(site_id, level)| {
            if level <= 0 {
                return false;
            }
            let Some(site) = radiation.site(site_id) else {
                return false;
            };
            let effective =
                crate::rules::phobos_radiation::effective_radiation(rules, site.rad_type());
            if site_warhead(rules, effective.site_warhead).is_none() {
                return false;
            }
            rules.radiation.use_global_rad_application_delay
                || (effective.application_delay > 0
                    && binary_frame.is_multiple_of(effective.application_delay as u32))
        })
}

/// Fast read-only check whether [`apply_building_radiation`] could apply damage
/// to building `stable_id` on `binary_frame`. Returns `false` in O(1) whenever
/// Phobos is off, radiation is disabled, or no radiation site exists on the map.
pub(crate) fn radiation_reaches_building(
    entities: &EntityStore,
    interner: &StringInterner,
    receiver_fixture: &ReceiverFixture,
    radiation: &RadiationState,
    binary_frame: u32,
    rules: &RuleSet,
    stable_id: u64,
) -> bool {
    if !rules.phobos() || !radiation_enabled(receiver_fixture) || radiation.is_empty() {
        return false;
    }
    if rules.radiation.use_global_rad_application_delay {
        let delay = rules.radiation.application_delay_building;
        if delay <= 0 || !binary_frame.is_multiple_of(delay as u32) {
            return false;
        }
    }
    let Some(entity) = entities.get(stable_id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if entity.module_immune(Radiation, object.immune_to_radiation) {
        return false;
    }
    let origin = (entity.position.rx(), entity.position.ry());
    crate::sim::crew_survival::foundation_cells(origin.0, origin.1, &object.foundation).any(
        |cell| {
            radiation.cell_site_levels(cell).any(|(site_id, level)| {
                if level <= 0 {
                    return false;
                }
                let Some(site) = radiation.site(site_id) else {
                    return false;
                };
                let effective =
                    crate::rules::phobos_radiation::effective_radiation(rules, site.rad_type());
                if site_warhead(rules, effective.site_warhead).is_none() {
                    return false;
                }
                rules.radiation.use_global_rad_application_delay
                    || (effective.application_delay_building > 0
                        && binary_frame
                            .is_multiple_of(effective.application_delay_building as u32))
            })
        },
    )
}

/// Fast read-only check whether [`apply_foot_radiation`] could apply damage to
/// `stable_id` on `binary_frame`. Returns `false` in O(1) whenever radiation is
/// disabled, off-cadence, or absent from the map; under Phobos checks the
/// entity's own cell sites via [`radiation_reaches_foot`] instead of deferring
/// the whole phase.
/// Fast global O(1) precheck for [`foot_radiation_could_apply`]: returns `false`
/// when radiation is disabled, off-cadence, or absent from the map, so callers
/// can skip loading individual entity records.
#[inline]
pub(crate) fn foot_radiation_globally_possible(
    receiver_fixture: &ReceiverFixture,
    radiation: &RadiationState,
    binary_frame: u32,
    rules: &RuleSet,
) -> bool {
    radiation_enabled(receiver_fixture)
        && radiation_delay_admits(binary_frame, rules)
        && !radiation.is_empty()
}

pub(crate) fn foot_radiation_could_apply(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    receiver_fixture: &ReceiverFixture,
    terrain: Option<&ResolvedTerrainGrid>,
    radiation: &RadiationState,
    binary_frame: u32,
    rules: &RuleSet,
    stable_id: u64,
) -> bool {
    if !foot_radiation_globally_possible(receiver_fixture, radiation, binary_frame, rules) {
        return false;
    }
    radiation_reaches_foot(
        entities,
        voxel_anims,
        terrain_objects,
        receiver_fixture,
        terrain,
        radiation,
        binary_frame,
        rules,
        stable_id,
    )
}
