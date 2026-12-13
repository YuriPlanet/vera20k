//! A building's sale as `BuildingClass::DrawIt @ 0x0043D290` draws it, read
//! through a retail GAWEAP's production sale.
use super::*;
use crate::app::presentation::frame::ObjectRecord;
use crate::app::presentation::render::draw_plan_lowering::{NativeDisplayOrder, ObjectTexture};
use crate::sim::building_construction::BuildingUp;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::runtime::SimRuntime;
use crate::sim::world::Simulation;

/// A sale drops `ZShapePointMove=` for the whole Selling mission
/// (`0x0043D6DB..0x0043D712`) and hides the slot anims once the build-up runs
/// backwards in BState 0 (`0x0043D2C1..0x0043D306`), not before.
#[test]
#[ignore = "slow; CI runs it"]
fn a_sale_hides_slot_anims_in_its_build_down_and_drops_the_zshape_move() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    // Asset binding gives GAWEAP its Buildup control; only a type with one
    // sells.
    let mut rules = retail.rules.clone();
    rules.set_buildup_control_for_test("GAWEAP", [0, 25, 2]);
    let rules = &rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 60);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let factory = sim
        .spawn_object("GAWEAP", "Americans", 10, 10, 0, rules)
        .expect("factory");
    let object = rules.object("GAWEAP").unwrap();
    let art = rules.art().resolve_metadata_entry("GAWEAP", &object.image);
    let sample = |sim: &Simulation| {
        sim.entities().get_with_hot(factory).map(|(building, hot)| {
            (
                building.building_down(hot.mission()),
                building.in_construction_bstate(),
                slot_anims_hidden_by_sale(&ObjectRecord::of_test_sim(sim, rules, factory)),
                building_zshape_point_move(
                    &ObjectRecord::of_test_sim(sim, rules, factory),
                    art,
                    rules.phobos(),
                ),
            )
        })
    };
    assert_eq!(sample(&sim), Some((false, false, false, (30, 15))));
    let order = CommandEnvelope::new(
        sim.entities().get(factory).unwrap().owner(),
        sim.session().tick() + 1,
        Command::SellBuilding { entity_id: factory },
    );
    sim.advance_tick(&[order], Some(rules), None, None, 67);
    let mut seen = Vec::new();
    while let Some(state) = sample(&sim)
        && seen.len() < 8
        && sim.session().tick() < 2000
    {
        if seen.last() != Some(&state) {
            seen.push(state);
        }
        sim.advance_tick(&[], Some(rules), None, None, 67);
    }
    assert_eq!(
        seen,
        [(true, false, false, (0, 0)), (true, true, true, (0, 0))]
    );
}

