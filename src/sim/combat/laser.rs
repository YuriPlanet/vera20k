//! LaserDraw construction facts. The ordered lifecycle stream hands copied
//! coordinates to presentation; lasers have no simulation object or pointer
//! registration. Original: SpawnLaser6FD210, support44ABD0, ctor54FE60.

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::{FrameChannel, LifecycleOutput};
use crate::util::native_x87::NativeF32Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LaserBirth {
    pub frame: i32,
    pub from: ProjectileCoord,
    pub to: ProjectileCoord,
    pub z_adjust: i32,
    pub duration: i32,
    pub width: i32,
    /// Laser+21: the supported Prism main beam's doubled first color.
    pub supported: bool,
    pub color: LaserColor,
    /// Laser+54, copied by54FE60: the intensity a fading laser starts at.
    /// Every caller passes 1.0 except the Railgun system's (`0x0062F8A4`),
    /// which passes 0.5.
    pub fade_start: NativeF32Bits,
    /// Laser+58, copied by54FE60. Ordinary lasers fade1→0; the delayed
    /// ring caller4A778E/4A785F retains0.5 as its other endpoint.
    pub fade_end: NativeF32Bits,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaserColor {
    /// House+56FC is resolved once at construction by the existing client
    /// color owner. Capture the owner now, never look up the firer later.
    House(InternedId),
    /// The general54FE60 caller4A7526 copies the same House RGB and half
    /// of it for the outer lines. It does not select DrawBeamSpecial.
    HouseWithHalfOuter { owner: InternedId, spread: [u8; 3] },
    Explicit {
        inner: [u8; 3],
        outer: [u8; 3],
        spread: [u8; 3],
    },
}

/// Techno6FD210 recomputes GetFLH after FireAt advances its burst/occupant.
/// The caller supplies the support count sampled before ProcessDelayedFire
/// consumes it; it is not a second stored count.
pub(crate) fn fired(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    source_id: u64,
    target: super::TargetKind,
    weapon_index: i32,
    weapon: &WeaponType,
    prism_support_count: i32,
) {
    if super::world_fire::fire_at_effect(weapon) != super::world_fire::FireAtEffect::Laser {
        return;
    }
    // 100563D0 reads the fired weapon's extension (EBX), not the building
    // arm's re-read below, so it is sampled before the rebind.
    let thickness = weapon.ares_visuals.laser_thickness;
    let Some(source) = entities.get(source_id) else {
        return;
    };
    let Some(obj) = interner.object_type(source.type_ref(), rules) else {
        return;
    };
    // FireAt6FF4CC gates on the fired weapon above, but its building arm
    // 6FF4EA re-reads GetCurrentWeapon after occupant/burst advancement.
    // Only the payload switches: GetFLH still receives the selected index.
    let weapon = if source.category() == EntityCategory::Structure {
        let Some(current) =
            super::combat_weapon::current_weapon(source, obj, entities, rules, interner)
        else {
            return;
        };
        current
    } else {
        weapon
    };
    // Ares TechnoClass_Fire_IsLaser (100563D0, hook 0x6FF4DE) skips the stock
    // widths (to 0x6FF656). The fired weapon's `LaserThickness=` (unset -1)
    // sets them: a building's beam is it or 3, and a `PrismForwarding=` tower
    // that can fire, with SupportingPrisms (Ares: the longest chain behind
    // it), thickens by `-Intensity` (a negative one) or `Intensity` per link
    // (a positive one) and is always supported. Any other firer's beam is it
    // (supported above 3) or 2.
    let (width, supported) = if rules.ares() {
        if source.category() == EntityCategory::Structure {
            let forwarding = obj.building_type_ext().prism_forwarding();
            let base = if thickness < 0 { 3 } else { thickness };
            if forwarding.can_attack() && prism_support_count > 0 {
                let width = match forwarding.intensity() {
                    intensity @ i32::MIN..0 => base.wrapping_sub(intensity),
                    0 => base,
                    intensity => base.wrapping_add(intensity.wrapping_mul(prism_support_count)),
                };
                (width, true)
            } else {
                (base, false)
            }
        } else if thickness < 0 {
            (2, false)
        } else {
            (thickness, thickness > 3)
        }
    } else {
        let prism = source.category() == EntityCategory::Structure && rules.is_prism_type(obj);
        let supported = prism && prism_support_count > 0;
        // FireAt6FF549..6FF571: every non-building firer's house-colour laser is
        // 2 wide (a LUNR on MoonPatr, which makes it buildable); a non-Prism
        // building keeps the constructor's 1.
        let width = if prism {
            if supported { 5 } else { 3 }
        } else if source.category() != EntityCategory::Structure && weapon.is_house_color {
            2
        } else {
            1
        };
        (width, supported)
    };
    if let Some(laser) = create(
        entities,
        interner,
        terrain_objects,
        session,
        lifecycle_outputs,
        terrain,
        shared_cell_dummy,
        rules,
        source_id,
        target.projectile_target(terrain_objects, terrain),
        weapon_index,
        weapon,
        None,
    ) {
        // FireAt6FF50A..6FF571 changes the returned LaserDraw after the
        // shared SpawnLaser constructor. Direct shrapnel calls omit this.
        laser.width = width;
        laser.supported = supported;
    }
}

/// TechnoClass::SpawnLaser6FD210. The caller owns the IsLaser admission
/// policy. Explicit source coordinates (SpawnShrapnel46A8AC/46AD81) keep
/// ZAdjust0; only the NullCoord arm computes GetFLH and building ZAdjust.
/// StaticInit6F2A50 establishes NullCoordB0EA90 as [0,0,0], so an explicitly
/// supplied zero coordinate takes the same arm as `None`.
pub(crate) fn create<'w>(
    entities: &'w EntityStore,
    interner: &'w StringInterner,
    terrain_objects: &'w TerrainObjectStore,
    session: &'w ScenarioSession,
    lifecycle_outputs: &'w mut FrameChannel<LifecycleOutput>,
    terrain: Option<&'w ResolvedTerrainGrid>,
    shared_cell_dummy: &'w SharedCellDummy,
    rules: &RuleSet,
    source_id: u64,
    target: ProjectileTarget,
    weapon_index: i32,
    weapon: &WeaponType,
    from: Option<ProjectileCoord>,
) -> Option<&'w mut LaserBirth> {
    let source = entities.get(source_id)?;
    #[cfg(feature = "phobos")]
    let single_color = weapon.phobos_laser_is_single_color;
    #[cfg(not(feature = "phobos"))]
    let single_color = false;
    let color = if weapon.is_house_color {
        LaserColor::House(source.owner())
    } else if single_color {
        // Phobos `TechnoClass_LaserZap_IsSingleColor` (`0x6FD446`) flips
        // `IsHouseColor` after the constructor; the special draw keeps the
        // stored inner colour and drops the outer pair.
        LaserColor::Explicit {
            inner: weapon.laser_inner_color,
            outer: [0; 3],
            spread: [0; 3],
        }
    } else {
        LaserColor::Explicit {
            inner: weapon.laser_inner_color,
            outer: weapon.laser_outer_color,
            spread: weapon.laser_outer_spread,
        }
    };
    let (from, z_adjust) =
        if let Some(from) = from.filter(|coord| *coord != ProjectileCoord::new(0, 0, 0)) {
            (from, 0)
        } else {
            let object = interner.object_type(source.type_ref(), rules)?;
            let from = super::fire_coord::fire_coordinate(
                entities,
                interner,
                terrain_objects,
                terrain,
                session.binary_frame(),
                rules,
                &super::fire_coord::FireSource::of_entity(source),
                object,
                weapon_index,
                (source.seldom.weapon_burst.index() & 1) as u8,
                Default::default(),
            )
            .coord;
            (
                from,
                super::fire_coord::effect_z_adjust(
                    terrain,
                    source,
                    from,
                    super::fire_coord::EffectDepthProjection::ClampedBuilding,
                ),
            )
        };
    let to = super::fire_coord::effect_target_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        target,
    )?;
    let birth = construct(
        session,
        &mut *lifecycle_outputs,
        from,
        to,
        z_adjust,
        weapon.laser_duration,
        color,
        NativeF32Bits::POSITIVE_ZERO,
    );
    // Ares 3.0 TechnoClass_FireLaser (100563A0, hook 0x6FD438): a
    // `LaserThickness=` above 1 replaces the constructed width.
    if rules.ares() && weapon.ares_visuals.laser_thickness > 1 {
        birth.width = weapon.ares_visuals.laser_thickness;
    }
    Some(birth)
}

