//! The phases of one FireAt that read or write only a few owners. The fire
//! drivers run them in the shot's order and keep every call that can damage,
//! remove or command another object.

use super::*;

/// Whether an object a shot names is off the map; a missing id is a retired
/// object.
pub(super) fn target_in_limbo(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    target_id: u64,
) -> bool {
    entities
        .status(target_id)
        .map(crate::sim::entity_store::HotStatus::in_limbo)
        .or_else(|| {
            terrain_objects
                .objects()
                .get(&target_id)
                .map(|target| !target.is_live())
        })
        .unwrap_or(true)
}

/// Whether the firer still holds a particle system of a kind this weapon
/// starts.
pub(super) fn attached_system_retained(
    entities: &EntityStore,
    weapon: &WeaponType,
    firer_id: u64,
) -> bool {
    entities.get_if_object_alive(firer_id).is_some_and(|firer| {
        (weapon.use_fire_particles && firer.seldom.fire_particle_system.system().is_some())
            || (weapon.is_railgun && firer.seldom.railgun_particle_system.system().is_some())
            || (weapon.use_spark_particles && firer.seldom.spark_particle_system.system().is_some())
    })
}

/// The cell under the firer, which an `AreaFire=` weapon shoots at instead of
/// its target.
pub(super) fn area_fire_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    obj: &ObjectType,
    weapon: &WeaponType,
    firer_id: u64,
) -> Option<(u16, u16)> {
    if !weapon.area_fire || !combat_weapon::is_not_spray_attack(obj) {
        return None;
    }
    let coord = object_get_coords(entities, voxel_anims, terrain_objects, terrain, firer_id)?;
    packed_map_cell(terrain, coord.x, coord.y)
}

