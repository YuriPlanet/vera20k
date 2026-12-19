//! Synthetic atlas markers exercise the production slot emitter and retained
//! Display lowering. Native field/sort goldens are independent of Rust. This
//! is not a retail-pixel golden; depth_gpu_tests separately reads real GPU output.
use super::*;
use crate::app::presentation::render::draw_plan_lowering::{
    OwnedPlannedObject, lower_ground_object_instances, lower_object_instances,
};
use crate::render::palette_light::PaletteLight;
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteEntry, SpriteAtlas};
use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::{game_entity::GameEntity, world::Simulation};
use std::collections::HashMap;

fn fixture(building_name: &str, damaged: bool) -> (Simulation, RuleSet, u64, SpriteAtlas) {
    fixture_with_anim_keys(building_name, damaged, "")
}

fn fixture_with_anim_keys(
    building_name: &str,
    damaged: bool,
    anim_keys: &str,
) -> (Simulation, RuleSet, u64, SpriteAtlas) {
    let golden: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_slot_replacement.display.json",
    ))
    .unwrap();
    let mut art_text = format!("[{building_name}]\n");
    for (key, value) in golden["art"]["physical_sections"][building_name]
        .as_object()
        .unwrap()
    {
        art_text.push_str(&format!("{key}={}\n", value.as_str().unwrap()));
    }
    let mut registry = format!(
        "[BuildingTypes]\n0={building_name}\n[{building_name}]\nStrength=100\n[Animations]\n"
    );
    let mut entries = HashMap::new();
    let mut names = Vec::new();
    for row in golden["rows"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|row| row["building"] == building_name)
    {
        for variant in ["normal", "damaged"] {
            let name = row["slot"][variant].as_str().unwrap();
            registry.push_str(&format!("{}={name}\n", names.len()));
            names.push(name.to_string());
            // A nonzero Start catches selecting relative AC as an atlas frame.
            // The offsets are atlas frame offsets, independent of slot X/Y.
            art_text.push_str(&format!(
                "[{name}]\nLayer=ground\nLoopCount=-1\nStart=3\n{anim_keys}"
            ));
            entries.insert(
                ShpSpriteKey {
                    palette_context: ShpPaletteContext::AnimScheme,
                    type_id: name.into(),
                    facing: 0,
                    frame: 3,
                    house_color: HouseColorIndex(1),
                },
                ShpSpriteEntry {
                    custom_palette: false,
                    uv_origin: [0.0; 2],
                    uv_size: [1.0; 2],
                    pixel_size: [8.0; 2],
                    offset_x: 2.0,
                    offset_y: -4.0,
                    canvas_rect: [0.0, 0.0, 8.0, 8.0],
                    extended: false,
                    page: row["slot"]["slot"].as_u64().unwrap() as u8,
                    source_palette: 1,
                },
            );
            if !anim_keys.is_empty() {
                let mut shadow_key = ShpSpriteKey {
                    palette_context: ShpPaletteContext::AnimScheme,
                    type_id: name.into(),
                    facing: 0,
                    frame: 3,
                    house_color: HouseColorIndex(1),
                };
                let mut shadow = entries[&shadow_key];
                shadow_key.frame = 23;
                shadow.page += 20;
                shadow.offset_x += 9.0;
                entries.insert(shadow_key, shadow);
            }
        }
    }
    let art_ini = IniFile::from_str(&art_text);
    let mut rules =
        RuleSet::from_ini_with_fixed_art_for_test(&IniFile::from_str(&registry), &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    for name in names {
        art.bind_anim_frame_count_for_test(&name, 40);
    }
    rules.install_art_data(art);
    let mut sim = Simulation::new();
    let id = sim.substrate_mut_for_test().allocate_stable_id();
    let mut building = GameEntity::test_default_of_category(
        id,
        building_name,
        "A",
        64,
        60,
        EntityCategory::Structure,
    );
    building.set_type_ref_for_test(sim.intern(building_name));
    building.set_owner_for_test(sim.intern("A"));
    sim.entities_mut_for_test().insert(building);
    sim.entities_mut_for_test()
        .health_mut_for_test(id)
        .unwrap()
        .set_for_test(if damaged { 40 } else { 100 });
    let slots: &[u8] = if building_name == "NATBNK" {
        &[10, 11]
    } else {
        &[3]
    };
    for &slot in slots {
        sim.set_building_anim_slot(id, slot, damaged, false, 0, &rules)
            .unwrap();
    }
    (sim, rules, id, SpriteAtlas::from_test_entries(entries))
}

fn emit(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    atlas: &SpriteAtlas,
    order: &NativeDisplayOrder,
) -> Vec<OwnedPlannedObject> {
    emit_with_material(
        sim,
        rules,
        building,
        atlas,
        order,
        PaletteLight::default(),
        DrawState::default(),
    )
}

fn emit_with_material(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    atlas: &SpriteAtlas,
    order: &NativeDisplayOrder,
    palette: PaletteLight,
    material: DrawState,
) -> Vec<OwnedPlannedObject> {
    emit_admitted(
        sim,
        rules,
        building,
        atlas,
        order,
        palette,
        material,
        HouseColorIndex(1),
        None,
        None,
    )
}

fn emit_admitted(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    atlas: &SpriteAtlas,
    order: &NativeDisplayOrder,
    palette: PaletteLight,
    material: DrawState,
    house_color: HouseColorIndex,
    house_colors: Option<&crate::map::houses::HouseColorMap>,
    admission: Option<([f32; 2], [f32; 2])>,
) -> Vec<OwnedPlannedObject> {
    let grid = crate::map::lighting::CellLightGrid::new();
    emit_admitted_in_view(
        sim,
        rules,
        building,
        atlas,
        order,
        palette,
        material,
        house_color,
        house_colors,
        admission,
        None,
        &grid,
    )
}