#[test]
fn retail_gate_make_body_uses_native_gate_and_selling_reflections() {
    use crate::map::houses::HouseColorMap;
    use crate::render::sprite_atlas::{
        ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas,
    };
    use crate::render::tactical_draw_plan::BuildingPieceKind::BuildupOrSpecial;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    let gate_stages = {
        let object = rules.object("GAGATE_A").expect("retail gate type");
        assert!(object.gate);
        rules
            .art()
            .resolve_metadata_entry("GAGATE_A", &object.image)
            .expect("retail gate ART entry")
            .building_gate_stages
    };
    assert_eq!(gate_stages, 9);
    // Seed the already-loaded type state through the shared native control
    // owner. This tests the emitter after Buildup admission, not asset presence.
    let buildup_time =
        crate::util::native_x87::NativeF64Bits::from_bits(rules.general.buildup_time.to_bits());
    let control =
        crate::rules::buildup_asset_catalog::buildup_control(0, Some(gate_stages), buildup_time);
    rules.set_buildup_control_for_test("GAGATE_A", control);
    let control = rules.buildup_control("GAGATE_A");
    assert!(rules.has_buildup("GAGATE_A"));
    assert!(control[1] > 0);
    let make_count = u16::try_from(control[1]).expect("retail make frame count");

    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x2246);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let gate = sim
        .spawn_object("GAGATE_A", "Americans", 10, 10, 0, &rules)
        .expect("retail gate placement");
    sim.entities_mut_for_test().install_building_up_for_test(
        gate,
        BuildingUp::completing_in_ticks(control[1], 0),
        0,
    );

    let keys = (0..make_count)
        .map(|frame| {
            (
                ShpSpriteKey {
                    palette_context: ShpPaletteContext::Legacy,
                    type_id: "GAGATE_A_MAKE".into(),
                    facing: 0,
                    frame,
                    house_color: crate::rules::house_colors::NO_REMAP,
                },
                ShpSpriteEntry {
                    uv_origin: [f32::from(frame), 0.0],
                    uv_size: [1.0, 1.0],
                    pixel_size: [8.0, 8.0],
                    offset_x: 0.0,
                    offset_y: 0.0,
                    canvas_rect: [0.0, 0.0, 8.0, 8.0],
                    extended: false,
                    page: u8::try_from(frame).expect("small retail gate buildup"),
                    source_palette: 1,
                },
            )
        })
        .collect();
    let mut atlas = SpriteAtlas::from_test_entries(keys);
    atlas
        .make_frame_counts
        .insert("GAGATE_A_MAKE".to_owned(), make_count);
    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules.clone();
    let house_colors =
        HouseColorMap::from([("Americans".to_owned(), crate::rules::house_colors::NO_REMAP)]);

    let initial_stage = runtime
        .simulation
        .entities()
        .construction_stage_value(gate)
        .unwrap();
    assert_eq!(initial_stage, 0);
    assert_eq!(
        gate_piece(&runtime, &atlas, gate, &house_colors, BuildupOrSpecial).0,
        u16::try_from(control[0] + control[1] - initial_stage - 1).unwrap(),
        "GetCurrentFrame reflects a gate's BState-0 build-up"
    );

    runtime
        .simulation
        .entities_mut_for_test()
        .finish_building_construction_for_test(gate);
    let owner = runtime.simulation.entities().get(gate).unwrap().owner();
    let order = CommandEnvelope::new(
        owner,
        runtime.simulation.session().tick() + 1,
        Command::SellBuilding { entity_id: gate },
    );
    runtime
        .simulation
        .advance_tick(&[order], Some(&rules), None, None, 67);
    for _ in 0..8 {
        let (entity, hot) = runtime.simulation.entities().get_with_hot(gate).unwrap();
        if entity.building_down(hot.mission()) && entity.in_construction_bstate() {
            break;
        }
        runtime
            .simulation
            .advance_tick(&[], Some(&rules), None, None, 67);
    }
    let (entity, hot) = runtime.simulation.entities().get_with_hot(gate).unwrap();
    assert!(entity.building_down(hot.mission()) && entity.in_construction_bstate());
    let sale_stage = runtime
        .simulation
        .entities()
        .construction_stage_value(gate)
        .unwrap();
    assert_eq!(
        gate_piece(&runtime, &atlas, gate, &house_colors, BuildupOrSpecial).0,
        u16::try_from(sale_stage).unwrap(),
        "the Selling reflection follows and cancels the gate reflection"
    );
}

