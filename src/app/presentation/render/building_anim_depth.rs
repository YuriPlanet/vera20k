//! Stock Tesla body overlays must agree with their parent's terrain occlusion.
//!
//! NATSLA_A/AD/B/BD repaint the coil itself, including its foot. Retail draws
//! them with an independent vertical gradient and ZAdjust=-30: on raised
//! foreground terrain the powered foot can show through where BUILDNGZ hides
//! the unpowered body. This is an intentional, narrowly scoped correction to
//! that retail rendering quirk, not a change to animation coordinates or INI.

use super::draw_plan_lowering::{ObjectTexture, PlannedObjects};
use crate::app::presentation::frame::PresentationFrame;
use crate::render::batch::SpriteInstance;
use crate::render::native_z::{Z_GRADIENT_RAW_FRAME_FLAG, Z_GRADIENT_ZSHAPE_FLAG, ZGradient};
use crate::render::tactical_draw_plan::RenderZPolicy;
use crate::sim::world::Simulation;
use crate::util::lookup_hash::LookupMap;

fn is_tesla_body_anim(building: &str, anim: &str) -> bool {
    building == "TESLA" && matches!(anim, "NATSLA_A" | "NATSLA_AD" | "NATSLA_B" | "NATSLA_BD")
}

/// Reuse the actual emitted body, including its damaged frame, elevation,
/// foundation and ZShapePointMove. Do not reconstruct a second building pose.
/// The shadow remains an ordinary Anim shadow; only the opaque body overlay
/// takes this depth. Other attachments and free anims are untouched. This is
/// name-based compatibility: mods overriding these stock names receive it too.
pub(super) fn constrain_tesla_body_anims(
    sim: &Simulation,
    frame: &PresentationFrame,
    buildings: &PlannedObjects,
    anims: &mut PlannedObjects,
) {
    let bodies: LookupMap<_, _> = buildings
        .iter()
        .filter_map(|object| {
            let building = frame.object(object.parent.id)?;
            (sim.interner().resolve(building.type_ref()) == "TESLA")
                .then(|| buildings.building_body(object).copied())
                .flatten()
                .map(|body| (object.parent.id, body))
        })
        .collect();
    if bodies.is_empty() {
        return;
    }
    anims.visit_object_pieces_mut(|id, piece| {
        if piece.render_z != RenderZPolicy::ReadOnly
            || !matches!(piece.target, ObjectTexture::ShpPage(_))
        {
            return;
        }
        let Some(anim) = sim.anim(id) else { return };
        let Some((owner, _)) = anim.building_slot() else {
            return;
        };
        let Some(body) = bodies.get(&owner) else {
            return;
        };
        if is_tesla_body_anim("TESLA", sim.interner().resolve(anim.type_id())) {
            inherit_body_depth(body, &mut piece.instance);
        }
    });
}