#[allow(clippy::too_many_arguments)]
fn emit_admitted_in_view(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    atlas: &SpriteAtlas,
    order: &NativeDisplayOrder,
    palette: PaletteLight,
    material: DrawState,
    house_color: HouseColorIndex,
    house_colors: Option<&crate::map::houses::HouseColorMap>,
    admission: Option<([f32; 2], [f32; 2])>,
    local_owner: Option<crate::sim::intern::InternedId>,
    grid: &crate::map::lighting::CellLightGrid,
) -> Vec<OwnedPlannedObject> {
    let mut out = PlannedObjects::default();
    let frame = crate::app::presentation::frame::PresentationFrame::of_test(sim, rules);
    let building = frame.object(building).unwrap();
    // Every slot, or those a Display walk with this camera and viewport admits.
    let slot_anims = match admission {
        None => super::every_slot_anim(sim, building),
        Some((corner, size)) => super::admitted_slot_anims(
            sim,
            &frame,
            building,
            crate::app::presentation::instances::LocalTacticalView::from_corner_size(corner, size),
        ),
    };
    emit_building_anims(
        &mut out,
        order,
        atlas,
        rules.art(),
        Some(rules),
        sim.interner().resolve(building.type_ref()),
        house_color,
        house_colors,
        [1.0; 3],
        palette,
        grid,
        (building.position.rx(), building.position.ry()),
        sim,
        &frame,
        local_owner.or_else(|| Some(building.owner())),
        building,
        &slot_anims,
        &mut super::super::overlays::AnimTypeArts::new(rules, atlas),
        &|_| 0,
        0.0,
        10000.0,
        [-10000.0, -10000.0, 20000.0, 20000.0],
        material,
        0,
        2,
    );
    let out = out.into_owned();
    out
}

/// Registered synthetic ART and the real slot allocator feed the retained
/// Display emitter. Only source-atlas metadata and the caller's material are
/// supplied. Forced translucency below is a declared draw-state control, not
/// proof of a CLEG attack or of native pixels.
fn material_fixture(name: &str, keys: &str) -> (Simulation, RuleSet, u64, u64, SpriteAtlas) {
    let rules_ini = IniFile::from_str(&format!(
        "[BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=100\n[Animations]\n0={name}\n"
    ));
    let art_ini = IniFile::from_str(&format!(
        "[PLANT]\nActiveAnim={name}\n[{name}]\nLayer=ground\nEnd=20\nLoopCount=-1\nShouldUseCellDrawer=yes\nUseNormalLight=yes\n{keys}"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test(name, 20);
    rules.install_art_data(art);
    let mut sim = Simulation::with_seed(31);
    let building = sim.substrate_mut_for_test().allocate_stable_id();
    let mut entity = GameEntity::test_default_of_category(
        building,
        "PLANT",
        "A",
        64,
        60,
        EntityCategory::Structure,
    );
    entity.set_type_ref_for_test(sim.intern("PLANT"));
    entity.set_owner_for_test(sim.intern("A"));
    sim.entities_mut_for_test().insert(entity);
    let anim = sim
        .set_building_anim_slot(building, 3, false, false, 0, &rules)
        .unwrap();
    assert_eq!(sim.anim(anim).unwrap().runtime().current_frame, 0);
    assert!(sim.display_layers().layer_of(anim).is_some());
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimScheme,
            type_id: name.into(),
            facing: 0,
            frame: 0,
            house_color: HouseColorIndex(1),
        },
        ShpSpriteEntry {
            custom_palette: false,
            uv_origin: [0.25, 0.125],
            uv_size: [0.125, 0.25],
            pixel_size: [8.0, 6.0],
            offset_x: -4.0,
            offset_y: -3.0,
            canvas_rect: [-4.0, -3.0, 8.0, 6.0],
            extended: false,
            page: 3,
            source_palette: 9,
        },
    )]));
    (sim, rules, building, anim, atlas)
}

fn force_slot_translucency(sim: &mut Simulation, anim: u64) {
    sim.anims_mut_for_test()
        .get_mut(anim)
        .unwrap()
        .draw_runtime_mut_for_test()
        .forced_translucent = true;
}

fn assert_slot_replay(
    planned: Vec<OwnedPlannedObject>,
    anim: u64,
    alpha: f32,
    material: DrawState,
    palette: PaletteLight,
) {
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].parent.id, anim);
    assert_eq!(planned[0].pieces.len(), 1);
    let layer = planned[0].parent.layer.0 as usize;
    let piece = &planned[0].pieces[0];
    assert_eq!(piece.target, ObjectTexture::ShpPage(3));
    assert_eq!(piece.instance.source_palette, 9);
    assert_eq!(piece.instance.uv_origin, [0.25, 0.125]);
    assert_eq!(piece.instance.uv_size, [0.125, 0.25]);
    assert_eq!(piece.instance.alpha, alpha);
    assert_eq!(piece.instance.draw_state, material);
    assert_eq!(piece.instance.palette_light, palette);
    let lowered = lower_object_instances(planned.into());
    assert_eq!(lowered[layer].owners, [anim]);
    assert_eq!(lowered[layer].runs.len(), 1);
    assert_eq!(
        lowered[layer].runs[0].packed_parent,
        (material.native_selector_bits() & 6 != 0).then_some(anim)
    );
    assert_eq!(lowered[layer].instances[0].alpha, alpha);
    assert_eq!(lowered[layer].instances[0].draw_state, material);
}

