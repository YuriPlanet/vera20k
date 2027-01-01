//! Asset-free compatibility controls for the actual free-Anim emitter.
//!
//! Parsed ART, real Anim construction and retained Display membership feed a
//! metadata-only atlas. These assert the scoped material change and unchanged
//! special-path fallback, not native pixels or complete special-path parity.

use super::{DisplayEffectInputs, build_display_effect_instances};
use crate::app::presentation::detail::DetailState;
use crate::app::presentation::render::draw_plan_lowering::{
    NativeDisplayOrder, ObjectTexture, OwnedPlannedObject, PlannedObjects, lower_object_instances,
};
use crate::map::houses::HouseColorMap;
use crate::map::lighting::CellLightGrid;
use crate::render::batch::DepthAxis;
use crate::render::draw_state::DrawState;
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteEntry, ShpSpriteKey, SpriteAtlas};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::rules::{
    art_data::ArtRegistry, house_colors::HouseColorIndex, ini_parser::IniFile, ruleset::RuleSet,
};
use crate::sim::anim_class::{AnimDrawRuntime, AnimWorldCoord};
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::world::Simulation;
use std::cell::RefCell;
use std::collections::HashMap;

fn fixture(
    name: &str,
    keys: &str,
    draw_flags: u32,
    ramp: u8,
) -> (Simulation, RuleSet, u64, SpriteAtlas) {
    fixture_with_drawer(name, keys, draw_flags, ramp, false)
}

fn fixture_with_drawer(
    name: &str,
    keys: &str,
    draw_flags: u32,
    ramp: u8,
    use_cell_drawer: bool,
) -> (Simulation, RuleSet, u64, SpriteAtlas) {
    fixture_with_options(
        name,
        keys,
        draw_flags,
        ramp,
        use_cell_drawer,
        "",
        AnimWorldCoord {
            x: 16512,
            y: 16512,
            z: 0,
        },
    )
}

fn fixture_with_options(
    name: &str,
    keys: &str,
    draw_flags: u32,
    ramp: u8,
    use_cell_drawer: bool,
    general: &str,
    coord: AnimWorldCoord,
) -> (Simulation, RuleSet, u64, SpriteAtlas) {
    let rules_ini = IniFile::from_str(&format!("[General]\n{general}[Animations]\n0={name}\n"));
    let art_ini = IniFile::from_str(&format!("[{name}]\nEnd=20\nTranslucency=50\n{keys}"));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    // Fixed ART supplies the ordered reader's inputs; map loading separately
    // installs the runtime metadata registry before binding image headers.
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    rules.bind_anim_frame_count_for_test(name, 20);
    let mut sim = Simulation::with_seed(31);
    let type_id = sim.intern(name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let id = sim
        .spawn_anim_at_world(
            &rules,
            AnimClassSpawnDescriptor {
                draw_flags,
                use_cell_drawer,
                draw_runtime: AnimDrawRuntime {
                    translucency_ramp: ramp,
                    ..Default::default()
                },
                ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
            },
            coord,
        )
        .unwrap();
    assert!(sim.display_layers().layer_of(id).is_some());
    assert_eq!(sim.anim(id).unwrap().runtime().current_frame, 0);
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::GlobalAnim,
            type_id: name.into(),
            facing: 0,
            frame: 0,
            house_color: HouseColorIndex(0),
        },
        ShpSpriteEntry {
            custom_palette: false,
            uv_origin: [0.25, 0.125],
            uv_size: [0.125, 0.25],
            pixel_size: [8., 6.],
            offset_x: -4.,
            offset_y: -3.,
            canvas_rect: [-4., -3., 8., 6.],
            extended: false,
            page: 2,
            source_palette: 5,
        },
    )]));
    (sim, rules, id, atlas)
}

fn emit(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    atlas: &SpriteAtlas,
) -> Vec<OwnedPlannedObject> {
    emit_with_house_colors(sim, rules, id, atlas, &Default::default())
}

fn emit_with_house_colors(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    atlas: &SpriteAtlas,
    house_colors: &HouseColorMap,
) -> Vec<OwnedPlannedObject> {
    emit_with_lighting(
        sim,
        rules,
        id,
        atlas,
        house_colors,
        &CellLightGrid::new(),
        None,
    )
}

fn emit_with_lighting(
    sim: &Simulation,
    rules: &RuleSet,
    id: u64,
    atlas: &SpriteAtlas,
    house_colors: &HouseColorMap,
    lighting: &CellLightGrid,
    intensities: Option<&std::collections::BTreeMap<u64, i32>>,
) -> Vec<OwnedPlannedObject> {
    // Meteor's real constructor changes its launch coordinate. Follow the
    // resulting location with the camera; do not overwrite the instance.
    let coord = sim.anim_absolute_coord(id).unwrap();
    let (rx, ry, sub_x, sub_y, _) = coord.to_cell_sub_z();
    let point = crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, coord.z);
    let camera = [point.0 - 80., point.1 - 70.];
    let mut detail = DetailState::new();
    for _ in 0..60 {
        detail.record_logic_visit();
    }
    detail.throttle_tail(0);
    let detail = RefCell::new(detail);
    let hidden = Default::default();
    let order = NativeDisplayOrder::from_world(&sim, None);
    let before_hash = sim.state_hash();
    let before_rng = sim.rng_state();
    let mut out = PlannedObjects::default();
    build_display_effect_instances(
        &DisplayEffectInputs {
            unit_motion: None,
            sim,
            frame: &crate::app::presentation::frame::PresentationFrame::of_test(sim, rules),
            rules,
            camera,
            render_size: [160, 160],
            tactical: [0, 0, 160, 160],
            zoom: 1.,
            axis: DepthAxis::NONE,
            z_seed: crate::render::native_z::DEFAULT_Z,
            atlas: Some(atlas),
            detail: &detail,
            detail_level: 2,
            lighting,
            retained_anim_intensities: intensities,
            house_colors,
            hidden_super_anims: &hidden,
            show_hidden: false,
            local_owner: None,
            observe_particles: false,
        },
        &mut out,
        &order,
        Default::default(),
    );
    let out = out.into_owned();
    assert_eq!(sim.state_hash(), before_hash);
    assert_eq!(sim.rng_state(), before_rng);
    out
}