fn inherit_body_depth(body: &SpriteInstance, anim: &mut SpriteInstance) {
    // Extended BUILDNGZ has a constant bottom seed. Raw frames do not consume
    // its values and Flat/Tiled anims have different semantics: retain their
    // original draw instead of silently assigning an incompatible gradient.
    if body.z_gradient & Z_GRADIENT_ZSHAPE_FLAG == 0
        || (body.z_gradient | anim.z_gradient) & Z_GRADIENT_RAW_FRAME_FLAG != 0
        || ZGradient::from_index(anim.z_gradient) != ZGradient::Vertical
    {
        return;
    }
    // The constant seed is 32768 - bottom + origin + 1 + ZAdjust. Account for
    // different cropped frame bottoms before copying the shape. Exactly one
    // row in front lets the animation repaint its body, but not jump 30 rows
    // through foreground terrain. This applies independently to every frame.
    let bottom = |sprite: &SpriteInstance| sprite.position[1] + sprite.size[1];
    anim.z_adjust = body.z_adjust + bottom(anim) - bottom(body) - 1.0;
    anim.z_gradient = body.z_gradient;
    anim.zshape_origin = body.zshape_origin;
    // No native ZWrite left-skip emulation for this read-only overlay. The
    // geometric shape is sampled at the same world pixels as the body.
    anim.draw_state.fx_params[3] = 0.0;
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;
    use crate::render::native_z::{pack_building_z_gradient, pack_z_gradient};

    fn body() -> SpriteInstance {
        SpriteInstance {
            position: [80.0, 30.0],
            size: [40.0, 70.0],
            z_adjust: -62.0, // raised building: -60 lift and DrawSHP -2
            z_gradient: pack_building_z_gradient(true, true),
            zshape_origin: [-98.0, -366.0],
            ..Default::default()
        }
    }

    fn overlay(bottom: f32) -> SpriteInstance {
        SpriteInstance {
            position: [78.0, 20.0],
            size: [44.0, bottom - 20.0],
            z_adjust: -92.0,
            z_gradient: pack_z_gradient(ZGradient::Vertical, false),
            ..Default::default()
        }
    }

    #[test]
    fn all_four_stock_tesla_states_are_scoped_to_the_coil() {
        for anim in ["NATSLA_A", "NATSLA_AD", "NATSLA_B", "NATSLA_BD"] {
            assert!(is_tesla_body_anim("TESLA", anim));
            assert!(!is_tesla_body_anim("OTHER", anim));
        }
        for anim in ["SMOKE", "GAPOWR_A", "CUSTOM", "NATSLA"] {
            assert!(!is_tesla_body_anim("TESLA", anim));
        }
    }

    #[test]
    fn every_cropped_frame_repaints_one_row_in_front_of_the_body() {
        let body = body();
        for bottom in [80.0, 99.0, 100.0, 104.0] {
            let mut anim = overlay(bottom);
            let original_position = anim.position;
            let original_size = anim.size;
            let original_uv = anim.uv_size;
            inherit_body_depth(&body, &mut anim);
            let seed = |sprite: &SpriteInstance| {
                32768.0 - sprite.position[1] - sprite.size[1] + 1.0 + sprite.z_adjust
            };
            assert_eq!(seed(&anim), seed(&body) - 1.0);
            assert_eq!(anim.zshape_origin, body.zshape_origin);
            assert_eq!(anim.z_gradient, body.z_gradient);
            assert_eq!(anim.position, original_position);
            assert_eq!(anim.size, original_size);
            assert_eq!(anim.uv_size, original_uv);
        }
    }

    #[test]
    fn retained_slot_lookup_changes_only_the_matching_coil_body_piece() {
        use super::super::draw_plan_lowering::{ObjectPieceInstance, PlannedBuildingPieceInstance};
        use crate::map::entities::EntityCategory;
        use crate::render::tactical_draw_plan::{
            BlitPolicy, BuildingPieceKind, ObjectDraw, SpriteEncoding, TacticalLayer,
        };
        use crate::render::terrain_draw::TerrainPiece;
        use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::game_entity::GameEntity;

        for building_name in ["TESLA", "OTHER"] {
            for name in ["NATSLA_A", "NATSLA_AD", "NATSLA_B", "NATSLA_BD", "CUSTOM"] {
                let art_ini = IniFile::from_str(&format!(
                    "[{building_name}]\nActiveAnim={name}\n[{name}]\nLayer=ground\nLoopCount=-1\n"
                ));
                let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
                    &IniFile::from_str(&format!(
                        "[BuildingTypes]\n0={building_name}\n[{building_name}]\nStrength=100\n[Animations]\n0={name}\n"
                    )),
                    &art_ini,
                ).unwrap();
                let mut art = ArtRegistry::from_ini(&art_ini);
                art.bind_anim_frame_count_for_test(name, 40);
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
                let anim_id = sim
                    .set_building_anim_slot(id, 3, false, false, 0, &rules)
                    .unwrap();
                let frame = PresentationFrame::of_test(&sim, &rules);
                let parent = |id| ObjectDraw {
                    id,
                    layer: TacticalLayer(3),
                    display_order: id,
                    policy: BlitPolicy::z_read(SpriteEncoding::Plain),
                };
                let mut buildings = PlannedObjects::default();
                buildings.building(
                    parent(id),
                    [PlannedBuildingPieceInstance {
                        kind: BuildingPieceKind::Body,
                        z_bias: 0,
                        policy: BlitPolicy::opaque(SpriteEncoding::Plain),
                        target: ObjectTexture::ShpPage(0),
                        instance: body(),
                    }],
                );
                let mut anims = PlannedObjects::default();
                anims.object(
                    parent(anim_id),
                    [
                        ObjectPieceInstance {
                            target: ObjectTexture::ShpPage(1),
                            render_z: RenderZPolicy::ReadOnly,
                            instance: overlay(104.0),
                        },
                        ObjectPieceInstance {
                            target: ObjectTexture::SpriteAtlasEdit(1, TerrainPiece::Shadow),
                            render_z: RenderZPolicy::ReadOnly,
                            instance: overlay(105.0),
                        },
                    ],
                );
                constrain_tesla_body_anims(&sim, &frame, &buildings, &mut anims);
                let objects = anims.into_owned();
                assert_eq!(objects[0].parent.id, anim_id);
                let pieces = &objects[0].pieces;
                let corrected = building_name == "TESLA" && name != "CUSTOM";
                assert_eq!(
                    pieces[0].instance.z_adjust,
                    if corrected { -59.0 } else { -92.0 }
                );
                assert_eq!(
                    pieces[1].instance.z_adjust, -92.0,
                    "shadow must stay unchanged"
                );
                assert_eq!(pieces[1].instance.zshape_origin, [0.0; 2]);
                let mut empty = PlannedObjects::default();
                constrain_tesla_body_anims(&sim, &frame, &buildings, &mut empty);
                assert!(empty.is_empty());
            }
        }
    }

    #[test]
    fn unsupported_body_or_anim_depth_modes_are_not_rewritten() {
        let mut absent_shape = body();
        absent_shape.z_gradient = pack_building_z_gradient(false, true);
        let mut raw_body = body();
        raw_body.z_gradient |= Z_GRADIENT_RAW_FRAME_FLAG;
        for parent in [absent_shape, raw_body] {
            let mut anim = overlay(104.0);
            inherit_body_depth(&parent, &mut anim);
            assert_eq!(anim.z_adjust, -92.0);
            assert_eq!(anim.zshape_origin, [0.0; 2]);
        }
        for mode in [
            pack_z_gradient(ZGradient::Flat, false),
            Z_GRADIENT_RAW_FRAME_FLAG | 2,
        ] {
            let mut anim = overlay(104.0);
            anim.z_gradient = mode;
            inherit_body_depth(&body(), &mut anim);
            assert_eq!(anim.z_adjust, -92.0);
            assert_eq!(anim.z_gradient, mode);
        }
    }
}