/// Phobos `BulletExt::SimulatedFiringLaser`: the same copied birth from
/// explicit endpoints and the child's firing House, so a shot whose Techno
/// already expired still draws. `IsSingleColor`/`LaserThickness` replace the
/// stock color pair and width; `IsHouseColor` takes the House laser color.
#[cfg(feature = "phobos")]
pub(crate) fn create_effect(
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    house: Option<InternedId>,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: &WeaponType,
) {
    let (color, width, supported) = if weapon.is_house_color || weapon.phobos_laser_is_single_color
    {
        let color = match (weapon.is_house_color, house) {
            (true, Some(house)) => LaserColor::House(house),
            _ => LaserColor::Explicit {
                inner: weapon.laser_inner_color,
                outer: [0; 3],
                spread: [0; 3],
            },
        };
        let width = weapon.phobos_laser_thickness;
        (color, width, width > 3)
    } else {
        (
            LaserColor::Explicit {
                inner: weapon.laser_inner_color,
                outer: weapon.laser_outer_color,
                spread: weapon.laser_outer_spread,
            },
            3,
            false,
        )
    };
    let birth = construct(
        session,
        &mut *lifecycle_outputs,
        from,
        to,
        0,
        weapon.laser_duration,
        color,
        NativeF32Bits::POSITIVE_ZERO,
    );
    birth.width = width;
    birth.supported = supported;
}