#[test]
fn attached_effect_sharing_canopy_art_keeps_its_lighting() {
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;

    let (mut sim, mut rules, id, atlas) = fixture("SHARED", "", 0x600, 0);
    rules.general.parachute_shp = Some("SHARED".into());
    let (entity, mut hot) = GameEntity::new_at_frame_zero_for_test(
        9001,
        64,
        64,
        0,
        0,
        sim.intern("Americans"),
        Health::new(100),
        sim.intern("E1"),
        EntityCategory::Infantry,
        0,
        5,
        false,
    );
    hot.status_mut_for_test()
        .lifecycle_mut_for_test()
        .set_in_limbo_for_test(false);
    sim.entities_mut_for_test().insert_pair((entity, hot));
    sim.anims_mut_for_test()
        .set_owner_entity_for_test(id, Some(9001));
    *sim.anims_mut_for_test()
        .get_mut(id)
        .unwrap()
        .world_coord_mut_for_test() = AnimWorldCoord { x: 0, y: 0, z: 0 };
    let mut light = CellLightGrid::new();
    light.set_compat_tint((64, 64), [0.5, 0.625, 0.75]);
    let effect = emit_with_lighting(&sim, &rules, id, &atlas, &Default::default(), &light, None);
    assert_eq!(effect.len(), 1);
    assert_eq!(effect[0].pieces[0].instance.tint, [0.5, 0.625, 0.75]);

    // Decode the production entity payload with Object+88 holding this anim.
    // The fall state is one of the rare states stored apart; give them storage
    // so the payload lists the fall state with every other field.
    let mut owner = sim.entities().get(9001).unwrap().clone();
    // Fall storage alone materialises the attachments box; parasite state
    // now lives in the store column, not in the payload.
    owner.begin_bomb_fall();
    let mut saved = serde_json::to_value(&owner).unwrap();
    saved["attachments"]["fall"]["parachute_animation"] = serde_json::json!(id);
    sim.entities_mut_for_test()
        .insert(serde_json::from_value::<GameEntity>(saved).unwrap());
    let canopy = emit_with_lighting(&sim, &rules, id, &atlas, &Default::default(), &light, None);
    assert_eq!(canopy.len(), 1);
    assert_eq!(canopy[0].pieces[0].instance.tint, [1.; 3]);
}

