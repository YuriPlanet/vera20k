//! Harvesting sprites, their animation frames and drawing depth.
use super::{
    DrawState, HouseColorIndex, SpriteInstance, UnitScene, ZGradient, compute_sprite_depth,
    pack_z_gradient,
};
use crate::render::native_z::SHP_DRAW_Z_ADJUST_PX;
use crate::render::palette_light::PaletteLight;
use crate::render::sprite_atlas::{
    HARVEST_OVERLAY_IMAGE, ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey,
};

/// Frames per facing in `OREGATH.SHP`, the literal `15` of
/// `0x0073D1E2..0x0073D273`.
const STOCK_GATHER_FRAMES_PER_DIR: i32 = 15;

/// `UnitClass::DrawIt @ 0x0073CEC0`'s gather overlay: which SHP it draws and
/// which frame of that SHP. Phobos' `UnitClass_DrawIt_OreGath @ 0x73D223` hook
/// selects both from the resource the harvester is standing on.
pub(super) struct HarvestOverlay<'a> {
    /// The stock OREGATH identity or the selected AnimType identity. The
    /// animation source owner, rather than raw Image text, resolves its Shape.
    type_id: &'a str,
    palette_context: ShpPaletteContext,
    frame: u16,
}

/// `UnitClass::DrawIt @ 0x0073CEC0`'s OREGATH.SHP frame, when it draws one: a
/// `Harvester=` type (`+0xE0E` of the unit's own type `+0x6C4`) whose unit is
/// harvesting (`+0x6D2`), whose locomotor is not moving now (`[loco+0x80]` at
/// `0x0073D114`: Drive `0x004AFC20`, rotating or moving with speed), and that
/// no Temporal weapon is warping (`+0x278`), warping out (vt+0x1D4) or warping
/// in (vt+0x1D8) (`0x0073D0DB..0x0073D221`). Frame capture also checks
/// `Is_Moving` to hide the overlay while waiting to reach the next ore cell.
/// Capture also checks the resource layer in case the destination cleared
/// while the harvest flag was still set.
/// With Ares, UnitClass_Draw_OreGatherAnim (Ares.dll
/// `10053E50`, hook `0x0073D219`) also refuses one under EMP (vt+0x37C).
pub(super) fn harvest_overlay<'a>(
    rules: Option<&'a crate::rules::ruleset::RuleSet>,
    sim: &crate::sim::world::Simulation,
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Option<HarvestOverlay<'a>> {
    let rules = rules?;
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    if !object.harvester
        || !entity
            .miner
            .is_some_and(|miner| miner.is_harvesting_at_rest())
        || entity.warped
        || entity.is_warped_out()
        || entity.is_warping_in()
        || (rules.ares() && entity.is_under_emp())
    {
        return None;
    }
    let frame = sim.session().binary_frame();
    let facing = entity.primary_facing;
    let counter = entity.body_frame_counter.get();
    match gather_animation(rules, object, sim, entity) {
        Ok(Some((anim, frames_per_dir))) => {
            let (type_id, palette_context) = anim
                .map_or((HARVEST_OVERLAY_IMAGE, ShpPaletteContext::Legacy), |anim| {
                    (anim, ShpPaletteContext::Harvest)
                });
            return Some(HarvestOverlay {
                type_id,
                palette_context,
                frame: oregath_frame(counter, frame, facing, frames_per_dir)?,
            });
        }
        Ok(None) => {}
        Err(error) => {
            // A cell whose resource art cannot resolve is outside the custom
            // selection: the native hook's `GetContainedTiberiumIndex` would
            // answer -1 and still draw OREGATH.SHP, so keep the stock overlay.
            log::warn!("Cannot read the ore gathering cell: {error}");
        }
    }
    Some(HarvestOverlay {
        type_id: HARVEST_OVERLAY_IMAGE,
        palette_context: ShpPaletteContext::Legacy,
        frame: oregath_frame(counter, frame, facing, STOCK_GATHER_FRAMES_PER_DIR)?,
    })
}