/// LaserDraw54FE60 initializes every caller's width1/unsupported object;
/// caller-specific postprocessing mutates that one returned birth.
pub(crate) fn construct<'a>(
    session: &ScenarioSession,
    lifecycle_outputs: &'a mut FrameChannel<LifecycleOutput>,
    from: ProjectileCoord,
    to: ProjectileCoord,
    z_adjust: i32,
    duration: i32,
    color: LaserColor,
    fade_end: NativeF32Bits,
) -> &'a mut LaserBirth {
    let birth = lifecycle_outputs.emit_and_finish(LifecycleOutput::LaserCreated(LaserBirth {
        frame: session.binary_frame() as i32,
        from,
        to,
        z_adjust,
        duration,
        width: 1,
        supported: false,
        color,
        fade_start: NativeF32Bits::ONE,
        fade_end,
    }));
    let LifecycleOutput::LaserCreated(laser) = birth else {
        unreachable!("newly appended laser birth")
    };
    laser
}

/// Building44ABD0's delayed support emission is unconditional once due.
/// It uses weapon0's current FLH and the copied endpoint stored when armed.
pub(crate) fn support(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    source_id: u64,
    to: ProjectileCoord,
) {
    let Some(from) = support_source(
        entities,
        interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        source_id,
    ) else {
        return;
    };
    let Some(owner) = entities.get(source_id).map(|source| source.owner()) else {
        return;
    };
    support_beam(
        session,
        lifecycle_outputs,
        rules,
        owner,
        from,
        to,
        None,
        0,
        0,
    );
}

/// The support beam's source, the building's current weapon-0 FLH.
pub(crate) fn support_source(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    source_id: u64,
) -> Option<ProjectileCoord> {
    let source = entities.get(source_id)?;
    let obj = interner.object_type(source.type_ref(), rules)?;
    Some(
        super::fire_coord::fire_coordinate(
            entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            &super::fire_coord::FireSource::of_entity(source),
            obj,
            0,
            (source.seldom.weapon_burst.index() & 1) as u8,
            Default::default(),
        )
        .coord,
    )
}

/// The support beam's LaserDraw, 3 wide: the House colour for
/// `PrismSupportDuration=` frames, or, for an Ares Prism `SupportWeapon`
/// (`10016490`), that weapon's colours (the House's for `IsHouseColor=`)
/// for its `LaserDuration=`. Ares FireLaser's tail (`10016490`) then
/// thickens the beam of a tower with `supporting_prisms` by `-intensity` (a
/// negative one) or `intensity` per link (a positive one), supported above
/// 5; with none (every stock beam) it stays as drawn.
pub(crate) fn support_beam(
    session: &ScenarioSession,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    rules: &RuleSet,
    owner: InternedId,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: Option<&WeaponType>,
    supporting_prisms: i32,
    intensity: i32,
) {
    let (color, duration) = match weapon {
        None => (
            LaserColor::House(owner),
            rules.general.prism_support.duration,
        ),
        Some(weapon) if weapon.is_house_color => (LaserColor::House(owner), weapon.laser_duration),
        Some(weapon) => (
            LaserColor::Explicit {
                inner: weapon.laser_inner_color,
                outer: weapon.laser_outer_color,
                spread: weapon.laser_outer_spread,
            },
            weapon.laser_duration,
        ),
    };
    let birth = construct(
        session,
        &mut *lifecycle_outputs,
        from,
        to,
        0,
        duration,
        color,
        NativeF32Bits::POSITIVE_ZERO,
    );
    birth.width = 3;
    // 10016490 gives a support weapon's beam its `LaserThickness=` when it
    // is not negative (the unset -1 keeps 3).
    if rules.ares()
        && let Some(weapon) = weapon
        && weapon.ares_visuals.laser_thickness >= 0
    {
        birth.width = weapon.ares_visuals.laser_thickness;
    }
    if supporting_prisms > 0 {
        if intensity < 0 {
            birth.width = birth.width.wrapping_sub(intensity);
        } else if intensity > 0 {
            birth.width = birth
                .width
                .wrapping_add(intensity.wrapping_mul(supporting_prisms));
        }
        birth.supported = birth.width > 5;
    }
}
