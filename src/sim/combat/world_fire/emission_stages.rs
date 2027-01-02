//! Phase helpers for `emit_admitted_fire`. Each function owns one section
//! of the native FireAt walk after admission; the parent keeps their order.

use super::*;
use crate::sim::combat::combat_weapon::SelectedWeapon;
use crate::sim::world::LifecycleOutput;

type TargetCoords = (u16, u16, SimFixed, SimFixed);

/// Reject a target in limbo before counting the firing attempt.
pub(super) fn pre_launch_hooks(
    entities: &mut EntityStore,
    terrain_objects: &TerrainObjectStore,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
) -> Option<()> {
    // ObjectCtor5F3B37 sets Abstract flag0x2 (Object, not Foot0x4).
    // FireAt6FDD88..6FDDBE refuses any Object with +81 InLimbo before
    // Suicide or launch work. Cells bypass this gate; missing IDs represent
    // retired Objects. Infantry's pre-base firing-latch clear stays above it.
    if let TargetKind::Entity(id) = snap.target {
        if shot_phases::target_in_limbo(entities, terrain_objects, id) {
            return None;
        }
    }
    // Phobos TechnoClass_FireAt_BeforeTruelyFire (0x6FDDC0): an admitted shot
    // counts towards DiscardOn.Firing.Count, including the branches below
    // that launch no bullet.
    record_phobos_attach_firing(entities, snap.stable_id, rules);
    Some(())
}

pub(super) enum EarlyExit {
    Continue,
    Stop,
    Spawner,
}

/// A retained system or drain link stops here. A spawner also needs
/// its separate reveal pass before returning without allocating a bullet.
pub(super) fn early_weapon_exits(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    wave_links: &ActiveWaveLinks,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    target_type_ref: InternedId,
    out: &mut CombatEmit,
) -> EarlyExit {
    if weapon.is_sonic && wave_links.wave_of(snap.stable_id).is_some() {
        return EarlyExit::Stop;
    }
    // 6FDE0E..6FDE48: direct FireAt callers also refuse a flagged weapon
    // while the actual Techno+304 Fire, +314 Railgun or +308 Spark system
    // remains retained. GetFireError is not the only admission caller, and a guessed
    // expiry tick is insufficient.
    if shot_phases::attached_system_retained(&substrate.entities, weapon, snap.stable_id) {
        return EarlyExit::Stop;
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
        let alive = substrate
            .spawn_manager(snap.stable_id)
            .map(|m| m.count_alive_spawns())
            .unwrap_or(0);
        if alive > 0 {
            out.spawn_target_updates.push((snap.stable_id, snap.target));
        }
        //6FDF30/4D occurs even though this path returns no Bullet. It adds
        // no Scenario draw, rearm write or detach; SetTarget keeps its owner.
        return EarlyExit::Spawner;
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
        if let TargetKind::Entity(target_id) = snap.target
            && interner
                .object_type(target_type_ref, rules)
                .is_some_and(|target_obj| target_obj.drainable)
        {
            out.drain_links.push((snap.stable_id, target_id));
        }
        return EarlyExit::Stop;
    }
    EarlyExit::Continue
}

/// The post-retarget state FireAt reads for the rest of emission.
pub(super) struct EmissionSetup {
    pub(super) snap: AttackerSnapshot,
    pub(super) target_coords: TargetCoords,
    pub(super) area_fire_cell: Option<(u16, u16)>,
    pub(super) entry_target: TargetKind,
    pub(super) burst: crate::sim::combat::burst::WeaponBurst,
    pub(super) prepared: Option<Box<PreparedShot>>,
    pub(super) tarcom: Option<TargetKind>,
    pub(super) head: shot_phases::ShotHead,
}