/// GetCurrentFrame's FirestormWall test, which Ares hooks (`0x43EFB3`,
/// GetImageFrameIndex `10011DB0`), comes before its BState-0 sale
/// reflection: an `IsTrench` building sold with a Buildup holds the
/// Buildup's frame 0 instead of running it backwards.
#[test]
fn an_ares_trench_sale_holds_its_buildup_at_frame_zero() {
    use crate::map::houses::HouseColorMap;
    use crate::render::sprite_atlas::{
        ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas,
    };
    use crate::render::tactical_draw_plan::BuildingPieceKind::BuildupOrSpecial;
    use crate::rules::ini_parser::IniFile;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let art = IniFile::from_str("[TRENCH]\nFoundation=1x1\n");
    let mut rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n[BuildingTypes]\n0=TRENCH\n\
             [TRENCH]\nStrength=300\nIsTrench=Sand\n",
        ),
        &art,
    )
    .expect("trench rules");
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    rules.set_buildup_control_for_test("TRENCH", [0, 8, 2]);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x10011DB0);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let trench = sim
        .spawn_object("TRENCH", "Americans", 10, 10, 0, &rules)
        .expect("trench placement");
    let keys = (0..8u16)
        .map(|frame| {
            (
                ShpSpriteKey {
                    palette_context: ShpPaletteContext::Legacy,
                    type_id: "TRENCH_MAKE".into(),
                    facing: 0,
                    frame,
                    house_color: crate::rules::house_colors::NO_REMAP,
                },
                ShpSpriteEntry {
                    uv_origin: [f32::from(frame), 0.0],
                    uv_size: [1.0, 1.0],
                    pixel_size: [8.0, 8.0],
                    offset_x: 0.0,
                    offset_y: 0.0,
                    canvas_rect: [0.0, 0.0, 8.0, 8.0],
                    extended: false,
                    page: u8::try_from(frame).unwrap(),
                    source_palette: 1,
                },
            )
        })
        .collect();
    let mut atlas = SpriteAtlas::from_test_entries(keys);
    atlas.make_frame_counts.insert("TRENCH_MAKE".to_owned(), 8);
    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules.clone();
    let colors =
        HouseColorMap::from([("Americans".to_owned(), crate::rules::house_colors::NO_REMAP)]);

    let owner = runtime.simulation.entities().get(trench).unwrap().owner();
    let order = CommandEnvelope::new(
        owner,
        runtime.simulation.session().tick() + 1,
        Command::SellBuilding { entity_id: trench },
    );
    runtime
        .simulation
        .advance_tick(&[order], Some(&rules), None, None, 67);
    let mut frames = Vec::new();
    for _ in 0..60 {
        let Some((entity, hot)) = runtime.simulation.entities().get_with_hot(trench) else {
            break;
        };
        if entity.building_down(hot.mission()) && entity.in_construction_bstate() {
            let frame = gate_piece(&runtime, &atlas, trench, &colors, BuildupOrSpecial).0;
            if frames.last() != Some(&frame) {
                frames.push(frame);
            }
        }
        runtime
            .simulation
            .advance_tick(&[], Some(&rules), None, None, 67);
    }
    assert_eq!(
        frames,
        [0],
        "the whole build-down draws the Buildup's frame 0"
    );
}

/// The atlas frame, Z gradient and palette brightness of the gate's `kind`
/// piece, from the production SHP emitter with BUILDNGZ loaded.
fn gate_piece(
    runtime: &SimRuntime,
    atlas: &crate::render::sprite_atlas::SpriteAtlas,
    gate: u64,
    colors: &crate::map::houses::HouseColorMap,
    kind: crate::render::tactical_draw_plan::BuildingPieceKind,
) -> (u16, u32, i32) {
    use crate::map::lighting::CellLightGrid;
    use crate::render::batch::DepthAxis;
    use crate::render::voxel_image_cache::VoxelImageCache;
    use std::cell::RefCell;
    let lighting = CellLightGrid::new();
    let voxel_images = RefCell::new(VoxelImageCache::default());
    let zshape_skips = std::cell::RefCell::default();
    let presented = crate::app::presentation::frame::PresentationFrame::capture(
        runtime,
        &Default::default(),
        false,
    );
    let input = ShpInputs {
        motion: None,
        diagnostics: None,
        runtime,
        frame: &presented,
        atlas: Some(atlas),
        overlay_atlas: None,
        unit_atlas: None,
        voxel_images: &voxel_images,
        zshape_skips: &zshape_skips,
        depth_tested_images: None,
        camera: [-1000.0, -1000.0],
        render_size: [5000, 5000],
        zoom: 1.0,
        building_viewport: crate::app::presentation::render::tactical_world_viewport(
            [-1000.0; 2],
            [0, 0, 5000, 5000],
        ),
        axis: DepthAxis::NONE,
        local_owner: None,
        ignore_visibility: true,
        lighting: &lighting,
        house_colors: colors,
        building_zshape: Some((0, 0)),
        model_frame: None,
    };
    let order = NativeDisplayOrder::from_world(&runtime.simulation, None);
    let mut planned = PlannedObjects::default();
    build_shp_instances_from_inputs(&input, &mut planned, &order);
    let planned = planned.into_owned();
    let piece = planned
        .iter()
        .find(|planned| planned.parent.id == gate)
        .expect("gate reaches the production SHP emitter")
        .building_pieces
        .as_ref()
        .expect("gate uses building piece owner")
        .iter()
        .find(|piece| piece.kind == kind)
        .expect("gate emits the piece");
    match piece.target {
        ObjectTexture::ShpPage(frame) => (
            u16::try_from(frame).unwrap(),
            piece.instance.z_gradient,
            piece.instance.palette_light.brightness(),
        ),
        target => panic!("unexpected gate target: {target:?}"),
    }
}