/// Phobos' `UnitClass_DrawIt_OreGath @ 0x73D223` selection: the cell's
/// `GetContainedTiberiumIndex @ 0x00485010` indexes `OreGathering.Tiberiums=`,
/// and the slot it answers picks the animation and its frames per facing. An
/// empty `Tiberiums=` list means slot 0 for every resource; an empty `Anims=`
/// list keeps OREGATH.SHP and only takes the custom frame count. `None` means
/// no custom resource image was selected, which leaves the stock draw.
fn gather_animation<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    object: &'a crate::rules::object_type::ObjectType,
    sim: &crate::sim::world::Simulation,
    entity: &crate::app::presentation::frame::ObjectRecord,
) -> Result<Option<(Option<&'a str>, i32)>, crate::rules::overlay_types::TiberiumImageError> {
    if !rules.phobos() {
        return Ok(None);
    }
    let gathering = object.ore_gathering();
    let Some(grid) = sim.overlay_grid() else {
        return Ok(None);
    };
    let Some(resource) = crate::sim::tiberium::tiberium_cell_view(
        grid,
        rules.overlay_registry(),
        &rules.tiberium_types,
        (entity.position.rx(), entity.position.ry()),
    )?
    else {
        return Ok(None);
    };
    Ok(gather_slot(gathering, i32::from(resource.tiberium_type.0)))
}

/// Select the Phobos gather-overlay slot for a resource index. An empty
/// `Tiberiums=` list means slot 0 for every resource; a missing slot keeps the
/// stock image, and a missing or non-positive `FramesPerDir=` entry keeps the
/// stock 15-frame row.
fn gather_slot<'a>(
    gathering: &'a crate::rules::object_type::PhobosOreGathering,
    tiberium_index: i32,
) -> Option<(Option<&'a str>, i32)> {
    let slot = if gathering.tiberiums.is_empty() {
        0
    } else {
        gathering
            .tiberiums
            .iter()
            .position(|index| *index == tiberium_index)?
    };
    let anim = gathering.anims.get(slot).map(String::as_str);
    let frames = gathering
        .frames_per_dir
        .get(slot)
        .filter(|frames| **frames > 0)
        .copied()
        .unwrap_or(STOCK_GATHER_FRAMES_PER_DIR);
    Some((anim, frames))
}

/// The gather overlay's frame (`0x0073D1E2..0x0073D273`): `(Foot+0x538 + Frame)
/// % frames`, a signed remainder, in the row
/// `7 - ((((Current >> 12) + 1) >> 1) & 7)` of the body facing (`+0x388`),
/// `frames` frames to a row. A negative index draws nothing.
fn oregath_frame(
    body_frame_counter: u32,
    frame: u32,
    body_facing: u16,
    frames_per_dir: i32,
) -> Option<u16> {
    let within = (body_frame_counter as i32).wrapping_add(frame as i32) % frames_per_dir;
    let row = 7 - i32::from(crate::util::direction_tables::dir_from_facing16(
        body_facing,
    ));
    u16::try_from(row * frames_per_dir + within).ok()
}

/// `UnitClass::DrawIt`'s OREGATH point (`0x0073D122..0x0073D1D6`): the render
/// coordinate (vt+0xAC, a unit's Location) moved 30 leptons (double
/// `0x007F61D0`) along its body facing rounded to eight directions,
/// `(((Current >> 12) + 1) >> 1) << 13` (`0x0073D134..0x0073D145`), then
/// projected by `CoordsToClient2` (`0x0073D1D6`). The step is Walk's
/// instruction for instruction, with 30 for its speed.
pub(super) fn harvest_arm_screen_position(
    entity: &crate::app::presentation::frame::ObjectRecord,
    high_terrain: crate::render::locomotor_visual::HighTerrainLift,
) -> (f32, f32) {
    let current = entity.primary_facing;
    // `MOVSX` takes the low word, so a heading from 0xF000 rounds up to north.
    let eighth = u16::from(crate::util::direction_tables::dir_from_facing16(current)) << 13;
    crate::render::locomotor_visual::facing_step_screen_position(entity, eighth, 30, high_terrain)
}