/// Resolve the AreaFire target cell, filter a prepared shot against the final
/// target, and compute the shot's muzzle/head data.
pub(super) fn prepare_emission_target(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    map: &WorldMap,
    rules: &RuleSet,
    snap: AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'_>,
    prepared: Option<Box<PreparedShot>>,
    target_coords: TargetCoords,
    is_garrison: bool,
) -> EmissionSetup {
    let weapon = selected.weapon;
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
    let area_fire_cell = shot_phases::area_fire_cell(
        &substrate.entities,
        &substrate.voxel_anims,
        &terrain_objects,
        map.resolved_terrain.as_ref(),
        obj,
        weapon,
        snap.stable_id,
    );
    // The Object local FireAt took at entry (`0x006FDD88..0x006FDDA1`),
    // which the retarget leaves alone; the Inviso OnBridge copy reads it.
    let entry_target = snap.target;
    let (snap, target_coords) = match area_fire_cell {
        Some((rx, ry)) => (
            AttackerSnapshot {
                target: TargetKind::Cell(rx, ry),
                ..snap
            },
            cell_center_coords(rx, ry),
        ),
        None => (snap, target_coords),
    };

    let burst = substrate
        .entities
        .get_if_object_alive(snap.stable_id)
        .map(|entity| entity.seldom.weapon_burst)
        .unwrap_or_default();
    let burst_index = burst.index();
    let prepared = prepared.filter(|prep| {
        area_fire_cell.is_none() && prep.matches_snap(&snap, selected.index, burst_index)
    });
    #[cfg(debug_assertions)]
    if let Some(prep) = prepared.as_deref() {
        shot_phases::debug_check_prepared(
            prep,
            substrate,
            interner,
            terrain_objects,
            session,
            houses,
            map,
            rules,
            &snap,
            obj,
            selected,
            (
                target_coords.0,
                target_coords.1,
                target_coords.2,
                target_coords.3,
            ),
        );
    }
    let tarcom = fireat_tarcom(&substrate.entities, &snap);
    let head = match prepared.as_deref() {
        Some(prep) => shot_phases::ShotHead::from(prep),
        None => shot_phases::shot_head(
            &substrate.entities,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            session,
            houses,
            map.resolved_terrain.as_ref(),
            rules,
            &snap,
            obj,
            selected,
            tarcom,
            burst_index,
            is_garrison,
        ),
    };
    EmissionSetup {
        snap,
        target_coords,
        area_fire_cell,
        entry_target,
        burst,
        prepared,
        tarcom,
        head,
    }
}

/// `WeaponType+0x11C` DiskLaser: arm its ROF and return no bullet.
pub(super) fn emit_disk_laser(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    houses: &Houses,
    scenario_rng: &mut SimRng,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    disk_lasers: &mut crate::sim::world::DiskLasers,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    burst: crate::sim::combat::burst::WeaponBurst,
    binary_frame: u32,
    base_damage: i32,
    alternate_single_burst: bool,
) {
    let disk_id = crate::sim::world::construct_disk_laser(substrate, disk_lasers);
    let (rof_weapon, rof_occupant) = shot_phases::rof_weapon(
        &substrate.entities,
        interner,
        rules,
        snap.stable_id,
        obj,
        selected.index,
    );
    let next_index = burst.next_index();
    let rof = fireat_get_rof_for_occupant(
        scenario_rng,
        substrate,
        interner,
        houses,
        rules,
        snap,
        obj,
        rof_weapon,
        next_index,
        rof_occupant,
        false,
    );
    shot_phases::rearm_firer(
        &mut substrate.entities,
        rules,
        snap,
        weapon,
        binary_frame,
        next_index,
        alternate_single_burst,
        false,
        |_| rof,
    );
    let weapon_id = interner.intern(selected.weapon_id);
    crate::sim::world::fire_disk_laser(
        &substrate.entities,
        &substrate.voxel_anims,
        &mut substrate.pending_delete,
        terrain_objects,
        terrain,
        disk_lasers,
        disk_id,
        Some(snap.stable_id),
        Some(snap.target),
        Some(weapon_id),
        base_damage,
    );
}

