//! Shared `SelectAnim @ 0x0048A4F0`, after the caller's land/height decision,
//! and where the chosen animation is placed: the impact's cell
//! ([`projectile_impact_cell`]) and its height byte ([`impact_z_byte`]).
//!
//! Native comparisons: tools/projectile_oracle/ifv_select_anim.{py,json,md}.
//! Selection coordinates and constructor coordinates are separate: Bullet
//! 469BCF supplies its live ObjectClass position even after bridge damage has
//! changed the terrain beneath the copied detonation coordinate.

use smallvec::SmallVec;

use super::{ExplosionEffect, ProjectileCoord, RuleSet, WarheadType};
use crate::sim::cell_rect::{CellRef, get_cellclass_fallback_leptons};
use crate::sim::intern::InternedId;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(all(test, tests_sim_combat_d_z))]
use crate::sim::world::Simulation;
use crate::sim::world::effective_shared_cell_dummy;
use crate::util::fixed_math::SimFixed;

fn cell_at<'w>(
    terrain: Option<&'w crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &'w crate::map::resolved_terrain::SharedCellDummy,
    coord: ProjectileCoord,
) -> CellRef<'w> {
    if terrain.is_some() {
        get_cellclass_fallback_leptons(terrain, coord.x, coord.y)
    } else {
        let cell = effective_shared_cell_dummy(terrain, shared_cell_dummy);
        cell.stamp_coord(coord.x / 256, coord.y / 256);
        CellRef::Dummy { cell }
    }
}

pub(crate) fn land_at(
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    coord: ProjectileCoord,
) -> i32 {
    match cell_at(terrain, shared_cell_dummy, coord) {
        CellRef::Real(cell) => i32::from(cell.land_type),
        CellRef::Dummy { cell } => cell.land_type(),
    }
}

/// Object::GetHeight and the first-ground-object gate at Bullet469AF0..469BCF.
pub(crate) fn bullet_land(
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    rules: &RuleSet,
    coordinate: ProjectileCoord,
    on_bridge: bool,
    receiver_dispatched: bool,
    ignore_units: bool,
) -> i32 {
    let surface = crate::sim::projectile::projectile_surface_z(
        terrain,
        &effective_shared_cell_dummy(terrain, shared_cell_dummy),
        coordinate,
        on_bridge,
    );
    let height = coordinate.z.wrapping_sub(surface);
    if height >= 2 * crate::util::lepton::LEPTONS_PER_LEVEL as i32 {
        return -1;
    }
    let land = land_at(terrain, shared_cell_dummy, coordinate);
    if land == 2 && receiver_dispatched && !ignore_units {
        // 469B45..469B87 reads exactly the ground list's first object, not
        // any naval object in the cell and not the bridge deck's list.
        let first = match cell_at(terrain, shared_cell_dummy, coordinate) {
            CellRef::Real(cell) => occupancy
                .cell_objects(
                    cell.rx,
                    cell.ry,
                    crate::sim::movement::locomotor::MovementLayer::Ground,
                    terrain_objects
                        .cell_index()
                        .get(&(cell.rx, cell.ry))
                        .copied(),
                )
                .next(),
            CellRef::Dummy { .. } => None,
        };
        if let Some(crate::sim::occupancy::CellObjectMember::Entity(id)) = first
            && let Some(unit) = entities.get(id)
            && unit.category() == crate::map::entities::EntityCategory::Unit
            && interner
                .object_type(unit.type_ref(), rules)
                .is_some_and(|kind| kind.naval && !kind.underwater)
        {
            return -1;
        }
    }
    land
}

fn damage_band<'a>(list: &'a [impl AsRef<str>], damage: i32, step: i32) -> Option<&'a str> {
    // Native uses signed division after an upper clamp. Negative indices read
    // before the vector allocation; Rust deterministically rejects that native
    // invalid-memory case rather than inventing an animation or an RNG draw.
    let last = i32::try_from(list.len())
        .ok()?
        .checked_mul(step)?
        .checked_sub(1)?;
    let index = usize::try_from(damage.min(last) / step).ok()?;
    list.get(index).map(AsRef::as_ref)
}

/// Phobos evaluates `SplashList.PickRandom` before its empty test, so an empty
/// list still draws `RandomRanged(0, -1)` and selects nothing.
fn select_splash_name<'a>(
    names: &'a [impl AsRef<str>],
    pick_random: bool,
    rng: &mut crate::sim::rng::SimRng,
    damage: i32,
) -> Option<&'a str> {
    let random_index = pick_random.then(|| {
        rng.next_range_i32_inclusive(
            0,
            i32::try_from(names.len()).expect("native SplashList count fits i32") - 1,
        )
    });
    if names.is_empty() {
        return None;
    }
    match random_index {
        Some(index) => Some(names[index as usize].as_ref()),
        None => damage_band(names, damage, 35),
    }
}

/// Phobos' `allowScatter` test: a configured bound or the Bullet's `Inviso`
/// permits a scatter, including a splash-list animation from an Inviso bullet.
fn allow_phobos_scatter(scatter_min: i32, scatter_max: i32, inviso: bool) -> bool {
    scatter_max >= 0 || scatter_min >= 0 || inviso
}

/// Phobos' distance: a configured bound enters the native range with its `-1`
/// sentinel when the other bound is unset; otherwise an Inviso bullet scatters
/// 32 leptons (0.125 cell) and a non-Inviso animation does not scatter.
fn phobos_scatter_distance(
    rng: &mut crate::sim::rng::SimRng,
    scatter_min: i32,
    scatter_max: i32,
) -> i32 {
    if scatter_max >= 0 || scatter_min >= 0 {
        rng.next_range_i32_inclusive(scatter_min, scatter_max)
    } else {
        32
    }
}

/// The selected AnimList/SplashList entry and whether the water splash list
/// supplied it. The Bullet tail needs `splashed` to choose the interval,
/// scatter and CreateAll settings Phobos reads in its late hook.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SelectedAnim {
    pub name: InternedId,
    /// Whether the water splash list supplied it.
    pub splashed: bool,
}

pub(crate) fn select(
    interner: &mut crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    lightning_storm: &LightningStorm,
    rules: &RuleSet,
    warhead: &WarheadType,
    damage: i32,
    land: i32,
    coordinate: ProjectileCoord,
    crit_active: bool,
) -> Option<InternedId> {
    select_with_context(
        interner,
        rng,
        terrain,
        shared_cell_dummy,
        lightning_storm,
        rules,
        warhead,
        damage,
        land,
        coordinate,
        crit_active,
    )
    .map(|selection| selection.name)
}

