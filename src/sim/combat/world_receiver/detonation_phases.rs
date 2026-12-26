//! The phases of a bullet's detonation and of an area damage call that read
//! or write only a few owners. The detonation and area drivers run them in
//! order and keep every call that can damage, remove or command an object.

use super::*;

/// Enter an area damage call at the moment of impact: Kratos's payment, the
/// entry gate and the wall route. Earlier detonations in the same batch may
/// already have changed the map or its occupants. The object list layer is
/// the one the receiver collection selects, filled in after it.
pub(super) fn enter_area_damage<'r>(
    houses: &mut Houses,
    map: &WorldMap,
    overlay_registry: Option<&OverlayTypeRegistry>,
    no_damage: bool,
    rules: &RuleSet,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &'r WarheadType,
    origin: (u64, Option<InternedId>, InternedId),
) -> AreaDamageContinuation<'r> {
    // Kratos `MapClass_DamageArea` (hook `0x489280`): one `TransactMoney` per entry.
    if rules.kratos()
        && warhead.show_me_the_money != 0
        && let Some(house) = origin.1
    {
        credit_income::transact_money(houses, house, warhead.show_me_the_money);
    }
    let (rx, ry, ..) = projectile_impact_cell(impact);
    let entered = combat_aoe::area_damage_enters(damage, warhead, no_damage, rules.ares());
    let routed_wall = entered
        && area_routes_to_wall(
            map.resolved_terrain.as_ref(),
            map.overlay_grid.as_ref(),
            overlay_registry,
            (rx, ry),
            warhead,
        );
    AreaDamageContinuation {
        cell: (rx, ry),
        impact,
        damage,
        source_id: origin.0,
        source_house: origin.1,
        warhead,
        warhead_ref: origin.2,
        object_list_layer: crate::sim::map::bridge_topology::ListLayer::Ground,
        routed_wall,
        isolation_armed: false,
        entered,
    }
}

/// The bridge callback an area damage call with a `Wall=` warhead makes.
pub(super) fn area_bridge_event(
    context: &AreaDamageContinuation<'_>,
    is_ion_cannon_warhead: bool,
    ares: bool,
) -> BridgeDamageEvent {
    BridgeDamageEvent {
        rx: context.cell.0,
        ry: context.cell.1,
        damage: context.damage,
        warhead_ref: context.warhead_ref,
        is_ion_cannon: bridge_absolute_destroyer(context.warhead, is_ion_cannon_warhead, ares),
        impact_z_leptons: context.impact.z,
    }
}

/// Build a particle system at `position` and its one immediate child. The
/// system freezes zero target coords; the child receives the position for both
/// its source and its target, not that frozen system target.
pub(super) fn spawn_area_particles(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    alpha_shapes: &mut AlphaShapes,
    system_name: Option<&str>,
    position: glam::IVec3,
    owner_house: Option<InternedId>,
    rules: &RuleSet,
) {
    let Some(type_id) = system_name.and_then(|name| rules.ps_type_id_by_name(name)) else {
        return;
    };
    if let Some(system) = spawn_particle_system(
        &mut *substrate,
        interner,
        terrain_objects,
        &mut *native_unique_ids,
        lifecycle_test_events,
        projectiles,
        terrain,
        &mut *alpha_shapes,
        type_id,
        position,
        None,
        None,
        glam::IVec3::ZERO,
        owner_house,
        rules,
    ) {
        spawn_particle_in_system(
            substrate,
            rng,
            native_unique_ids,
            terrain,
            alpha_shapes,
            system,
            position,
            position,
            rules,
        );
    }
}