#[test]
fn metadata_free_slot_keeps_alpha_and_compatibility_replay() {
    let (mut sim, rules, building, anim, atlas) = material_fixture("ORDINARY", "");
    force_slot_translucency(&mut sim, anim);
    let inherited = DrawState {
        remap_row: 7,
        ..DrawState::default()
    };
    // UseNormalLight sets the brightness argument even when there is no
    // indexed metadata. Zero rows must not acquire a packed replay path.
    let palette = PaletteLight::default().with_brightness(1000);
    assert_eq!(palette.rows(), 0);
    let order = NativeDisplayOrder::from_world(&sim, None);
    let planned = emit_with_material(&sim, &rules, building, &atlas, &order, palette, inherited);
    assert_slot_replay(planned, anim, 0.5, inherited, palette);
}

#[test]
fn rgba_slot_with_palette_metadata_keeps_compatibility_replay() {
    let (mut sim, rules, building, anim, indexed_atlas) = material_fixture("ORDINARY", "");
    force_slot_translucency(&mut sim, anim);
    // This declared RGBA-source compatibility input is outside the indexed
    // atlas path even though the caller supplies a full palette descriptor.
    let atlas = SpriteAtlas::from_test_entries(
        indexed_atlas
            .entries_iter()
            .map(|(key, entry)| {
                (
                    key.clone(),
                    ShpSpriteEntry {
                        custom_palette: false,
                        source_palette: 0,
                        ..*entry
                    },
                )
            })
            .collect(),
    );
    let inherited = DrawState {
        remap_row: 7,
        ..DrawState::default()
    };
    let palette = PaletteLight::color_scheme([1000; 3], 1000);
    assert_eq!(palette.rows(), 53);
    let order = NativeDisplayOrder::from_world(&sim, None);
    let planned = emit_with_material(&sim, &rules, building, &atlas, &order, palette, inherited);
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].parent.id, anim);
    assert_eq!(planned[0].pieces.len(), 1);
    let layer = planned[0].parent.layer.0 as usize;
    let piece = &planned[0].pieces[0];
    assert_eq!(piece.target, ObjectTexture::ShpPage(3));
    assert_eq!(piece.instance.source_palette, 0);
    assert_eq!(piece.instance.palette_light, palette);
    assert_eq!(piece.instance.alpha, 0.5);
    assert_eq!(piece.instance.draw_state, inherited);
    let lowered = lower_object_instances(planned.into());
    assert_eq!(lowered[layer].owners, [anim]);
    assert_eq!(lowered[layer].runs.len(), 1);
    assert_eq!(lowered[layer].runs[0].packed_parent, None);
    assert_eq!(lowered[layer].instances[0].alpha, 0.5);
    assert_eq!(lowered[layer].instances[0].draw_state, inherited);
}

#[test]
fn building_slot_draw_retains_body_shadow_order_and_absolute_start_frame() {
    use crate::render::{tactical_draw_plan::RenderZPolicy, terrain_draw::TerrainPiece};
    let (sim, rules, building, atlas) = fixture_with_anim_keys("CAOILD", false, "Shadow=yes\n");
    let anim = sim
        .entities()
        .get(building)
        .unwrap()
        .building_art
        .anim_slots()[3]
        .unwrap();
    let order = NativeDisplayOrder::new(&[anim]);
    let planned = emit(&sim, &rules, building, &atlas, &order);
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].parent.id, anim);
    assert_eq!(planned[0].pieces.len(), 2);
    assert_eq!(planned[0].pieces[0].target, ObjectTexture::ShpPage(3));
    assert_eq!(
        planned[0].pieces[1].target,
        ObjectTexture::SpriteAtlasEdit(23, TerrainPiece::Shadow)
    );
    assert!(
        planned[0]
            .pieces
            .iter()
            .all(|piece| piece.render_z == RenderZPolicy::ReadOnly)
    );
    let pass = lower_ground_object_instances(planned);
    assert_eq!(pass.owners, [anim, anim]);
}

#[test]
fn building_slot_draws_a_nonempty_shadow_when_the_body_has_no_atlas_entry() {
    use crate::render::{tactical_draw_plan::RenderZPolicy, terrain_draw::TerrainPiece};
    let (sim, rules, building, atlas) = fixture_with_anim_keys("CAOILD", false, "Shadow=yes\n");
    let anim = sim
        .entities()
        .get(building)
        .unwrap()
        .building_art
        .anim_slots()[3]
        .unwrap();
    let order = NativeDisplayOrder::new(&[anim]);
    let full = emit(&sim, &rules, building, &atlas, &order);
    let shadow_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimScheme,
        type_id: sim
            .interner()
            .resolve(sim.anim(anim).unwrap().type_id())
            .into(),
        facing: 0,
        frame: 23,
        house_color: HouseColorIndex(1),
    };
    // render_shp_frame omits a zero-W/H body; the physical companion frame
    // still supplies its own nonempty rectangle and palette context.
    let shadow_only = SpriteAtlas::from_test_entries(HashMap::from([(
        shadow_key.clone(),
        *atlas.get(&shadow_key).unwrap(),
    )]));
    let planned = emit(&sim, &rules, building, &shadow_only, &order);
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].parent.id, anim);
    assert_eq!(planned[0].pieces.len(), 1);
    assert_eq!(
        planned[0].pieces[0].target,
        ObjectTexture::SpriteAtlasEdit(23, TerrainPiece::Shadow)
    );
    assert_eq!(planned[0].pieces[0].render_z, RenderZPolicy::ReadOnly);
    assert_eq!(
        planned[0].pieces[0].instance.position,
        full[0].pieces[1].instance.position
    );
    assert_eq!(
        planned[0].pieces[0].instance.z_adjust,
        full[0].pieces[1].instance.z_adjust
    );
}