pub(crate) fn select_with_context(
    interner: &mut crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    lightning_storm: &LightningStorm,
    rules: &RuleSet,
    warhead: &WarheadType,
    damage: i32,
    land: i32,
    coordinate: ProjectileCoord,
    crit_active: bool,
) -> Option<SelectedAnim> {
    // Phobos `WarheadTypeExt::CreateAnimsOnZeroDamage` (`0x48A4F3`): a zero
    // packet normally returns no animation; the key (or its `[General]`
    // fallback) lets selection continue with damage 0.
    let create_zero_damage = rules.phobos()
        && warhead
            .phobos_anim
            .create_anims_on_zero_damage(&rules.phobos_warhead_anim);
    if damage == 0 && !create_zero_damage {
        return None;
    }
    // Phobos `SelectDamageAnimation_NegativeZeroDamage` (`0x48A4F3`) and
    // Ares 3.0 SelectDamageAnimation_FixNegatives (1005D070, hook 0x48A4F9):
    // a negative packet selects by its magnitude (`std::abs`, wrapping).
    let damage = if (rules.ares() || rules.phobos()) && damage < 0 {
        damage.wrapping_neg()
    } else {
        damage
    };
    // 48A50D..48A592: water's Conventional branch precedes the weather
    // override, and the cell's structural flag suppresses splash selection.
    if land == 2
        && warhead.conventional
        && cell_at(terrain, shared_cell_dummy, coordinate).bridge_flags_0x1180()
            & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL
            == 0
    {
        let floor = crate::sim::projectile::projectile_ground_z(
            terrain,
            &effective_shared_cell_dummy(terrain, shared_cell_dummy),
            coordinate,
        );
        if coordinate.z < floor.wrapping_add(2 * crate::util::lepton::LEPTONS_PER_LEVEL as i32) {
            // Phobos `WarheadTypeClass_AnimList_SplashList` (`0x48A551`): a
            // present per-warhead list replaces the global list; a present
            // empty list stays empty and selects nothing. With the Phobos
            // switch off the stock global list is used unchanged.
            let pick_random = rules.phobos() && warhead.phobos_anim.splash_list_pick_random;
            let name = if rules.phobos() {
                let names = warhead.phobos_anim.splash_list_names(rules);
                let selected = select_splash_name(&names, pick_random, rng, damage)?;
                interner.intern(selected)
            } else {
                let selected =
                    select_splash_name(&rules.combat_damage.splash_list, false, rng, damage)?;
                interner.intern(selected)
            };
            return Some(SelectedAnim {
                name,
                splashed: true,
            });
        }
    }
    // Ares hook 48A59A (100377E0): a current Ares storm's own warhead and
    // bolt explosion come first; no Ares storm is current without Ares.
    if let Some(name) = crate::sim::superweapon::lightning_storm::ares_bolt_explosion(
        &*interner,
        lightning_storm,
        rules,
        warhead,
    ) {
        return Some(SelectedAnim {
            name: interner.intern(name),
            splashed: false,
        });
    }
    // 48A594..48A5A6 compares the retained LightningWarhead pointer, then
    // returns WeatherConBoltExplosion (including its null default).
    if !rules.general.lightning_warhead.is_empty() && warhead.id == rules.general.lightning_warhead
    {
        if rules.general.weather_con_bolt_explosion.is_empty() {
            return None;
        }
        return Some(SelectedAnim {
            name: interner.intern(&rules.general.weather_con_bolt_explosion),
            splashed: false,
        });
    }
    // Phobos `SelectDamageAnimation_CritAnim` (`0x48A5B3`, ahead of the
    // AnimList count load and empty test at `0x48A5BB`): an active crit
    // replaces the damage animation with a `Crit.AnimList` entry while that
    // list stays off the affected targets, even when `AnimList=` is empty.
    if rules.phobos()
        && crit_active
        && !warhead.crit.anim_list().is_empty()
        && !warhead.crit.anim_on_affected_targets(rules.crit_globals())
    {
        let list = warhead.crit.anim_list();
        // `Crit.AnimList.PickRandom.Get(AnimList.PickRandom)`.
        let crit_pick_random = warhead.crit.anim_list_pick_random();
        let index = if warhead.em_effect || crit_pick_random {
            rng.next_range_i32_inclusive(
                0,
                i32::try_from(list.len() - 1).expect("native AnimList count fits i32"),
            ) as usize
        } else {
            // `std::min(size * 25 - 1, (size_t)nDamage) / 25`: the unsigned
            // cast sends a negative packet to the last entry.
            (list.len() * 25 - 1).min(damage as u32 as usize) / 25
        };
        return Some(SelectedAnim {
            name: interner.intern(&list[index]),
            splashed: false,
        });
    }
    if warhead.anim_list.is_empty() {
        return None;
    }
    let pick_random =
        warhead.em_effect || (rules.phobos() && warhead.phobos_anim.anim_list_pick_random);
    let name = if pick_random {
        let index = rng.next_range_i32_inclusive(
            0,
            i32::try_from(warhead.anim_list.len() - 1).expect("native AnimList count fits i32"),
        );
        &warhead.anim_list[index as usize]
    } else {
        damage_band(&warhead.anim_list, damage, 25)?
    };
    Some(SelectedAnim {
        name: interner.intern(name),
        splashed: false,
    })
}

/// Build the selected animation's sole delivery packet. The caller decides
/// when to construct it relative to its own damage and RNG operations.
pub(crate) fn explosion_effect(
    interner: &mut crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &crate::map::resolved_terrain::SharedCellDummy,
    lightning_storm: &LightningStorm,
    rules: &RuleSet,
    warhead: &WarheadType,
    damage: i32,
    land: i32,
    selection_coordinate: ProjectileCoord,
    placement: ProjectileCoord,
    crit_active: bool,
) -> Option<ExplosionEffect> {
    let shp_name = select(
        interner,
        rng,
        terrain,
        shared_cell_dummy,
        lightning_storm,
        rules,
        warhead,
        damage,
        land,
        selection_coordinate,
        crit_active,
    )?;
    Some(placed_effect(shp_name, placement))
}

/// `AnimExt::SetAnimOwnerHouseKind(pAnim, pInvoker, pVictim)` for this tail:
/// a `MakeInfantry=` type uses `MakeInfantryOwner`, a `CreateUnit=` type
/// overrides it with `CreateUnit.Owner`, and anything else keeps the invoker
/// House. `Random` draws one House in native array order. `Victim` is the
/// Bullet target's House, not the invoker.
fn anim_owner_house(
    interner: &crate::sim::intern::StringInterner,
    rng: &mut crate::sim::rng::SimRng,
    houses: &crate::sim::houses::Houses,
    rules: &RuleSet,
    type_id: InternedId,
    invoker: Option<InternedId>,
    victim: Option<InternedId>,
) -> Option<InternedId> {
    use crate::rules::ares_warhead::HouseSelector;
    let (make_owner, create_unit) = {
        let name = interner.resolve(type_id);
        rules
            .art()
            .anim_runtime_config(name)
            .map_or((None, None), |config| {
                (
                    (config.make_infantry > -1).then_some(config.phobos_make_infantry_owner),
                    config.phobos_create_unit,
                )
            })
    };
    let kind = create_unit
        .map(|(owner, _)| owner)
        .or(make_owner)
        .unwrap_or(HouseSelector::Default);
    let random_house = if kind == HouseSelector::Random {
        let order = houses.order();
        if order.is_empty() {
            None
        } else {
            let index = rng.next_range_i32_inclusive(0, order.len() as i32 - 1) as usize;
            order.get(index).copied()
        }
    } else {
        None
    };
    crate::sim::world::house_kind(
        interner,
        houses,
        kind,
        invoker,
        invoker,
        invoker,
        victim,
        rules,
        random_house,
    )
    .or(invoker)
}

/// Phobos' `BulletClass_Logics_DamageAnimSelected` (`0x469C46`) late tail:
/// place the animation against the cell floor, expand CreateAll lists, gate
/// on the shared creation interval, and scatter each constructed animation
/// independently. With the Phobos switch off this is the stock single
/// animation at the caller's already-scattered placement.
pub(crate) type BulletEffects = SmallVec<[ExplosionEffect; 1]>;

