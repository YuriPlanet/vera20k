//! The radiation receivers [`super`] runs: FootClass::AI's cell radiation step
//! and the building radiation step, with the application gate and cell reads
//! they share. Split from `world_receiver.rs` by responsibility; the damage
//! itself still commits through the parent's receivers.

use super::*;
use std::collections::BTreeMap;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::foundation::Foundation;
use crate::rules::phobos_radiation::{EffectiveRadiation, effective_radiation};
use crate::sim::crew_survival::foundation_cells;
use crate::sim::entity_store::EntityStore;
use crate::sim::radiation::{RadSiteId, RadiationState};
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::damage_consequences::DamageCommitReceipt;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::{ObjectSubstrate, WorldMap};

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

/// The radiation one object takes this frame, for [`apply_radiation`].
pub(crate) enum RadiationDose<'r> {
    /// FootClass::AI's one receiver call for its cell's retained total.
    Total(EntityDamageEvent),
    /// Phobos: the sites on the Foot's own cell, each through its own type.
    Cell((u16, u16)),
    /// Phobos: the sites on a building's foundation cells, in their order and
    /// with the building delay.
    Foundation {
        origin: (u16, u16),
        foundation: &'r Foundation,
    },
}

/// FootClass::AI `0x004DA554..0x004DA635`: after the whole Techno AI and
/// before locomotor Process, read this Foot's current cell for the
/// synchronous ReceiveDamage its caller enters ([`apply_radiation`]).
/// Unit/Infantry/Aircraft call Foot at `0x0073647B` / `0x0051BC9F` /
/// `0x00414DA3`; buildings never reach it.
/// Numeric/receiver controls: `tools/spatial_oracle/radiation_damage_boundary`.
pub(crate) fn foot_radiation_dose(
    fixture: &ReceiverFixture,
    substrate: &ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    radiation: &RadiationState,
    binary_frame: u32,
    rules: &RuleSet,
    stable_id: u64,
) -> Option<RadiationDose<'static>> {
    if !radiation_enabled(fixture) || !radiation_delay_admits(binary_frame, rules) {
        return None;
    }
    let chain_head = substrate.entities.temporal(stable_id).chain_head();
    let (entity, core) = substrate.entities.get_with_core(stable_id)?;
    // NPATCH (#2950, NPExt changelog item 38): an infantryman already at
    // Health 0 is a corpse in his InfDeath=1/2 death sequence; native
    // TechnoClass::ReceiveDamage reports Dead again (0x0070202E), so
    // radiation re-ran the death ladder. The corpse takes no radiation.
    if rules.spares_dead_infantry_from_radiation()
        && entity.category().is_infantry()
        && !core.is_alive()
    {
        return None;
    }
    // Ares 3.0 FootClass_Update_RadImmune (10049490, hook 0x4DA584): the
    // rank's RADIMMUNE skips the whole radiation block.
    let rad_immune = rules.ares()
        && interner
            .object_type(entity.type_ref(), rules)
            .and_then(|object| object.promotion_abilities())
            .is_some_and(|abilities| abilities.rad_immune(entity.veterancy.raw()));
    let immune_to_radiation = core.mover_facts().immune_to_radiation();
    let status = core.status();
    if !matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    ) || !status.is_object_alive()
        || chain_head.is_some()
        || entity.module_immune(Radiation, rad_immune || immune_to_radiation)
        || crate::sim::movement::air_movement::is_high_flying(
            entity,
            status,
            terrain,
            Some((rules, &*interner)),
        )
        || status.in_limbo()
    {
        return None;
    }
    let cell = foot_radiation_cell(
        &substrate.entities,
        &substrate.voxel_anims,
        terrain_objects,
        terrain,
        stable_id,
    )?;
    let crate::sim::cell_rect::CellRef::Real(cell) = cell else {
        return None;
    };
    if rules.phobos() {
        return (!radiation.is_empty()).then_some(RadiationDose::Cell((cell.rx, cell.ry)));
    }
    // FootClass::AI @ 0x004DA5EB..0x004DA629 reads the retained
    // Cell487CB0 total once and makes one direct receiver call. Site
    // membership is irrelevant, including residual F0 after site deletion.
    let level = cell_radiation_level(radiation, rules, cell);
    if level <= 0 {
        return None;
    }
    let warhead = rules.radiation_site_warhead()?;
    // Interned here, not at rules load: interned ids are saved and
    // hashed, and take the order of their first use.
    let warhead_id = interner.intern(&warhead.id);
    let damage = scale_rad_level(level, rules.radiation.level_factor);
    Some(RadiationDose::Total(radiation_hit(
        stable_id,
        damage,
        RAD_NO_ATTACKER,
        None,
        warhead_id,
    )))
}