#[test]
fn retained_squid_light_follows_event_order_and_keeps_live_palette_colours() {
    use crate::app::presentation::lighting::MatchLighting;
    use crate::map::lighting::{LightingConfig, radiation_point_light};
    use crate::sim::light_sources::{LightingEvent, PaletteUpdate};
    // This is an asset-free transport history, using the actual free-Anim
    // emitter. The stock attack/owner gate is exercised in squid_grapple_tests.
    let (mut sim, rules, id, global_atlas) = fixture("SQDG", "UseCellDrawer=yes\n", 0x600, 0);
    let terrain = crate::map::resolved_terrain::test_flat_ground_grid(128);
    sim.install_resolved_terrain_for_new_map(terrain);
    // Supplied rectangular allocation with a native Size64 traversal: unlike
    // the loaded-map fixture, it also retains cells outside that traversal.
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 64,
        off_fc: -128,
        off_100: -128,
        off_104: 256,
        off_108: 256,
    }));
    sim.set_playfield_size_height_for_test(Some(64));
    assert_eq!(sim.map_size_diamond(), Some((64, 64)));
    assert!(
        !crate::map::lighting::native_lighting_cells(sim.resolved_terrain().unwrap(), 64)
            .any(|coord| coord == (1, 1))
    );
    let house = sim.intern("RemapOwner");
    sim.anims_mut_for_test().set_anim_house_remap(id, house);
    assert!(
        !sim.anim(id).unwrap().use_cell_drawer(),
        "instance flag is independent of type"
    );
    let global_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "SQDG".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let remap_atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimScheme,
            house_color: HouseColorIndex(3),
            ..global_key.clone()
        },
        ShpSpriteEntry {
            custom_palette: false,
            source_palette: 9,
            ..*global_atlas.get(&global_key).unwrap()
        },
    )]));
    let colors = HashMap::from([("RemapOwner".into(), HouseColorIndex(3))]);
    let cell = (64, 64);
    let mut high = MatchLighting::default();
    let mut low = MatchLighting::default();
    for (owner, detail) in [(&mut high, 2), (&mut low, 0)] {
        owner.install(
            CellLightGrid::new(),
            LightingConfig::default(),
            detail,
            Some((sim.resolved_terrain().unwrap(), &sim)),
            None,
        );
    }
    assert_eq!(
        high.grid().cell_light_at((1, 1)).unwrap().top_scalar,
        950,
        "ordinary noniterator witness avoids the special constructor cell0,0"
    );
    let lamp = radiation_point_light(cell.0, cell.1, 512, 200, [0; 3]);
    let capture = LightingEvent::RetainAnimIntensity {
        anim: id,
        cell: Some(cell),
    };
    let events = [
        LightingEvent::Building {
            id: 42,
            source: Some(lamp),
        },
        capture.clone(),
    ];
    let before = (sim.state_hash(), sim.rng_state());
    high.apply_events(sim.resolved_terrain().unwrap(), &events);
    low.apply_events(sim.resolved_terrain().unwrap(), &events);
    assert_eq!(high.anim_intensities().get(&id).copied(), Some(1150));
    assert_eq!(low.anim_intensities().get(&id).copied(), Some(950));
    assert_eq!(
        (sim.state_hash(), sim.rng_state()),
        before,
        "local detail cannot affect synchronization"
    );

    // A raw height store changes later samples, and source removal must finish
    // before the global retained refresh. No operation recaptures an owner.
    sim.resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(cell.0, cell.1)
        .unwrap()
        .level = 2;
    let frame = sim.session().binary_frame() as i32;
    sim.session_mut_for_test()
        .lighting_mut()
        .set_nuke_flash_for_test(1, frame, 30);
    sim.session_mut_for_test()
        .lighting_mut()
        .select(crate::sim::scenario_session::ScenarioLightingProfile::Nuke);
    sim.publish_global_lighting(PaletteUpdate::from_scenario(sim.session().lighting()));
    let global = sim.lighting_sources().pending().last().unwrap().clone();
    high.apply_events(
        sim.resolved_terrain().unwrap(),
        &[
            LightingEvent::Building {
                id: 42,
                source: None,
            },
            LightingEvent::CellLevels {
                cells: vec![(cell, 2)],
            },
        ],
    );
    assert_eq!(
        high.grid().cell_light_at(cell).unwrap().top_scalar,
        950,
        "older source removal samples the old level; the raw write does not resample"
    );
    high.apply_events(sim.resolved_terrain().unwrap(), &[global]);
    assert_eq!(high.grid().cell_light_at(cell).unwrap().top_scalar, 1100);
    assert_eq!(
        high.grid().cell_light_at((1, 1)).unwrap().top_scalar,
        950,
        "global refresh does not sweep allocated noniterator cells"
    );
    let (mut saved_cells, saved_anims) = high.clone().saved_at(&sim);
    saved_cells
        .cells
        .iter_mut()
        .find(|row| row.0 == (1, 1))
        .unwrap()
        .3 = 333;
    let mut staged = high.grid().clone();
    staged.stage_saved_local_lighting(&saved_cells, high.grid().color_scheme_normal_rgb());
    let mut loaded = MatchLighting::default();
    loaded.install(
        staged,
        LightingConfig::default(),
        2,
        Some((sim.resolved_terrain().unwrap(), &sim)),
        None,
    );
    loaded.restore_anim_intensities(saved_anims);
    assert_eq!(
        loaded.grid().cell_light_at((1, 1)).unwrap().top_scalar,
        333,
        "post-load refresh preserves saved noniterator10A"
    );
    assert_eq!(loaded.grid().cell_light_at(cell).unwrap().top_scalar, 1100);
    assert_eq!(loaded.anim_intensities().get(&id).copied(), Some(1150));
    let drawn = emit_with_lighting(
        &sim,
        &rules,
        id,
        &remap_atlas,
        &colors,
        high.grid(),
        Some(high.anim_intensities()),
    );
    let body = drawn[0].pieces[0].instance;
    assert_eq!(
        body.palette_light,
        crate::render::palette_light::PaletteLight::color_scheme([1750, 1500, 1250], 1150)
    );
    assert_eq!(
        body.tint, [1.; 3],
        "scheme material does not multiply live Cell tint"
    );
    assert_eq!(body.source_palette, 9);
    assert_eq!(body.alpha, 1.);
    assert_eq!(body.draw_state.native_selector_bits(), 4);
    let mut normal_rules = rules.clone();
    normal_rules.replace_art_registry_for_test(ArtRegistry::from_ini(&IniFile::from_str(
        "[SQDG]\nEnd=20\nTranslucency=50\nUseNormalLight=yes\n",
    )));
    let normal = emit_with_lighting(
        &sim,
        &normal_rules,
        id,
        &remap_atlas,
        &colors,
        high.grid(),
        Some(high.anim_intensities()),
    );
    assert_eq!(
        normal[0].pieces[0].instance.palette_light,
        crate::render::palette_light::PaletteLight::color_scheme([1750, 1500, 1250], 1000)
    );
    high.apply_events(
        sim.resolved_terrain().unwrap(),
        &[LightingEvent::Global {
            state: *sim.session().lighting(),
            cell_profile: sim.lighting_cell_profile(),
            palette: PaletteUpdate::Normal([1200, 800, 600]),
            constructor_rgb: sim.palette_constructor_rgb(),
        }],
    );
    high.refresh(sim.resolved_terrain().unwrap(), &sim, 0);
    assert_eq!(
        high.anim_intensities().get(&id).copied(),
        Some(1150),
        "detail refresh preserves FC"
    );
    let after_detail = emit_with_lighting(
        &sim,
        &rules,
        id,
        &remap_atlas,
        &colors,
        high.grid(),
        Some(high.anim_intensities()),
    );
    assert_eq!(
        after_detail[0].pieces[0].instance.palette_light,
        crate::render::palette_light::PaletteLight::color_scheme([1200, 800, 600], 1150)
    );
    assert_eq!(
        high.grid()
            .palette_rgb(high.grid().profiles().default_profile_id()),
        [1750, 1500, 1250],
        "Cell Convert is reconstructed independently"
    );
    high.apply_events(sim.resolved_terrain().unwrap(), &[capture]);
    assert_eq!(
        high.anim_intensities().get(&id).copied(),
        Some(1100),
        "later owner assignment recaptures"
    );
    assert_eq!(
        high.normal_scheme_for_user_load(None, sim.session().theater()),
        [1200, 800, 600],
        "same-theater menu load retains the process normal cache"
    );
    assert_eq!(
        high.normal_scheme_for_user_load(Some(&sim), "different-theater"),
        [1000; 3],
        "Init_Theater recreates schemes on a theater change"
    );
    let mut restarted = high.clone();
    restarted.install(
        CellLightGrid::new(),
        LightingConfig::default(),
        0,
        Some((sim.resolved_terrain().unwrap(), &sim)),
        None,
    );
    assert_eq!(restarted.grid().color_scheme_normal_rgb(), [1000; 3]);
    assert_eq!(
        restarted.anim_intensities().get(&id).copied(),
        None,
        "fresh/restart Rules reset recreates schemes even in the same theater"
    );

    // A null instance Convert takes the ordinary current-cell branch even
    // when the old retained copy still exists; it must not activate FC alone.
    let (plain_sim, plain_rules, plain_id, plain_atlas) = fixture("SQDG", "", 0x600, 0);
    assert_eq!(
        plain_id, id,
        "the supplied FC row also exists for this null-Convert control"
    );
    let plain = emit_with_lighting(
        &plain_sim,
        &plain_rules,
        plain_id,
        &plain_atlas,
        &colors,
        high.grid(),
        Some(high.anim_intensities()),
    );
    assert_eq!(
        plain[0].pieces[0].instance.palette_light,
        crate::render::palette_light::PaletteLight::plain(53, 1100)
    );

    // An explicit instance CellDrawer reads the live common scalar despite a
    // retained FC entry and a house remap. The type flag alone above did not.
    let (mut drawer_sim, drawer_rules, drawer_id, drawer_global) =
        fixture_with_drawer("SQDG", "", 0x600, 0, true);
    let drawer_house = drawer_sim.intern("RemapOwner");
    drawer_sim
        .anims_mut_for_test()
        .set_anim_house_remap(drawer_id, drawer_house);
    let drawer_atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimCell,
            // Cell-drawer keys are registered with house 0 even when a
            // house remap exists; UseCellLightConvert precedes AltPalette.
            house_color: HouseColorIndex(0),
            ..global_key.clone()
        },
        *drawer_global.get(&global_key).unwrap(),
    )]));
    let drawer = emit_with_lighting(
        &drawer_sim,
        &drawer_rules,
        drawer_id,
        &drawer_atlas,
        &colors,
        high.grid(),
        Some(high.anim_intensities()),
    );
    let live_cell = high.grid().cell_light_at(cell).unwrap();
    assert_eq!(
        drawer[0].pieces[0].instance.palette_light.brightness(),
        live_cell.common_scalar
    );
    assert_eq!(
        drawer[0].pieces[0].instance.tint,
        high.grid().anim_tint_at(cell, None)
    );
}