pub(super) struct PreparedLaunch<'a> {
    pub(super) weapon_id: InternedId,
    pub(super) native: super::super::fire_plan::NativeShot<'a>,
    pub(super) launch_speed: i32,
    pub(super) guided: bool,
}

/// Allocate and prepare the native shot before asking for a module plan.
/// A failed trajectory still consumes the allocated identifiers.
#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_bullet<'r>(
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    map: &WorldMap,
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'r>,
    weapon: &'r WeaponType,
    head: &shot_phases::ShotHead,
    prepared: Option<&PreparedShot>,
    target_coords: TargetCoords,
    area_fire_cell: Option<(u16, u16)>,
    entry_target: TargetKind,
    tarcom: Option<TargetKind>,
    binary_frame: u32,
    attacker_override: Option<u64>,
    kratos_burst: Option<super::KratosCustomBurst>,
) -> Option<PreparedLaunch<'r>> {
    let (target_rx, target_ry, target_sub_x, target_sub_y) = target_coords;
    let delivery = classify_projectile_delivery(weapon, rules);
    // `CreateBullet @ 0x0046B050` (called at `0x006FE55D`) takes the bullet's
    // unique id (`0x00410230`) before the launch math, so a launch that then
    // fails has still spent one.
    let bullet_id = substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(native_unique_ids);
    fireat_estimate_debit(
        &mut substrate.entities,
        interner,
        session,
        houses,
        rules,
        snap.stable_id,
        tarcom,
        obj,
        weapon,
    );

    let origin = head.launch_source.coord;
    let shot_phases::ShotLaunch {
        target,
        impact,
        launch,
        target_on_bridge,
    } = match prepared {
        Some(prep) => shot_phases::ShotLaunch::from(prep),
        None => shot_phases::shot_launch(
            substrate,
            interner,
            terrain_objects,
            session,
            houses,
            map,
            scenario_rng,
            rules,
            snap,
            obj,
            selected,
            head,
            &delivery,
            (target_rx, target_ry, target_sub_x, target_sub_y),
            area_fire_cell,
            entry_target,
            tarcom,
            binary_frame,
        ),
    };
    if let Some((mut velocity, launch_speed)) = launch {
        if let Some(burst) = kratos_burst
            && burst.radial
        {
            let count = burst.count.max(1);
            let start = burst.start.clamp(0, count - 1);
            velocity = super::super::fire_coord::kratos_radial_fire_velocity(
                burst.facing,
                count,
                burst.radial_angle,
                burst.radial_z,
                start,
                launch_speed,
            );
        }
        let (weapon_id, mut payload) =
            shot_phases::shot_payload(substrate, interner, rules, snap, selected, prepared, head);
        // A disappearing object can leave the bullet aimed at its last
        // cell. Only an original order to attack the ice may plant on it.
        if obj.ivan
            && let TargetKind::Cell(x, y) = snap.target
            && let Some(terrain) = map.resolved_terrain()
            && crate::sim::world::ice::supports_ice_charge(terrain, (x, y))
        {
            payload = payload.with_ice_charge_cell((x, y));
        }
        let guided = delivery.guidance.is_some();
        let bullet = super::super::FiredBullet {
            native_unique_id,
            source_id: attacker_override.unwrap_or(snap.stable_id),
            target,
            target_position: impact,
            payload,
            max_speed: weapon.speed,
            origin,
            velocity,
            speed: if guided {
                crate::sim::projectile::projectile_velocity_magnitude(velocity)
                    .clamp(0.0, f64::from(u16::MAX)) as u16
            } else {
                launch_speed.clamp(0, i32::from(u16::MAX)) as u16
            },
            target_on_bridge,
            ares_nuke_sw: None,
        };
        let shot = super::super::fire_plan::NativeShot {
            shooter: snap.stable_id,
            target: snap.target,
            target_cell: (target_rx, target_ry),
            slot: selected.module_slot(),
            weapon,
            weapon_name: selected.weapon_id,
            bullet_id,
            bullet,
        };
        Some(PreparedLaunch {
            weapon_id,
            native: shot,
            launch_speed,
            guided,
        })
    } else {
        None
    }
}