/// Phobos `BuildingClass_AI_Radiation @ 0x0043FB23`, the branch that follows
/// the operational edge sample at `0x0043FB20` and runs for every live
/// building each frame: each foundation cell's sites group by bound type,
/// each type clamps its summed level at `RadLevelMax` and applies its
/// `RadLevelFactor` through its own `RadSiteWarhead`. Retail has no such path
/// (Phobos labels it "Too OP"), so a game with the switch off keeps buildings
/// immune.
///
/// `RadBuildingDamageMaxCount` caps how many times one site may damage the
/// building in one building AI pass; all foundation cells share that counter,
/// and values <= 0 leave it unlimited. Current Phobos checks a local counter
/// without ever incrementing it; VERA applies the documented limit.
pub(crate) fn building_radiation_dose<'r>(
    fixture: &ReceiverFixture,
    entities: &EntityStore,
    interner: &StringInterner,
    radiation: &RadiationState,
    binary_frame: u32,
    rules: &'r RuleSet,
    stable_id: u64,
) -> Option<RadiationDose<'r>> {
    if !rules.phobos() || !radiation_enabled(fixture) || radiation.is_empty() {
        return None;
    }
    let chain_head = entities.temporal(stable_id).chain_head();
    let (entity, status) = entities.get_with_status(stable_id)?;
    if !entity.category().is_structure()
        || !status.is_object_alive()
        || status.in_limbo()
        || status.is_warped_out()
        || chain_head.is_some()
        || entity.ai_frozen(status, chain_head)
    {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    if entity.module_immune(Radiation, object.immune_to_radiation) {
        return None;
    }
    // The shared gate is the building-specific delay; native's `delay == 0`
    // leaves buildings untouched even on a boundary frame.
    if rules.radiation.use_global_rad_application_delay {
        let delay = rules.radiation.application_delay_building;
        if delay <= 0 || !binary_frame.is_multiple_of(delay as u32) {
            return None;
        }
    }
    Some(RadiationDose::Foundation {
        origin: (entity.position.rx(), entity.position.ry()),
        foundation: &object.foundation,
    })
}

/// One radiation type's sites on a cell, in the order they act.
struct RadiationGroup<'r> {
    name: std::borrow::Cow<'r, str>,
    effective: EffectiveRadiation<'r>,
    sites: Vec<(RadSiteId, i32)>,
}

/// The cell's per-site levels grouped by bound radiation type, as native
/// groups `CellExt::RadLevels` by `RadTypeClass*`. A type whose warhead does
/// not resolve contributes nothing, as native's `!GetWarhead()` skip does.
fn cell_radiation_groups<'r>(
    radiation: &RadiationState,
    rules: &'r RuleSet,
    binary_frame: u32,
    cell: (u16, u16),
    building: bool,
) -> Vec<RadiationGroup<'r>> {
    let mut groups: Vec<RadiationGroup<'r>> = Vec::new();
    for (site_id, level) in radiation.cell_site_levels(cell) {
        if level <= 0 {
            continue;
        }
        let Some(site) = radiation.site(site_id) else {
            continue;
        };
        let effective = effective_radiation(rules, site.rad_type());
        if site_warhead(rules, effective.site_warhead).is_none() {
            continue;
        }
        if !rules.radiation.use_global_rad_application_delay {
            let delay = if building {
                effective.application_delay_building
            } else {
                effective.application_delay
            };
            if delay <= 0 || !binary_frame.is_multiple_of(delay as u32) {
                continue;
            }
        }
        let name = crate::sim::radiation::site_radiation_type_name(rules, site);
        if let Some(group) = groups
            .iter_mut()
            .find(|group| group.name.as_ref() == name.as_ref())
        {
            group.sites.push((site_id, level));
        } else {
            groups.push(RadiationGroup {
                name,
                effective,
                sites: vec![(site_id, level)],
            });
        }
    }
    for group in &mut groups {
        // Native stable-sorts each type's sites by level, descending.
        group.sites.sort_by(|left, right| right.1.cmp(&left.1));
    }
    groups
}