#[test]
fn remapped_free_anim_uses_constructor_light_and_native_material() {
    // Unit SimpleDeploy assigns a House remap through this same store owner.
    // The translucent ART combination here is synthetic compatibility input;
    // it is not a captured retail SCHPDEPL rendering result.
    let (mut sim, rules, id, global_atlas) = fixture("DEPLOY", "", 0x600, 0);
    let plain = emit(&sim, &rules, id, &global_atlas);
    assert_eq!(plain.len(), 1);
    assert_eq!(plain[0].pieces[0].instance.alpha, 1.);
    assert_eq!(
        plain[0].pieces[0]
            .instance
            .draw_state
            .native_selector_bits(),
        4
    );
    let key = ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "DEPLOY".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let remap_entry = ShpSpriteEntry {
        custom_palette: false,
        page: 3,
        source_palette: 9,
        ..*global_atlas.get(&key).unwrap()
    };
    let remap_atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimScheme,
            house_color: HouseColorIndex(3),
            ..key
        },
        remap_entry,
    )]));
    let house = sim.intern("RemapOwner");
    assert!(sim.anims_mut_for_test().set_anim_house_remap(id, house));
    let colors = HashMap::from([("RemapOwner".to_string(), HouseColorIndex(3))]);
    let remapped = emit_with_house_colors(&sim, &rules, id, &remap_atlas, &colors);
    assert_eq!(remapped.len(), 1);
    assert_eq!(remapped[0].parent.id, id);
    assert_eq!(remapped[0].pieces.len(), 1);
    let layer_index = remapped[0].parent.layer.0 as usize;
    let piece = &remapped[0].pieces[0];
    assert_eq!(piece.target, ObjectTexture::ShpPage(3));
    assert_eq!(piece.instance.source_palette, 9);
    assert_eq!(
        piece.instance.palette_light,
        crate::render::palette_light::PaletteLight::color_scheme([1000; 3], 1000)
    );
    assert_eq!(piece.instance.alpha, 1.);
    assert_eq!(piece.instance.draw_state.native_selector_bits(), 4);
    assert_eq!(piece.instance.tint, [1.; 3]);
    assert_eq!(
        piece.instance.position,
        plain[0].pieces[0].instance.position
    );
    assert_eq!(piece.instance.size, plain[0].pieces[0].instance.size);
    let layers = lower_object_instances(remapped.into());
    assert_eq!(layers[layer_index].owners, [id]);
    assert_eq!(layers[layer_index].runs.len(), 1);
    assert_eq!(layers[layer_index].runs[0].packed_parent, Some(id));

    let fallback_atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimScheme,
            type_id: "DEPLOY".into(),
            facing: 0,
            frame: 0,
            house_color: HouseColorIndex(3),
        },
        ShpSpriteEntry {
            custom_palette: false,
            source_palette: 0,
            ..remap_entry
        },
    )]));
    let fallback = emit_with_house_colors(&sim, &rules, id, &fallback_atlas, &colors);
    assert_eq!(fallback[0].pieces[0].instance.alpha, 0.5);
    assert_eq!(
        fallback[0].pieces[0].instance.draw_state,
        DrawState::default()
    );
}