pub(crate) fn bullet_effects(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    context: &mut crate::sim::world::damage_consequences::ExplosionAdmissionContext<'_>,
    rules: &RuleSet,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    selection: SelectedAnim,
    inviso: bool,
    placement: ProjectileCoord,
    source_id: u64,
    crit_active: bool,
    invoker_house: Option<InternedId>,
    victim_house: Option<InternedId>,
) -> BulletEffects {
    // Kratos AnimExtHook `0x469C46` replaces the same tail as Phobos:
    // one animation at the already-chosen placement, carrying the bullet's
    // retained source house and living firing Techno
    // (`SetAnimOwner`/`SetAnimCreater`).
    if rules.kratos() {
        let owner_house = context.kratos_owner_house;
        let creator = context.kratos_creator;
        let mut effect = placed_effect(selection.name, placement);
        effect.owner_house = owner_house;
        effect.kratos_creator = creator;
        context.admit(effect);
        let mut effect = placed_effect(selection.name, placement);
        effect.owner_house = owner_house;
        effect.kratos_creator = creator;
        let mut effects = BulletEffects::new();
        effects.push(effect);
        return effects;
    }
    if !rules.phobos() {
        let mut effect = placed_effect(selection.name, placement);
        let admission = context.admit(placed_effect(selection.name, placement));
        // Resolve ownership after construction, so only a live MakeInfantry
        // animation can consume the Random house draw. The firer is both
        // invoker and killer, and a ground target has no victim house.
        if rules.ares_form()
            && let Some(id) = admission.anim
            && context
                .interner
                .anim_type_config(selection.name, rules)
                .is_some_and(|config| config.make_infantry >= 0)
        {
            super::destruction_effects::ares_set_make_inf_owner(
                context.substrate,
                context.interner,
                context.rng,
                context.houses,
                id,
                selection.name,
                invoker_house,
                victim_house,
                invoker_house,
                rules,
            );
            effect.owner_house = context
                .substrate
                .anims
                .get(id)
                .and_then(|a| a.owner_house());
        }
        return smallvec::smallvec![effect];
    }
    // `MapClass::GetCellFloorHeight 0x00578080` runs before the interval
    // queue. `PlayAnimAboveSurface` lifts the animation to the floor;
    // `PlayAnimUnderground=no` then drops it when the floor is still above
    // the result. Each constructed animation keeps `AnimZAdjust`.
    let cell_height = {
        let terrain = context.resolved_terrain.as_ref();
        crate::sim::projectile::projectile_ground_z(
            terrain,
            &effective_shared_cell_dummy(terrain, context.shared_cell_dummy),
            placement,
        )
    };
    let base_z = if warhead.phobos_anim.play_anim_above_surface {
        placement.z.max(cell_height)
    } else {
        placement.z
    };
    if cell_height > base_z && !warhead.phobos_anim.play_anim_underground {
        return BulletEffects::new();
    }
    let placement = ProjectileCoord::new(placement.x, placement.y, base_z);
    let z_adjust = warhead
        .phobos_anim
        .anim_z_adjust(&rules.phobos_warhead_anim);
    // Phobos' tail assigns `pOwner ? pOwner->Owner : BulletExt::FirerHouse`
    // to each constructed animation; the caller supplies that house.

    let interval = if selection.splashed {
        warhead.phobos_anim.splash_list_creation_interval
    } else {
        warhead.phobos_anim.anim_list_creation_interval
    };
    // Phobos uses the Techno's shared counter only for a positive interval
    // with a live owner; otherwise the warhead type owns it. The gate runs
    // before any list expansion so a skipped detonation interns nothing.
    let allowed = if interval > 0
        && let Some(source) = context.substrate.entities.get_mut(source_id)
    {
        source.warhead_anim_interval_allows(interval)
    } else {
        context
            .warhead_anim_runtime
            .interval_allows(warhead_ref, interval)
    };
    if !allowed {
        return BulletEffects::new();
    }

    // Phobos replaces its single selected type only when the relevant
    // CreateAll key is on; an expansion whose list is empty then creates
    // nothing (e.g. the lightning override with an empty AnimList) instead of
    // falling back to the selected type.
    let create_all_types: Option<SmallVec<[InternedId; 1]>> = if selection.splashed {
        warhead.phobos_anim.splash_list_create_all.then(|| {
            warhead
                .phobos_anim
                .splash_list_names(rules)
                .into_iter()
                .map(|name| context.interner.intern(name))
                .collect()
        })
    } else {
        let crit_replaces = crit_active
            && !warhead.crit.anim_list().is_empty()
            && !warhead.crit.anim_on_affected_targets(rules.crit_globals());
        if crit_replaces {
            warhead
                .crit
                .anim_list_create_all
                .unwrap_or(warhead.phobos_anim.anim_list_create_all)
                .then(|| {
                    warhead
                        .crit
                        .anim_list()
                        .iter()
                        .map(|name| context.interner.intern(name))
                        .collect()
                })
        } else {
            warhead.phobos_anim.anim_list_create_all.then(|| {
                warhead
                    .anim_list
                    .iter()
                    .map(|name| context.interner.intern(name))
                    .collect()
            })
        }
    };
    let types = create_all_types.unwrap_or_else(|| {
        let mut types = SmallVec::new();
        types.push(selection.name);
        types
    });

    let (scatter_min, scatter_max) = if selection.splashed {
        (
            warhead.phobos_anim.splash_list_scatter_min,
            warhead.phobos_anim.splash_list_scatter_max,
        )
    } else {
        (
            warhead.phobos_anim.anim_list_scatter_min,
            warhead.phobos_anim.anim_list_scatter_max,
        )
    };
    let allow_scatter = allow_phobos_scatter(scatter_min, scatter_max, inviso);
    let mut effects = BulletEffects::with_capacity(types.len());
    // Phobos `Hooks.DetonateLogics.cpp:383-412`: per animation, scatter ->
    // `GameCreate<AnimClass>` (constructor RNG) -> `SetAnimOwnerHouseKind`
    // (random House RNG). Admitting each animation before selecting its owner
    // keeps both draw orders identical to Phobos.
    for type_id in types {
        let coordinate = if allow_scatter {
            let distance = phobos_scatter_distance(&mut *context.rng, scatter_min, scatter_max);
            let terrain = context.resolved_terrain.as_ref();
            let grid =
                crate::sim::world::cell_grid(playfield_bounds, playfield_size_height, terrain);
            let (x, y) = super::inviso_scatter::random_direction_coord(
                grid,
                &mut *context.rng,
                placement.x,
                placement.y,
                distance,
                super::inviso_scatter::RandomDirectionSnap::Preserve,
            );
            ProjectileCoord::new(x, y, placement.z)
        } else {
            placement
        };
        let invoker = (rules.phobos() && source_id != crate::sim::combat::RAD_NO_ATTACKER)
            .then_some(source_id);
        let mut admitted_effect = placed_effect_with_z_adjust(type_id, coordinate, z_adjust);
        // Phobos `BulletClass_Logics_DamageAnimSelected` (`0x469C46`):
        // `SetInvoker(pOwner)` with the bullet's firing Techno.
        admitted_effect.invoker = invoker;
        let admission = context.admit(admitted_effect);
        let owner_house = anim_owner_house(
            &*context.interner,
            &mut *context.rng,
            &*context.houses,
            rules,
            type_id,
            invoker_house,
            victim_house,
        );
        context.apply_anim_owner_house(type_id, admission.anim, owner_house);
        let mut effect = placed_effect_with_z_adjust(type_id, coordinate, z_adjust);
        effect.owner_house = owner_house;
        effect.invoker = invoker;
        effects.push(effect);
    }
    effects
}

pub(crate) fn placed_effect(shp_name: InternedId, placement: ProjectileCoord) -> ExplosionEffect {
    placed_effect_with_z_adjust(
        shp_name,
        placement,
        crate::sim::anim_class::COMBAT_EXPLOSION_Z_ADJUST,
    )
}

pub(crate) fn placed_effect_with_z_adjust(
    shp_name: InternedId,
    placement: ProjectileCoord,
    z_adjust: i32,
) -> ExplosionEffect {
    let (rx, ry, sub_x, sub_y, world_z) = projectile_impact_cell(placement);
    ExplosionEffect {
        shp_name,
        rx,
        ry,
        sub_x,
        sub_y,
        z: impact_z_byte(world_z.div_euclid(crate::util::lepton::LEPTONS_PER_LEVEL as i32)),
        world_z,
        z_adjust,
        owner_house: None,
        invoker: None,
        kratos_creator: None,
        death: None,
    }
}

/// Narrow an impact z into the byte the presentation path carries it in.
///
/// The projection that turns that byte into a pixel decodes it with `as i8`
/// (`util::lepton::lepton_to_screen`), so the byte is a *signed* level count
/// and the only correct saturation is into `i8` range: clamping into `u8`
/// range instead would let 200 through, which decodes as -56 levels and throws
/// the sprite most of a screen away.
///
/// Known mismatch, outside this file: the sprite depth key reads the same byte
/// as unsigned. The two readings agree over 0..=127, which covers every map
/// height, so it is latent — but a negative impact z would sort by one rule
/// and draw by the other.
pub(crate) fn impact_z_byte(impact_z: i32) -> u8 {
    impact_z.clamp(i32::from(i8::MIN), i32::from(i8::MAX)) as i8 as u8
}