/// The live sim interns radiation warheads on the first hit. Keep the same
/// ids for known names and add any unseen ones to a private copy only.
pub(crate) fn radiation_names<'a>(
    names: &'a StringInterner,
    radiation: &RadiationState,
    rules: &RuleSet,
) -> std::borrow::Cow<'a, StringInterner> {
    let mut names = std::borrow::Cow::Borrowed(names);
    let mut register = |wh: &WarheadType| {
        if names.get(&wh.id).is_none() {
            names.to_mut().intern(&wh.id);
        }
    };
    if rules.phobos() {
        for site in radiation.sites() {
            let settings = effective_radiation(rules, site.rad_type());
            if let Some(wh) = site_warhead(rules, settings.site_warhead) {
                register(wh);
            }
        }
    } else if let Some(wh) = rules.radiation_site_warhead() {
        register(wh);
    }
    names
}

/// Test a future Foot position between damage pulses. Frame zero admits
/// every enabled type's cadence, independent of when the planner runs.
pub(crate) fn radiation_hazard(
    radiation: &RadiationState,
    rules: &RuleSet,
    names: &StringInterner,
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    cell: (u16, u16),
    hurts: impl Fn(&EntityDamageEvent) -> bool,
) -> bool {
    let harmful = |wh: &WarheadType, damage, site: Option<&crate::sim::radiation::RadSite>| {
        let Some(unit) = entities.get(id) else {
            return false;
        };
        let Some(ty) = names.object_type(unit.type_ref(), rules) else {
            return false;
        };
        if unit.immunity_flags(ty, rules) & (1_i64 << (Radiation as u32)) != 0 {
            return false;
        }
        let Some(wh_id) = names.get(&wh.id) else {
            return false;
        };
        let hit = radiation_hit(
            id,
            damage,
            site.and_then(|s| s.invoker()).unwrap_or(RAD_NO_ATTACKER),
            site.and_then(|s| s.firing_house()),
            wh_id,
        );
        let hit = receiver_call::prepare_infantry_receiver(&hit, entities, rules, names, terrain);
        hurts(&hit)
    };
    if !rules.phobos() {
        let level = radiation.damaging_level(cell, rules.radiation.level_max);
        return level > 0
            && rules.radiation_site_warhead().is_some_and(|wh| {
                harmful(
                    wh,
                    scale_rad_level(level, rules.radiation.level_factor),
                    None,
                )
            });
    }
    cell_radiation_groups(radiation, rules, 0, cell, false)
        .into_iter()
        .any(|group| {
            let settings = group.effective;
            let Some(wh) = site_warhead(rules, settings.site_warhead) else {
                return false;
            };
            let mut remain = settings.level_max;
            for (id, level) in group.sites {
                let (used, damage) = rad_damage(level, remain, settings.level_factor);
                if harmful(wh, damage, radiation.site(id)) {
                    return true;
                }
                if used >= remain {
                    break;
                }
                remain -= used;
            }
            false
        })
}

/// One site's share of the damage, by the warhead of its type.
struct SiteHit<'r> {
    warhead: &'r WarheadType,
    warhead_id: InternedId,
    damage: i32,
    /// Phobos keeps the round's firing house and invoker on the site when the
    /// bound type asks for them (`RadHasOwner`, `RadHasInvoker`); the
    /// receiver call then carries them.
    attacker: u64,
    source_house: Option<InternedId>,
}