/// Record the fire event and return its report sound.
pub(super) fn record_fire_event(
    entities: &EntityStore,
    interner: &mut StringInterner,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    prepared: Option<&PreparedShot>,
    head: &shot_phases::ShotHead,
    binary_frame: u32,
    weapon_id: InternedId,
    out: &mut CombatEmit,
) -> Option<InternedId> {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = binary_frame;
    let (report_sound_id, muzzle_anim) = shot_phases::shot_cues(
        entities,
        interner,
        rules,
        snap,
        obj,
        weapon,
        prepared,
        head.fire.aim_facing16,
    );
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
        fire_coord: head.launch_source.coord,
        fire_offset_y: head.launch_source.offset_y,
        muzzle_anim,
        occupied_building: snap.garrison.is_some(),
        firer_category: snap.category,
    });
    report_sound_id
}

/// Advance a garrison occupant, arm recoil and start the Fire/Spark particle
/// systems after a successful launch.
pub(super) fn advance_occupant_recoil_and_particles(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    is_garrison: bool,
    launch_source: FireAtLaunchSource,
) {
    // `TechnoClass::FireAt @ 0x006FF031..0x006FF085`, right after
    // `BulletClass::Fire`: an occupied building advances its firing occupant,
    // `(+0x69C + 1) % occupants`. Everything after reads the new index: the
    // rearm below (`GetROF` at `0x006FF289` takes the building's weapon
    // through `BuildingClass::GetWeapon @ 0x004526F0`, i.e. the NEXT
    // occupant's ROF and Burst) and the shot's own kill credit, since its
    // Inviso bullet detonates later in its own AI (possibly this frame's
    // Logic tail, once its impact/fuse admits it).
    if is_garrison
        && let Some(building) = substrate.entities.get_mut_if_object_alive(snap.stable_id)
    {
        building
            .passenger_role_mut()
            .occupants_mut()
            .advance_fire_index(selected.air_garrison().map(|crew| crew.fire_index));
    }
    // Techno6FF0B7..6FF15B: only a successfully launched shot arms recoil.
    shot_phases::arm_recoil(
        &mut substrate.entities,
        interner,
        rules,
        snap.stable_id,
        obj,
        weapon,
    );
    // FireAt6FF15F..6FF1A7: a UseFireParticles weapon with no live +304
    // system builds its AttachedParticleSystem as the Spark arm below does.
    let launch = glam::IVec3::new(
        launch_source.coord.x,
        launch_source.coord.y,
        launch_source.coord.z,
    );
    // Its Spark twin follows, FireAt6FF1AD..6FF1F5: after successful
    // Bullet::Fire and recoil, before burst/GetROF/rearm. The coordinate is
    // the retained launch-source local [ESP+44], not a later recomputation.
    // Constructor62DC50 owns identity, registration and target derivation; its
    // result owns Techno+308 liveness.
    for arm in [
        shot_phases::ShotParticles::Fire,
        shot_phases::ShotParticles::Spark,
    ] {
        shot_phases::start_shot_particles(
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
            arm,
        );
    }
}

/// Ares DetachedRailgun / stock IsRailgun's line damage and attached system.
pub(super) fn railgun_mode(
    entities: &EntityStore,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
) -> Option<bool> {
    // FireAt6FF1FB..6FF26E: an IsRailgun weapon with no live +314 system runs
    // the line damage from the launch source, then builds the Railgun system
    // from there to the coordinate it returns, with no target and no House.
    // Ares TechnoClass_Fire_DetachedRailgun (Ares.dll 1004D0C0, hook
    // 0x6FF1FB) enters for IsDetachedRailgun regardless of both tests, and
    // DetachedRailgun2 (1004D0F0, hook 0x6FF26E) then skips the +314 store.
    let detached = rules.ares() && weapon.ares_visuals.is_detached_railgun;
    if detached
        || weapon.is_railgun
            && entities
                .get_if_object_alive(snap.stable_id)
                .is_some_and(|firer| firer.seldom.railgun_particle_system.system().is_none())
    {
        Some(detached)
    } else {
        None
    }
}