#[test]
fn free_anim_material_transport_preserves_special_draw_fallbacks() {
    use crate::render::terrain_draw::TerrainPiece;
    for (name, keys, flags, alpha, selector) in [
        ("ORDINARY", "", 0x600, 1., 4),
        ("FLAT", "Flat=yes\n", 0x600, 1., 4),
        // The constructor's existing selector is ORed by DrawIt, not replaced.
        ("INHERITED", "", 0x602, 1., 6),
        // DrawIt has no Bouncer/IsMeteor body arm: 4237AE draws their bodies,
        // after the separate HasBounce ground shadow.
        ("BOUNCER", "Bouncer=yes\n", 0x600, 1., 4),
        ("METEOR", "IsMeteor=yes\n", 0x600, 1., 4),
        // Retail never sets 8A0DF0, so 422CB3 skips RING1's D3D ring.
        ("RING1", "Flat=yes\n", 0x600, 1., 4),
    ] {
        let (sim, rules, id, atlas) = fixture(name, keys, flags, 0);
        let bounce = sim.anim(id).unwrap().bounce().is_some();
        assert_eq!(bounce, matches!(name, "BOUNCER" | "METEOR"), "{name}");
        let out = emit(&sim, &rules, id, &atlas);
        assert_eq!(out.len(), 1, "{name}: real Display instance admitted");
        assert_eq!(out[0].parent.id, id);
        let count = 1 + usize::from(bounce);
        assert_eq!(out[0].pieces.len(), count, "{name}");
        if bounce {
            let ground = &out[0].pieces[0];
            assert_eq!(
                ground.target,
                ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow),
                "{name}"
            );
            assert_eq!(ground.render_z, RenderZPolicy::ReadOnly, "{name}");
        }
        let layer_index = out[0].parent.layer.0 as usize;
        let piece = out[0].pieces.last().unwrap();
        assert_eq!(piece.target, ObjectTexture::ShpPage(2), "{name}");
        assert_eq!(piece.render_z, RenderZPolicy::ReadOnly, "{name}");
        let instance = &piece.instance;
        assert_eq!(instance.alpha, alpha, "{name}: source alpha");
        assert_eq!(
            instance.draw_state.native_selector_bits(),
            selector,
            "{name}: selector transport"
        );
        assert_eq!(instance.uv_origin, [0.25, 0.125], "{name}");
        assert_eq!(instance.uv_size, [0.125, 0.25], "{name}");
        assert_eq!(instance.size, [8., 6.], "{name}");
        assert_eq!(instance.source_palette, 5, "{name}");
        if selector == 0 {
            assert_eq!(
                instance.draw_state,
                DrawState::default(),
                "{name}: complete legacy material"
            );
        }
        let layers = lower_object_instances(out.into());
        let layer = &layers[layer_index];
        assert_eq!(layer.owners, vec![id; count], "{name}");
        assert_eq!(layer.runs.len(), count, "{name}");
        assert_eq!(
            layer.runs.last().unwrap().packed_parent,
            (selector != 0).then_some(id),
            "{name}: actual replay route"
        );
        assert_eq!(layer.instances.last().unwrap().alpha, alpha, "{name}");
    }
}

#[test]
fn mixed_case_free_effect_draws_the_custom_palette_and_its_shadow() {
    let (sim, rules, id, source) = fixture("dEbRis", "Shadow=yes\n", 0x600, 0);
    let mut key = ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "dEbRis".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let entry = ShpSpriteEntry {
        custom_palette: true,
        source_palette: 11,
        ..*source.get(&key).unwrap()
    };
    key.type_id = "DEBRIS".into();
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (key.clone(), entry),
        (ShpSpriteKey { frame: 10, ..key }, entry),
    ]));
    let out = emit(&sim, &rules, id, &atlas);
    assert_eq!(out.len(), 1);
    assert_eq!(out[0].pieces.len(), 2);
    for piece in &out[0].pieces {
        assert_eq!(piece.instance.source_palette, 11);
    }
}