/// The radiation a bullet's weapon leaves at its impact, with the house and
/// firer a Phobos radiation type may ask for.
pub(super) fn radiation_detonation(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    projectiles: &ProjectileStore,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
) -> Option<crate::sim::radiation::RadDetonation> {
    let weapon = detonation
        .payload
        .installed_weapon()
        .and_then(|weapon| interner.weapon_type(weapon, rules))
        .filter(|weapon| weapon.rad_level > 0)?;
    let rad_warhead = rules.weapon_warhead(weapon)?;
    let (rx, ry, ..) = projectile_impact_cell(detonation.impact);
    Some(crate::sim::radiation::RadDetonation {
        rx,
        ry,
        rad_level: weapon.rad_level,
        // 46917A/469180 read Weapon+AC -> Warhead+124, which
        // need not be the Bullet's independently constructed warhead.
        spread: super::super::cell_spread::whole_cells(rad_warhead.cell_spread_f64),
        // Phobos `WeaponTypeExt::RadType` binds the field's type.
        rad_type: weapon.rad_type.clone(),
        // Phobos `CreateInstance(owner, invoker)`: the round's house
        // and firer, kept only when the bound type asks for them.
        // `BulletExt::FirerHouse` / the simulated detonation's
        // `pFiringHouse` stand in after the source Techno expires.
        firing_house: detonation_source_house(entities, projectiles, detonation, rules),
        invoker: entities
            .contains(detonation.source_id)
            .then_some(detonation.source_id),
    })
}

/// The snapped target an Ares weapon may abduct, with that weapon:
/// `Abductor.Temporal` weapons abduct elsewhere.
pub(super) fn abduction_target<'r>(
    snapped: Option<TargetKind>,
    weapon: Option<&'r crate::rules::weapon_type::WeaponType>,
) -> Option<(u64, &'r crate::rules::weapon_type::WeaponType)> {
    match (snapped, weapon) {
        (Some(TargetKind::Entity(target)), Some(weapon)) if !weapon.ares_abductor.temporal => {
            Some((target, weapon))
        }
        _ => None,
    }
}

/// What a shot that passed through a garrisoned building does to the occupant
/// it reached.
pub(super) struct OccupantHit {
    pub(super) building_id: u64,
    pub(super) victim: u64,
    /// How many occupants stay inside.
    pub(super) inside: i32,
    /// The damage he receives; none when he was taken out of the list to die.
    pub(super) damage: Option<EntityDamageEvent>,
}

/// `BulletExt::ExtData::DamageOccupants @ 10019AC0`: a shot at a garrisoned
/// building whose type has a positive `UC.PassThrough` passes through to one
/// occupant, unless its projectile is `SubjectToTrenches=` (default) and a
/// Scenario `RandomDouble` is at least the pass-through rate. The occupant
/// is `RandomRanged(0, n - 1)`; when `UC.FatalRate` is positive and another
/// `RandomDouble` is below it he is taken out of the list, and the caller
/// announces him (`Destroyed`, the Death_Announcement slot) and UnInits him,
/// with no kill recorded; otherwise he receives
/// `ceil(Health * UC.DamageMultiplier)` of the bullet's warhead from its owner
/// (not ignoring defences, no passenger escape). None when nothing passed
/// through.
pub(super) fn occupant_hit(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    projectiles: &ProjectileStore,
    rng: &mut crate::sim::rng::SimRng,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
) -> Option<OccupantHit> {
    let current = projectiles.current_detonation(*detonation);
    let ProjectileTarget::Entity(building_id) = current.target else {
        return None;
    };
    let building = entities
        .get_if_object_alive(building_id)
        .filter(|building| building.category() == EntityCategory::Structure)?;
    let ext = interner
        .object_type(building.type_ref(), rules)?
        .building_type_ext();
    let occupants = building.passenger_role().occupants().ids();
    let pass_through = f64::from_bits(ext.uc_pass_through.bits());
    if occupants.is_empty() || pass_through <= 0.0 {
        return None;
    }
    let subject_to_trenches = current
        .payload
        .projectile_type()
        .and_then(|id| interner.projectile_type(id, rules))
        .is_none_or(|projectile| projectile.bullet_type_ext.subject_to_trenches);
    if subject_to_trenches && rng.random_double() >= pass_through {
        return None;
    }
    let pick = rng.next_range_i32_inclusive(0, occupants.len() as i32 - 1) as usize;
    let victim = *occupants.get(pick)?;
    if !entities.is_object_alive(victim) {
        return None;
    }
    let fatal_rate = f64::from_bits(ext.uc_fatal_rate.bits());
    let damage = if fatal_rate > 0.0 && rng.random_double() < fatal_rate {
        if let Some(building) = entities.get_mut_if_object_alive(building_id) {
            building
                .passenger_role_mut()
                .occupants_mut()
                .remove_expired(victim);
        }
        None
    } else {
        // `static_cast<int>(std::ceil(Health * multiplier))`; Health is the
        // bullet's undivided damage.
        let multiplier = f64::from_bits(ext.uc_damage_multiplier.bits());
        Some(EntityDamageEvent::direct_receiver(
            victim,
            (f64::from(current.payload.base_damage) * multiplier).ceil() as i32,
            0,
            current.source_id,
            detonation_source_house(entities, projectiles, &current, rules),
            current.payload.warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: true,
            },
        ))
    };
    let inside = entities.get(building_id).map_or(0, |building| {
        building.passenger_role().occupants().ids().len() as i32
    });
    Some(OccupantHit {
        building_id,
        victim,
        inside,
        damage,
    })
}