/// Install the particle system only after resolving damage along the line.
pub(super) fn finish_railgun(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    launch_source: FireAtLaunchSource,
    end: ProjectileCoord,
    detached: bool,
) {
    let launch = glam::IVec3::new(
        launch_source.coord.x,
        launch_source.coord.y,
        launch_source.coord.z,
    );
    let system = weapon
        .attached_particle_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name))
        .and_then(|type_id| {
            spawn_particle_system(
                substrate,
                interner,
                terrain_objects,
                native_unique_ids,
                lifecycle_test_events,
                projectiles,
                terrain,
                alpha_shapes,
                type_id,
                launch,
                None,
                Some(snap.stable_id),
                glam::IVec3::new(end.x, end.y, end.z),
                None,
                rules,
            )
        });
    if !detached && let Some(firer) = substrate.entities.get_mut_if_object_alive(snap.stable_id) {
        let note = firer.note_names();
        firer.bind_railgun_particle_system(system, note);
    }
}

/// GetROF, the berserk halving rearm, and the since-last-shot frame write.
pub(super) fn schedule_rearm_and_last_fire(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    prepared: Option<&PreparedShot>,
    burst: crate::sim::combat::burst::WeaponBurst,
    binary_frame: u32,
    alternate_single_burst: bool,
    force_full_rearm: bool,
) {
    // GetROF (`0x006FCFA0`) reads its weapon through GetWeapon (vt+0x3F8,
    // `0x006FCFCA`), after the advance above. Preserve a missing weapon:
    // `0x006FCFD2..0x006FCFDD` returns 1 without an RNG draw, rather than
    // reusing the weapon just fired (native `techno_rearm.json` null arm).
    let (rof_weapon, rof_occupant) = if prepared.is_some_and(|prep| prep.same_rof_weapon) {
        (Some(weapon), None)
    } else {
        shot_phases::rof_weapon(
            &substrate.entities,
            interner,
            rules,
            snap.stable_id,
            obj,
            selected.index,
        )
    };

    let next_index = burst.next_index();
    // `CALL [EDX+0x318]` at `0x006FF289`.
    let rof = fireat_get_rof_for_occupant(
        scenario_rng,
        substrate,
        interner,
        houses,
        rules,
        snap,
        obj,
        rof_weapon,
        next_index,
        rof_occupant,
        force_full_rearm,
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
    let berserk = substrate.entities.berserk_is_active(snap.stable_id);
    shot_phases::rearm_firer(
        &mut substrate.entities,
        rules,
        snap,
        weapon,
        binary_frame,
        next_index,
        alternate_single_burst,
        force_full_rearm,
        |_| shot_phases::berserk_rearm(rules, obj, berserk, rof),
    );
    if let Some(last_fire) = substrate.entities.last_fire_frame_mut(snap.stable_id) {
        last_fire.record(binary_frame);
    }
}

/// TechnoClass::FireAt's Report sound after GetROF, before the muzzle anim.
pub(super) fn play_report_sound(
    receiver_fixture: &ReceiverFixture,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    house_alliances: &HouseAlliances,
    fog: &crate::sim::vision::FogState,
    terrain: Option<&ResolvedTerrainGrid>,
    entities: &EntityStore,
    super_weapons: &SuperWeapons,
    rules: &RuleSet,
    report_sound_id: Option<InternedId>,
    launch_source: FireAtLaunchSource,
    effects: &mut FrameEffects<'_>,
) {
    // TechnoClass::FireAt6FF38F calls VocClass::PlayAt7509E0 before the
    // muzzle constructor6FF3C2. Admit through the shared sound owner here:
    // later Bullet AI can submit a death cue competing for the same pool.
    if let Some(report_id) = report_sound_id
        && sound_enabled_in(receiver_fixture)
    {
        sound_events.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(interner.resolve(report_id)),
            crate::sim::anim_class::AnimWorldCoord {
                x: launch_source.coord.x,
                y: launch_source.coord.y,
                z: launch_source.coord.z,
            },
        ));
        effects.flush_sound(
            || {
                crate::sim::world::client_world(
                    session,
                    interner,
                    houses,
                    house_alliances,
                    fog,
                    terrain,
                    entities,
                    sound_events,
                    super_weapons,
                )
            },
            rules,
        );
    }
}