#[test]
fn bunker_slot_emitter_interleaves_front_and_back_around_the_unit() {
    let golden: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
        "tools/spatial_oracle/building_slot_replacement.display.json",
    ))
    .unwrap();
    for damaged in [false, true] {
        let (mut sim, rules, building, atlas) = fixture("NATBNK", damaged);
        let slots = sim
            .entities()
            .get(building)
            .unwrap()
            .building_art
            .anim_slots();
        let back = slots[11].unwrap();
        let front = slots[10].unwrap();
        let unit = sim.substrate_mut_for_test().allocate_stable_id();
        let identities = [back, unit, front];
        let native_order: Vec<_> = golden["orders"][0]["order"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| identities[v.as_u64().unwrap() as usize])
            .collect();
        // Parent has no Display membership at all. Only the actual Anim ids
        // appear in this native order; parent admission cannot supply it.
        let order = NativeDisplayOrder::new(&native_order);
        let mut planned = emit(&sim, &rules, building, &atlas, &order);
        assert_eq!(planned.len(), 2);
        assert!(planned.iter().all(|entry| entry.building_pieces.is_none()));
        assert!(planned.iter().all(|entry| entry.parent.id != building));
        planned.push(OwnedPlannedObject::object(
            order.object_draw(unit, SpriteEncoding::Voxel).unwrap(),
            vec![ObjectPieceInstance {
                target: ObjectTexture::UnitAtlasPage(0),
                render_z: crate::render::tactical_draw_plan::RenderZPolicy::ReadOnly,
                instance: SpriteInstance::default(),
            }],
        ));
        let pass = lower_ground_object_instances(planned);
        assert_eq!(pass.owners, native_order);
        assert_eq!(
            pass.runs.iter().map(|run| run.target).collect::<Vec<_>>(),
            [
                ObjectTexture::ShpPage(11),
                ObjectTexture::UnitAtlasPage(0),
                ObjectTexture::ShpPage(10)
            ]
        );
        let hidden = sim.anims_mut_for_test().get_mut(front).unwrap();
        hidden.draw_runtime_mut_for_test().hidden = true;
        let remaining = emit(&sim, &rules, building, &atlas, &order);
        assert_eq!(
            remaining
                .iter()
                .map(|entry| entry.parent.id)
                .collect::<Vec<_>>(),
            [back]
        );
        sim.clear_building_anim_slot(building, 11);
        assert!(sim.anim(back).is_none());
        assert!(sim.display_layers().layer_of(back).is_none());
        assert!(
            emit(
                &sim,
                &rules,
                building,
                &atlas,
                &NativeDisplayOrder::from_world(&sim, None)
            )
            .is_empty()
        );
        let replacement = sim
            .set_building_anim_slot(building, 10, damaged, false, 0, &rules)
            .unwrap();
        assert_ne!(replacement, front);
        assert!(sim.anim(front).is_none());
        assert!(sim.display_layers().layer_of(front).is_none());
        let visible = emit(
            &sim,
            &rules,
            building,
            &atlas,
            &NativeDisplayOrder::from_world(&sim, None),
        );
        assert_eq!(
            visible
                .iter()
                .map(|entry| entry.parent.id)
                .collect::<Vec<_>>(),
            [replacement]
        );
    }
}

#[test]
fn bunker_migration_keeps_active_anim_offsets_start_and_independent_membership() {
    for name in ["CAOILD", "GAHPAD"] {
        let (mut sim, rules, building, atlas) = fixture(name, false);
        let anim_id = sim
            .entities()
            .get(building)
            .unwrap()
            .building_art
            .anim_slots()[3]
            .unwrap();
        let order = NativeDisplayOrder::new(&[anim_id]);
        let before = emit(&sim, &rules, building, &atlas, &order);
        assert_eq!(before.len(), 1);
        let coord = sim.anim_absolute_coord(anim_id).unwrap();
        let (x, y, ..) = super::super::overlays::anim_world_render_coords(coord);
        assert_eq!(before[0].pieces[0].instance.position, [x + 2.0, y - 4.0]);
        assert_eq!(before[0].pieces[0].instance.source_palette, 1);
        // The retained Anim coordinate is the owner. A changed body coordinate
        // cannot silently recalculate its child's location in presentation.
        sim.entity_mut_for_test(building)
            .unwrap()
            .position
            .set_rx_for_test(2);
        let after = emit(&sim, &rules, building, &atlas, &order);
        assert_eq!(
            after[0].pieces[0].instance.position,
            before[0].pieces[0].instance.position
        );
        assert!(
            emit(
                &sim,
                &rules,
                building,
                &atlas,
                &NativeDisplayOrder::new(&[])
            )
            .is_empty()
        );
    }
}

/// Preparation keeps exactly the slots the Display encounter can consume:
/// Tactical6D2140 admits a projected point up to 360 px right of the view
/// with its building far outside, not 361, and AnimDrawIfVisible422C70
/// stops a pending delay+184 first.
#[test]
fn slot_preparation_keeps_only_slots_display_can_admit() {
    let (mut sim, rules, building, atlas) = fixture("CAOILD", false);
    let anim = sim
        .entities()
        .get(building)
        .unwrap()
        .building_art
        .anim_slots()[3]
        .unwrap();
    let order = NativeDisplayOrder::new(&[anim]);
    let (x, y, ..) =
        super::super::overlays::anim_world_render_coords(sim.anim_absolute_coord(anim).unwrap());
    let viewport = [800.0, 600.0];
    let prepared = |sim: &Simulation, beyond: f32| {
        let camera = [x - viewport[0] - beyond, y];
        emit_admitted(
            sim,
            &rules,
            building,
            &atlas,
            &order,
            PaletteLight::default(),
            DrawState::default(),
            HouseColorIndex(1),
            None,
            Some((camera, viewport)),
        )
        .len()
    };
    assert_eq!(prepared(&sim, 360.0), 1);
    assert_eq!(prepared(&sim, 361.0), 0);
    sim.anims_mut_for_test()
        .get_mut(anim)
        .unwrap()
        .runtime_mut_for_test()
        .delay_remaining = 1;
    assert_eq!(prepared(&sim, 360.0), 0);
}

