//! Copied straight radiation-beam construction inputs. SpawnRadBeam6FD620
//! supplies these to the non-Abstract registry659110; presentation owns its
//! Tactical-composite progress and drawing. Native evidence is retained in
//! tools/procedural_drawing_oracle/{rad_beam,chrono_beam}.md.

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::util::native_x87::{MaskedX87Chop53 as M, NativeF64Bits};

pub use vera20k_sim_world::sim::combat::radiation_beam_state::{
    BeamHouseColor, RadiationBeamBirth,
};

/// SpawnRadBeam's copied-endpoint modes0/1. Attached Magna mode2 has a
/// different lifecycle and does not belong to this birth transport.
#[derive(Debug, Clone, Copy)]
pub(crate) enum CopiedBeamMode {
    Radiation,
    Chrono,
}

/// FireAt6FF594..6FF5C6, after the laser/bolt alternatives. WH.Temporal
/// selects copied mode1 at6FF5B7; other IsRadBeam weapons use mode0.
/// Magna mode2 has a separate native caller/lifecycle; eruption kind2 is
/// [`erupted`]. `weapon_index` is FireAt's own argument.
pub(crate) fn fired(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: super::TargetKind,
    weapon: &crate::rules::weapon_type::WeaponType,
    weapon_index: i32,
) {
    if super::world_fire::fire_at_effect(weapon) != super::world_fire::FireAtEffect::RadiationBeam {
        return;
    }
    let mode = if rules
        .weapon_warhead(weapon)
        .is_some_and(|warhead| warhead.temporal)
    {
        CopiedBeamMode::Chrono
    } else {
        CopiedBeamMode::Radiation
    };
    create(
        entities,
        interner,
        terrain_objects,
        lifecycle_outputs,
        terrain,
        shared_cell_dummy,
        binary_frame,
        rules,
        source_id,
        crate::sim::combat::target_projectile_target(target, terrain_objects, terrain),
        mode,
        Some((weapon_index, weapon)),
    );
}

/// SpawnRadBeam6FD620's modes0/1: recompute GetFLH(index0, NullCoord)
/// after burst advancement and copy both endpoints.6FD752 selects retained
/// Rules.ChronoBeamColor for mode1, otherwise RadColor for mode0. Duration15
/// and amplitude40 are shared. Neither endpoint attaches; no RNG, ID or timer.
///
/// `fired_weapon` is FireAt's weapon index and weapon, which Ares's hooks
/// read from FireAt's frame; a game without Ares ignores it.
pub(crate) fn create(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    target: crate::sim::projectile::ProjectileTarget,
    mode: CopiedBeamMode,
    fired_weapon: Option<(i32, &crate::rules::weapon_type::WeaponType)>,
) {
    // Ares TechnoClass_FireRadBeam1 (Ares.dll 10056010, hook 0x6FD64A)
    // replaces the pushed GetFLH index0 with FireAt's weapon index. NPatch
    // item 14 (#2944) adopts the same index for the beam's anchor.
    let flh_index = if rules.ares() || rules.waves_follow_emitting_weapon() {
        fired_weapon.map_or(0, |(index, _)| index)
    } else {
        0
    };
    let Some((slot, source)) = entities.get_in_hot_slot(source_id) else {
        return;
    };
    let Some(object) = interner.object_type(source.type_ref(), rules) else {
        return;
    };
    let hot = entities.hot_at(slot);
    let from = super::fire_coord::fire_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        binary_frame,
        rules,
        &super::fire_coord::FireSource::of_entity(
            source,
            hot.body_facing(),
            hot.attack_target().target(),
        ),
        object,
        flh_index,
        entities.weapon_burst(source.stable_id()).index(),
        Default::default(),
    )
    .coord;
    let owner = source.owner();
    let z_adjust = super::fire_coord::effect_z_adjust(
        terrain,
        source,
        hot.status().on_bridge(),
        from,
        super::fire_coord::EffectDepthProjection::ChangedY,
        true,
    );
    let Some(to) = super::fire_coord::effect_target_coordinate(
        entities,
        interner,
        terrain_objects,
        terrain,
        shared_cell_dummy,
        rules,
        target,
    ) else {
        return;
    };
    // Ares TechnoClass_FireRadBeam2 (Ares.dll 10056080, hook 0x6FD79C)
    // skips SetColor: the House colour FireRadBeam1 stored stays only for
    // Beam.IsHouseColor, otherwise GetBeamColor (10055210) supplies it; the
    // period and amplitude come from Beam.Duration and Beam.Amplitude.
    if rules.ares()
        && let Some((_, weapon)) = fired_weapon
    {
        let visuals = &weapon.ares_visuals;
        let [rad_color, chrono_color] = [
            mode_color(rules, CopiedBeamMode::Radiation),
            mode_color(rules, CopiedBeamMode::Chrono),
        ];
        let color = visuals.beam_color(
            matches!(mode, CopiedBeamMode::Chrono),
            chrono_color,
            rad_color,
        );
        emit(
            lifecycle_outputs,
            RadiationBeamBirth {
                frame: binary_frame as i32,
                from,
                to,
                z_adjust,
                color,
                house: Some(owner),
                house_color: if visuals.beam_is_house_color {
                    BeamHouseColor::House
                } else {
                    BeamHouseColor::None
                },
                duration: visuals.beam_duration,
                amplitude: visuals.beam_amplitude,
                eruption: false,
            },
        );
        return;
    }
    create_endpoints(
        lifecycle_outputs,
        binary_frame,
        rules,
        from,
        to,
        z_adjust,
        mode,
        None,
    );
}