/// The mutually exclusive FireAt effect ladder: laser, electric bolt,
/// radiation beam and radiation eruption.
pub(super) fn emit_fired_effect_layers(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    main_rng: &mut SimRng,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    session: &ScenarioSession,
    house_alliances: &HouseAlliances,
    houses: &Houses,
    bombs: &crate::sim::bomb::BombList,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    effect_anims: &crate::sim::anim_class::EffectAnims,
    map: &WorldMap,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    prism_support_count: i32,
) {
    // 6FF4CC..6FF54B: successful FireAt only, after burst advance and before
    // ammo/RevealOnFire. SpawnLaser recomputes its own current GetFLH.
    super::super::laser::fired(
        &substrate.entities,
        interner,
        terrain_objects,
        session,
        lifecycle_outputs,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        rules,
        snap.stable_id,
        snap.target,
        selected.index,
        weapon,
        prism_support_count,
    );
    super::super::electric_bolt::fired(
        substrate,
        interner,
        terrain_objects,
        main_rng,
        native_unique_ids,
        house_alliances,
        houses,
        bombs,
        lifecycle_outputs,
        lifecycle_test_events,
        projectiles,
        effect_anims,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        map.overlay_grid.as_ref(),
        alpha_shapes,
        session.binary_frame(),
        rules,
        snap.stable_id,
        snap.target,
        weapon,
    );
    super::super::radiation_beam::fired(
        &substrate.entities,
        interner,
        terrain_objects,
        lifecycle_outputs,
        map.resolved_terrain.as_ref(),
        &map.shared_cell_dummy,
        session.binary_frame(),
        rules,
        snap.stable_id,
        snap.target,
        weapon,
        selected.index,
    );
    super::super::radiation_beam::erupted(
        &substrate.entities,
        &substrate.voxel_anims,
        terrain_objects,
        main_rng,
        lifecycle_outputs,
        map.resolved_terrain.as_ref(),
        session.binary_frame(),
        rules,
        snap.stable_id,
        weapon,
    );
}

/// Mag's linked wave or Ares OtherWaves after the four effect layers.
pub(super) fn later_wave(
    active_wave_links: &ActiveWaveLinks,
    rules: &RuleSet,
    shooter: u64,
    weapon: &WeaponType,
) -> Option<u8> {
    // Mag6FF5F5..6FF650 admits at most one linked Wave. The native Unit
    // constructor/update can reverse its endpoints before returning here.
    // Ares 3.0 TechnoClass_Fire_OtherWaves (10056E60, hook 0x6FF5F5): a
    // weapon past the four earlier effects and without IsMagBeam creates a TS
    // laser wave (type 2 for `Wave.IsBigLaser`, else 1 for `Wave.IsLaser`)
    // through CreateWave, whatever wave the firer links already; the new wave
    // replaces the link (Techno+0x324).
    match fire_at_effect(weapon) {
        FireAtEffect::MagneticWave => active_wave_links.wave_of(shooter).is_none().then_some(3),
        FireAtEffect::None if rules.ares() => weapon.ares_visuals.laser_wave_type(),
        _ => None,
    }
}