/// Emit the harvest overlay sprite [`harvest_overlay`] selected (OREGATH.SHP,
/// or a Phobos `OreGathering.Anims=` type's loaded Shape) on the arm point `arm`
/// ([`harvest_arm_screen_position`]), using the selected type's atlas identity.
/// `depth_xyz` is the body's Foot depth point: DrawIt hands the overlay the
/// body's own Z adjustment.
pub(super) fn emit_harvest_overlay(
    scene: &UnitScene<'_>,
    entity: &crate::app::presentation::frame::ObjectRecord,
    overlay: &HarvestOverlay<'_>,
    arm: (f32, f32),
    z: u8,
    tint: [f32; 3],
    light: PaletteLight,
    depth_xyz: [i32; 3],
) -> Option<(usize, SpriteInstance)> {
    let sprite_atlas = scene.presentation.atlases().sprite_atlas()?;
    let key = ShpSpriteKey {
        palette_context: overlay.palette_context,
        type_id: overlay.type_id.into(),
        facing: 0,
        frame: overlay.frame,
        house_color: HouseColorIndex::default(),
    };
    let entry = sprite_atlas.get(&key)?;
    let page = entry.page as usize;
    let (_, draw_y) = arm;
    let depth_y: f32 = draw_y + entry.offset_y + entry.pixel_size[1];
    let depth: f32 = compute_sprite_depth(scene.presentation, depth_y, z);
    let unit_z_adjust = super::super::foot_depth::unit_z_adjust(
        scene.depth_world(),
        entity,
        false,
        Some(depth_xyz),
    );
    Some((
        page,
        harvest_overlay_instance(entry, arm, depth, tint, light, unit_z_adjust),
    ))
}

/// Build the `OREGATH.SHP` sprite instance at `arm` with hardcoded opaque
/// Z-read-only draw state (`DrawState::default()`), global ANIM palette light,
/// and the unit's Z adjustment minus 2 on the ground-flat gradient.
fn harvest_overlay_instance(
    entry: &ShpSpriteEntry,
    (draw_x, draw_y): (f32, f32),
    depth: f32,
    tint: [f32; 3],
    light: PaletteLight,
    unit_z_adjust: i32,
) -> SpriteInstance {
    SpriteInstance {
        position: [draw_x + entry.offset_x, draw_y + entry.offset_y],
        size: entry.pixel_size,
        uv_origin: entry.uv_origin,
        uv_size: entry.uv_size,
        source_palette: entry.source_palette,
        depth,
        tint,
        palette_light: light.as_plain_light(53),
        alpha: 1.0,
        draw_state: DrawState::default(),
        ..harvest_overlay_depth(unit_z_adjust)
    }
}