fn phobos_slot_fixture(anim_keys: &str, extra_rules: &str) -> (Simulation, RuleSet, u64, u64) {
    phobos_slot_fixture_with_normal_light(anim_keys, extra_rules, true)
}

fn phobos_slot_fixture_with_normal_light(
    anim_keys: &str,
    extra_rules: &str,
    use_normal_light: bool,
) -> (Simulation, RuleSet, u64, u64) {
    let normal_light = if use_normal_light { "yes" } else { "no" };
    let rules_ini = IniFile::from_str(&format!(
        "[General]\nPhobos=yes\n\
         [BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=100\nTurret=yes\nTurretAnim=GUN\n{extra_rules}\
         [Animations]\n0=GUN\n"
    ));
    let art_ini = IniFile::from_str(&format!(
        "[PLANT]\nHeight=2\n[GUN]\nLayer=ground\nEnd=20\nUseNormalLight={normal_light}\n{anim_keys}"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test("GUN", 20);
    rules.install_art_data(art);
    let mut sim = Simulation::with_seed(31);
    let building = sim.substrate_mut_for_test().allocate_stable_id();
    let mut entity = GameEntity::test_default_of_category(
        building,
        "PLANT",
        "A",
        64,
        60,
        EntityCategory::Structure,
    );
    entity.set_type_ref_for_test(sim.intern("PLANT"));
    entity.set_owner_for_test(sim.intern("A"));
    sim.entities_mut_for_test().insert(entity);
    sim.entities_mut_for_test()
        .health_mut_for_test(building)
        .unwrap()
        .set_for_test(100);
    let anim = sim
        .set_building_anim_slot(building, 9, false, false, 0, &rules)
        .unwrap();
    assert_eq!(
        sim.entities()
            .get(building)
            .unwrap()
            .building_art
            .anim_slots()[9],
        Some(anim)
    );
    assert!(
        sim.display_layers().layer_of(anim).is_some(),
        "slot-9 animation joins the Display layers"
    );
    assert!(sim.anim(anim).is_some());
    let frame = crate::app::presentation::frame::PresentationFrame::of_test(&sim, &rules);
    assert!(
        frame.anim_coord(anim).is_some(),
        "slot-9 anim has a draw coord"
    );
    assert!(
        frame.object(building).is_some(),
        "building has a frame record"
    );
    assert!(
        rules
            .art()
            .resolve_metadata_entry("PLANT", "PLANT")
            .is_some(),
        "building ART metadata resolves"
    );
    let owner = sim.intern("A");
    assert!(!sim.anim(anim).unwrap().hidden_for(Some(owner)));
    assert!(
        NativeDisplayOrder::from_world(&sim, None)
            .object_draw(anim, SpriteEncoding::Plain)
            .is_some(),
        "slot-9 animation is admitted to the Display order"
    );
    (sim, rules, building, anim)
}

fn slot9_atlas(
    frame: u16,
    context: ShpPaletteContext,
    house_color: HouseColorIndex,
) -> SpriteAtlas {
    SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: context,
            type_id: "GUN".into(),
            facing: 0,
            frame,
            house_color,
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
            page: 3,
            source_palette: 1,
        },
    )]))
}