/// FireAt6FF65A DecreaseAmmo and 0x006FF66C RevealOnFire.
pub(super) fn debit_ammo_and_reveal(
    substrate: &mut ObjectSubstrate,
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut crate::sim::vision::FogState,
    house_alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    map: &WorldMap,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    trigger_runtime: &TriggerRuntime,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    binary_frame: u32,
) {
    // FireAt6FF65A: shared DecreaseAmmo70D670 (+390) debits only signed>0.
    // Aircraft's override is RET41B900; release/dock retain their own writes.
    if let Some(entity) = substrate.entities.get_mut_if_object_alive(snap.stable_id)
        && !entity.category().is_aircraft()
        && let Some(ammo) = entity.ammo_mut()
    {
        ammo.decrease_by(weapon.ammo_cost());
    }
    // Kratos `StandExtHook.cpp:121` (hook `0x006FF66C`, after DecreaseAmmo):
    // a Stand with `UseMasterAmmo=yes` debits one round from its master and
    // restarts the master's reload clock when the master has ammo.
    if rules.kratos()
        && let Some(master_id) = substrate
            .entities
            .get(snap.stable_id)
            .and_then(|entity| entity.kratos_attach_effects().stand_link.as_ref())
            .filter(|link| link.data.use_master_ammo)
            .map(|link| link.master)
        && crate::sim::kratos_attach_effect::kratos_entity_alive(&substrate.entities, master_id)
        && substrate
            .entities
            .get(master_id)
            .and_then(|entity| entity.ammo())
            .is_some_and(|ammo| ammo.current() > 0)
    {
        let master_type_ref = substrate
            .entities
            .get(master_id)
            .map(|entity| entity.type_ref());
        if let Some(entity) = substrate.entities.get_mut(master_id)
            && let Some(ammo) = entity.ammo_mut()
        {
            ammo.decrease_by(1);
        }
        if master_type_ref
            .and_then(|type_ref| interner.object_type(type_ref, rules))
            .is_some()
        {
            // Phobos shared-ammo hook 0x6FB086 sits at StartReloading entry.
            crate::sim::transport_reloaders::start_reloading_ammo_with_shared(
                &mut substrate.entities,
                interner,
                rules,
                master_id,
                binary_frame as i32,
            );
        }
    }
    // `0x006FF66C`, after DecreaseAmmo (`0x006FF656`): RevealOnFire.
    reveal_on_fire(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.discovery_follow_ups,
        interner,
        terrain_objects,
        session,
        fog,
        house_alliances,
        houses,
        reveal_viewers,
        &map.path_grid,
        &map.resolved_terrain,
        dirty_cells,
        power_states,
        trigger_runtime,
        rules,
        snap.stable_id,
        snap.target,
        weapon.reveal_on_fire,
        FireDisclosurePath::Shot,
    );
}

/// Apply the class-specific suffix and the disguise blink after the base tail.
pub(super) fn settle_after_shot(
    entities: &mut EntityStore,
    interner: &StringInterner,
    projectiles: &mut ProjectileStore,
    scan_batch: &mut Option<crate::sim::world::ScanBatch>,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    weapon: &WeaponType,
    shot_bullet: Option<u64>,
    binary_frame: u32,
) {
    // Concrete class FireAt suffixes follow the base tail, including
    // LimboLaunch. Ares reload / Infantry panic and Unit's firing counter /
    // Scalable work stay here for ordinary and direct mission FireAt callers.
    shot_phases::settle_class_fire(
        entities,
        interner,
        projectiles,
        rules,
        snap,
        weapon,
        shot_bullet,
        binary_frame,
    );
    // Fire741340's last step (74143E..741471): a DisguiseWhenStill= Unit
    // (UnitType+0xD32) starts its disguise blink for the weapon's
    // DisguiseFakeBlinkTime= (+0x13C), read by IsClearlyVisibleTo and the
    // computer's disguise detection.
    if snap.category.is_unit()
        && obj.disguise_when_still
        && let Some(disguise) = entities
            .get_mut_if_object_alive(snap.stable_id)
            .and_then(|entity| entity.existing_disguise_mut())
    {
        disguise.start_fire_blink(binary_frame, weapon.disguise_fake_blink_time);
        note_disguise_blink_started(scan_batch);
    }
}