/// OREGATH's Z terms: ground-flat gradient at the unit's Z adjustment minus 2.
fn harvest_overlay_depth(unit_z_adjust: i32) -> SpriteInstance {
    SpriteInstance {
        z_adjust: unit_z_adjust.wrapping_add(SHP_DRAW_Z_ADJUST_PX) as f32,
        z_gradient: pack_z_gradient(ZGradient::Flat, false),
        ..Default::default()
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::{test_clear_cell, test_grid};
    use crate::rules::terrain_rules::LandType;

    fn check_gather_motion(type_id: &str) {
        use crate::app::presentation::frame::ObjectRecord;
        use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::components::DriveCoord;
        use crate::sim::movement::{DriveLocomotionRuntime, FacingClass, motion_query};
        use crate::sim::world::Simulation;
        use crate::util::fixed_math::{SIM_ONE, SIM_ZERO};

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=HARV\n1=CMIN\n\
             [HARV]\nHarvester=yes\nSpeed=4\nStrength=100\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [CMIN]\nHarvester=yes\nTeleporter=yes\nSpeed=4\nStrength=100\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let id = sim
            .spawn_object(type_id, "Americans", 5, 5, 0, &rules)
            .unwrap();
        let draws = |sim: &Simulation| {
            let record = ObjectRecord::of_test_sim(sim, &rules, id);
            harvest_overlay(Some(&rules), sim, &record).is_some()
        };
        let mut terrain = test_grid(12, 12, test_clear_cell);
        terrain.cell_mut_for_test(5, 5).unwrap().land_type = LandType::Tiberium.as_index();
        *sim.resolved_terrain_mut_for_test() = Some(terrain);
        assert!(!draws(&sim), "idle without a harvest latch");
        sim.miner_record_mut_for_test(id)
            .unwrap()
            .set_harvesting_for_test(true);
        assert!(draws(&sim), "harvesting at rest");

        // A lost destination or the last ore removal can leave the latch set.
        let ore_frame = ObjectRecord::of_test_sim(&sim, &rules, id);
        let set_cell = |sim: &mut Simulation, land: LandType, low_bridge: bool| {
            let grid = sim.resolved_terrain_mut_for_test().as_mut().unwrap();
            let cell = grid.cell_mut_for_test(5, 5).unwrap();
            cell.land_type = land.as_index();
            cell.has_bridge_deck = low_bridge;
        };
        set_cell(&mut sim, LandType::Clear, false);
        assert!(!draws(&sim), "ore gone before the latch clears");
        assert!(harvest_overlay(Some(&rules), &sim, &ore_frame).is_some());
        set_cell(&mut sim, LandType::Road, true);
        assert!(!draws(&sim), "stopped on a low bridge");
        set_cell(&mut sim, LandType::Tiberium, false);
        let set_deck = |sim: &mut Simulation, on_bridge| {
            sim.entities_mut_for_test()
                .status_mut_for_test(id)
                .unwrap()
                .set_on_bridge_for_test(on_bridge);
        };
        set_deck(&mut sim, true);
        assert!(!draws(&sim), "ore below a raised bridge deck");
        set_deck(&mut sim, false);
        assert!(draws(&sim), "back on the ore layer");

        let frame = sim.session().binary_frame().wrapping_sub(1);
        let facing = sim
            .entities_mut_for_test()
            .body_facing_mut_for_test(id)
            .unwrap();
        *facing = FacingClass::new(0, 5);
        facing.set(0x4000, frame);
        assert!(!draws(&sim), "turning in place");
        sim.entities_mut_for_test()
            .body_facing_mut_for_test(id)
            .unwrap()
            .snap(0x4000, frame);

        // The harvest latch survives the hop to the next ore cell, even in a traffic jam.
        let next = DriveCoord::cell(6, 5, 0);
        let drive = DriveLocomotionRuntime::default()
            .with_destination_for_test(Some(next))
            .with_head_to_for_test(Some(next));
        let unit = sim.entity_mut_for_test(id).unwrap();
        assert!(
            unit.locomotor
                .as_mut()
                .unwrap()
                .install_drive_state_for_test(Some(drive))
        );
        unit.foot_speed.set_speed_fraction(SIM_ONE);
        assert!(!draws(&sim), "driving between cells");
        let unit = sim.entity_mut_for_test(id).unwrap();
        unit.foot_speed.set_speed_fraction(SIM_ZERO);
        assert_eq!(motion_query::is_moving(unit, false), Some(true));
        let (unit, hot) = sim.entities().get_with_hot(id).unwrap();
        assert!(!motion_query::is_moving_now(
            unit,
            hot.body_facing(),
            crate::sim::movement::SpeedRules::new(&rules, sim.interner(), sim.houses()),
            frame,
        ));
        assert!(!draws(&sim), "stopped with movement pending");
    }

    #[test]
    fn war_miner_gathers_only_at_rest() {
        check_gather_motion("HARV");
    }

    #[test]
    fn chrono_miner_gathers_only_at_rest() {
        check_gather_motion("CMIN");
    }

    /// OREGATH walks the ground gradient (`0x0073D233`): each row one unit
    /// nearer than the row above, from GetZAdjustment - 2 at its top row.
    #[test]
    fn oregath_steps_one_z_per_row_from_its_top() {
        let depth = harvest_overlay_depth(-15);
        assert_eq!(depth.z_adjust, -17.0);
        let gradient = ZGradient::from_index(depth.z_gradient);
        for row in [0, 1, 2, 23] {
            assert_eq!(
                crate::render::native_z::sprite_row_z(gradient, 100, 24, -17, row),
                crate::render::native_z::DEFAULT_Z - 100 - 17 - row,
            );
        }
    }

    /// OREGATH's row rounds the body facing to eight directions, `0x1000` on
    /// either side of each (`0x0073D1E7..0x0073D1FD`); the frame within the
    /// row is `(Foot+0x538 + Frame) % 15`, signed (`0x0073D25C..0x0073D273`).
    #[test]
    fn oregath_frame_rounds_the_facing_row_and_adds_the_global_frame() {
        assert_eq!(oregath_frame(0, 0, 0x0000, 15), Some(105));
        assert_eq!(oregath_frame(0, 0, 0x0FFF, 15), Some(105));
        assert_eq!(oregath_frame(0, 0, 0x1000, 15), Some(90));
        assert_eq!(oregath_frame(0, 0, 0x2FFF, 15), Some(90));
        assert_eq!(oregath_frame(0, 0, 0x3000, 15), Some(75));
        assert_eq!(oregath_frame(0, 0, 0xEFFF, 15), Some(0));
        assert_eq!(oregath_frame(0, 0, 0xF000, 15), Some(105));
        // (7 + 20) % 15 in row 6.
        assert_eq!(oregath_frame(7, 20, 0x2000, 15), Some(102));
        // A negative sum leaves a negative remainder, which row 0 cannot hold.
        assert_eq!(oregath_frame(u32::MAX - 20, 0, 0xE000, 15), None);
    }

    /// Phobos' `OreGathering.Tiberiums=`, `Anims=` and `FramesPerDir=` are
    /// parallel lists; an empty tiberium list selects slot 0, a missing slot
    /// keeps the stock image, and a missing or non-positive frame count keeps
    /// the literal 15.
    #[test]
    fn gather_slot_follows_the_phobos_parallel_lists() {
        use crate::rules::object_type::PhobosOreGathering;

        let two = PhobosOreGathering {
            anims: vec!["A".into(), "B".into()],
            tiberiums: vec![0, 2],
            frames_per_dir: vec![10, 20],
        };
        assert_eq!(gather_slot(&two, 0), Some((Some("A"), 10)));
        assert_eq!(gather_slot(&two, 2), Some((Some("B"), 20)));
        assert_eq!(gather_slot(&two, 1), None);

        let every_resource = PhobosOreGathering {
            anims: vec!["A".into()],
            tiberiums: Vec::new(),
            frames_per_dir: Vec::new(),
        };
        assert_eq!(
            gather_slot(&every_resource, 7),
            Some((Some("A"), STOCK_GATHER_FRAMES_PER_DIR))
        );

        let missing_anim = PhobosOreGathering {
            anims: Vec::new(),
            tiberiums: vec![0],
            frames_per_dir: vec![8],
        };
        assert_eq!(
            gather_slot(&missing_anim, 0),
            Some((None, 8)),
            "an absent Anims= entry keeps OREGATH.SHP but takes the slot's frames"
        );

        let non_positive = PhobosOreGathering {
            anims: vec!["A".into()],
            tiberiums: vec![0],
            frames_per_dir: vec![0],
        };
        assert_eq!(
            gather_slot(&non_positive, 0),
            Some((Some("A"), STOCK_GATHER_FRAMES_PER_DIR)),
            "a zero frame count falls back instead of dividing by zero"
        );
    }

    /// Phobos' `UnitClass_DrawIt_OreGath @ 0x73D223` keeps the same row and
    /// signed remainder with `OreGathering.FramesPerDir=` in place of the
    /// literal 15.
    #[test]
    fn oregath_frame_uses_the_custom_frames_per_facing_row() {
        assert_eq!(oregath_frame(0, 0, 0x0000, 10), Some(70));
        assert_eq!(oregath_frame(3, 24, 0x0000, 10), Some(77));
        // The same facing at the stock count lands in a different row.
        assert_eq!(oregath_frame(0, 0, 0x0000, 15), Some(105));
    }

    #[test]
    fn harvest_overlay_uses_opaque_default_draw_state_and_flat_z() {
        let entry = ShpSpriteEntry {
            custom_palette: false,
            uv_origin: [0.0; 2],
            uv_size: [1.0; 2],
            pixel_size: [20.0, 16.0],
            offset_x: -10.0,
            offset_y: -8.0,
            canvas_rect: [-10.0, -8.0, 20.0, 16.0],
            extended: true,
            page: 0,
            source_palette: 0,
        };
        let draw =
            |light| harvest_overlay_instance(&entry, (100.0, 200.0), 0.5, [1.0; 3], light, -15);
        let unit = PaletteLight::color_scheme([800, 850, 950], 1000);
        let instance = draw(unit);
        assert_eq!(instance.draw_state, DrawState::default());
        assert_eq!(instance.position, [90.0, 192.0]);
        assert_eq!(instance.z_adjust, -17.0);
        assert_eq!(instance.z_gradient, pack_z_gradient(ZGradient::Flat, false));
        assert_eq!(instance.palette_light, PaletteLight::plain(53, 1000));
        let mode = crate::render::palette_light::SMOOTH_MODE_LIFT;
        let lit = draw(unit.with_brightness(500).with_smooth(45, mode));
        assert_eq!(
            lit.palette_light,
            PaletteLight::plain(53, 500).with_smooth(45, mode)
        );
    }
}