#[test]
fn slot9_translucency_keyframes_use_anim_own_frame_not_turret_draw_frame() {
    let keys = "Translucency.Keyframe0.Percentage=0.1\nTranslucency.Keyframe0.Value=25\n\
                Translucency.Keyframe1.Percentage=0.9\nTranslucency.Keyframe1.Value=75\n";
    let (mut sim, rules, building, anim) = phobos_slot_fixture(keys, "");
    sim.anims_mut_for_test()
        .get_mut(anim)
        .unwrap()
        .runtime_mut_for_test()
        .current_frame = 18;
    // The presentation turret draw frame is 0, so a draw that mistakes it for
    // Animation.Value would evaluate before the first key (level 0, opaque)
    // instead of key 1's 75% translucency at frame 18/20.
    sim.entities_mut_for_test()
        .get_mut_for_test(building)
        .unwrap()
        .building_art
        .set_turret_anim_draw_frame_for_test(Some(0));
    // An omitted `TheaterPalette=` under Phobos leaves the slot's stock
    // `ShouldUseCellDrawer=` scheme palette (PlayAnim 0x451A76 -> +0xD4), so
    // the prepared key is AnimScheme with the building house colour.
    let atlas = slot9_atlas(0, ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let order = NativeDisplayOrder::from_world(&sim, None);
    let planned = emit_admitted(
        &sim,
        &rules,
        building,
        &atlas,
        &order,
        PaletteLight::default(),
        DrawState::default(),
        HouseColorIndex(1),
        None,
        None,
    );
    assert_eq!(planned.len(), 1);
    let piece = &planned[0].pieces[0].instance;
    let opacity = piece.alpha * piece.draw_state.fx_params[0];
    assert_eq!(
        opacity, 0.25,
        "key 1's 75% translucency at Animation.Value 18/20 must use the anim's own frame"
    );
}

#[test]
fn building_slot_cloaked_translucency_uses_building_cloak_state_1_2_not_3() {
    let keys = "Translucency.Keyframe0.Percentage=0.1\nTranslucency.Keyframe0.Value=25\n\
                Translucency.Cloaked.Keyframe0.Percentage=0.1\n\
                Translucency.Cloaked.Keyframe0.Value=75\n";
    for (state, expected_alpha) in [(1, 0.25), (2, 0.25), (3, 0.75), (0, 0.75)] {
        let (mut sim, rules, building, anim) = phobos_slot_fixture(keys, "");
        let mut cloak = crate::sim::cloak_disguise::CloakRuntime::new(0);
        cloak.set_state_for_test(state);
        sim.entities_mut_for_test()
            .get_mut_for_test(building)
            .unwrap()
            .set_cloak_for_test(Some(Box::new(cloak)));
        sim.anims_mut_for_test()
            .get_mut(anim)
            .unwrap()
            .runtime_mut_for_test()
            .current_frame = 10;
        let atlas = slot9_atlas(10, ShpPaletteContext::AnimScheme, HouseColorIndex(1));
        let order = NativeDisplayOrder::from_world(&sim, None);
        let planned = emit_admitted(
            &sim,
            &rules,
            building,
            &atlas,
            &order,
            PaletteLight::default(),
            DrawState::default(),
            HouseColorIndex(1),
            None,
            None,
        );
        assert_eq!(planned.len(), 1, "state {state}");
        let piece = &planned[0].pieces[0].instance;
        let opacity = piece.alpha * piece.draw_state.fx_params[0];
        assert_eq!(opacity, expected_alpha, "building slot cloak state {state}");
    }
}

#[test]
fn building_slot_alt_palette_uses_default_scheme_before_and_after_capture() {
    let keys = "ShouldUseCellDrawer=no\nAltPalette=yes\n";
    let rules_extra = "[AudioVisual]\nAnimRemapDefaultColorScheme=Gold\n\
                       [Colors]\nGold=40,200,255\n";
    let (mut sim, rules, building, anim) = phobos_slot_fixture(keys, rules_extra);
    let mut house_colors = crate::map::houses::HouseColorMap::new();
    house_colors.insert("Gold".to_owned(), HouseColorIndex(0));
    house_colors.insert("A".to_owned(), HouseColorIndex(2));
    house_colors.insert("B".to_owned(), HouseColorIndex(3));
    let owner_a = sim.intern("A");
    let owner_b = sim.intern("B");
    sim.entities_mut_for_test()
        .get_mut_for_test(building)
        .unwrap()
        .set_owner_for_test(owner_a);
    // Native building-slot construction (0x451890 -> 0x421EA0) leaves
    // AnimClass::Owner (+0x180) null and never calls SetOwnerHouse (0x424CA0),
    // so Phobos 0x4232E2 uses AnimRemapDefaultColorScheme=Gold (entry 0).
    assert_eq!(sim.anim(anim).unwrap().owner_house(), None);
    let atlas = slot9_atlas(0, ShpPaletteContext::AnimScheme, HouseColorIndex(0));
    let emit = |sim: &Simulation| {
        let order = NativeDisplayOrder::from_world(sim, None);
        emit_admitted(
            sim,
            &rules,
            building,
            &atlas,
            &order,
            PaletteLight::default(),
            DrawState::default(),
            HouseColorIndex(1),
            Some(&house_colors),
            None,
        )
    };
    let before = emit(&sim);
    assert_eq!(before.len(), 1, "before capture: default scheme key exists");
    assert_eq!(before[0].pieces.len(), 1);

    // A capture changes the building's owner. The slot Anim's own Owner stays
    // null, so the draw key does not move to the new owner's colour.
    sim.change_owner(building, owner_b);
    assert_eq!(
        sim.entities().get(building).unwrap().owner(),
        owner_b,
        "capture transfers the building"
    );
    assert_eq!(
        sim.anim(anim).unwrap().owner_house(),
        None,
        "capture leaves the slot Anim owner null as native does"
    );
    let after = emit(&sim);
    assert_eq!(after.len(), 1, "after capture: same default scheme key");
    assert_eq!(after[0].pieces.len(), 1);
}

/// `AnimClass::DrawIt` tests `UseCellLightConvert` (`0x4231FB`) before the
/// slot's `AnimClass+0xD4` scheme convert (`0x4232A3`). Phobos writes that
/// byte from `TheaterPalette=` (`0x4226F6`, default `no`) without clearing
/// `+0xD4` (`PlayAnim` `0x451A76`), so a stock slot (`ShouldUseCellDrawer=`
/// default `yes`) keeps its scheme key and light when the key is omitted or
/// `no`; only an explicit `TheaterPalette=yes` moves it to the cell palette
/// (`AnimCell`, house 0) and the cell light.
#[test]
fn phobos_building_slot_theater_palette_keeps_scheme_unless_explicitly_yes() {
    let scheme_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimScheme,
        type_id: "GUN".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(1),
    };
    let cell_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimCell,
        type_id: "GUN".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let global_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::GlobalAnim,
        type_id: "GUN".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let base = slot9_atlas(0, ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let base_entry = *base.get(&scheme_key).expect("base slot-9 entry");
    let entry = |source_palette: u32| ShpSpriteEntry {
        source_palette,
        ..base_entry
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (scheme_key, entry(7)),
        (cell_key, entry(8)),
        (global_key, entry(9)),
    ]));
    for (keys, marker, expected_rows) in [
        ("", 7u32, 0u32),
        ("TheaterPalette=no\n", 7, 0),
        ("TheaterPalette=yes\n", 8, 53),
    ] {
        let (sim, rules, building, _) = phobos_slot_fixture(keys, "");
        let order = NativeDisplayOrder::from_world(&sim, None);
        let planned = emit_admitted(
            &sim,
            &rules,
            building,
            &atlas,
            &order,
            PaletteLight::default(),
            DrawState::default(),
            HouseColorIndex(1),
            None,
            None,
        );
        assert_eq!(planned.len(), 1, "{keys}");
        let piece = &planned[0].pieces[0].instance;
        assert_eq!(
            piece.source_palette, marker,
            "[{keys}] slot must pick its native palette arm, not ANIM.PAL"
        );
        assert_eq!(piece.palette_light.rows(), expected_rows, "{keys}");
    }
}