impl<'r> SiteHit<'r> {
    /// `None` without the warhead, or for a site an earlier hit removed.
    fn of(
        radiation: &RadiationState,
        interner: &mut StringInterner,
        rules: &'r RuleSet,
        effective: &EffectiveRadiation<'_>,
        site_id: RadSiteId,
        damage: i32,
    ) -> Option<Self> {
        let warhead = site_warhead(rules, effective.site_warhead)?;
        let warhead_id = interner.intern(&warhead.id);
        let site = radiation.site(site_id)?;
        Some(Self {
            warhead,
            warhead_id,
            damage,
            attacker: site.invoker().unwrap_or(RAD_NO_ATTACKER),
            source_house: site.firing_house(),
        })
    }
}

/// Radiation's direct receiver call. Native calls the concrete receiver
/// directly: Apply_area_damage's marked/positive-health gates must not
/// suppress it.
fn radiation_hit(
    stable_id: u64,
    damage: i32,
    attacker: u64,
    source_house: Option<InternedId>,
    warhead_id: InternedId,
) -> EntityDamageEvent {
    EntityDamageEvent::direct_receiver(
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
    )
}

/// Commit `dose` to `stable_id`, forwarding each direct hit's frame
/// notifications. Return true when Phobos ends the unit's turn before
/// movement because a direct hit killed it. One that was already falling or
/// sinking goes on: Phobos (hook `0x004D7431`) answers such a hit as one on a
/// dead unit. The sites that follow still detonate, but their direct hits do
/// nothing to a unit without Health (hook `0x005F53AA`).
///
/// Each type's sites sort by level descending, the summed level caps at the
/// type's `RadLevelMax`, and each site commits `min(level, remain) ×
/// RadLevelFactor` through the type's own `RadSiteWarhead`. Stop when the
/// object becomes inactive. A lethal direct hit also ends a unit's pass
/// while its death animation is still active. For a building, a positive
/// `RadBuildingDamageMaxCount` stops one site after that many accepted hits
/// in this pass, across all foundation cells.
pub(crate) fn apply_radiation(
    world: &mut Simulation,
    rules: &RuleSet,
    stable_id: u64,
    dose: RadiationDose<'_>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
    mut on_hit: impl FnMut(DamageCommitReceipt),
) -> bool {
    let (own_cell, foundation) = match dose {
        RadiationDose::Total(hit) => {
            on_hit(world.commit_direct_damage_receiver(rules, overlay_registry, hit, effects));
            return false;
        }
        RadiationDose::Cell(cell) => (Some(cell), None),
        RadiationDose::Foundation { origin, foundation } => (None, Some((origin, foundation))),
    };
    let building = foundation.is_some();
    let cells = own_cell.into_iter().chain(
        foundation
            .into_iter()
            .flat_map(|((rx, ry), foundation)| foundation_cells(rx, ry, foundation)),
    );
    let frame = world.session.binary_frame();
    let mut building_site_hits: BTreeMap<RadSiteId, i32> = BTreeMap::new();
    let mut spent = false;
    for cell in cells {
        for group in cell_radiation_groups(&world.radiation, rules, frame, cell, building) {
            let effective = &group.effective;
            let mut level_sum = 0_i32;
            for (site_id, level) in group.sites {
                if building
                    && effective.building_damage_max_count > 0
                    && building_site_hits.get(&site_id).copied().unwrap_or(0)
                        >= effective.building_damage_max_count
                {
                    continue;
                }
                let remain = effective.level_max.saturating_sub(level_sum);
                // Foot4DA5FA..4DA60A multiplies the clamped integer by the
                // stored double factor under PC53/chop, then calls Math::ftol
                // before its direct receiver.
                let (level, damage) = rad_damage(level, remain, effective.level_factor);
                let Some(hit) = SiteHit::of(
                    &world.radiation,
                    &mut world.interner,
                    rules,
                    effective,
                    site_id,
                    damage,
                ) else {
                    continue;
                };
                if effective.site_warhead_detonate {
                    detonate_radiation_site(
                        world,
                        rules,
                        overlay_registry,
                        stable_id,
                        &hit,
                        effective.site_warhead_detonate_full,
                        effects,
                    );
                } else if !spent {
                    let hit = radiation_hit(
                        stable_id,
                        hit.damage,
                        hit.attacker,
                        hit.source_house,
                        hit.warhead_id,
                    );
                    // Check only this hit. A later blast can kill a unit
                    // that survived it and leave the object active.
                    let alive = !building && world.substrate.entities.is_alive(stable_id);
                    let goes_on = falls_or_sinks(&world.substrate.entities, stable_id);
                    on_hit(world.commit_direct_damage_receiver(
                        rules,
                        overlay_registry,
                        hit,
                        effects,
                    ));
                    if alive && !world.substrate.entities.is_alive(stable_id) {
                        if !goes_on {
                            return true;
                        }
                        spent = true;
                    }
                }
                if !world.substrate.entities.is_object_alive(stable_id) {
                    return false;
                }
                if building && effective.building_damage_max_count > 0 {
                    let hits = building_site_hits.entry(site_id).or_default();
                    *hits = hits.saturating_add(1);
                }
                if level >= remain {
                    break;
                }
                level_sum = level_sum.wrapping_add(level);
            }
        }
    }
    false
}