/// Compare a worker's prepared shot with the same shot computed here.
#[cfg(debug_assertions)]
pub(super) fn debug_check_prepared(
    prep: &PreparedShot,
    substrate: &ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &combat_weapon::SelectedWeapon<'_>,
    target_coords: (u16, u16, SimFixed, SimFixed),
) {
    let dummy = crate::sim::world::sim_state_access::effective_shared_cell_dummy(
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
    );
    let live_prep = dummy.detached_touches(|| {
        let (slot, firer) = substrate.entities.get_in_hot_slot(snap.stable_id)?;
        let mission = substrate.entities.mission_at(slot);
        let target_status = match snap.target {
            TargetKind::Entity(tid) => substrate.entities.status(tid)?,
            TargetKind::Cell(..) => return None,
        };
        try_prepare_shot(
            &substrate.entities,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            map.resolved_terrain.as_ref(),
            &dummy,
            rules,
            slot,
            firer,
            obj,
            mission,
            snap.target,
            target_coords,
            target_status,
            selected,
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

/// What a shot takes from its firer before the launch.
#[derive(Clone, Copy)]
pub(super) struct ShotHead {
    pub(super) fire: super::super::fire_coord::FireCoordinate,
    pub(super) launch_source: FireAtLaunchSource,
    pub(super) prism_support_count: i32,
    pub(super) base_damage: i32,
    pub(super) phobos_firepower: crate::util::native_x87::NativeF64Bits,
    pub(super) alternate_single_burst: bool,
}

impl From<&PreparedShot> for ShotHead {
    fn from(prep: &PreparedShot) -> Self {
        Self {
            fire: prep.fire,
            launch_source: prep.launch_source,
            prism_support_count: 0,
            base_damage: prep.base_damage,
            phobos_firepower: prep.phobos_firepower,
            alternate_single_burst: prep.alternate_single_burst,
        }
    }
}

/// The muzzle, launch source, damage and burst side of a shot no worker
/// prepared.
pub(super) fn shot_head(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &combat_weapon::SelectedWeapon<'_>,
    tarcom: Option<TargetKind>,
    burst_index: i32,
    is_garrison: bool,
) -> ShotHead {
    let weapon = selected.weapon;
    let fire = super::super::fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        &super::super::fire_coord::FireSource {
            tar_com: tarcom,
            ..super::super::fire_coord::FireSource::from(snap)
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
        snap,
        &fire,
        weapon,
    );
    let prism_support_count = entities
        .get_if_object_alive(snap.stable_id)
        .map_or(0, |entity| entity.building.prism_support_count.count());
    let bunker = (!snap.category.is_structure())
        .then(|| {
            entities
                .get_if_object_alive(snap.stable_id)
                .and_then(|firer| firer.bunker.link().installed_in())
                .and_then(|id| entities.get_if_object_alive(id))
                .and_then(|building| interner.object_type(building.type_ref(), rules))
        })
        .flatten();
    let damage_stages = fire_damage_stages(
        entities,
        interner,
        houses,
        rules,
        snap,
        obj,
        is_garrison,
        session.extra_upgrade_crates(),
        bunker,
    );
    let base_damage =
        damage::attacker::fire_damage(weapon.damage, weapon.fire_damage_zeroed(), &damage_stages);
    let phobos_firepower = phobos_firepower_multiplier(&damage_stages);
    let alternate_single_burst = rules.alternates_single_burst_unit_sides()
        && snap.category.is_unit()
        && weapon.burst == 1
        && entities
            .get_if_object_alive(snap.stable_id)
            .and_then(|firer| {
                combat_weapon::get_weapon_record(
                    firer,
                    obj,
                    selected.index,
                    entities,
                    rules,
                    interner,
                )
            })
            .is_some_and(|record| record.flh.lateral != 0);
    ShotHead {
        fire,
        launch_source,
        prism_support_count,
        base_damage,
        phobos_firepower,
        alternate_single_burst,
    }
}

/// The weapon GetROF reads, as GetWeapon answers it now, with the occupant of
/// an aircraft garrison that holds it.
pub(super) fn rof_weapon<'r>(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &'r RuleSet,
    firer_id: u64,
    obj: &'r ObjectType,
    weapon_index: i32,
) -> (Option<&'r WeaponType>, Option<i32>) {
    let record = entities.get_if_object_alive(firer_id).and_then(|firer| {
        combat_weapon::get_weapon_record(firer, obj, weapon_index, entities, rules, interner)
    });
    (
        record.as_ref().and_then(|record| record.weapon(rules)),
        record
            .as_ref()
            .and_then(|record| record.air_garrison().map(|crew| crew.fire_index)),
    )
}

/// Start the firer's rearm with the frames `rearm` answers for it, and step
/// its burst past this shot.
pub(super) fn rearm_firer(
    entities: &mut EntityStore,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    binary_frame: u32,
    next_index: i32,
    alternate_single_burst: bool,
    force_full_rearm: bool,
    rearm: impl FnOnce(&crate::sim::game_entity::GameEntity) -> i32,
) {
    let Some((entity, rearm_timer)) = entities.get_mut_with_rearm_timer(snap.stable_id) else {
        return;
    };
    let frames = rearm(entity);
    let burst_slot = if weapon.burst > 1 {
        next_index.wrapping_sub(1)
    } else {
        0
    };
    entity.rearm_after_fire(
        rearm_timer,
        binary_frame as i32,
        frames,
        weapon.charge_turret_delays(rules.phobos()),
        burst_slot,
        rules.phobos() && !weapon.decloak_to_fire,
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
    if force_full_rearm {
        // Phobos `TechnoClass_FireAt_LateLogic` (`0x6FF660`, hooks
        // `Hooks.Firing.cpp:965-970`): after the native increment/remainder
        // the forced full-rearm flag clears the burst index.
        entity.seldom.weapon_burst.reset();
    }
}

/// The frames a berserk firer (`+0x298`) rearms in: half of GetROF's, signed
/// and toward zero (`0x006FF28F..0x006FF29C`), or Ares's own multiplier.
pub(super) fn berserk_rearm(rules: &RuleSet, obj: &ObjectType, berserk: bool, rof: i32) -> i32 {
    if !rules.ares() {
        return fireat_rearm_frames(rof, berserk);
    }
    ares_berserk_rearm_frames(
        rof,
        berserk.then(|| {
            obj.techno_combat()
                .combat()
                .berserk_rof_multiplier(rules.ares_techno_combat().berserk_rof_multiplier())
        }),
    )
}

/// Where a shot goes and how its bullet leaves the muzzle.
pub(super) struct ShotLaunch {
    pub(super) target: crate::sim::projectile::ProjectileTarget,
    pub(super) impact: ProjectileCoord,
    /// The velocity and speed; none when the launch fails.
    pub(super) launch: Option<(crate::sim::projectile::ProjectileVelocity, i32)>,
    pub(super) target_on_bridge: bool,
}

impl From<&PreparedShot> for ShotLaunch {
    fn from(prep: &PreparedShot) -> Self {
        Self {
            target: prep.projectile_target,
            impact: prep.impact,
            launch: prep.launch,
            target_on_bridge: prep.target_on_bridge,
        }
    }
}

/// The launch of a shot no worker prepared. A scattering projectile draws its
/// offset here, and a radial weapon takes its next segment.
pub(super) fn shot_launch(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    map: &WorldMap,
    rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &combat_weapon::SelectedWeapon<'_>,
    head: &ShotHead,
    delivery: &ProjectileDelivery,
    (target_rx, target_ry, target_sub_x, target_sub_y): (u16, u16, SimFixed, SimFixed),
    area_fire_cell: Option<(u16, u16)>,
    entry_target: TargetKind,
    tarcom: Option<TargetKind>,
    binary_frame: u32,
) -> ShotLaunch {
    let ShotHead {
        fire,
        launch_source,
        ..
    } = head;
    let ProjectileDelivery {
        collision,
        ballistic,
        vertical,
        launch_scatter_is_flak,
        guidance,
        ..
    } = *delivery;
    let weapon = selected.weapon;
    let origin = launch_source.coord;
    let projectile_type = rules.weapon_projectile(weapon);
    let impact_world_z_leptons = attack_world_z_leptons(
        snap.target,
        &substrate.entities,
        terrain_objects,
        map.resolved_terrain.as_ref(),
    );
    let origin_world_z_leptons = fire.source_z;
    let impact = ProjectileCoord::new(
        i32::from(target_rx) * 256 + target_sub_x.to_num::<i32>(),
        i32::from(target_ry) * 256 + target_sub_y.to_num::<i32>(),
        impact_world_z_leptons,
    );
    let target = crate::sim::combat::target_projectile_target(
        snap.target,
        terrain_objects,
        map.resolved_terrain.as_ref(),
    );
    let launch_geometry = fireat_launch_aim(
        &substrate.entities,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        houses,
        map.resolved_terrain.as_ref(),
        rules,
        snap,
        weapon,
        launch_source.coord,
        match area_fire_cell {
            Some((rx, ry)) => {
                crate::sim::projectile::cell_ground_coord(map.resolved_terrain.as_ref(), rx, ry)
            }
            None => super::super::fire_coord::effect_target_coordinate(
                &substrate.entities,
                interner,
                terrain_objects,
                map.resolved_terrain.as_ref(),
                &map.shared_cell_dummy,
                rules,
                crate::sim::combat::target_projectile_target(
                    snap.target,
                    terrain_objects,
                    map.resolved_terrain.as_ref(),
                ),
            )
            .unwrap_or(impact),
        },
        tarcom,
    );
    let aim = launch_geometry.aim;
    let delta = ProjectileCoord::new(aim.x - origin.x, aim.y - origin.y, aim.z - origin.z);
    let delta = match launch_scatter_is_flak {
        Some(flak) => {
            let range = substrate
                .entities
                .get_if_object_alive(snap.stable_id)
                .map_or(weapon.range_leptons, |firer| {
                    combat_weapon::weapon_range(
                        firer,
                        obj,
                        selected.index,
                        &substrate.entities,
                        rules,
                        interner,
                    )
                });
            let bounds = crate::sim::projectile::launch::fireat_scatter_bounds(
                flak,
                rules.combat_damage.ballistic_scatter,
            );
            let bounds = if rules.ares() {
                projectile_type.map_or(bounds, |kind| {
                    kind.bullet_type_ext
                        .launch_scatter_bounds(flak, rules.combat_damage.ballistic_scatter)
                })
            } else {
                bounds
            };
            crate::sim::projectile::launch::fireat_launch_scatter(delta, bounds, range, flak, rng)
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
                &substrate.entities,
                &substrate.voxel_anims,
                terrain_objects,
                map.resolved_terrain.as_ref(),
                id,
            ),
            TargetKind::Cell(rx, ry) => {
                use crate::sim::cell_rect::{CellRef, get_cellclass_fallback};
                let cell = get_cellclass_fallback(
                    map.resolved_terrain.as_ref(),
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
    let body_heading = substrate
        .entities
        .body_facing_current(snap.stable_id, binary_frame)
        .unwrap_or_else(|| snap.hull_facing.current(binary_frame));
    let directed_heading = projectile_type
        .filter(|projectile| projectile.dropping || projectile.rot != 0)
        .map(|_| {
            let source = substrate.entities.get_if_object_alive(snap.stable_id);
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
    let pivot_z = if snap.category.is_infantry() {
        flh_origin_z
    } else {
        raw_source.z
    };
    let voxel = projectile_type.is_some_and(|projectile| projectile.voxel);
    let building_pitch_height = (!ballistic && !voxel && delta.z.wrapping_abs() > 200)
        .then_some(current_target)
        .flatten()
        .and_then(|target| match target {
            TargetKind::Entity(id) => substrate.entities.get_if_object_alive(id),
            TargetKind::Cell(_, _) => None,
        })
        .filter(|target| target.category().is_structure())
        .and_then(|target| interner.object_type(target.type_ref(), rules))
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
    let radial_index = substrate
        .entities
        .get_mut_if_object_alive(snap.stable_id)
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
    let target_on_bridge = super::super::projectile_delivery::target_on_bridge(
        &substrate.entities,
        crate::sim::combat::target_projectile_target(
            entry_target,
            terrain_objects,
            map.resolved_terrain.as_ref(),
        ),
    );
    ShotLaunch {
        target,
        impact,
        launch,
        target_on_bridge,
    }
}

/// The payload of a launched shot, with its weapon's id. A delayed building
/// shot spends its Prism support here.
pub(super) fn shot_payload(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    selected: &combat_weapon::SelectedWeapon<'_>,
    prepared: Option<&PreparedShot>,
    head: &ShotHead,
) -> (InternedId, ProjectilePayload) {
    let weapon = selected.weapon;
    let warhead = selected.warhead;
    let projectile_type = rules.weapon_projectile(weapon);
    let damage_multiplier = match snap.building_shot {
        Some(super::super::BuildingShot::Delayed { .. }) => {
            substrate.take_support_bonus(snap.stable_id, rules)
        }
        _ => ProjectilePayload::UNSCALED,
    };
    let base_damage = match snap.building_shot {
        Some(super::super::BuildingShot::Delayed { .. }) if rules.ares() => {
            head.base_damage.wrapping_add(ares_prism_shot_damage_add(
                &substrate.entities,
                interner,
                snap.stable_id,
                rules,
            ))
        }
        _ => head.base_damage,
    };
    let (warhead_id, projectile_id, weapon_id) = if let Some(prep) = prepared {
        (
            prep.warhead_interned
                .unwrap_or_else(|| interner.intern(&warhead.id)),
            projectile_type.map(|kind| {
                prep.projectile_interned
                    .unwrap_or_else(|| interner.intern(&kind.id))
            }),
            prep.weapon_interned
                .unwrap_or_else(|| interner.intern(selected.weapon_id)),
        )
    } else {
        (
            interner.intern(&warhead.id),
            projectile_type.map(|kind| interner.intern(&kind.id)),
            interner.intern(selected.weapon_id),
        )
    };
    let payload = ProjectilePayload::new(base_damage, warhead_id, projectile_id, weapon.bright)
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
        payload.with_firepower_multiplier(head.phobos_firepower)
    } else {
        payload
    };
    (weapon_id, payload)
}

/// The report a shot plays and the muzzle anim it shows.
pub(super) fn shot_cues(
    entities: &EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    weapon: &WeaponType,
    prepared: Option<&PreparedShot>,
    aim_facing16: u16,
) -> (Option<InternedId>, Option<InternedId>) {
    if let Some(prep) = prepared {
        let report_sound_id = if prep.has_report_sound {
            prep.report_sound_interned.or_else(|| {
                let sequence = entities
                    .get_if_object_alive(snap.stable_id)
                    .map_or(0, |firer| firer.techno_ctor_random_word());
                per_shot_report(weapon, obj.is_gattling, sequence)
                    .map(|report| interner.intern(report))
            })
        } else {
            None
        };
        let muzzle_anim = if prep.has_muzzle_anim {
            prep.muzzle_anim_interned.or_else(|| {
                super::super::fire_coord::muzzle_anim_name(
                    weapon,
                    aim_facing16,
                    false,
                    prep.in_open_transport,
                    rules.ares(),
                    rules.ra2(),
                )
                .map(|name| interner.intern(name))
            })
        } else {
            None
        };
        (report_sound_id, muzzle_anim)
    } else {
        let sequence = entities
            .get_if_object_alive(snap.stable_id)
            .map_or(0, |firer| firer.techno_ctor_random_word());
        let report_sound_id = per_shot_report(weapon, obj.is_gattling, sequence)
            .map(|report| interner.intern(report));
        let in_open_transport = entities
            .get_if_object_alive(snap.stable_id)
            .is_some_and(|firer| firer.passenger_role().in_open_transport());
        let muzzle_anim = super::super::fire_coord::muzzle_anim_name(
            weapon,
            aim_facing16,
            snap.garrison.is_some(),
            in_open_transport,
            rules.ares(),
            rules.ra2(),
        )
        .map(|name| interner.intern(name));
        (report_sound_id, muzzle_anim)
    }
}

/// Start the turret and barrel recoil of a launched shot. FireAt6FF0BB
/// dispatches HasTurret; Building4527D0 includes upgrades, while recoil
/// configuration and state still belong to the host.
pub(super) fn arm_recoil(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    firer_id: u64,
    obj: &ObjectType,
    weapon: &WeaponType,
) {
    // Read-only admission: `has_turret` and the category gates are answered
    // before the store arms anything, so a firer that is no longer alive is
    // not woken. An admitted firer always wakes, even when its weapon
    // suppresses recoil; the store then gates on `has_turret` and presence.
    let Some(entity) = entities.get_if_object_alive(firer_id) else {
        return;
    };
    let has_turret = if entity.category().is_structure() {
        entity.building_upgrades().has_turret(obj, rules, interner)
    } else {
        obj.has_turret
    };
    let burst_index = entity.seldom.weapon_burst.index();
    let burst_per_turret = obj.burst_per_turret();
    let is_unit = entity.category().is_unit();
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
        if phobos && is_unit {
            entities.record_phobos_voxel_recoil_burst(
                firer_id,
                has_turret,
                burst_index,
                burst_per_turret,
                obj.recoil,
                obj.extra_turret_count().max(0) as usize,
                obj.extra_barrel_count().max(0) as usize,
            );
        } else {
            entities.fire_voxel_recoil(firer_id, has_turret);
        }
    } else {
        // Firing wakes the actor whether or not its weapon recoils.
        entities.wake_voxel_recoil(firer_id);
    }
}

/// The particle systems a shot attaches to its firer, one of each at a time.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ShotParticles {
    Fire,
    Spark,
}

/// Start the system `arm` names when the weapon uses it and the firer holds
/// none.
pub(super) fn start_shot_particles(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    weapon: &WeaponType,
    snap: &AttackerSnapshot,
    launch: glam::IVec3,
    arm: ShotParticles,
) {
    let used = match arm {
        ShotParticles::Fire => weapon.use_fire_particles,
        ShotParticles::Spark => weapon.use_spark_particles,
    };
    let due = used
        && substrate
            .entities
            .get_if_object_alive(snap.stable_id)
            .is_some_and(|firer| match arm {
                ShotParticles::Fire => firer.seldom.fire_particle_system.system().is_none(),
                ShotParticles::Spark => firer.seldom.spark_particle_system.system().is_none(),
            });
    if !due {
        return;
    }
    let system = fireat_attached_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids,
        lifecycle_test_events,
        projectiles,
        terrain,
        alpha_shapes,
        rules,
        weapon,
        snap,
        launch,
    );
    if arm == ShotParticles::Fire
        && let Some(system) = system
    {
        substrate.particle_systems.link_to_owner_fire_slot(system);
    }
    if let Some(firer) = substrate.entities.get_mut_if_object_alive(snap.stable_id) {
        let note = firer.note_names();
        match arm {
            ShotParticles::Fire => firer.bind_fire_particle_system(system, note),
            ShotParticles::Spark => firer.bind_spark_particle_system(system, note),
        }
    }
}

/// The firer class's own work after the base FireAt: an infantryman's magazine
/// and panic, or a unit's magazine, firing counter and scalable bullet.
pub(super) fn settle_class_fire(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    projectiles: &mut ProjectileStore,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    shot_bullet: Option<u64>,
    binary_frame: u32,
) {
    let (transport_reload, ares_reload) = if snap.category.is_infantry() {
        // Phobos `InfantryClass_FireAt_ReloadInTransport` (`0x51DF82`,
        // Hooks.Transport.cpp:151-165): a transported infantry with
        // `ReloadInTransport` and ammo below its maximum starts reloading here.
        let transport_reload = rules.phobos()
            && entities.get(snap.stable_id).is_some_and(|entity| {
                entity.passenger_role().transporter().is_some()
                    && interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|t| {
                            t.ammo > 0
                                && t.reload_in_transport()
                                    .unwrap_or(rules.phobos_globals.reload_in_transport)
                                && entity.ammo().is_some_and(|ammo| ammo.current() < t.ammo)
                        })
            });
        let ares_reload = rules.ares()
            && weapon.ammo_cost() > 0
            && entities
                .get_with_status(snap.stable_id)
                .is_some_and(|(entity, status)| {
                    !status.in_limbo()
                        && interner
                            .object_type(entity.type_ref(), rules)
                            .is_some_and(|t| {
                                t.ammo > 0
                                    && entity.ammo().is_some_and(|ammo| ammo.current() < t.ammo)
                            })
                });
        (transport_reload, ares_reload)
    } else {
        (false, false)
    };
    if transport_reload {
        // Installed Phobos InfantryClass_FireAt_ReloadInTransport (`0x51DF82`)
        // calls StartReloading before Ares' hook.
        crate::sim::transport_reloaders::start_reloading_ammo_with_shared(
            entities,
            interner,
            rules,
            snap.stable_id,
            binary_frame as i32,
        );
    }
    if ares_reload {
        // Installed Ares InfantryClass_Fire_Ammo10047910, gamemd51DF8C:
        // after a returned Bullet, start the shared reload clock. The
        // Weapon Ammo<=0 arm consumes nothing and does not restart it.
        crate::sim::transport_reloaders::start_reloading_ammo_with_shared(
            entities,
            interner,
            rules,
            snap.stable_id,
            binary_frame as i32,
        );
    }
    // Installed Ares 51DF8C returns 0, so this panic follows its reload.
    if snap.category.is_infantry()
        && let Some((entity, mut hot)) = entities.hot_slot_mut(snap.stable_id)
        && let Some(live_type) = interner.object_type(entity.type_ref(), rules)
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
    if snap.category.is_unit() {
        // UnitFireAt7413D3..741401: only a nonnull base Bullet return
        // restarts a finite, non-full automatic magazine. Re-read the live
        // type after the common tail, before the firing counter/scalable.
        let restarts_reload = entities
            .get_if_object_alive(snap.stable_id)
            .is_some_and(|entity| {
                interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|live_type| {
                        if rules.ares() {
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
                    })
            });
        if restarts_reload {
            crate::sim::transport_reloaders::start_reloading_ammo_with_shared(
                entities,
                interner,
                rules,
                snap.stable_id,
                binary_frame as i32,
            );
        }
    }
    if snap.category.is_unit() {
        let frames = interner
            .object_type(snap.type_id, rules)
            .and_then(|object| rules.unit_shp_read_state_of(object))
            .map_or(0, |layout| layout.firing_frames());
        if !crate::sim::combat::fire_up::controls_firing_counter(rules, interner, snap.type_id)
            && let Some(counter) = entities.unit_firing_counter_mut(snap.stable_id)
        {
            crate::sim::animation::commit_unit_firing_counter(counter, frames);
        }
        if let Some(shot_bullet) = shot_bullet
            && let Some(kind) = projectiles
                .get(shot_bullet)
                .and_then(|bullet| bullet.payload().projectile_type())
                .and_then(|type_id| interner.projectile_type(type_id, rules))
        {
            projectiles.init_scalable(shot_bullet, kind);
        }
    }
}

/// The Wasm module events of a completed shot, in the order they are raised:
/// `Fire` on the shooter, then `AttackedBy` on each object a bullet aims at.
pub(super) fn shot_module_events(
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    selected: &combat_weapon::SelectedWeapon<'_>,
    target_cell: (u16, u16),
    bullet_id: u64,
    planned: Option<&[(u64, u64)]>,
) -> Vec<ModuleEvent> {
    use vera20k_wasm_ext_abi::triggers::{EVENT_ATTACKED_BY, EVENT_FIRE};
    let mut events = Vec::new();
    let target = match snap.target {
        TargetKind::Entity(id) => id,
        _ => 0,
    };
    if triggers.module_listens(EVENT_FIRE) {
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
        events.push(ModuleEvent {
            other: target,
            // A plan's bullets have their own `AttackedBy`.
            projectile: if planned.is_some() { 0 } else { bullet_id },
            cell: Some(target_cell),
            value: selected.module_slot(),
            id: weapon,
            weapon,
            warhead,
            projectile_type,
            ..ModuleEvent::new(EVENT_FIRE, snap.stable_id)
        });
    }
    if triggers.module_listens(EVENT_ATTACKED_BY) {
        let native = [(bullet_id, target)];
        events.extend(
            planned
                .unwrap_or(&native)
                .iter()
                .filter(|&&(_, target)| target != 0)
                .map(|&(projectile, target)| ModuleEvent {
                    other: snap.stable_id,
                    projectile,
                    value: selected.module_slot(),
                    ..ModuleEvent::new(EVENT_ATTACKED_BY, target)
                }),
        );
    }
    events
}

/// Remember the target of a `DistributedFire=` firer's shot; true when the
/// shot releases it.
pub(super) fn remember_distributed_target(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
) -> bool {
    let distributed = entities
        .get_with_hot(snap.stable_id)
        .is_some_and(|(entity, hot)| {
            interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|kind| kind.distributed_fire)
                && (entity.category().is_structure()
                    || hot.mission().current().known()
                        != Some(crate::sim::mission::MissionType::Attack))
        });
    if distributed && let Some(firer) = entities.get_mut_if_object_alive(snap.stable_id) {
        firer.remember_distributed_fire_target(snap.target);
    }
    distributed
}

/// Spawner weapons: hand the fire target to the parent's spawn manager.
/// `SpawnManagerClass::SetTarget` only queues a target that differs from the
/// live one; the manager's own AI pass promotes it.
pub(super) fn queue_spawn_targets(
    substrate: &mut ObjectSubstrate,
    updates: Vec<(u64, TargetKind)>,
) {
    for (parent_id, target) in updates {
        let note = substrate
            .entities
            .get_mut(parent_id)
            .map(|parent| parent.note_names());
        if let Some(note) = note {
            substrate.update_spawn_manager(parent_id, |manager| {
                manager.queue_target(Some(target), note);
            });
        }
    }
}

/// Assign a drainer no target, with its spawn manager's when it had one.
/// Returns whether the bare target store was admitted.
pub(super) fn clear_drainer_target(
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    drainer_id: u64,
) -> bool {
    let had_target = substrate.entities.attack_target_of(drainer_id).is_some();
    let assigned = if let Some(mission) = substrate.entities.mission(drainer_id)
        && let Some((drainer, attack_target, passive_scan)) = substrate
            .entities
            .get_mut_with_target_and_passive_scan(drainer_id)
    {
        represented_assign_target(
            drainer,
            mission,
            attack_target,
            passive_scan,
            None,
            rules.ares_form(),
            rules.keeps_interrupted_burst(),
        )
    } else {
        false
    };
    if had_target {
        substrate.clear_spawn_manager_target(drainer_id);
    }
    assigned
}

/// The snapshot of an actor whose class routine asks for the shot: a building
/// with the target its visit fired at, or a Unit or Infantryman that holds a
/// target (`visit_without_target` took every other visit of theirs). None for
/// a visit that carries its own shot.
pub(super) fn visit_snapshot(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    visit: &FireVisit,
) -> Option<AttackerSnapshot> {
    let (id, building_shot) = match *visit {
        FireVisit::Building { id, shot } => (id, Some(shot)),
        FireVisit::UnitTarget(id) | FireVisit::InfantryTarget(id) => (id, None),
        FireVisit::Direct { .. }
        | FireVisit::CustomWeapon { .. }
        | FireVisit::AircraftStrike(_) => return None,
    };
    let (slot, actor) = entities.get_in_hot_slot(id)?;
    let target = match building_shot {
        Some(shot) => shot.target(),
        None => shot_target(entities.attack_target_at(slot), None)?,
    };
    let garrison = building_shot
        .and_then(|_| interner.object_type(actor.type_ref(), rules))
        .filter(|obj| combat_weapon::is_occupied(actor, obj))
        .map(|_| GarrisonSnapshot {
            fire_index: actor.passenger_role().occupants().fire_index(),
            occupant_count: actor.passenger_role().occupants().count(),
        });
    Some(AttackerSnapshot {
        building_shot,
        ..build_attacker_snapshot(
            actor,
            entities.body_facing_at(slot),
            entities.mission_at(slot),
            target,
            garrison,
        )
    })
}

/// The shot of a mission that calls FireAt directly. These are the actual
/// FireAt arguments, independently of TarCom; legality and dispatch cadence
/// belong to the calling mission.
pub(super) fn direct_shot<'r>(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &'r RuleSet,
    id: u64,
    target: TargetKind,
    weapon_index: i32,
) -> Option<AdmittedFire<'r>> {
    let (slot, actor) = entities.get_in_hot_slot(id)?;
    let obj = interner.object_type(actor.type_ref(), rules)?;
    let selected =
        combat_weapon::resolve_weapon_index(rules, actor, obj, weapon_index, entities, interner)?;
    let (target_coords, target_type_ref) = admission_phases::target_coords_and_type(
        entities,
        terrain_objects,
        terrain,
        target,
        actor.type_ref(),
    )?;
    Some(AdmittedFire {
        prepared: None,
        snap: build_attacker_snapshot(
            actor,
            entities.body_facing_at(slot),
            entities.mission_at(slot),
            target,
            None,
        ),
        attacker_override: None,
        obj,
        selected,
        target_coords,
        target_type_ref,
        is_garrison: false,
        force_full_rearm: false,
    })
}