fn slot9_anim_key(
    palette_context: ShpPaletteContext,
    house_color: HouseColorIndex,
) -> ShpSpriteKey {
    ShpSpriteKey {
        palette_context,
        type_id: "GUN".into(),
        facing: 0,
        frame: 0,
        house_color,
    }
}

/// `AnimClass::DrawIt` tests `IsVeins` (`AnimTypeClass+0x355`) at `0x423122`
/// before `UseCellLightConvert` (`0x4231FB`), `+0xD4` (`0x4232A3`) and
/// `AltPalette` (`0x4232E2`). The arm reads `HouseClass::Player->ColorSchemeIndex`
/// (`0xA83D4C -> +0x16054 -> ColorScheme::Array[]->LightConvert +0x30C`), so a
/// building-slot `IsVeins=yes` animation uses the local player's scheme, not
/// the building's, regardless of Phobos' `TheaterPalette=` or `AltPalette=`.
#[test]
fn is_veins_building_slot_uses_local_player_scheme_ahead_of_theater_and_alt_palette() {
    let scheme_building = slot9_anim_key(ShpPaletteContext::AnimScheme, HouseColorIndex(2));
    let scheme_player = slot9_anim_key(ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let scheme_default = slot9_anim_key(ShpPaletteContext::AnimScheme, HouseColorIndex(0));
    let cell_key = slot9_anim_key(ShpPaletteContext::AnimCell, HouseColorIndex(0));
    let global_key = slot9_anim_key(ShpPaletteContext::GlobalAnim, HouseColorIndex(0));
    let base = slot9_atlas(0, ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let base_entry = *base.get(&scheme_player).expect("base slot-9 entry");
    let entry = |source_palette: u32| ShpSpriteEntry {
        source_palette,
        ..base_entry
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (scheme_building, entry(11)),
        (scheme_player, entry(7)),
        (scheme_default, entry(12)),
        (cell_key, entry(8)),
        (global_key, entry(9)),
    ]));
    let house_colors = crate::map::houses::HouseColorMap::from([
        ("A".to_owned(), HouseColorIndex(2)),
        ("Player".to_owned(), HouseColorIndex(1)),
    ]);
    for keys in [
        "IsVeins=yes\n",
        "IsVeins=yes\nTheaterPalette=no\n",
        "IsVeins=yes\nTheaterPalette=yes\n",
        "IsVeins=yes\nShouldUseCellDrawer=no\nAltPalette=yes\nTheaterPalette=yes\n",
    ] {
        let (mut sim, rules, building, _) = phobos_slot_fixture_with_normal_light(keys, "", true);
        let player = sim.intern("Player");
        let order = NativeDisplayOrder::from_world(&sim, None);
        let grid = crate::map::lighting::CellLightGrid::new();
        let planned = emit_admitted_in_view(
            &sim,
            &rules,
            building,
            &atlas,
            &order,
            PaletteLight::default(),
            DrawState::default(),
            HouseColorIndex(2),
            Some(&house_colors),
            None,
            Some(player),
            &grid,
        );
        assert_eq!(planned.len(), 1, "[{keys}]");
        let piece = &planned[0].pieces[0].instance;
        assert_eq!(
            piece.source_palette, 7,
            "[{keys}] IsVeins must select the local player's AnimScheme, not the building/cell/global arm"
        );
        assert_eq!(piece.palette_light.rows(), 53, "[{keys}]");
        assert_eq!(
            piece.palette_light.brightness(),
            1000,
            "[{keys}] UseNormalLight=yes skips the IsVeins cell shade"
        );
    }
}