/// Whether the unit is sinking, or falling with no Magnetron holding it.
fn falls_or_sinks(entities: &EntityStore, stable_id: u64) -> bool {
    entities.get(stable_id).is_some_and(|unit| {
        unit.sinking().is_active() || (unit.crash.is_crashing() && !unit.lift().swap_active())
    })
}

/// Phobos `RadSiteWarhead.Detonate`: the site detonates its warhead at the
/// target instead of calling the receiver directly. `.Detonate.Full`
/// additionally runs the ordinary detonation tail (the anim and flash
/// `WarheadTypeExt::DetonateAt` reaches through `BulletExt::Detonate`); the
/// plain form is the bare area call that `DamageAreaWithTarget` makes.
fn detonate_radiation_site(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    stable_id: u64,
    hit: &SiteHit<'_>,
    full: bool,
    effects: &mut FrameEffects<'_>,
) {
    let Some(coord) = object_get_coords(
        &world.substrate.entities,
        &world.substrate.voxel_anims,
        &world.terrain_objects,
        world.map.resolved_terrain.as_ref(),
        stable_id,
    ) else {
        return;
    };
    let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);
    let mut run = ReceiverRun::default().with_effects(effects);
    let mut pings = Vec::new();
    let (death, crit_active, area_result) = apply_area_damage_in_run(
        world,
        &mut run,
        rules,
        overlay_registry,
        impact,
        hit.damage,
        hit.warhead,
        true,
        (hit.attacker, hit.source_house, hit.warhead_id),
        Some(stable_id),
        &mut pings,
    );
    let navigation = run.finish();
    crate::sim::world::damage_consequences::DamageConsequences::immediate(death, pings, navigation)
        .commit(world, rules, effects);
    if !full {
        return;
    }
    // Phobos `RadSiteExt::ApplyRadiationDamage` calls
    // `WarheadTypeExt::DetonateAt`, which reaches `BulletExt::Detonate`
    // and the complete `BulletClass_Logics_DamageAnimSelected`
    // (`0x469C46`) tail as a fired Bullet. Its default bullet type is
    // not Inviso, the RadInvoker is the owner and RadHouse the firing
    // house; the fake Bullet's DamageArea is the call just made, so its
    // receipt gates the land check and the Iron Curtain substitution
    // exactly as the Bullet path.
    let selection = site_detonation_anim(
        &world.substrate,
        &mut world.interner,
        &mut world.scenario_rng,
        &world.terrain_objects,
        &world.map,
        &world.lightning_storm,
        rules,
        hit,
        impact,
        area_result,
        crit_active,
    );
    if area_result == AreaDamageResult::IronCurtain {
        if rules.general.weapon_nullify_anim.is_empty() {
            return;
        }
        let type_id = world.interner.intern(&rules.general.weapon_nullify_anim);
        let effect = crate::sim::combat::detonation_anim::placed_effect(type_id, impact);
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
        return;
    }
    let Some(selection) = selection else {
        return;
    };
    let houses = SiteAnimHouses::of(&world.substrate.entities, rules, stable_id, hit);
    let (playfield_bounds, playfield_size_height) =
        (world.playfield_bounds(), world.playfield_size_height());
    let mut admission = crate::sim::world::damage_consequences::ExplosionAdmissionContext {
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
        houses: &mut world.houses,
        effect_anims: &world.effect_anims,
        resolved_terrain: &mut world.map.resolved_terrain,
        shared_cell_dummy: &world.map.shared_cell_dummy,
        overlay_grid: &mut world.map.overlay_grid,
        smudge_grid_slot: &mut world.map.smudge_grid,
        dirty_cells: &mut world.dirty_cells,
        alpha_shapes: &mut world.alpha_shapes,
        rules,
        kratos_owner_house: houses.kratos_owner,
        kratos_creator: houses.kratos_creator,
    };
    let _ = crate::sim::combat::detonation_anim::bullet_effects(
        playfield_bounds,
        playfield_size_height,
        &mut admission,
        rules,
        hit.warhead,
        hit.warhead_id,
        selection,
        false,
        impact,
        hit.attacker,
        crit_active,
        houses.invoker,
        houses.victim,
    );
}