/// Ares `BuildingClass_FireLaser` (`Ares.dll 10016490`, hook `0x44ABD0`):
/// an `IsRadBeam=` support weapon directly allocates a `RadBeam` and sets its
/// endpoints, colour and timing. It does not enter `SpawnRadBeam` (`0x6FD620`),
/// so `z_adjust` stays 0. `Beam.IsHouseColor` uses the owner's `LaserColor`
/// (`House+0x56FC`); otherwise `GetBeamColor` supplies the colour, with the
/// warhead check that lets a support weapon omit `Warhead=`.
pub(crate) fn support_beam(
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    owner: crate::sim::intern::InternedId,
    from: ProjectileCoord,
    to: ProjectileCoord,
    weapon: &crate::rules::weapon_type::WeaponType,
) {
    let visuals = &weapon.ares_visuals;
    let temporal = rules
        .weapon_warhead(weapon)
        .is_some_and(|warhead| warhead.temporal);
    let color = visuals.beam_color(
        temporal,
        mode_color(rules, CopiedBeamMode::Chrono),
        mode_color(rules, CopiedBeamMode::Radiation),
    );
    emit(
        lifecycle_outputs,
        RadiationBeamBirth {
            frame: binary_frame as i32,
            from,
            to,
            z_adjust: 0,
            color,
            house: Some(owner),
            house_color: if visuals.beam_is_house_color {
                BeamHouseColor::Laser
            } else {
                BeamHouseColor::None
            },
            duration: visuals.beam_duration,
            amplitude: visuals.beam_amplitude,
            eruption: false,
        },
    );
}

/// 6FD752's mode colour: retained Rules.ChronoBeamColor for mode1, RadColor
/// for mode0.
fn mode_color(rules: &crate::rules::ruleset::RuleSet, mode: CopiedBeamMode) -> [u8; 3] {
    match mode {
        CopiedBeamMode::Radiation => {
            let (r, g, b) = rules.radiation.color;
            [r, g, b]
        }
        CopiedBeamMode::Chrono => rules.general.chrono_beam_color,
    }
}

fn emit(
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    birth: RadiationBeamBirth,
) {
    lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::RadiationBeamCreated(
        birth,
    ));
}