/// DrawBody's gate branch (`0x0043D546..0x0043D68F`) draws an opening gate
/// through DrawSHP with a null z-shape (`0x0043D633`, a12), so it neither
/// subtracts nor clips to BUILDNGZ, and lights it without the type's
/// ExtraLight (`0x0043D644`); the closed gate's ordinary body does both
/// (`0x0043D806`, `0x0043D824`).
#[test]
fn an_opening_gate_draws_without_the_buildngz_zshape_or_extra_light() {
    use crate::map::houses::HouseColorMap;
    use crate::render::native_z::{Z_GRADIENT_ZSHAPE_CLIP_FLAG, Z_GRADIENT_ZSHAPE_FLAG};
    use crate::render::sprite_atlas::{
        ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas,
    };
    use crate::render::tactical_draw_plan::BuildingPieceKind::Body;
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let mut rules = retail.rules;
    let Some((_, mut art)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
        return;
    };
    art.merge(&crate::rules::ini_parser::IniFile::from_str(
        "[GAGATE_A]\nExtraLight=200\n",
    ));
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x2246);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let gate = sim
        .spawn_object("GAGATE_A", "Americans", 10, 10, 0, &rules)
        .expect("retail gate placement");
    let tank = sim
        .spawn_object("MTNK", "Americans", 10, 12, 0, &rules)
        .expect("allied tank");
    let keys = (0..18u16)
        .map(|frame| {
            (
                ShpSpriteKey {
                    palette_context: ShpPaletteContext::Legacy,
                    type_id: "GAGATE_A".into(),
                    facing: 0,
                    frame,
                    house_color: crate::rules::house_colors::NO_REMAP,
                },
                ShpSpriteEntry {
                    uv_origin: [f32::from(frame), 0.0],
                    uv_size: [1.0, 1.0],
                    pixel_size: [8.0, 8.0],
                    offset_x: 0.0,
                    offset_y: 0.0,
                    canvas_rect: [0.0, 0.0, 8.0, 8.0],
                    extended: false,
                    page: u8::try_from(frame).unwrap(),
                    source_palette: 1,
                },
            )
        })
        .collect();
    let atlas = SpriteAtlas::from_test_entries(keys);
    let mut runtime = SimRuntime::from_simulation(sim);
    runtime.resources_mut().rules = rules.clone();
    let colors =
        HouseColorMap::from([("Americans".to_owned(), crate::rules::house_colors::NO_REMAP)]);
    let zshape = Z_GRADIENT_ZSHAPE_FLAG | Z_GRADIENT_ZSHAPE_CLIP_FLAG;

    let (frame, closed, closed_light) = gate_piece(&runtime, &atlas, gate, &colors, Body);
    assert_eq!(frame, 0);
    assert_eq!(closed_light, 1200, "closed gate adds ExtraLight");
    assert_eq!(
        closed & zshape,
        Z_GRADIENT_ZSHAPE_CLIP_FLAG,
        "closed gate clips to BUILDNGZ"
    );

    crate::sim::gate_runtime::request_gate_open_for_test(
        &mut runtime.simulation,
        (10, 10),
        tank,
        &rules,
    );
    let mut opening = None;
    for _ in 0..60 {
        runtime
            .simulation
            .advance_tick(&[], Some(&rules), None, None, 67);
        let (frame, gradient, light) = gate_piece(&runtime, &atlas, gate, &colors, Body);
        if frame > 0 {
            opening = Some((gradient, light));
            break;
        }
    }
    let (opening, opening_light) = opening.expect("the gate opens");
    assert_eq!(opening_light, 1000, "opening gate takes no ExtraLight");
    assert_eq!(opening & zshape, 0, "opening gate draws without BUILDNGZ");
    assert_eq!(opening & !zshape, closed & !zshape, "same gradient entry");
}