/// Without `UseNormalLight=yes`, the `IsVeins` arm's intensity is the draw
/// cell's common scalar (`0x423170`, `Cell+0x10C`, shared with the cell
/// drawer), not the top scalar the global/AltPalette arms read at `0x42334D`.
#[test]
fn is_veins_building_slot_dims_with_cell_common_unless_use_normal_light() {
    let scheme_player = slot9_anim_key(ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let cell_key = slot9_anim_key(ShpPaletteContext::AnimCell, HouseColorIndex(0));
    let base = slot9_atlas(0, ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let base_entry = *base.get(&scheme_player).expect("base slot-9 entry");
    let entry = |source_palette: u32| ShpSpriteEntry {
        source_palette,
        ..base_entry
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (scheme_player, entry(7)),
        (cell_key, entry(8)),
    ]));
    let house_colors = crate::map::houses::HouseColorMap::from([
        ("A".to_owned(), HouseColorIndex(2)),
        ("Player".to_owned(), HouseColorIndex(1)),
    ]);
    // This profile lights the fixture cell at (64, 60) to top 1000 / common 799.
    let profile = crate::map::lighting::parse_lighting_profiles(&IniFile::from_str(
        "[Lighting]\nAmbient=1\nGround=0\nLevel=0\nRed=.24\nGreen=.48\nBlue=.80\n",
    ))
    .normal;
    let grid = crate::map::lighting::build_cell_light_grid_from_heights_and_units(
        [((64, 60), 0)],
        profile,
    );
    let light = grid.cell_light_at((64, 60)).expect("fixture cell light");
    assert_eq!((light.top_scalar, light.common_scalar), (1000, 799));
    for (keys, use_normal_light, expected_brightness) in [
        ("IsVeins=yes\nTheaterPalette=yes\n", false, 799),
        ("IsVeins=yes\nTheaterPalette=no\n", false, 799),
        ("IsVeins=yes\nTheaterPalette=yes\n", true, 1000),
    ] {
        let (mut sim, rules, building, _) =
            phobos_slot_fixture_with_normal_light(keys, "", use_normal_light);
        let player = sim.intern("Player");
        let order = NativeDisplayOrder::from_world(&sim, None);
        let planned = emit_admitted_in_view(
            &sim,
            &rules,
            building,
            &atlas,
            &order,
            PaletteLight::default(),
            DrawState::default(),
            HouseColorIndex(2),
            Some(&house_colors),
            None,
            Some(player),
            &grid,
        );
        assert_eq!(planned.len(), 1, "[{keys}]");
        let piece = &planned[0].pieces[0].instance;
        assert_eq!(piece.source_palette, 7, "[{keys}] IsVeins scheme");
        assert_eq!(
            piece.palette_light.brightness(),
            expected_brightness,
            "[{keys}]"
        );
        assert_eq!(piece.palette_light.rows(), 53, "[{keys}]");
    }
}

/// `AnimClass::DrawIt` tests `Tiled` (`AnimTypeClass+0x35B`) at `0x423636`,
/// after palette selection, and its blit loads the literal `ANIM.PAL` Convert
/// (`[0x87F6C0]`) at `0x4236F0` for every tile. `TheaterPalette=yes` and
/// `IsVeins=yes` therefore cannot change a Tiled slot's baked palette at the
/// atlas key, but the palette selection arm's intensity (`[esp+0x38]`) still
/// reaches the Tiled draw as `TintColor`.
#[test]
fn tiled_building_slot_uses_anim_palette_and_keeps_palette_arm_brightness() {
    let tiled_key = ShpSpriteKey {
        palette_context: ShpPaletteContext::AnimPalette,
        type_id: "GUN".into(),
        facing: 0,
        frame: 0,
        house_color: HouseColorIndex(0),
    };
    let cell_key = slot9_anim_key(ShpPaletteContext::AnimCell, HouseColorIndex(0));
    let scheme_player = slot9_anim_key(ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let scheme_building = slot9_anim_key(ShpPaletteContext::AnimScheme, HouseColorIndex(2));
    let base = slot9_atlas(0, ShpPaletteContext::AnimScheme, HouseColorIndex(1));
    let base_entry = *base.get(&scheme_player).expect("base slot-9 entry");
    let entry = |source_palette: u32| ShpSpriteEntry {
        source_palette,
        ..base_entry
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (
            tiled_key,
            ShpSpriteEntry {
                pixel_size: [8.0, 10000.0],
                ..entry(10)
            },
        ),
        (cell_key, entry(8)),
        (scheme_player, entry(7)),
        (scheme_building, entry(11)),
    ]));
    let house_colors = crate::map::houses::HouseColorMap::from([
        ("A".to_owned(), HouseColorIndex(2)),
        ("Player".to_owned(), HouseColorIndex(1)),
    ]);
    let profile = crate::map::lighting::parse_lighting_profiles(&IniFile::from_str(
        "[Lighting]\nAmbient=1\nGround=0\nLevel=0\nRed=.24\nGreen=.48\nBlue=.80\n",
    ))
    .normal;
    // Offset the turret by one tile and light only its draw cell. The building stays at (64, 60).
    let offsets = "TurretAnimX=30\nTurretAnimY=15\n";
    let grid = crate::map::lighting::build_cell_light_grid_from_heights_and_units(
        [((65, 60), 0)],
        profile,
    );
    for (keys, use_normal_light, expected_brightness) in [
        ("Tiled=yes\nTheaterPalette=yes\n", false, 799),
        ("Tiled=yes\nIsVeins=yes\nTheaterPalette=yes\n", false, 799),
        (
            "Tiled=yes\nIsVeins=yes\nShouldUseCellDrawer=no\n",
            true,
            1000,
        ),
    ] {
        let (mut sim, rules, building, anim) =
            phobos_slot_fixture_with_normal_light(keys, offsets, use_normal_light);
        let (rx, ry, ..) = sim.anim_absolute_coord(anim).unwrap().to_cell_sub_z();
        assert_eq!((rx, ry), (65, 60));
        let player = sim.intern("Player");
        let order = NativeDisplayOrder::from_world(&sim, None);
        let planned = emit_admitted_in_view(
            &sim,
            &rules,
            building,
            &atlas,
            &order,
            PaletteLight::default(),
            DrawState::default(),
            HouseColorIndex(2),
            Some(&house_colors),
            None,
            Some(player),
            &grid,
        );
        assert_eq!(planned.len(), 1, "[{keys}]");
        let piece = &planned[0].pieces[0].instance;
        assert_eq!(
            piece.source_palette, 10,
            "[{keys}] Tiled must draw from the AnimPalette (ANIM.PAL) key"
        );
        assert_eq!(piece.palette_light.rows(), 53, "[{keys}]");
        assert_eq!(
            piece.palette_light.brightness(),
            expected_brightness,
            "[{keys}] the palette arm's intensity still reaches the Tiled draw"
        );
        assert_eq!(piece.tint, [1.0; 3], "[{keys}]");
        assert_eq!(piece.alpha, 1.0, "[{keys}]");
    }
}