/// The free-anim caller hands DrawIt's Tiled column AC + Start (423055) and
/// the view's top, 70 rows above the point: frame 0 is 10 tall, so the rows
/// climb by 10 from 65 below that top, and the eighth, 5 above it, is last.
#[test]
fn a_free_tiled_anim_draws_its_start_frame_column_through_anim_pal() {
    use crate::render::sprite_atlas::tiled_anim_key;
    let (sim, rules, id, _) = fixture("Tiled", "Tiled=yes\nStart=1\n", 0x600, 0);
    let entry = ShpSpriteEntry {
        custom_palette: false,
        uv_origin: [0.25, 0.125],
        uv_size: [0.125, 0.25],
        pixel_size: [8., 6.],
        offset_x: -4.,
        offset_y: -3.,
        canvas_rect: [-4., -3., 8., 6.],
        extended: false,
        page: 4,
        source_palette: 7,
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (
            tiled_anim_key("TILED", 0),
            ShpSpriteEntry {
                custom_palette: false,
                pixel_size: [8., 10.],
                page: 1,
                ..entry
            },
        ),
        (tiled_anim_key("TILED", 1), entry),
    ]));
    let out = emit(&sim, &rules, id, &atlas);
    assert_eq!(out.len(), 1);
    let tiles = &out[0].pieces;
    assert_eq!(tiles.len(), 8);
    for pair in tiles.windows(2) {
        assert_eq!(
            pair[0].instance.position[1] - pair[1].instance.position[1],
            10.
        );
    }
    for tile in tiles {
        assert_eq!(tile.target, ObjectTexture::ShpPage(4));
        assert_eq!(tile.instance.source_palette, 7);
        assert_eq!(tile.instance.alpha, 1.);
        assert_eq!(tile.instance.draw_state.native_selector_bits(), 4);
        assert_eq!(
            tile.instance.palette_light,
            crate::render::palette_light::PaletteLight::plain(53, 1000)
        );
    }
}

/// A free `IsVeins=yes` animation uses the local player's indexed scheme
/// ahead of cell palettes, explicit remaps and `AltPalette`.
#[test]
fn free_anim_is_veins_uses_local_player_scheme_ahead_of_remap_theater_and_alt_palette() {
    use crate::render::palette_light::PaletteLight;
    use crate::sim::anim_class::AnimRemap;

    let cell = (64u16, 60u16);
    let coord = AnimWorldCoord {
        x: i32::from(cell.0) * 256 + 128,
        y: i32::from(cell.1) * 256 + 128,
        z: 0,
    };
    let (mut sim, rules, id, global_atlas) = fixture_with_options(
        "YVEIN",
        "IsVeins=yes\nTheaterPalette=yes\nShouldUseCellDrawer=no\nAltPalette=yes\n",
        0x600,
        0,
        true,
        "Phobos=yes\n",
        coord,
    );
    assert!(rules.phobos());
    let player = sim.intern("Player");
    let remap_house = sim.intern("A");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(player));
    assert!(
        sim.anims_mut_for_test()
            .set_anim_remap(id, AnimRemap::House(remap_house))
    );
    let house_colors = HouseColorMap::from([
        ("Player".to_owned(), HouseColorIndex(1)),
        ("A".to_owned(), HouseColorIndex(2)),
        ("Neutral".to_owned(), crate::rules::house_colors::NO_REMAP),
    ]);
    let global_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "YVEIN".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let base = *global_atlas.get(&global_key).expect("fixture entry");
    let entry = |source_palette| ShpSpriteEntry {
        source_palette,
        ..base
    };
    let key = |palette_context, house_color| ShpSpriteKey {
        palette_context,
        type_id: "YVEIN".into(),
        facing: 0,
        frame: 0,
        house_color,
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (
            key(ShpPaletteContext::AnimScheme, HouseColorIndex(1)),
            entry(7),
        ),
        (
            key(ShpPaletteContext::AnimScheme, HouseColorIndex(2)),
            entry(11),
        ),
        (
            key(ShpPaletteContext::AnimScheme, HouseColorIndex(0)),
            entry(12),
        ),
        (
            key(ShpPaletteContext::AnimCell, HouseColorIndex(0)),
            entry(8),
        ),
        (
            key(ShpPaletteContext::GlobalAnim, HouseColorIndex(0)),
            entry(9),
        ),
    ]));
    let grid = CellLightGrid::new();
    let out = emit_with_lighting(&sim, &rules, id, &atlas, &house_colors, &grid, None);
    assert_eq!(out.len(), 1);
    let piece = &out[0].pieces[0].instance;
    assert_eq!(
        piece.source_palette, 7,
        "IsVeins must select the local player's AnimScheme, not the remap/building/Alt/cell/global arm"
    );
    assert_eq!(piece.palette_light.rows(), 53);
    assert_eq!(
        piece.palette_light,
        PaletteLight::color_scheme(grid.color_scheme_rgb(), 1000)
    );
    assert_eq!(piece.tint, [1.; 3]);
    assert_eq!(piece.alpha, 1.);
    assert_eq!(piece.draw_state.native_selector_bits(), 4);

    // A NO_REMAP local player falls back to scheme 0 while still taking the
    // IsVeins arm, ahead of the explicit remap and AltPalette default.
    let neutral = sim.intern("Neutral");
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(neutral));
    let fallback = emit_with_lighting(&sim, &rules, id, &atlas, &house_colors, &grid, None);
    assert_eq!(fallback[0].pieces[0].instance.source_palette, 12);
}