pub(crate) fn projectile_impact_cell(
    impact: ProjectileCoord,
) -> (u16, u16, SimFixed, SimFixed, i32) {
    let (rx, sub_x) = crate::util::lepton::split_lepton_axis(impact.x);
    let (ry, sub_y) = crate::util::lepton::split_lepton_axis(impact.y);
    (rx, ry, sub_x, sub_y, impact.z)
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::sim::rng::SimRng;
    use serde_json::Value;

    #[test]
    fn projectile_impact_cell_preserves_signed_native_cell_and_subcell() {
        // AreaDamage489309..489330 truncates each signed Coord component
        // toward zero and stores AX. Keep the signed remainder so its exact
        // distance/layer point survives that packed-cell representation.
        for (point, expected_cell, expected_subcell) in [
            ((-257, -511), (-1_i16, -1_i16), (-1, -255)),
            ((-1, -255), (0, 0), (-1, -255)),
            ((-128_128, 5_248), (-500, 20), (-128, 128)),
            ((2_694, 5_253), (10, 20), (134, 133)),
        ] {
            let (rx, ry, sub_x, sub_y, z) =
                projectile_impact_cell(ProjectileCoord::new(point.0, point.1, 209));
            assert_eq!((rx as i16, ry as i16), expected_cell, "{point:?}");
            assert_eq!(
                (sub_x.to_num::<i32>(), sub_y.to_num::<i32>()),
                expected_subcell,
                "{point:?}"
            );
            assert_eq!(
                (
                    i32::from(rx as i16) * 256 + sub_x.to_num::<i32>(),
                    i32::from(ry as i16) * 256 + sub_y.to_num::<i32>()
                ),
                point
            );
            assert_eq!(z, 209);
        }
    }

    #[test]
    fn dummy_land_survives_misses_and_resets_at_native_resize() {
        let native: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/ifv_select_anim.json",
        ))
        .unwrap();
        let mut world = Simulation::new();
        let dummy = crate::sim::world::effective_shared_cell_dummy(
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
        );
        let rows = native["dummy_land_controls"].as_array().unwrap();
        assert_eq!(dummy.land_type(), rows[0]["land"].as_i64().unwrap() as i32);
        let clean_hash = world.state_hash();
        for row in &rows[1..4] {
            dummy.test_set_land_type(row["supplied_land"].as_i64().unwrap() as i32);
            assert_eq!(
                land_at(
                    world.map.resolved_terrain.as_ref(),
                    &world.map.shared_cell_dummy,
                    ProjectileCoord::new(1_000_000, 0, 0)
                ),
                row["land"].as_i64().unwrap() as i32
            );
            assert_eq!(serde_json::json!(dummy.snapshot().coord), row["coord"]);
            assert_eq!(dummy.fork_query_identity().land_type(), dummy.land_type());
            let prepared = crate::map::resolved_terrain::SharedCellDummy::fresh();
            prepared.adopt_prepared_load_state(&dummy);
            assert_eq!(prepared.land_type(), dummy.land_type());
        }
        assert_ne!(
            world.state_hash(),
            clean_hash,
            "live fallback land affects subsequent impact choice"
        );
        crate::sim::world::reconstruct_cellclass_dummy_for_map_resize(
            &mut world.substrate.raw_cell_occupation,
            &mut world.substrate.base_reservations,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &mut world.trigger_runtime,
        );
        assert_eq!(dummy.land_type(), rows[4]["land"].as_i64().unwrap() as i32);
        assert_eq!(world.state_hash(), clean_hash);
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn first_ground_occupant_and_area_receipt_match_native_naval_selection() {
        use crate::map::entities::EntityCategory;
        use crate::rules::ini_parser::IniFile;
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::sim::game_entity::GameEntity;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::occupancy::{CellListInsertion, CellObjectMember};

        let Some((base, art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let native: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/ifv_select_anim.json",
        ))
        .unwrap();
        let rows = native["rows"].as_array().unwrap();
        let controls: Vec<_> = rows
            .iter()
            .filter(|row| row["input"]["building"] == true)
            .collect();
        assert_eq!(controls.len(), 5);
        for row in controls {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let naval = row["unit_naval"].as_bool().unwrap();
            let underwater = row["unit_underwater"].as_bool().unwrap();
            let mut layers = RulesLayerStack::new(base.clone());
            // Same yes/no overrides as the original FV UnitType reader in
            // the corpus. The legacy input label "building" means an object
            // was supplied; only nonbuilding=true selects its Building vtable.
            layers.push(
                RulesLayerKind::Scenario,
                IniFile::from_str(&format!(
                    "[FV]\nNaval={}\nUnderwater={}\n",
                    if naval { "yes" } else { "no" },
                    if underwater { "yes" } else { "no" },
                )),
            );
            let processed = layers.process_with_fixed_art(&art).unwrap();
            let rules = RuleSet::from_processed_rules(&processed).unwrap();
            let kind = rules.object("FV").unwrap();
            assert_eq!((kind.naval, kind.underwater), (naval, underwater));
            let mut world = Simulation::with_seed(31);
            for id in ["Americans", "FV", "DEST"] {
                crate::sim::intern::test_intern(id);
            }
            world.interner = crate::sim::intern::test_interner();
            let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
            let cell = terrain.cell_mut_for_test(10, 20).unwrap();
            cell.level = input["level"].as_u64().unwrap() as u8;
            cell.land_type = input["land"].as_i64().unwrap() as u8;
            cell.bridge_facts.raw_flags = input["flags"].as_u64().unwrap() as u32;
            world.install_resolved_terrain_for_new_map(terrain);
            let mut entity = GameEntity::test_default(1, "FV", "Americans", 10, 20);
            entity.set_category_for_test(if input["nonbuilding"] == true {
                EntityCategory::Structure
            } else {
                EntityCategory::Unit
            });
            let insertion = CellListInsertion::from_category(entity.category());
            world.substrate.entities.insert(entity);
            // Original fixture supplies Cell+E4 and the object/type pointer;
            // this uses the production retained-list owner at that boundary.
            // It does not claim native Unlimbo/Mark or placement admission.
            world
                .substrate
                .occupancy
                .add(10, 20, 1, MovementLayer::Ground, None, insertion);
            assert_eq!(
                world
                    .substrate
                    .occupancy
                    .cell_objects(10, 20, MovementLayer::Ground, None)
                    .next(),
                Some(CellObjectMember::Entity(1))
            );
            let coordinate = ProjectileCoord::new(2688, 5248, input["z"].as_i64().unwrap() as i32);
            let on_bridge = input["on_bridge"].as_bool().unwrap();
            let dispatched = input["direct"] == 0;
            let land = bullet_land(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.interner,
                &world.terrain_objects,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                &rules,
                coordinate,
                on_bridge,
                dispatched,
                false,
            );
            assert_eq!(
                land,
                row["passed"]["land"].as_i64().unwrap() as i32,
                "{name}"
            );
            let before = world.scenario_rng.logical_state();
            let selected = select(
                &mut world.interner,
                &mut world.scenario_rng,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                &world.lightning_storm,
                &rules,
                rules.warhead("HE").unwrap(),
                25,
                land,
                coordinate,
                false,
            );
            assert_eq!(
                selected.map(|id| world.interner.resolve(id)),
                row["selected"].as_str(),
                "{name}"
            );
            assert_eq!(
                world.scenario_rng.logical_state(),
                before,
                "{name} native RNG unchanged"
            );
            assert_eq!(row["rng_unchanged"], true);

            // Additional list-owner invariants from469B45..469B87, not new
            // native executable rows: neither a later object nor deck list
            // membership may replace the supplied first Ground object.
            if !naval {
                let naval_kind = rules.object("DEST").unwrap();
                assert!(naval_kind.naval && !naval_kind.underwater);
                world.substrate.entities.insert(GameEntity::test_default(
                    2,
                    "DEST",
                    "Americans",
                    10,
                    20,
                ));
                world.substrate.occupancy.add(
                    10,
                    20,
                    2,
                    MovementLayer::Ground,
                    None,
                    CellListInsertion::PrependNonBuilding,
                );
                // Reinsert the original nonnaval head in front of the new unit.
                world.substrate.occupancy.remove(10, 20, 1);
                world
                    .substrate
                    .occupancy
                    .add(10, 20, 1, MovementLayer::Ground, None, insertion);
                assert_eq!(
                    bullet_land(
                        &world.substrate.occupancy,
                        &world.substrate.entities,
                        &world.interner,
                        &world.terrain_objects,
                        world.map.resolved_terrain.as_ref(),
                        &world.map.shared_cell_dummy,
                        &rules,
                        coordinate,
                        on_bridge,
                        dispatched,
                        false
                    ),
                    land,
                    "later naval member"
                );
                world.substrate.occupancy.remove(10, 20, 2);
                world.substrate.occupancy.add(
                    10,
                    20,
                    2,
                    MovementLayer::Bridge,
                    None,
                    CellListInsertion::PrependNonBuilding,
                );
                assert_eq!(
                    bullet_land(
                        &world.substrate.occupancy,
                        &world.substrate.entities,
                        &world.interner,
                        &world.terrain_objects,
                        world.map.resolved_terrain.as_ref(),
                        &world.map.shared_cell_dummy,
                        &rules,
                        coordinate,
                        on_bridge,
                        dispatched,
                        false
                    ),
                    land,
                    "naval deck member"
                );
                for height in [207, 208, 209] {
                    let height_name = format!("caller_flags0_height{height}");
                    let expected = rows
                        .iter()
                        .find(|r| r["input"]["name"] == height_name)
                        .unwrap();
                    let probe = ProjectileCoord::new(
                        2688,
                        5248,
                        expected["input"]["z"].as_i64().unwrap() as i32,
                    );
                    assert_eq!(
                        bullet_land(
                            &world.substrate.occupancy,
                            &world.substrate.entities,
                            &world.interner,
                            &world.terrain_objects,
                            world.map.resolved_terrain.as_ref(),
                            &world.map.shared_cell_dummy,
                            &rules,
                            probe,
                            false,
                            true,
                            false
                        ),
                        expected["passed"]["land"].as_i64().unwrap() as i32,
                        "{height_name} with nonnaval head"
                    );
                }
            }
        }
    }

    #[test]
    fn selection_and_bullet_height_match_original_executed_controls() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules() else {
            return;
        };
        let native: Value = serde_json::from_str(crate::test_fixture::text(
            "tools/projectile_oracle/ifv_select_anim.json",
        ))
        .unwrap();
        assert_eq!(native["rows"].as_array().unwrap().len(), 48);
        for row in native["rows"].as_array().unwrap() {
            let input = &row["input"];
            let name = input["name"].as_str().unwrap();
            let mut world = Simulation::with_seed(31);
            let mut terrain = crate::map::resolved_terrain::test_flat_ground_grid(32);
            let cell = terrain.cell_mut_for_test(10, 20).unwrap();
            cell.level = input["level"].as_u64().unwrap() as u8;
            cell.land_type = input["land"].as_i64().unwrap() as u8;
            cell.bridge_facts.raw_flags = input["flags"].as_u64().unwrap() as u32;
            world.install_resolved_terrain_for_new_map(terrain);
            let coordinate = ProjectileCoord::new(2688, 5248, input["z"].as_i64().unwrap() as i32);
            // Unit occupancy/type bytes are independently supplied in the
            // caller corpus. Here selection consumes the actual passed land;
            // the plain height rows also exercise our production caller probe.
            let land = row["passed"]["land"].as_i64().unwrap() as i32;
            if input["route"] == "caller"
                && !input.get("unit").is_some_and(|v| v == true)
                && !name.contains("unit")
            {
                assert_eq!(
                    bullet_land(
                        &world.substrate.occupancy,
                        &world.substrate.entities,
                        &world.interner,
                        &world.terrain_objects,
                        world.map.resolved_terrain.as_ref(),
                        &world.map.shared_cell_dummy,
                        &rules,
                        coordinate,
                        input["on_bridge"].as_bool().unwrap(),
                        input["direct"] == 0,
                        false
                    ),
                    land,
                    "{name} caller land"
                );
            }
            let mut warhead = rules.warhead("HE").unwrap().clone();
            // Reader controls are tested by select_anim_inputs; these bytes
            // are the original retained inputs to this executable comparison.
            warhead.conventional = row["conventional"].as_bool().unwrap();
            warhead.em_effect = row["em_effect"].as_bool().unwrap();
            let actual = if input["null_warhead"] == true {
                None
            } else {
                select(
                    &mut world.interner,
                    &mut world.scenario_rng,
                    world.map.resolved_terrain.as_ref(),
                    &world.map.shared_cell_dummy,
                    &world.lightning_storm,
                    &rules,
                    &warhead,
                    input["damage"].as_i64().unwrap() as i32,
                    land,
                    coordinate,
                    false,
                )
            };
            assert_eq!(
                actual.map(|id| world.interner.resolve(id)),
                row["selected"].as_str(),
                "{name}"
            );
            let hex = world.scenario_rng.native_state_hex();
            let bytes: Vec<u8> = hex
                .as_bytes()
                .as_chunks::<2>()
                .0
                .iter()
                .map(|digits| u8::from_str_radix(std::str::from_utf8(digits).unwrap(), 16).unwrap())
                .collect();
            assert_eq!(
                crate::util::sha256::sha256_hex(&bytes),
                row["rng_after_sha256"].as_str().unwrap(),
                "{name} full RNG"
            );
            assert_eq!(
                world.scenario_rng.state() == SimRng::new(31).state(),
                row["rng_unchanged"].as_bool().unwrap(),
                "{name}"
            );
        }
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod phobos_enhancement_tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::house_state::HouseState;

    fn animation_rules(keys: &str, splash_global: &str, general: &str) -> RuleSet {
        animation_rules_with_audio(keys, splash_global, general, "")
    }

    fn animation_rules_with_audio(
        keys: &str,
        splash_global: &str,
        general: &str,
        audio: &str,
    ) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\n{general}\n[AudioVisual]\n{audio}\n\
             [CombatDamage]\nSplashList={splash_global}\n\
             [Warheads]\n0=WH\n\
             [Animations]\n0=A\n1=B\n2=C\n3=D\n4=G1\n5=G2\n\
             [WH]\nAnimList=A,B\nConventional=yes\n{keys}\n"
        ));
        RuleSet::from_ini(&ini).unwrap()
    }

    fn animated_rules(keys: &str, general: &str, art: &IniFile) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[Clear]\nBuildable=yes\n\
             [Water]\nBuildable=no\nFoot=0%\nTrack=0%\nFloat=100%\nHover=100%\n\
             [General]\n{general}\n[CombatDamage]\nSplashList=G1\n\
             [VehicleTypes]\n0=DEST\n\
             [DEST]\nStrength=300\nArmor=heavy\nSpeed=6\nSpeedType=Float\nNaval=yes\nPrimary=Gun\n\
             [WeaponTypes]\n0=Gun\n\
             [Gun]\nDamage=100\nROF=50\nRange=10\nProjectile=Shell\nWarhead=WH\n\
             [Projectiles]\n0=Shell\n[Shell]\nInviso=no\n\
             [Warheads]\n0=WH\n\
             [Animations]\n0=A\n1=G1\n2=B\n\
             [WH]\nAnimList=A\nSplashList=G1\nConventional=yes\nCellSpread=1\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{keys}\n"
        ));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, art).unwrap();
        let mut art_registry = ArtRegistry::from_ini(art);
        for name in ["A", "B", "G1"] {
            if art.section(name).is_some() {
                art_registry.bind_anim_frame_count_for_test(name, 1);
            }
        }
        rules.install_art_data(art_registry);
        rules
    }

    fn name(interner: &crate::sim::intern::StringInterner, id: InternedId) -> String {
        interner.resolve(id).to_owned()
    }

    #[test]
    fn inviso_splash_and_one_sided_scatter_match_the_native_gate() {
        assert!(allow_phobos_scatter(-1, -1, true));
        assert!(!allow_phobos_scatter(-1, -1, false));
        assert!(allow_phobos_scatter(-1, 1, false));

        let mut rng = crate::sim::rng::SimRng::new(7);
        let before = rng.state();
        assert_eq!(phobos_scatter_distance(&mut rng, -1, -1), 32);
        assert_eq!(rng.state(), before, "the default distance draws nothing");

        let mut expected = crate::sim::rng::SimRng::new(11);
        let expected_distance = expected.next_range_i32_inclusive(-1, 256);
        let mut actual = crate::sim::rng::SimRng::new(11);
        assert_eq!(
            phobos_scatter_distance(&mut actual, -1, 256),
            expected_distance,
            "an unset bound keeps the -1 lepton sentinel"
        );
        assert_eq!(actual.state(), expected.state());
    }

    #[test]
    fn an_empty_splash_list_still_consumes_the_pick_random_draw() {
        let empty: [&str; 0] = [];
        let mut rng = crate::sim::rng::SimRng::new(7);
        let before = rng.state();
        assert!(select_splash_name(&empty, true, &mut rng, 35).is_none());
        assert_ne!(rng.state(), before);
    }

    fn run_effects(
        world: &mut Simulation,
        rules: &RuleSet,
        selection: SelectedAnim,
        placement: ProjectileCoord,
    ) -> BulletEffects {
        run_effects_for(world, rules, selection, placement, 0)
    }

    fn run_effects_for(
        world: &mut Simulation,
        rules: &RuleSet,
        selection: SelectedAnim,
        placement: ProjectileCoord,
        source_id: u64,
    ) -> BulletEffects {
        let warhead_ref = world.interner.intern("WH");
        let playfield_bounds = world.playfield_bounds();
        let playfield_size_height = world.playfield_size_height();
        let mut admission = admission_context(world, rules);
        bullet_effects(
            playfield_bounds,
            playfield_size_height,
            &mut admission,
            rules,
            rules.warhead("WH").unwrap(),
            warhead_ref,
            selection,
            false,
            placement,
            source_id,
            false,
            None,
            None,
        )
    }

    fn admission_context<'a>(
        world: &'a mut Simulation,
        rules: &'a RuleSet,
    ) -> crate::sim::world::damage_consequences::ExplosionAdmissionContext<'a> {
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
            houses: &mut world.houses,
            effect_anims: &world.effect_anims,
            resolved_terrain: &mut world.map.resolved_terrain,
            shared_cell_dummy: &world.map.shared_cell_dummy,
            overlay_grid: &mut world.map.overlay_grid,
            smudge_grid_slot: &mut world.map.smudge_grid,
            dirty_cells: &mut world.dirty_cells,
            alpha_shapes: &mut world.alpha_shapes,
            rules,
            kratos_owner_house: None,
            kratos_creator: None,
        }
    }

    fn ship_water_arena(rules: &RuleSet) -> (Simulation, u64) {
        let mut sim = crate::sim::arena_fixture::rival_water_arena(rules, 7, 20);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, rules);
        sim.resolve_type_handles(rules);
        let ship = sim
            .spawn_object("DEST", "Americans", 10, 10, 0, rules)
            .expect("a ship enters the water arena");
        (sim, ship)
    }

    fn ship_world_detonation_anim_names(rules: &RuleSet) -> Vec<String> {
        let (mut sim, ship) = ship_water_arena(rules);
        let payload = crate::sim::projectile::ProjectilePayload::new(
            100,
            sim.interner.intern("WH"),
            Some(sim.interner.intern("Shell")),
            false,
        )
        .with_installed_weapon(Some(sim.interner.intern("Gun")))
        .with_source_house(sim.interner.get("Russians"));
        sim.commit_projectile_detonations(
            rules,
            None,
            &[crate::sim::projectile::ProjectileDetonation {
                projectile_id: 1,
                source_id: 0,
                target: crate::sim::projectile::ProjectileTarget::Entity(ship),
                impact: ProjectileCoord::new(10 * 256 + 128, 10 * 256 + 128, 0),
                payload,
                reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
            }],
            &mut crate::sim::world::FrameEffects::default(),
        );
        let mut names: Vec<_> = sim
            .anims()
            .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_owned())
            .collect();
        names.sort();
        names
    }

    fn ship_water_bullet_land(rules: &RuleSet) -> i32 {
        let (sim, _ship) = ship_water_arena(rules);
        let ignore = rules
            .warhead("WH")
            .unwrap()
            .phobos_anim
            .conventional_ignore_units(&rules.phobos_warhead_anim);
        bullet_land(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.map.resolved_terrain.as_ref(),
            &sim.map.shared_cell_dummy,
            rules,
            ProjectileCoord::new(10 * 256 + 128, 10 * 256 + 128, 0),
            false,
            true,
            ignore,
        )
    }

    #[test]
    fn zero_damage_pick_random_and_create_all() {
        let plain = animation_rules("", "", "");
        let mut world = Simulation::with_seed(7);
        assert!(
            select_with_context(
                &mut world.interner,
                &mut world.scenario_rng,
                world.map.resolved_terrain.as_ref(),
                &world.map.shared_cell_dummy,
                &world.lightning_storm,
                &plain,
                plain.warhead("WH").unwrap(),
                0,
                0,
                ProjectileCoord::new(0, 0, 0),
                false,
            )
            .is_none(),
            "zero damage is silent without CreateAnimsOnZeroDamage"
        );

        let zero = animation_rules("CreateAnimsOnZeroDamage=yes\n", "", "");
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &zero,
            zero.warhead("WH").unwrap(),
            0,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .expect("zero damage creates the first AnimList entry");
        assert_eq!(name(&world.interner, selected.name), "A");

        let random = animation_rules(
            "CreateAnimsOnZeroDamage=yes\nAnimList.PickRandom=yes\n",
            "",
            "",
        );
        let mut world = Simulation::with_seed(7);
        let before = world.scenario_rng.native_state_hex();
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &random,
            random.warhead("WH").unwrap(),
            0,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .unwrap();
        assert_ne!(world.scenario_rng.native_state_hex(), before);
        assert!(matches!(
            name(&world.interner, selected.name).as_str(),
            "A" | "B"
        ));

        let all = animation_rules("AnimList.CreateAll=yes\n", "", "");
        let mut world = Simulation::with_seed(7);
        let selection = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &all,
            all.warhead("WH").unwrap(),
            50,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .unwrap();
        let warhead_ref = world.interner.intern("WH");
        let playfield_bounds = world.playfield_bounds();
        let playfield_size_height = world.playfield_size_height();
        let effects = {
            let mut admission = admission_context(&mut world, &all);
            bullet_effects(
                playfield_bounds,
                playfield_size_height,
                &mut admission,
                &all,
                all.warhead("WH").unwrap(),
                warhead_ref,
                selection,
                false,
                ProjectileCoord::new(2_560, 5_120, 0),
                0,
                false,
                None,
                None,
            )
        };
        assert_eq!(
            effects
                .iter()
                .map(|effect| name(&world.interner, effect.shp_name))
                .collect::<Vec<_>>(),
            vec!["A", "B"]
        );
    }

    #[test]
    fn phobos_master_switch_off_keeps_stock_selection() {
        let rules = animation_rules(
            "AnimList.PickRandom=yes\nAnimList.CreateAll=yes\n",
            "G1,G2",
            "Phobos=no",
        );
        assert!(!rules.phobos(), "the master switch keeps Phobos off");
        let mut world = Simulation::with_seed(7);
        let before = world.scenario_rng.native_state_hex();
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .unwrap();
        assert_eq!(name(&world.interner, selected.name), "B");
        assert_eq!(
            world.scenario_rng.native_state_hex(),
            before,
            "PickRandom stays inert with Phobos off"
        );
        let effects = run_effects(
            &mut world,
            &rules,
            selected,
            ProjectileCoord::new(2_560, 5_120, 0),
        );
        assert_eq!(effects.len(), 1, "CreateAll stays inert with Phobos off");
        assert_eq!(name(&world.interner, effects[0].shp_name), "B");
    }

    #[test]
    fn splash_list_override_and_create_all() {
        let rules = animation_rules("SplashList=C,D\nSplashList.CreateAll=yes\n", "G1,G2", "");
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            2,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .expect("a water hit selects the per-warhead SplashList");
        assert!(selected.splashed);
        assert_eq!(name(&world.interner, selected.name), "D");
        let effects = run_effects(
            &mut world,
            &rules,
            selected,
            ProjectileCoord::new(2_560, 5_120, 0),
        );
        assert_eq!(
            effects
                .iter()
                .map(|effect| name(&world.interner, effect.shp_name))
                .collect::<Vec<_>>(),
            vec!["C", "D"]
        );
    }

    #[test]
    fn splash_list_pick_random_selects_a_non_empty_entry() {
        let rules = animation_rules(
            "SplashList=C,D\nSplashList.PickRandom=yes\n",
            "G1,G2",
            "Phobos=yes",
        );
        let mut world = Simulation::with_seed(7);
        let before = world.scenario_rng.native_state_hex();
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            2,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .expect("a water hit selects the per-warhead SplashList");
        assert!(selected.splashed);
        assert!(matches!(
            name(&world.interner, selected.name).as_str(),
            "C" | "D"
        ));
        assert_ne!(
            world.scenario_rng.native_state_hex(),
            before,
            "PickRandom draws once for a non-empty SplashList"
        );
        let effects = run_effects(
            &mut world,
            &rules,
            selected,
            ProjectileCoord::new(2_560, 5_120, 0),
        );
        assert_eq!(effects.len(), 1);
        assert_eq!(
            name(&world.interner, effects[0].shp_name),
            name(&world.interner, selected.name)
        );
    }

    #[test]
    fn splash_list_scatter_min_max_moves_a_water_anim() {
        let placement = ProjectileCoord::new(2_688, 2_688, 0);
        let unscattered = animation_rules("SplashList=C\n", "G1,G2", "Phobos=yes");
        let scattered = animation_rules(
            "SplashList=C\nSplashList.ScatterMin=1\nSplashList.ScatterMax=1\n",
            "G1,G2",
            "Phobos=yes",
        );
        let mut plain_world = Simulation::with_seed(7);
        let plain_selected = SelectedAnim {
            name: plain_world.interner.intern("C"),
            splashed: true,
        };
        let plain = run_effects(&mut plain_world, &unscattered, plain_selected, placement);
        let mut scatter_world = Simulation::with_seed(7);
        let scatter_selected = SelectedAnim {
            name: scatter_world.interner.intern("C"),
            splashed: true,
        };
        let scattered_effects =
            run_effects(&mut scatter_world, &scattered, scatter_selected, placement);
        assert_eq!(plain.len(), 1);
        assert_eq!(scattered_effects.len(), 1);
        assert_ne!(
            (plain[0].rx, plain[0].ry),
            (scattered_effects[0].rx, scattered_effects[0].ry),
            "SplashList.ScatterMin/Max moves the water animation"
        );
        assert_ne!(
            plain_world.scenario_rng.native_state_hex(),
            scatter_world.scenario_rng.native_state_hex()
        );
    }

    #[test]
    fn splash_list_creation_interval_skips_water_detonations() {
        let rules = animation_rules(
            "SplashList=C,D\nSplashList.CreationInterval=2\n",
            "G1,G2",
            "Phobos=yes",
        );
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            2,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .unwrap();
        assert!(selected.splashed);
        let placement = ProjectileCoord::new(2_688, 2_688, 0);
        assert_eq!(
            run_effects(&mut world, &rules, selected, placement).len(),
            1
        );
        assert!(
            run_effects(&mut world, &rules, selected, placement).is_empty(),
            "the SplashList interval skips the next water detonation"
        );
        assert!(run_effects(&mut world, &rules, selected, placement).is_empty());
        assert_eq!(
            run_effects(&mut world, &rules, selected, placement).len(),
            1
        );
    }

    #[test]
    fn create_all_empty_expansion_creates_nothing() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [Warheads]\n0=WH\n\
             [Animations]\n0=A\n\
             [WH]\nAnimList=\nConventional=yes\nAnimList.CreateAll=yes\n",
        ))
        .unwrap();
        let mut world = Simulation::with_seed(7);
        let selected = SelectedAnim {
            name: world.interner.intern("A"),
            splashed: false,
        };
        let effects = run_effects(
            &mut world,
            &rules,
            selected,
            ProjectileCoord::new(2_560, 5_120, 0),
        );
        assert!(
            effects.is_empty(),
            "CreateAll with an empty AnimList replaces the selection with nothing"
        );
    }

    #[test]
    fn play_anim_above_surface_lifts_a_below_surface_anim_to_the_cell_floor() {
        let above = animation_rules(
            "PlayAnimAboveSurface=yes\nAnimZAdjust=4\n",
            "",
            "Phobos=yes",
        );
        let mut world = Simulation::with_seed(7);
        let selected = SelectedAnim {
            name: world.interner.intern("A"),
            splashed: false,
        };
        let effects = run_effects(
            &mut world,
            &above,
            selected,
            ProjectileCoord::new(2_688, 2_688, -200),
        );
        assert_eq!(effects.len(), 1);
        assert_eq!(
            effects[0].z, 0,
            "PlayAnimAboveSurface lifts to the cell floor"
        );
    }

    #[test]
    fn play_anim_underground_no_drops_a_below_surface_anim() {
        let underground_no = animation_rules("PlayAnimUnderground=no\n", "", "Phobos=yes");
        let mut world = Simulation::with_seed(7);
        let selected = SelectedAnim {
            name: world.interner.intern("A"),
            splashed: false,
        };
        let effects = run_effects(
            &mut world,
            &underground_no,
            selected,
            ProjectileCoord::new(2_688, 2_688, -200),
        );
        assert!(
            effects.is_empty(),
            "PlayAnimUnderground=no drops an anim below the surface"
        );
    }

    #[test]
    fn anim_z_adjust_overrides_and_defaults_to_the_global_warhead_adjust() {
        let local = animation_rules(
            "PlayAnimAboveSurface=yes\nAnimZAdjust=4\n",
            "",
            "Phobos=yes",
        );
        let mut world = Simulation::with_seed(7);
        let selected = SelectedAnim {
            name: world.interner.intern("A"),
            splashed: false,
        };
        let effects = run_effects(
            &mut world,
            &local,
            selected,
            ProjectileCoord::new(2_688, 2_688, -200),
        );
        assert_eq!(effects[0].z_adjust, 4, "AnimZAdjust overrides the global");

        let global = animation_rules_with_audio("", "", "Phobos=yes", "WarheadAnimZAdjust=-7");
        let mut world = Simulation::with_seed(7);
        let effects = run_effects(
            &mut world,
            &global,
            selected,
            ProjectileCoord::new(2_688, 2_688, 0),
        );
        assert_eq!(
            effects[0].z_adjust, -7,
            "WarheadAnimZAdjust supplies the default"
        );
    }

    /// Phobos `AnimZAdjust=0` is a set override of the global
    /// `WarheadAnimZAdjust=` (default -15), carried by every animation the
    /// bullet creates (CreateAll AnimList and SplashList members).
    #[test]
    fn anim_z_adjust_zero_overrides_global_for_bullet_create_all_and_splash() {
        let rules = animation_rules(
            "AnimList.CreateAll=yes\nSplashList=C,D\nSplashList.CreateAll=yes\nAnimZAdjust=0\n",
            "",
            "Phobos=yes\nWarheadAnimZAdjust=-15",
        );
        let mut world = Simulation::with_seed(7);
        let selected = SelectedAnim {
            name: world.interner.intern("A"),
            splashed: false,
        };
        let effects = run_effects(
            &mut world,
            &rules,
            selected,
            ProjectileCoord::new(2_688, 2_688, 0),
        );
        assert!(effects.len() >= 2, "CreateAll expands the warhead AnimList");
        assert!(
            effects.iter().all(|effect| effect.z_adjust == 0),
            "explicit AnimZAdjust=0 overrides WarheadAnimZAdjust=-15"
        );

        let mut splash_world = Simulation::with_seed(7);
        let splash_selected = SelectedAnim {
            name: splash_world.interner.intern("C"),
            splashed: true,
        };
        let splash = run_effects(
            &mut splash_world,
            &rules,
            splash_selected,
            ProjectileCoord::new(2_688, 2_688, 0),
        );
        assert!(splash.len() >= 2, "CreateAll expands the SplashList");
        assert!(
            splash.iter().all(|effect| effect.z_adjust == 0),
            "SplashList animations keep the explicit zero adjustment"
        );

        let default = animation_rules_with_audio("", "", "Phobos=yes", "");
        let mut default_world = Simulation::with_seed(7);
        let default_selected = SelectedAnim {
            name: default_world.interner.intern("A"),
            splashed: false,
        };
        let default_effects = run_effects(
            &mut default_world,
            &default,
            default_selected,
            ProjectileCoord::new(2_688, 2_688, 0),
        );
        assert!(
            default_effects.iter().all(|effect| effect.z_adjust == -15),
            "the unset global keeps Phobos' constructor default -15"
        );
    }

    #[test]
    fn global_create_anims_on_zero_damage_fallback_runs_in_selection() {
        let rules = animation_rules("", "", "Phobos=yes\nCreateAnimsOnZeroDamage=yes");
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            0,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .expect("[General] CreateAnimsOnZeroDamage=yes admits zero damage");
        assert_eq!(name(&world.interner, selected.name), "A");
    }

    #[test]
    fn anim_z_adjust_zero_with_zero_damage_reaches_the_final_anim_object() {
        let art = IniFile::from_str(
            "[A]\nRate=100\nZAdjust=7\n[B]\nRate=100\nZAdjust=3\n[G1]\nRate=100\nZAdjust=9\n",
        );
        let rules = animated_rules(
            "AnimZAdjust=0\n",
            "Phobos=yes\nCreateAnimsOnZeroDamage=yes\nWarheadAnimZAdjust=-15",
            &art,
        );
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            0,
            0,
            ProjectileCoord::new(2_688, 2_688, 0),
            false,
        )
        .expect("zero damage selects an AnimList entry with CreateAnimsOnZeroDamage");
        let effects = run_effects(
            &mut world,
            &rules,
            selected,
            ProjectileCoord::new(2_688, 2_688, 0),
        );
        assert_eq!(effects.len(), 1);
        assert_eq!(
            effects[0].z_adjust, 0,
            "AnimZAdjust=0 overrides WarheadAnimZAdjust=-15 in the effect packet"
        );
        let anims: Vec<(String, i32)> = world
            .anims()
            .map(|(_, anim)| (name(&world.interner, anim.type_id()), anim.z_adjust()))
            .collect();
        assert!(
            anims
                .iter()
                .any(|(type_name, z_adjust)| type_name == "A" && *z_adjust == 7),
            "the final AnimObject takes the anim art ZAdjust rather than the global -15: {anims:?}"
        );
    }

    fn ship_water_art() -> IniFile {
        IniFile::from_str("[DEST]\nImage=DEST\n[A]\nRate=900\n[G1]\nRate=900\n[B]\nRate=900\n")
    }

    #[test]
    fn conventional_ignore_units_off_keeps_ground_bullet_land_at_water() {
        let rules = animated_rules(
            "Conventional.IgnoreUnits=no\n",
            "Phobos=yes",
            &ship_water_art(),
        );
        assert!(
            !rules
                .warhead("WH")
                .unwrap()
                .phobos_anim
                .conventional_ignore_units(&rules.phobos_warhead_anim)
        );
        assert_eq!(ship_water_bullet_land(&rules), -1);
    }

    #[test]
    fn conventional_ignore_units_on_selects_water_bullet_land() {
        let rules = animated_rules(
            "Conventional.IgnoreUnits=yes\n",
            "Phobos=yes",
            &ship_water_art(),
        );
        assert!(
            rules
                .warhead("WH")
                .unwrap()
                .phobos_anim
                .conventional_ignore_units(&rules.phobos_warhead_anim)
        );
        assert_eq!(ship_water_bullet_land(&rules), 2);
    }

    #[test]
    fn creation_interval_gates_repeated_detonations() {
        let rules = animation_rules(
            "AnimList.CreateAll=yes\nAnimList.CreationInterval=2\n",
            "",
            "",
        );
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .unwrap();
        let placement = ProjectileCoord::new(2_560, 5_120, 0);
        assert_eq!(
            run_effects(&mut world, &rules, selected, placement).len(),
            2
        );
        assert!(run_effects(&mut world, &rules, selected, placement).is_empty());
        assert!(run_effects(&mut world, &rules, selected, placement).is_empty());
        assert_eq!(
            run_effects(&mut world, &rules, selected, placement).len(),
            2
        );
    }

    #[test]
    fn a_live_firing_techno_owns_the_creation_interval_counter() {
        let rules = animation_rules(
            "AnimList.CreateAll=yes\nAnimList.CreationInterval=2\n",
            "",
            "",
        );
        let mut world = Simulation::with_seed(7);
        world
            .substrate
            .entities
            .insert(crate::sim::game_entity::GameEntity::test_default(
                1,
                "MTNK",
                "Americans",
                5,
                5,
            ));
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .unwrap();
        let placement = ProjectileCoord::new(2_560, 5_120, 0);
        assert_eq!(
            run_effects_for(&mut world, &rules, selected, placement, 1).len(),
            2
        );
        assert_eq!(
            world
                .substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .wh_anim_remaining_creation_interval
                .remaining(),
            2
        );
        assert!(
            run_effects_for(&mut world, &rules, selected, placement, 1).is_empty(),
            "the firing Techno's counter skips the next detonation"
        );
        assert_eq!(
            world
                .substrate
                .entities
                .get(1)
                .unwrap()
                .seldom
                .wh_anim_remaining_creation_interval
                .remaining(),
            1
        );
    }

    #[test]
    fn create_all_constructor_draws_precede_each_owner_house_draw() {
        let art = IniFile::from_str(
            "[DEST]\nImage=DEST\n\
             [A]\nRate=900\nRandomRate=300,100\nMakeInfantry=0\nMakeInfantryOwner=Random\n\
             [B]\nRate=900\nRandomRate=300,100\nMakeInfantry=0\nMakeInfantryOwner=Random\n",
        );
        let ini = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [InfantryTypes]\n0=E1\n[E1]\nStrength=100\n\
             [Warheads]\n0=WH\n\
             [Animations]\n0=A\n1=B\n\
             [WH]\nAnimList=A,B\nConventional=yes\nAnimList.CreateAll=yes\n",
        );
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
        let mut art_registry = ArtRegistry::from_ini(&art);
        art_registry.bind_anim_frame_count_for_test("A", 1);
        art_registry.bind_anim_frame_count_for_test("B", 1);
        rules.install_art_data(art_registry);
        let mut world = Simulation::with_seed(7);
        for (index, house_name) in ["Americans", "Russians"].into_iter().enumerate() {
            let id = world.interner.intern(house_name);
            world
                .houses
                .register(HouseState::new(id, index as i32, None, false, 0, 10));
        }
        let selected = SelectedAnim {
            name: world.interner.intern("A"),
            splashed: false,
        };
        let mut expected = crate::sim::rng::SimRng::new(7);
        assert_eq!(world.scenario_rng.state(), expected.state());
        for _ in 0..2 {
            let _ = expected.next_range_u32_inclusive(3, 9);
            let _ = expected.next_range_i32_inclusive(0, 1);
        }
        let effects = run_effects(
            &mut world,
            &rules,
            selected,
            ProjectileCoord::new(2_560, 5_120, 0),
        );
        assert_eq!(effects.len(), 2);
        assert_eq!(
            world.scenario_rng.state(),
            expected.state(),
            "each animation draws RandomRate before its random owner House; \
             the next animation's scatter/constructor follows, not two constructors first"
        );
    }

    #[test]
    fn conventional_ignore_units_off_keeps_the_world_bullet_animation_list() {
        let rules = animated_rules(
            "Conventional.IgnoreUnits=no\n",
            "Phobos=yes",
            &IniFile::from_str("[A]\nRate=900\n[G1]\nRate=900\n"),
        );
        assert_eq!(ship_world_detonation_anim_names(&rules), ["A"]);
    }

    #[test]
    fn conventional_ignore_units_on_selects_the_water_world_animation_list() {
        let rules = animated_rules(
            "Conventional.IgnoreUnits=yes\n",
            "Phobos=yes",
            &IniFile::from_str("[A]\nRate=900\n[G1]\nRate=900\n"),
        );
        assert_eq!(ship_world_detonation_anim_names(&rules), ["G1"]);
    }

    #[test]
    fn conventional_ignore_units_global_fallback_selects_the_water_world_animation_list() {
        let rules = animated_rules(
            "",
            "Phobos=yes\nConventional.IgnoreUnits=yes\n",
            &IniFile::from_str("[A]\nRate=900\n[G1]\nRate=900\n"),
        );
        assert!(
            rules
                .warhead("WH")
                .unwrap()
                .phobos_anim
                .conventional_ignore_units(&rules.phobos_warhead_anim)
        );
        assert_eq!(ship_world_detonation_anim_names(&rules), ["G1"]);
    }

    #[test]
    fn scatter_consumes_the_configured_draws() {
        let rules = animation_rules(
            "AnimList.CreateAll=yes\nAnimList.ScatterMin=1\nAnimList.ScatterMax=1\n",
            "",
            "",
        );
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            0,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .unwrap();
        let placement = ProjectileCoord::new(2_560, 5_120, 0);
        let before = world.scenario_rng.native_state_hex();
        let effects = run_effects(&mut world, &rules, selected, placement);
        assert_eq!(effects.len(), 2);
        assert_ne!(
            world.scenario_rng.native_state_hex(),
            before,
            "each constructed animation consumes its own scatter draw"
        );
    }

    #[test]
    fn inviso_water_splash_keeps_32_lepton_scatter_when_bounds_unset() {
        let rules = animation_rules("SplashList=C,D\n", "G1,G2", "");
        let mut world = Simulation::with_seed(7);
        let selected = select_with_context(
            &mut world.interner,
            &mut world.scenario_rng,
            world.map.resolved_terrain.as_ref(),
            &world.map.shared_cell_dummy,
            &world.lightning_storm,
            &rules,
            rules.warhead("WH").unwrap(),
            50,
            2,
            ProjectileCoord::new(0, 0, 0),
            false,
        )
        .expect("water hit selects SplashList");
        assert!(selected.splashed);
        let placement = ProjectileCoord::new(2_560, 5_120, 0);
        let before = world.scenario_rng.native_state_hex();
        let warhead_ref = world.interner.intern("WH");
        let playfield_bounds = world.playfield_bounds();
        let playfield_size_height = world.playfield_size_height();
        let effects = {
            let mut admission = admission_context(&mut world, &rules);
            bullet_effects(
                playfield_bounds,
                playfield_size_height,
                &mut admission,
                &rules,
                rules.warhead("WH").unwrap(),
                warhead_ref,
                selected,
                true,
                placement,
                0,
                false,
                None,
                None,
            )
        };
        assert_eq!(effects.len(), 1);
        assert_ne!(
            world.scenario_rng.native_state_hex(),
            before,
            "an Inviso water splash with unset SplashList.Scatter* still scatters"
        );
    }

    #[test]
    fn ares_impact_infantry_use_the_selected_house_and_its_remap() {
        use crate::sim::anim_class::AnimRemap;

        for (ares, art_keys, expected) in [
            (true, "MakeInfantry=0", Some("Firer")),
            (
                true,
                "MakeInfantry=2\nMakeInfantryOwner=invoker",
                Some("Firer"),
            ),
            (
                true,
                "MakeInfantry=0\nMakeInfantryOwner=killer",
                Some("Firer"),
            ),
            (
                true,
                "MakeInfantry=1\nMakeInfantryOwner=victim",
                Some("Target"),
            ),
            (true, "MakeInfantryOwner=invoker", None),
            (false, "MakeInfantry=0", None),
        ] {
            let _scope = crate::rules::ares_switch::read_ares_way(ares);
            let art = IniFile::from_str(&format!("[A]\n{art_keys}\n"));
            let rules = animated_rules("", "Phobos=no", &art);
            assert_eq!(rules.ares_form(), ares);
            let mut world = Simulation::with_seed(7);
            let firer = world.interner.intern("Firer");
            let target = world.interner.intern("Target");
            for (index, house) in [firer, target].into_iter().enumerate() {
                world
                    .houses
                    .register(HouseState::new(house, index as i32, None, false, 0, 10));
            }
            let selection = SelectedAnim {
                name: world.interner.intern("A"),
                splashed: false,
            };
            let wh = world.interner.intern("WH");
            let effects = bullet_effects(
                world.playfield_bounds(),
                world.playfield_size_height(),
                &mut admission_context(&mut world, &rules),
                &rules,
                rules.warhead("WH").unwrap(),
                wh,
                selection,
                false,
                ProjectileCoord::new(2560, 5120, 0),
                0,
                false,
                Some(firer),
                (expected == Some("Target")).then_some(target),
            );
            let owner = expected.map(|name| world.interner.get(name).unwrap());
            assert_eq!(effects[0].owner_house, owner, "{art_keys}");
            let (_, anim) = world.anims().next().expect("impact animation");
            assert_eq!(anim.owner_house(), owner, "{art_keys}");
            assert_eq!(anim.remap(), owner.map(AnimRemap::House), "{art_keys}");
        }
    }

    #[test]
    fn make_infantry_owner_victim_uses_the_bullet_target_house() {
        let art = IniFile::from_str("[A]\nMakeInfantry=0\nMakeInfantryOwner=Victim\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[General]\nPhobos=yes\n\
                 [Warheads]\n0=WH\n\
                 [Animations]\n0=A\n\
                 [WH]\nAnimList=A\nConventional=yes\n",
            ),
            &art,
        )
        .expect("a MakeInfantry anim with MakeInfantryOwner=Victim");
        rules.install_art_data(ArtRegistry::from_ini(&art));
        assert!(rules.phobos(), "the test needs Phobos on");
        assert!(rules.art().anim_runtime_config("A").is_some_and(|config| {
            config.make_infantry == 0
                && config.phobos_make_infantry_owner
                    == crate::rules::ares_warhead::HouseSelector::Victim
        }));

        let mut world = Simulation::with_seed(7);
        let invoker = world.interner.intern("Invoker");
        let victim = world.interner.intern("Victim");
        world
            .houses
            .register(HouseState::new(invoker, 0, None, false, 0, 10));
        world
            .houses
            .register(HouseState::new(victim, 1, None, false, 0, 10));

        let selection = SelectedAnim {
            name: world.interner.intern("A"),
            splashed: false,
        };
        let warhead_ref = world.interner.intern("WH");
        let playfield_bounds = world.playfield_bounds();
        let playfield_size_height = world.playfield_size_height();
        let effects = {
            let mut admission = admission_context(&mut world, &rules);
            bullet_effects(
                playfield_bounds,
                playfield_size_height,
                &mut admission,
                &rules,
                rules.warhead("WH").unwrap(),
                warhead_ref,
                selection,
                false,
                ProjectileCoord::new(2_560, 5_120, 0),
                0,
                false,
                Some(invoker),
                Some(victim),
            )
        };
        assert_eq!(effects.len(), 1);
        assert_eq!(
            effects[0].owner_house,
            Some(victim),
            "Victim is the Bullet target's House, not its invoker"
        );
    }
}