/// The damage animation a full site detonation picks at `impact`.
fn site_detonation_anim(
    substrate: &ObjectSubstrate,
    interner: &mut StringInterner,
    rng: &mut SimRng,
    terrain_objects: &TerrainObjectStore,
    map: &WorldMap,
    storm: &LightningStorm,
    rules: &RuleSet,
    hit: &SiteHit<'_>,
    impact: ProjectileCoord,
    area_result: AreaDamageResult,
    crit_active: bool,
) -> Option<crate::sim::combat::detonation_anim::SelectedAnim> {
    let ignore_water_units = rules.phobos()
        && hit
            .warhead
            .phobos_anim
            .conventional_ignore_units(&rules.phobos_warhead_anim);
    let land = crate::sim::combat::detonation_anim::bullet_land(
        &substrate.occupancy,
        &substrate.entities,
        interner,
        terrain_objects,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        rules,
        impact,
        false,
        area_result == AreaDamageResult::ReceiverDispatched,
        ignore_water_units,
    );
    crate::sim::combat::detonation_anim::select_with_context(
        interner,
        rng,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        storm,
        rules,
        hit.warhead,
        hit.damage,
        land,
        impact,
        crit_active,
    )
}

/// The Houses a full site detonation's animations belong to.
struct SiteAnimHouses {
    invoker: Option<InternedId>,
    victim: Option<InternedId>,
    kratos_owner: Option<InternedId>,
    kratos_creator: Option<u64>,
}

impl SiteAnimHouses {
    fn of(entities: &EntityStore, rules: &RuleSet, stable_id: u64, hit: &SiteHit<'_>) -> Self {
        let attacker_house = entities.get(hit.attacker).map(|source| source.owner());
        let kratos_dead =
            crate::sim::anim_class::kratos_damage::kratos_techno_dead(entities, hit.attacker);
        Self {
            invoker: attacker_house.or(hit.source_house),
            victim: entities.get(stable_id).map(|target| target.owner()),
            kratos_owner: hit
                .source_house
                .or(attacker_house)
                .filter(|_| rules.kratos()),
            kratos_creator: (rules.kratos() && !kratos_dead).then_some(hit.attacker),
        }
    }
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

/// [`foot_radiation_dose`]'s shared application gate: the frame is a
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

/// The cell [`foot_radiation_dose`] reads (`0x004DA5EB`): GetCoords ->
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

/// The retained Cell487CB0 total [`foot_radiation_dose`] reads once
/// (`0x004DA5EB..0x004DA629`); site membership is irrelevant for stock play.
fn cell_radiation_level(
    radiation: &RadiationState,
    rules: &RuleSet,
    cell: &crate::map::resolved_terrain::ResolvedTerrainCell,
) -> i32 {
    radiation.damaging_level((cell.rx, cell.ry), rules.radiation.level_max)
}

/// Whether [`foot_radiation_dose`] would find radiation at `stable_id` on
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

/// Fast read-only check whether [`building_radiation_dose`] could apply damage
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
                        && binary_frame.is_multiple_of(effective.application_delay_building as u32))
            })
        },
    )
}

/// Workers need per-unit radiation checks only on a damage frame
/// with an active site. Recheck a plan if another unit adds a site.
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