/// Announce an occupant a shot killed inside his building (`Destroyed`, the
/// Death_Announcement slot).
pub(super) fn announce_dead_occupant(
    entities: &EntityStore,
    interner: &mut crate::sim::intern::StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    rules: &RuleSet,
    victim: u64,
) {
    let event = entities.get_if_object_alive(victim).and_then(|entity| {
        death_announcement_event(
            interner.object_type(entity.type_ref(), rules)?,
            entity.type_ref(),
            entity.category(),
            entity.position.rx(),
            entity.position.ry(),
            entity.owner(),
            rules.ares_form(),
        )
    });
    if let Some(event) = event {
        dispatch_unit_lost_events(interner, session, sounds, houses, &[event]);
    }
}

/// Fix a hit garrison's firing index and settle its raid status.
pub(super) fn settle_hit_garrison(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    houses: &Houses,
    building_id: u64,
) {
    if let Some(building) = entities.get_mut_if_object_alive(building_id) {
        building
            .passenger_role_mut()
            .occupants_mut()
            .repair_fire_index();
    }
    ares_eval_raid_status(entities, call_follow_ups, houses, building_id);
}

/// Whether the bullet's target is a unit. `BulletClass::DetonateAtCoord
/// @ 0x0046978e` is the chain's only conditional arm and the only one that
/// consults the target: it reads the bullet's raw `+0x10c` and calls
/// `What_Am_I` through vtable `+0x2c`, claiming the impact only for RTTI 1
/// (`UnitClass::What_Am_I @ 0x00746e20`). A cell, dummy-cell or null target is
/// never a UnitClass.
pub(super) fn special_detonation_target(
    entities: &EntityStore,
    target: ProjectileTarget,
) -> SpecialDetonationTarget {
    SpecialDetonationTarget {
        is_unit: matches!(target, ProjectileTarget::Entity(id)
            if entities.get(id).is_some_and(|entity| entity.category() == EntityCategory::Unit)),
    }
}

/// Which objects an immediate effect shot still refers to. Such a shot has no
/// projectile listening for expiry, so the references an effect pass retires
/// are cleared by comparing the two ends of the pass.
pub(super) struct ImmediateShotReferences {
    source_live: bool,
    target_live: bool,
}

impl ImmediateShotReferences {
    /// A destroyed building can keep its object until the explosion finishes,
    /// even though its health reached zero.
    fn live(entities: &EntityStore, id: u64) -> bool {
        entities
            .get_with_core(id)
            .is_some_and(|(_, core)| core.status().is_object_alive() && core.is_alive())
    }

    fn target_live(entities: &EntityStore, detonation: &ProjectileDetonation) -> bool {
        matches!(detonation.target, ProjectileTarget::Entity(id) if Self::live(entities, id))
    }

    pub(super) fn before(entities: &EntityStore, detonation: &ProjectileDetonation) -> Self {
        Self {
            source_live: Self::live(entities, detonation.source_id),
            target_live: Self::target_live(entities, detonation),
        }
    }