/// Free `IsVeins` animations take the draw cell's common brightness unless
/// `UseNormalLight=yes` fixes the intensity at 1000.
#[test]
fn free_anim_is_veins_dims_with_cell_common_unless_use_normal_light() {
    use crate::map::lighting::{
        build_cell_light_grid_from_heights_and_units, parse_lighting_profiles,
    };
    use crate::render::palette_light::PaletteLight;

    let cell = (64u16, 60u16);
    let coord = AnimWorldCoord {
        x: i32::from(cell.0) * 256 + 128,
        y: i32::from(cell.1) * 256 + 128,
        z: 0,
    };
    let profile = parse_lighting_profiles(&IniFile::from_str(
        "[Lighting]\nAmbient=1\nGround=0\nLevel=0\nRed=.24\nGreen=.48\nBlue=.80\n",
    ))
    .normal;
    let grid = build_cell_light_grid_from_heights_and_units([(cell, 0)], profile);
    let light = grid.cell_light_at(cell).expect("fixture cell light");
    assert_eq!((light.top_scalar, light.common_scalar), (1000, 799));
    let global_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "YVEIND".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let key = |palette_context, house_color| ShpSpriteKey {
        palette_context,
        type_id: "YVEIND".into(),
        facing: 0,
        frame: 0,
        house_color,
    };
    for (keys, use_normal_light, expected_brightness) in [
        ("IsVeins=yes\nTheaterPalette=yes\n", false, 799),
        ("IsVeins=yes\nTheaterPalette=no\n", false, 799),
        ("IsVeins=yes\nTheaterPalette=yes\n", true, 1000),
    ] {
        let art_keys = format!(
            "{keys}{}",
            if use_normal_light {
                "UseNormalLight=yes\n"
            } else {
                ""
            }
        );
        let (mut sim, rules, id, global_atlas) =
            fixture_with_options("YVEIND", &art_keys, 0x600, 0, true, "Phobos=yes\n", coord);
        let player = sim.intern("Player");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        let house_colors = HouseColorMap::from([("Player".to_owned(), HouseColorIndex(1))]);
        let base = *global_atlas.get(&global_key).expect("fixture entry");
        let atlas = SpriteAtlas::from_test_entries(HashMap::from([
            (
                key(ShpPaletteContext::AnimScheme, HouseColorIndex(1)),
                ShpSpriteEntry {
                    source_palette: 7,
                    ..base
                },
            ),
            (
                key(ShpPaletteContext::AnimCell, HouseColorIndex(0)),
                ShpSpriteEntry {
                    source_palette: 8,
                    ..base
                },
            ),
            (
                key(ShpPaletteContext::GlobalAnim, HouseColorIndex(0)),
                ShpSpriteEntry {
                    source_palette: 9,
                    ..base
                },
            ),
        ]));
        let out = emit_with_lighting(&sim, &rules, id, &atlas, &house_colors, &grid, None);
        assert_eq!(out.len(), 1, "[{keys}]");
        let piece = &out[0].pieces[0].instance;
        assert_eq!(piece.source_palette, 7, "[{keys}]");
        assert_eq!(
            piece.palette_light,
            PaletteLight::color_scheme(grid.color_scheme_rgb(), expected_brightness),
            "[{keys}] IsVeins brightness must be common unless UseNormalLight=yes"
        );
        assert_eq!(piece.tint, [1.; 3], "[{keys}]");
    }
}

/// A tiled animation uses `ANIM.PAL` or its Phobos custom palette and
/// retains the brightness selected by `IsVeins`.
#[test]
fn free_anim_is_veins_tiled_uses_anim_palette_and_keeps_palette_arm_brightness() {
    use crate::map::lighting::{
        build_cell_light_grid_from_heights_and_units, parse_lighting_profiles,
    };
    use crate::render::palette_light::PaletteLight;
    use crate::render::sprite_atlas::tiled_anim_key;

    let cell = (64u16, 60u16);
    let coord = AnimWorldCoord {
        x: i32::from(cell.0) * 256 + 128,
        y: i32::from(cell.1) * 256 + 128,
        z: 0,
    };
    let profile = parse_lighting_profiles(&IniFile::from_str(
        "[Lighting]\nAmbient=1\nGround=0\nLevel=0\nRed=.24\nGreen=.48\nBlue=.80\n",
    ))
    .normal;
    let grid = build_cell_light_grid_from_heights_and_units([(cell, 0)], profile);
    let light = grid.cell_light_at(cell).expect("fixture cell light");
    assert_eq!((light.top_scalar, light.common_scalar), (1000, 799));
    let global_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "YVEINT".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let key = |palette_context, house_color| ShpSpriteKey {
        palette_context,
        type_id: "YVEINT".into(),
        facing: 0,
        frame: 0,
        house_color,
    };
    for (keys, use_normal_light, expected_brightness) in [
        ("Tiled=yes\nIsVeins=yes\nTheaterPalette=yes\n", false, 799),
        ("Tiled=yes\nIsVeins=yes\nTheaterPalette=no\n", false, 799),
        ("Tiled=yes\nIsVeins=yes\nTheaterPalette=yes\n", true, 1000),
    ] {
        let art_keys = format!(
            "{keys}{}",
            if use_normal_light {
                "UseNormalLight=yes\n"
            } else {
                ""
            }
        );
        let (mut sim, rules, id, global_atlas) =
            fixture_with_options("YVEINT", &art_keys, 0x600, 0, false, "Phobos=yes\n", coord);
        let player = sim.intern("Player");
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(player));
        let house_colors = HouseColorMap::from([("Player".to_owned(), HouseColorIndex(1))]);
        let base = *global_atlas.get(&global_key).expect("fixture entry");
        let atlas = SpriteAtlas::from_test_entries(HashMap::from([
            (
                tiled_anim_key("YVEINT", 0),
                ShpSpriteEntry {
                    source_palette: 9,
                    pixel_size: [8., 10000.],
                    page: 4,
                    ..base
                },
            ),
            (
                key(ShpPaletteContext::AnimScheme, HouseColorIndex(1)),
                ShpSpriteEntry {
                    source_palette: 7,
                    ..base
                },
            ),
            (
                key(ShpPaletteContext::AnimCell, HouseColorIndex(0)),
                ShpSpriteEntry {
                    source_palette: 8,
                    ..base
                },
            ),
        ]));
        let out = emit_with_lighting(&sim, &rules, id, &atlas, &house_colors, &grid, None);
        assert_eq!(out.len(), 1, "[{keys}]");
        let pieces = &out[0].pieces;
        assert!(!pieces.is_empty(), "[{keys}]");
        for tile in pieces {
            assert_eq!(tile.target, ObjectTexture::ShpPage(4), "[{keys}]");
            assert_eq!(
                tile.instance.source_palette, 9,
                "[{keys}] Tiled uses AnimPalette with house colour 0"
            );
            assert_eq!(
                tile.instance.palette_light,
                PaletteLight::plain(53, expected_brightness),
                "[{keys}] Tiled keeps the palette arm's brightness"
            );
            assert_eq!(tile.instance.tint, [1.; 3], "[{keys}]");
            assert_eq!(tile.instance.alpha, 1., "[{keys}]");
            assert_eq!(
                tile.instance.draw_state.native_selector_bits(),
                4,
                "[{keys}]"
            );
        }
    }
}

