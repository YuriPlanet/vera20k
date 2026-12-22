//! Phase helpers for `emit_admitted_fire`. Each function owns one section
//! of the native FireAt walk after admission; the parent keeps their order.

use super::*;
use crate::sim::combat::combat_weapon::SelectedWeapon;
use crate::sim::world::LifecycleOutput;

type TargetCoords = (u16, u16, SimFixed, SimFixed);

/// Phobos firing-count and weapon AttachEffect hooks, the limpet intercept and
/// the target-in-limbo gate, all before any FireAt launch branch.
pub(super) fn pre_launch_hooks(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    snap: &AttackerSnapshot,
    selected: &SelectedWeapon<'_>,
    effects: &mut FrameEffects<'_>,
) -> Option<()> {
    let weapon = selected.weapon;
    // ObjectCtor5F3B37 sets Abstract flag0x2 (Object, not Foot0x4).
    // FireAt6FDD88..6FDDBE refuses any Object with +81 InLimbo before
    // Suicide or launch work. Cells bypass this gate; missing IDs represent
    // retired Objects. Infantry's pre-base firing-latch clear stays above it.
    if let TargetKind::Entity(id) = snap.target {
        if shot_phases::target_in_limbo(&world.substrate.entities, &world.terrain_objects, id) {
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
            Some(snap.stable_id),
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
        world.commit_projectile_detonations(rules, overlay_registry, &detonations, effects);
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
        return None;
    }
    Some(())
}

/// The weapons that return from FireAt before a bullet is created: suicide,
/// retained systems, spawner and drain links. The caller turns `None` into a
/// return from `emit_admitted_fire`.
pub(super) fn early_weapon_exits(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'_>,
    target_type_ref: InternedId,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) -> Option<()> {
    let weapon = selected.weapon;
    if weapon.suicide {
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
    if shot_phases::attached_system_retained(&world.substrate.entities, weapon, snap.stable_id) {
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
        let alive = world
            .substrate
            .spawn_manager(snap.stable_id)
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
    Some(())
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
        .get(snap.stable_id)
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
    );
    shot_phases::rearm_firer(
        &mut substrate.entities,
        rules,
        snap,
        weapon,
        binary_frame,
        next_index,
        alternate_single_burst,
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

/// The allocated bullet and the outcome of its launch attempt.
pub(super) struct ShotLaunchOutcome {
    pub(super) bullet_id: u64,
    pub(super) planned: Option<Vec<super::super::fire_plan::PlanBullet>>,
    pub(super) weapon_id: Option<InternedId>,
}

/// Allocate the bullet and run CreateBullet's launch path, including any
/// Wasm fire-plan delegation. A failed launch leaves `weapon_id` empty; the
/// caller still runs the FireAt tail.
pub(super) fn launch_shot_bullet(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    head: &shot_phases::ShotHead,
    prepared: Option<&PreparedShot>,
    target_coords: TargetCoords,
    area_fire_cell: Option<(u16, u16)>,
    entry_target: TargetKind,
    tarcom: Option<TargetKind>,
    binary_frame: u32,
) -> ShotLaunchOutcome {
    let (target_rx, target_ry, target_sub_x, target_sub_y) = target_coords;
    let delivery = classify_projectile_delivery(weapon, rules);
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
    let mut planned: Option<Vec<super::super::fire_plan::PlanBullet>> = None;
    let launched_weapon = {
        let origin = head.launch_source.coord;
        let shot_phases::ShotLaunch {
            target,
            impact,
            launch,
            target_on_bridge,
        } = match prepared {
            Some(prep) => shot_phases::ShotLaunch::from(prep),
            None => shot_phases::shot_launch(
                &mut world.substrate,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                &world.houses,
                &world.map,
                &mut world.scenario_rng,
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
        if let Some((velocity, launch_speed)) = launch {
            let (weapon_id, payload) = shot_phases::shot_payload(
                &mut world.substrate,
                &mut world.interner,
                rules,
                snap,
                selected,
                prepared,
                head,
            );
            let bullet = super::super::FiredBullet {
                native_unique_id,
                source_id: snap.stable_id,
                target,
                target_position: impact,
                payload,
                max_speed: weapon.speed,
                origin,
                velocity,
                speed: if delivery.guidance.is_some() {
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
            let plan = super::super::fire_plan::fire_plan_ask(
                &world.trigger_runtime,
                &world.interner,
                rules,
                &shot,
            )
            .and_then(|ask| super::super::fire_plan::fire_plan(world.decide(rules, ask)));
            match plan {
                None => {
                    super::super::admit_fired_bullet(world, rules, weapon, bullet_id, bullet, true)
                        .then_some(weapon_id)
                }
                Some(plan) => {
                    planned = Some(super::super::fire_plan::launch_fire_plan(
                        world, rules, &shot, &plan,
                    ));
                    Some(weapon_id)
                }
            }
        } else {
            None
        }
    };
    ShotLaunchOutcome {
        bullet_id,
        planned,
        weapon_id: launched_weapon,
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
    if is_garrison && let Some(building) = substrate.entities.get_mut(snap.stable_id) {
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
pub(super) fn emit_railgun_stage(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    weapon: &WeaponType,
    launch_source: FireAtLaunchSource,
    overlay_registry: Option<&OverlayTypeRegistry>,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) {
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
        let end = super::super::railgun::line_damage(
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
                    &mut world.substrate,
                    &world.interner,
                    &mut world.terrain_objects,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.projectiles,
                    world.map.resolved_terrain.as_ref(),
                    &mut world.alpha_shapes,
                    type_id,
                    launch,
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
    shot_phases::rearm_firer(
        &mut substrate.entities,
        rules,
        snap,
        weapon,
        binary_frame,
        next_index,
        alternate_single_burst,
        |firer| shot_phases::berserk_rearm(rules, obj, firer, rof),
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

/// The muzzle anim and the Sonic wave committed beside it.
pub(super) fn admit_muzzle_and_sonic_wave(
    world: &mut Simulation,
    rules: &RuleSet,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) {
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
            &world.effect_anims,
            &mut world.map.resolved_terrain,
            &world.map.shared_cell_dummy,
            &mut world.map.overlay_grid,
            &mut world.map.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            rules,
            event,
            Some(&world.houses),
        );
        // Sonic6FF470 precedes the independent later-effect ladder.
        if weapon.is_sonic && callbacks_enabled(&world.receiver_fixture) {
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
pub(super) fn commit_later_wave(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    selected: &SelectedWeapon<'_>,
    weapon: &WeaponType,
    out: &mut CombatEmit,
    effects: &mut FrameEffects<'_>,
) {
    // Mag6FF5F5..6FF650 admits at most one linked Wave. The native Unit
    // constructor/update can reverse its endpoints before returning here.
    // Ares 3.0 TechnoClass_Fire_OtherWaves (10056E60, hook 0x6FF5F5): a
    // weapon past the four earlier effects and without IsMagBeam creates a TS
    // laser wave (type 2 for `Wave.IsBigLaser`, else 1 for `Wave.IsLaser`)
    // through CreateWave, whatever wave the firer links already; the new wave
    // replaces the link (Techno+0x324).
    let later_wave = match fire_at_effect(weapon) {
        FireAtEffect::MagneticWave => world.active_wave_id(snap.stable_id).is_none().then_some(3),
        FireAtEffect::None if rules.ares() => weapon.ares_visuals.laser_wave_type(),
        _ => None,
    };
    if let Some(wave_type) = later_wave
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
) {
    // FireAt6FF65A: shared DecreaseAmmo70D670 (+390) debits only signed>0.
    // Aircraft's override is RET41B900; release/dock retain their own writes.
    if let Some(entity) = substrate.entities.get_mut(snap.stable_id)
        && entity.category() != EntityCategory::Aircraft
        && let Some(ammo) = entity.ammo_mut()
    {
        ammo.decrease_by(weapon.ammo_cost());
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

/// The FireAt tail, concrete class suffix and the disguise blink it triggers.
pub(super) fn settle_after_shot(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    obj: &ObjectType,
    weapon: &WeaponType,
    shot_bullet: Option<u64>,
    binary_frame: u32,
    effects: &mut FrameEffects<'_>,
) {
    fireat_tail(world, rules, snap, weapon, shot_bullet, effects);
    // Concrete class FireAt suffixes follow the base tail, including
    // LimboLaunch. Ares reload / Infantry panic and Unit's firing counter /
    // Scalable work stay here for ordinary and direct mission FireAt callers.
    shot_phases::settle_class_fire(
        &mut world.substrate.entities,
        &world.interner,
        &mut world.projectiles,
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
    if snap.category == EntityCategory::Unit
        && obj.disguise_when_still
        && let Some(disguise) = world
            .substrate
            .entities
            .get_mut(snap.stable_id)
            .and_then(|entity| entity.existing_disguise_mut())
    {
        disguise.start_fire_blink(binary_frame, weapon.disguise_fake_blink_time);
        note_disguise_blink_started(&mut world.scan_batch);
    }
}

/// Wasm `Fire` on the shooter and `AttackedBy` on the target after launch.
pub(super) fn emit_shot_module_events(
    world: &mut Simulation,
    rules: &RuleSet,
    snap: &AttackerSnapshot,
    selected: &SelectedWeapon<'_>,
    target_coords: (u16, u16),
    bullet_id: u64,
    planned: Option<&[super::super::fire_plan::PlanBullet]>,
    effects: &mut FrameEffects<'_>,
) {
    for event in shot_phases::shot_module_events(
        &world.trigger_runtime,
        rules,
        snap,
        selected,
        target_coords,
        bullet_id,
        planned,
    ) {
        world.raise_module_event(rules, effects, event);
    }
}