/// Phobos `ZShapePointMove.OnBuildup=` keeps the native `ZShapePointMove`
/// origin during Construction and Selling (`0x43D6E5` Apply) instead of
/// dropping it at `0x43D6DB`; the key itself needs the runtime Phobos switch,
/// as every ART key does, and the settled body keeps the origin either way.
#[test]
fn zshape_point_move_survives_buildup_only_with_phobos_and_the_key() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    let make = |phobos: bool, on_buildup: bool| {
        let mut ini = crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n[BuildingTypes]\n0=B\n\
             [B]\nOwner=Americans\nStrength=100\nFoundation=2x2\n",
        );
        let art_ini = IniFile::from_str("[B]\nFoundation=2x2\nZShapePointMove=30,15\n");
        if phobos {
            ini.merge(&IniFile::from_str("[General]\nPhobos=yes\n"));
        }
        let mut art = art_ini;
        if on_buildup {
            art.merge(&IniFile::from_str("[B]\nZShapePointMove.OnBuildup=yes\n"));
        }
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &IniFile::empty()).unwrap();
        rules.set_buildup_control_for_test("B", [0, 8, 2]);
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art));
        rules
    };

    for (phobos, on_buildup, during) in [
        (false, false, (0, 0)),
        (false, true, (0, 0)),
        (true, false, (0, 0)),
        (true, true, (30, 15)),
    ] {
        let rules = make(phobos, on_buildup);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 60);
        sim.intern_rule_type_ids(&rules);
        sim.resolve_type_handles(&rules);
        let id = sim
            .spawn_object("B", "Americans", 10, 10, 0, &rules)
            .expect("building placement");
        sim.entities_mut_for_test().install_building_up_for_test(
            id,
            BuildingUp::completing_in_ticks(8, 0),
            0,
        );
        let art = rules.art().get("B");
        assert!(
            art.is_some_and(|art| art.z_shape_point_move == (30, 15)),
            "the fixture's ART carries ZShapePointMove"
        );
        let record = ObjectRecord::of_test_sim(&sim, &rules, id);
        assert!(record.building_up(), "the fixture enters Construction");
        assert_eq!(
            building_zshape_point_move(&record, art, rules.phobos()),
            during,
            "Phobos={phobos}, ZShapePointMove.OnBuildup={on_buildup}"
        );

        sim.entities_mut_for_test()
            .finish_building_construction_for_test(id);
        let record = ObjectRecord::of_test_sim(&sim, &rules, id);
        assert!(!record.building_up(), "the fixture leaves Construction");
        assert!(!record.building_down(), "the fixture leaves Selling");
        assert_eq!(
            building_zshape_point_move(&record, art, rules.phobos()),
            (30, 15),
            "the settled body keeps the native origin"
        );

        let order = CommandEnvelope::new(
            sim.entities().get(id).unwrap().owner(),
            sim.session().tick() + 1,
            Command::SellBuilding { entity_id: id },
        );
        sim.advance_tick(&[order], Some(&rules), None, None, 67);
        let record = ObjectRecord::of_test_sim(&sim, &rules, id);
        assert!(record.building_down(), "the fixture enters Selling");
        assert_eq!(
            building_zshape_point_move(&record, art, rules.phobos()),
            during,
            "Phobos={phobos}, ZShapePointMove.OnBuildup={on_buildup} while Selling"
        );
    }
}