    /// Clear what was live before the pass and no longer is.
    pub(super) fn clear_retired(
        &self,
        entities: &EntityStore,
        detonation: &mut ProjectileDetonation,
    ) {
        if self.source_live && !Self::live(entities, detonation.source_id) {
            detonation.source_id = RAD_NO_ATTACKER;
        }
        if self.target_live && !Self::target_live(entities, detonation) {
            detonation.target = ProjectileTarget::None;
        }
    }
}

/// How many times a bullet detonates, and whether each detonation draws its
/// successor's place.
///
/// A death weapon and a Phobos instant AttachEffect shot both skip the
/// BulletClass cluster loop and its draws. A grinder weapon's
/// `FireWeaponAtSelf` detonation and a module's `DetonateWeapon` do the same. Phobos
/// `BulletClass_Explodes_AirburstCheck1/2` and Ares BulletClass_Fire_SplitsB
/// (1001A810, hook 0x468FFA) make `Splits` take the airburst arm: one
/// detonation and no outer cluster draws.
pub(super) fn detonation_clusters(
    projectile_type: Option<&crate::rules::projectile_type::ProjectileType>,
    reason: crate::sim::projectile::ProjectileDetonationReason,
    phobos: bool,
) -> (i32, bool) {
    use crate::sim::projectile::ProjectileDetonationReason as Reason;
    let single = matches!(
        reason,
        Reason::DeathWeapon
            | Reason::AttachEffectShot
            | Reason::GrindingWeapon
            | Reason::ModuleWeapon
    );
    match projectile_type {
        Some(projectile) if !projectile.airburst_arm(phobos) && !single => {
            (projectile.cluster.max(0), true)
        }
        _ => (1, false),
    }
}

/// How far from the impact the next cluster lands, at least and at most.
pub(super) fn cluster_scatter(
    projectile_type: Option<&crate::rules::projectile_type::ProjectileType>,
    phobos: bool,
) -> (i32, i32) {
    projectile_type
        .filter(|_| phobos)
        .map_or((0x100, 0x200), |projectile| {
            (
                projectile.cluster_scatter_min,
                projectile.cluster_scatter_max,
            )
        })
}

/// The screen shake a detonation rolls.
///
/// BulletClass::DetonateAtCoord prologue @0x004690B0 reads each axis pair
/// before its special/damage chain (0x004690CE..0x0046912B). The native tests
/// either bound for nonzero, then calls the shared RandomRanged @0x0065C7E0 on
/// g_MainRng @0x00886B88, X before Y.
///
/// Phobos `BulletClass_Logics_NewChecks` (`0x4690D4`): when `ShakeIsLocal`
/// resolves true and `TacticalClass::CoordsToClient` reports the detonation
/// outside the current view, the hook returns `SkipShaking` (`0x469130`). That
/// skips only the axis pair draws and still runs the detonation body.
pub(super) fn roll_screen_shake(
    main_rng: &mut crate::sim::rng::SimRng,
    local_tactical_view: Option<crate::sim::combat::LocalTacticalView>,
    rules: &RuleSet,
    warhead: &WarheadType,
    impact: ProjectileCoord,
) -> Option<crate::sim::combat::ScreenShakeUpdate> {
    let visible = !rules.shake_is_local_for(warhead)
        || local_tactical_view.is_none_or(|view| {
            view.contains_world_point(crate::util::lepton::absolute_leptons_to_screen(
                impact.x, impact.y, impact.z,
            ))
        });
    if !visible {
        return None;
    }
    let mut roll =
        |low, high| (low != 0 || high != 0).then(|| main_rng.next_range_i32_inclusive(low, high));
    let x = roll(warhead.shake_x_lo, warhead.shake_x_hi);
    let y = roll(warhead.shake_y_lo, warhead.shake_y_hi);
    (x.is_some() || y.is_some()).then_some(crate::sim::combat::ScreenShakeUpdate { x, y })
}