/// Phobos `BulletExt::SimulatedFiringRadBeam`: the same copied modes0/1 with
/// caller-supplied endpoints (the simulated child's source coordinate).
/// `house` is `Some` when `Beam.IsHouseColor` takes that House's laser color.
pub(crate) fn create_endpoints(
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    from: ProjectileCoord,
    to: ProjectileCoord,
    z_adjust: i32,
    mode: CopiedBeamMode,
    house: Option<crate::sim::intern::InternedId>,
) {
    let color = mode_color(rules, mode);
    emit(
        lifecycle_outputs,
        RadiationBeamBirth {
            frame: binary_frame as i32,
            from,
            to,
            z_adjust,
            color,
            house,
            house_color: if house.is_some() {
                BeamHouseColor::Laser
            } else {
                BeamHouseColor::None
            },
            duration: 15,
            amplitude: NativeF64Bits::from_bits(40.0_f64.to_bits()),
            eruption: false,
        },
    );
}

/// `TechnoClass::SpawnRadEruption @ 0x006FD800`, FireAt's IsRadEruption arm
/// (`0x006FF5D0..0x006FF5EE`, after the rad-beam alternative). The spread is
/// ftol of the warhead's float CellSpread (`+0x124`). Each of the 8 cells
/// around the firer's GetCoords cell, `spread` cells away (X outer, Y inner,
/// -1..1, skipping the centre; 16-bit wrapping cell words), takes
/// Map5657A0/Cell480A30 centre coordinates, then five Main draws in order:
/// X and Y jitter -128..128, duration 5..20, amplitude 100..500 and travel
/// rate 0..20. The beam runs from the firer's GetCoords (z-adjust 0) in
/// RadColor (`Rules+0x1830`). Its only travel-scale write (`0x006FD9B1`)
/// stores 0.0, so RadBeam659EE0's travel term is always zero and the drawn
/// rate is inert.
pub(crate) fn erupted(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    main_rng: &mut SimRng,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &crate::rules::ruleset::RuleSet,
    source_id: u64,
    weapon: &crate::rules::weapon_type::WeaponType,
) {
    if super::world_fire::fire_at_effect(weapon)
        != super::world_fire::FireAtEffect::RadiationEruption
    {
        return;
    }
    // Native dereferences the warhead unguarded; a weapon without one
    // would crash there.
    let Some(warhead) = rules.weapon_warhead(weapon) else {
        return;
    };
    let spread = M::ftol_i32_low_masked(M::load_f64(NativeF64Bits::from_bits(
        warhead.cell_spread_f64.to_bits(),
    )));
    let Some(from) = super::world_fire::object_get_coords(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        source_id,
    ) else {
        return;
    };
    let cell = [(from.x / 256) as i16, (from.y / 256) as i16];
    let (r, g, b) = rules.radiation.color;
    let frame = binary_frame as i32;
    for dx in -1_i32..=1 {
        for dy in -1_i32..=1 {
            if dx == 0 && dy == 0 {
                continue;
            }
            let x = cell[0].wrapping_add(dx.wrapping_mul(spread) as i16);
            let y = cell[1].wrapping_add(dy.wrapping_mul(spread) as i16);
            let center =
                crate::sim::cell_rect::get_cellclass_fallback(terrain, i32::from(x), i32::from(y))
                    .get_coords();
            let main = &mut *main_rng;
            let to = ProjectileCoord::new(
                center
                    .x
                    .wrapping_add(main.next_range_i32_inclusive(-128, 128)),
                center
                    .y
                    .wrapping_add(main.next_range_i32_inclusive(-128, 128)),
                center.z,
            );
            let duration = main.next_range_i32_inclusive(5, 20);
            let amplitude = main.next_range_i32_inclusive(100, 500);
            let _travel_rate = main.next_range_i32_inclusive(0, 20);
            lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::RadiationBeamCreated(
                RadiationBeamBirth {
                    frame,
                    from,
                    to,
                    z_adjust: 0,
                    color: [r, g, b],
                    house: None,
                    house_color: BeamHouseColor::None,
                    duration,
                    amplitude: NativeF64Bits::from_bits(f64::from(amplitude).to_bits()),
                    eruption: true,
                },
            ));
        }
    }
}