#[test]
fn free_anim_cloaked_translucency_uses_techno_cloak_state_1_2_only() {
    use crate::map::entities::EntityCategory;
    use crate::sim::cloak_disguise::CloakRuntime;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;

    let art = IniFile::from_str("[CLOAKED]\nEnd=20\nTranslucency=25\nTranslucency.Cloaked=75\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[General]\nPhobos=yes\n[Animations]\n0=CLOAKED\n"),
        &art,
    )
    .unwrap();
    assert!(rules.phobos());
    let mut art_reg = ArtRegistry::from_ini(&art);
    art_reg.bind_anim_frame_count_for_test("CLOAKED", 20);
    rules.install_art_data(art_reg);

    let mut sim = Simulation::with_seed(31);
    let type_id = sim.intern("CLOAKED");
    let coord = AnimWorldCoord {
        x: 16512,
        y: 16512,
        z: 0,
    };
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let mut descriptor = AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z);
    descriptor.use_cell_drawer = true;
    let id = sim.spawn_anim_at_world(&rules, descriptor, coord).unwrap();
    let (entity, _) = GameEntity::new_at_frame_zero_for_test(
        9001,
        rx,
        ry,
        0,
        0,
        sim.intern("Americans"),
        Health::new(100),
        sim.intern("MTNK"),
        EntityCategory::Unit,
        0,
        5,
        false,
    );
    sim.entities_mut_for_test().insert(entity);
    sim.anims_mut_for_test()
        .set_owner_entity_for_test(id, Some(9001));
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimCell,
            type_id: "CLOAKED".into(),
            facing: 0,
            frame: 0,
            house_color: HouseColorIndex(0),
        },
        ShpSpriteEntry {
            custom_palette: false,
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            pixel_size: [8.0, 8.0],
            offset_x: -4.0,
            offset_y: -4.0,
            canvas_rect: [-4.0, -4.0, 8.0, 8.0],
            extended: false,
            page: 2,
            source_palette: 5,
        },
    )]));
    for (state, expected_bits) in [(0, 2), (1, 6), (2, 6), (3, 2)] {
        let mut cloak = CloakRuntime::new(0);
        cloak.set_state_for_test(state);
        sim.entities_mut_for_test()
            .get_mut_for_test(9001)
            .unwrap()
            .set_cloak_for_test(Some(Box::new(cloak)));
        let out = emit(&sim, &rules, id, &atlas);
        assert_eq!(out.len(), 1, "cloak state {state}");
        assert_eq!(
            out[0].pieces[0].instance.draw_state.native_selector_bits(),
            expected_bits,
            "Phobos counts only CloakState 1/2 as cloaked (state {state})"
        );
    }

    // A missing/non-Techno owner never counts as cloaked even when the
    // attached object id cannot resolve to a Techno entity.
    let mut cloak = CloakRuntime::new(0);
    cloak.set_state_for_test(2);
    sim.entities_mut_for_test()
        .get_mut_for_test(9001)
        .unwrap()
        .set_cloak_for_test(Some(Box::new(cloak)));
    sim.anims_mut_for_test()
        .set_owner_entity_for_test(id, Some(777_777));
    let non_techno = emit(&sim, &rules, id, &atlas);
    assert_eq!(
        non_techno[0].pieces[0]
            .instance
            .draw_state
            .native_selector_bits(),
        2
    );

    // A terrain-attached anim has no Techno OwnerObject, so Cloaked does not
    // override its ordinary curve.
    sim.anims_mut_for_test().set_owner_entity_for_test(id, None);
    sim.anims_mut_for_test()
        .get_mut(id)
        .unwrap()
        .set_terrain_attached_for_test(true);
    let terrain = emit(&sim, &rules, id, &atlas);
    assert_eq!(
        terrain[0].pieces[0]
            .instance
            .draw_state
            .native_selector_bits(),
        2
    );
}

#[test]
fn free_anim_suppressed_ramp_emits_no_piece_for_ordinary_or_special_paths() {
    for (name, keys) in [
        ("ORDINARY", ""),
        ("FLAT", "Flat=yes\n"),
        ("RING1", ""),
        ("TILED", "Tiled=yes\n"),
        ("BOUNCER", "Bouncer=yes\n"),
        ("METEOR", "IsMeteor=yes\n"),
    ] {
        let (sim, rules, id, atlas) = fixture(name, keys, 0x600, 16);
        // The image and Display membership exist; only DrawIt's retained
        // instance ramp suppresses this supplied presentation state.
        let out = emit(&sim, &rules, id, &atlas);
        assert!(
            out.is_empty(),
            "{name}: suppressed draw must not become an opaque piece"
        );
        let layers = lower_object_instances(out.into());
        assert!(
            layers
                .iter()
                .all(|layer| layer.instances.is_empty() && layer.runs.is_empty())
        );
    }
}
