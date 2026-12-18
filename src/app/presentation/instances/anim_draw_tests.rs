//! Synthetic presentation inputs exercise the shared ordinary pass builder.
//! Expected geometry follows the cited DrawIt instructions; these tests are
//! not a captured native-pixel corpus.

use super::*;
use crate::render::palette_light::PaletteLight;
use crate::render::sprite_atlas::ShpPaletteContext;
use crate::rules::{art_data::ArtRegistry, house_colors::HouseColorIndex, ini_parser::IniFile};
use std::collections::HashMap;

/// The pieces one Anim's draw makes ([`anim_draw_pieces`]).
fn drawn_pieces(atlas: &SpriteAtlas, input: AnimDrawInput<'_>) -> Vec<ObjectPieceInstance> {
    let mut pieces = Vec::new();
    anim_draw_pieces(atlas, input, &mut pieces);
    pieces
}

fn fixture(keys: &str) -> (SpriteAtlas, ShpSpriteKey, AnimTypeRuntimeConfig) {
    // Native-style INI lookup retains the first duplicate key, so each
    // control must author a single Shadow value rather than append an override.
    let shadow = if keys.contains("Shadow=") {
        ""
    } else {
        "Shadow=yes\n"
    };
    let mut art = ArtRegistry::from_ini(&IniFile::from_str(&format!(
        "[ANIM]\n{shadow}YDrawOffset=7\nEnd=2\n{keys}"
    )));
    art.bind_anim_frame_count_for_test("ANIM", 11);
    let config = art.anim_runtime_config("ANIM").unwrap().clone();
    let key = ShpSpriteKey {
        type_id: "ANIM".into(),
        palette_context: ShpPaletteContext::AnimScheme,
        facing: 0,
        frame: 1,
        house_color: HouseColorIndex(2),
    };
    let entry = |page, offset_x, offset_y| ShpSpriteEntry {
        custom_palette: false,
        page,
        offset_x,
        offset_y,
        pixel_size: [8.0, 6.0],
        uv_origin: [f32::from(page) / 4.0, 0.25],
        uv_size: [0.1, 0.2],
        canvas_rect: [0.0, 0.0, 24.0, 24.0],
        extended: true,
        source_palette: u32::from(page) + 4,
    };
    let mut shadow_key = key.clone();
    shadow_key.frame = 6;
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (key.clone(), entry(1, 3.0, 11.0)),
        (shadow_key, entry(2, -5.0, 19.0)),
    ]));
    (atlas, key, config)
}

fn input<'a>(
    atlas: &'a SpriteAtlas,
    key: &'a ShpSpriteKey,
    config: &'a AnimTypeRuntimeConfig,
) -> AnimDrawInput<'a> {
    let entry = atlas.get(key).unwrap();
    AnimDrawInput {
        key,
        entry: Some(entry),
        point: [100.0, 200.0],
        config: Some(config),
        flags: 0x1604,
        lift_px: 9,
        axis: DepthAxis {
            origin_y: 0.0,
            world_height: 10000.0,
        },
        viewport: [-10000.0, -10000.0, 20000.0, 20000.0],
        legacy_policy: RenderZPolicy::ReadOnly,
        bounce_drop_px: None,
        extra_shadow: true,
        phobos: false,
        body: SpriteInstance {
            position: [100.0 + entry.offset_x, 200.0 + entry.offset_y],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            source_palette: entry.source_palette,
            depth: 0.5,
            alpha: 0.5,
            tint: [0.4, 0.7, 0.8],
            palette_light: PaletteLight::color_scheme([900, 800, 700], 600)
                .with_colour_word(0x1234),
            z_adjust: lifted_z_adjust(9, 17 + 7 - 2),
            z_gradient: pack_z_gradient(ZGradient::Vertical, false),
            ..Default::default()
        },
    }
}

#[test]
fn producer_flags_select_shadow_depth_independently_of_the_body() {
    let (atlas, key, config) = fixture("");
    for (flags, body_policy, shadow_policy) in [
        (0x600, RenderZPolicy::ReadOnly, RenderZPolicy::None),
        (0x1600, RenderZPolicy::ReadOnly, RenderZPolicy::ReadOnly),
    ] {
        let mut draw = input(&atlas, &key, &config);
        draw.flags = flags;
        let pieces = drawn_pieces(&atlas, draw);
        assert_eq!(pieces[0].render_z, body_policy);
        assert_eq!(pieces[1].render_z, shadow_policy);
        assert_eq!(pieces[0].instance.palette_light.colour_word(), 0x1234);
    }
}

#[test]
fn flat_has_one_flat_body_with_its_separate_minus_three_term() {
    let (atlas, key, config) = fixture("Flat=yes\n");
    let pieces = drawn_pieces(&atlas, input(&atlas, &key, &config));
    assert_eq!(pieces.len(), 1);
    assert_eq!(
        pieces[0].instance.z_gradient,
        pack_z_gradient(ZGradient::Flat, false)
    );
    assert_eq!(pieces[0].instance.z_adjust, 12.0);
}

/// Tiled423636 precedes Flat and Shadow=. Frame 0 is 10 tall, so the rows
/// climb by 10 from 5 above the point, and the Z terms fall by 15 from 48
/// below the ordinary body's. The view's top is row 170: row 165 is the last.
#[test]
fn the_tiled_column_rises_by_frame_zero_through_anim_pal_until_a_row_leaves_the_view() {
    let (source, key, config) = fixture("Tiled=yes\nFlat=yes\n");
    let tile = ShpSpriteEntry {
        custom_palette: false,
        page: 3,
        source_palette: 9,
        ..*source.get(&key).unwrap()
    };
    let frame_zero = ShpSpriteEntry {
        custom_palette: false,
        pixel_size: [8.0, 10.0],
        ..tile
    };
    let column = |frame_zero: Option<ShpSpriteEntry>| {
        let mut entries = HashMap::from([
            (key.clone(), *source.get(&key).unwrap()),
            (crate::render::sprite_atlas::tiled_anim_key("ANIM", 1), tile),
        ]);
        if let Some(entry) = frame_zero {
            entries.insert(
                crate::render::sprite_atlas::tiled_anim_key("ANIM", 0),
                entry,
            );
        }
        SpriteAtlas::from_test_entries(entries)
    };
    let atlas = column(Some(frame_zero));
    let mut draw = input(&atlas, &key, &config);
    draw.viewport[1] = 170.0;
    draw.bounce_drop_px = Some(-4);
    let pieces = drawn_pieces(&atlas, draw);
    assert_eq!(
        pieces[0].target,
        ObjectTexture::SpriteAtlasEdit(3, TerrainPiece::Shadow),
        "the ground shadow comes first, from the column's frame"
    );
    assert_eq!(pieces[0].instance.position, [103.0, 207.0]);
    let tiles = &pieces[1..];
    assert_eq!(
        tiles
            .iter()
            .map(|tile| (tile.instance.position, tile.instance.z_adjust))
            .collect::<Vec<_>>(),
        [
            ([103.0, 206.0], -35.0),
            ([103.0, 196.0], -50.0),
            ([103.0, 186.0], -65.0),
            ([103.0, 176.0], -80.0),
        ]
    );
    for tile in tiles {
        assert_eq!(tile.target, ObjectTexture::ShpPage(3));
        assert_eq!(tile.render_z, RenderZPolicy::ReadOnly);
        assert_eq!(tile.instance.source_palette, 9);
        assert_eq!(
            tile.instance.palette_light,
            PaletteLight::plain(53, 600).with_colour_word(0x1234),
            "ANIM.PAL at the shared intensity and colour word"
        );
        assert_eq!((tile.instance.alpha, tile.instance.tint), (1.0, [1.0; 3]));
        assert_eq!(
            tile.instance.draw_state,
            DrawState::from_native_selector(0, 4)
        );
        assert_eq!(
            tile.instance.z_gradient,
            pack_z_gradient(ZGradient::Vertical, false)
        );
    }

    // An empty frame 0 would hang gamemd; VERA draws the first tile alone.
    let atlas = column(None);
    let pieces = drawn_pieces(&atlas, input(&atlas, &key, &config));
    assert_eq!(pieces.len(), 1);
    assert_eq!(pieces[0].instance.position, [103.0, 211.0]);
    assert_eq!(pieces[0].instance.z_adjust, -35.0);
}

#[test]
fn tiled_custom_palette_frame_still_uses_a_53_row_temperate_light() {
    // Phobos AnimTypeExt constructs CustomPalette in PaletteMode::Temperate
    // (Ext/AnimType/Body.h:88), whose CreateConvert makes a 53-row Convert
    // (Utilities/Constructs.cpp:104-108), the same row count as stock
    // ANIM.PAL. The atlas entry's custom-palette marker must not shrink it.
    let (source, key, config) = fixture("Tiled=yes\nFlat=yes\n");
    let base = *source.get(&key).unwrap();
    let custom = ShpSpriteEntry {
        custom_palette: true,
        page: 3,
        ..base
    };
    let frame_zero = ShpSpriteEntry {
        pixel_size: [8.0, 10.0],
        ..custom
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (key.clone(), base),
        (
            crate::render::sprite_atlas::tiled_anim_key("ANIM", 1),
            custom,
        ),
        (
            crate::render::sprite_atlas::tiled_anim_key("ANIM", 0),
            frame_zero,
        ),
    ]));
    let pieces = drawn_pieces(&atlas, input(&atlas, &key, &config));
    let tiles: Vec<_> = pieces
        .iter()
        .filter(|piece| piece.target == ObjectTexture::ShpPage(3))
        .collect();
    assert!(!tiles.is_empty());
    for tile in tiles {
        assert_eq!(
            tile.instance.palette_light,
            PaletteLight::plain(53, 600).with_colour_word(0x1234),
            "Phobos Tiled CustomPalette uses a 53-row Temperate light"
        );
    }
}

#[test]
fn has_bounce_draws_the_body_frame_as_a_z_read_ground_shadow_before_the_body() {
    let (atlas, key, config) = fixture("Bouncer=yes\n");
    let mut draw = input(&atlas, &key, &config);
    // Producer flags 600: the Shadow= pass keeps them and never tests Z,
    // while 4233D2's own 2601 always reads it.
    draw.flags = 0x600;
    draw.bounce_drop_px = Some(37);
    let pieces = drawn_pieces(&atlas, draw);
    assert_eq!(pieces.len(), 3);
    let [ground, body, shadow] = [&pieces[0], &pieces[1], &pieces[2]];
    assert_eq!(
        ground.target,
        ObjectTexture::SpriteAtlasEdit(1, TerrainPiece::Shadow),
        "the body frame's own page is the stencil"
    );
    assert_eq!(ground.render_z, RenderZPolicy::ReadOnly);
    assert_eq!(
        ground.instance.position,
        [103.0, 248.0],
        "point + AdjustForZ(GetHeight), then the body frame's offset"
    );
    assert_eq!(ground.instance.size, body.instance.size);
    assert_eq!(ground.instance.uv_origin, body.instance.uv_origin);
    assert_eq!(ground.instance.uv_size, body.instance.uv_size);
    assert_eq!(ground.instance.source_palette, 5);
    assert_eq!(
        ground.instance.z_adjust, -2.0,
        "YDrawOffset 7 - AdjustForZ(GetCoordZ) 9"
    );
    assert_eq!(
        ground.instance.z_gradient,
        pack_z_gradient(ZGradient::Flat, false)
    );
    assert_eq!(ground.instance.draw_state.native_selector_bits(), 1);
    assert_eq!(ground.instance.palette_light.brightness(), 1000);
    assert_eq!(ground.instance.palette_light.colour_word(), 0);
    assert_eq!(ground.instance.alpha, 1.0);
    assert_eq!(body.target, ObjectTexture::ShpPage(1));
    assert_eq!(body.instance.position, [103.0, 211.0]);
    assert_eq!(body.instance.z_adjust, 13.0);
    assert_eq!(
        shadow.target,
        ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow)
    );
    assert_eq!(shadow.render_z, RenderZPolicy::None);

    // Phobos `ExtraShadow=no` suppresses that HasBounce ground shadow only;
    // the ordinary Shadow= pass still draws.
    let mut hidden = input(&atlas, &key, &config);
    hidden.flags = 0x600;
    hidden.bounce_drop_px = Some(37);
    hidden.extra_shadow = false;
    let pieces = drawn_pieces(&atlas, hidden);
    assert_eq!(pieces.len(), 2);
    assert_eq!(pieces[0].target, ObjectTexture::ShpPage(1));
    assert_eq!(
        pieces[1].target,
        ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow)
    );
}

#[test]
fn the_ground_shadow_needs_a_drawn_body_frame() {
    // A zero-sized body frame has no entry: the same frame draws no shadow,
    // while the later Shadow= pass keeps its own frame.
    let (source, key, config) = fixture("Bouncer=yes\n");
    let mut shadow_key = key.clone();
    shadow_key.frame = 6;
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        shadow_key.clone(),
        *source.get(&shadow_key).unwrap(),
    )]));
    let mut draw = input(&source, &key, &config);
    draw.entry = atlas.get(&key);
    draw.bounce_drop_px = Some(37);
    let pieces = drawn_pieces(&atlas, draw);
    assert_eq!(pieces.len(), 1);
    assert_eq!(
        pieces[0].target,
        ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow)
    );
}

#[test]
fn a_visible_shadow_is_not_culled_by_its_offscreen_body_crop() {
    let (atlas, key, config) = fixture("");
    let mut draw = input(&atlas, &key, &config);
    let mut offscreen_entry = *draw.entry.unwrap();
    offscreen_entry.offset_x = 1000.0;
    offscreen_entry.offset_y = 1000.0;
    draw.entry = Some(&offscreen_entry);
    draw.point = [0.0, 0.0];
    draw.viewport = [0.0, 0.0, 16.0, 16.0];
    let pieces = drawn_pieces(&atlas, draw);
    assert_eq!(pieces.len(), 1);
    assert_eq!(
        pieces[0].target,
        ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow)
    );
    assert_eq!(pieces[0].instance.position, [-5.0, 12.0]);
}

#[test]
fn empty_body_bounds_still_draw_the_companion_shadow_at_the_resolved_point() {
    let (source, key, config) = fixture("");
    let mut shadow_key = key.clone();
    shadow_key.frame = 6;
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        shadow_key.clone(),
        *source.get(&shadow_key).unwrap(),
    )]));
    let mut draw = input(&source, &key, &config);
    draw.entry = atlas.get(&key);
    assert!(
        draw.entry.is_none(),
        "zero-sized SHP frames have no atlas entry"
    );
    // The shadow uses the explicit draw point, without deriving it from any
    // body rectangle. Native DrawIt continues after an empty CC_Draw_Shape.
    draw.body.position = [f32::NAN; 2];
    let pieces = drawn_pieces(&atlas, draw);
    assert_eq!(pieces.len(), 1);
    assert_eq!(
        pieces[0].target,
        ObjectTexture::SpriteAtlasEdit(2, TerrainPiece::Shadow)
    );
    assert_eq!(pieces[0].instance.position, [95.0, 212.0]);
    assert_eq!(pieces[0].instance.z_adjust, -11.0);
}

fn tiled_fixture(keys: &str) -> (SpriteAtlas, ShpSpriteKey, AnimTypeRuntimeConfig) {
    let (source, key, config) = fixture(&format!("Tiled=yes\n{keys}"));
    let tile = ShpSpriteEntry {
        custom_palette: false,
        page: 3,
        source_palette: 9,
        ..*source.get(&key).unwrap()
    };
    let frame_zero = ShpSpriteEntry {
        custom_palette: false,
        pixel_size: [8.0, 10.0],
        ..tile
    };
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([
        (key.clone(), *source.get(&key).unwrap()),
        (
            crate::render::sprite_atlas::tiled_anim_key("ANIM", 0),
            frame_zero,
        ),
        (crate::render::sprite_atlas::tiled_anim_key("ANIM", 1), tile),
    ]));
    (atlas, key, config)
}

#[test]
fn phobos_tiled_interval_and_align_to_center_change_the_column_geometry() {
    let (atlas, key, config) = tiled_fixture("Tiled.Interval=30\nTiled.AlignToCenter=yes\n");
    let mut draw = input(&atlas, &key, &config);
    draw.phobos = true;
    draw.viewport[1] = 170.0;
    let pieces = drawn_pieces(&atlas, draw);
    let tiles = &pieces[..];
    assert_eq!(
        tiles
            .iter()
            .map(|tile| (tile.instance.position, tile.instance.z_adjust))
            .collect::<Vec<_>>(),
        [
            ([103.0, 211.0], -35.0),
            ([103.0, 181.0], -65.0),
            ([103.0, 151.0], -95.0),
        ],
        "AlignToCenter removes the first-row half-height and Z step becomes the interval"
    );

    // Zero and negative intervals keep frame 0's stored height; Phobos off
    // ignores both keys even when the ART type declares them.
    for (interval, phobos, align) in [
        (0, true, true),
        (-30, true, true),
        (30, false, true),
        (30, true, false),
    ] {
        let keys = format!(
            "Tiled.Interval={interval}\nTiled.AlignToCenter={}\n",
            if align { "yes" } else { "no" }
        );
        let (atlas, key, config) = tiled_fixture(&keys);
        let mut draw = input(&atlas, &key, &config);
        draw.phobos = phobos;
        draw.viewport[1] = 170.0;
        let pieces = drawn_pieces(&atlas, draw);
        let tiles = &pieces[..];
        let expected: &[(f32, f32)] = match (phobos, interval > 0, align) {
            (true, true, false) => &[(196.0, -35.0), (166.0, -80.0)],
            (true, true, true) => &[(211.0, -35.0), (181.0, -65.0), (151.0, -95.0)],
            (true, false, true) => &[
                (211.0, -35.0),
                (201.0, -45.0),
                (191.0, -55.0),
                (181.0, -65.0),
                (171.0, -75.0),
            ],
            _ => &[
                (206.0, -35.0),
                (196.0, -50.0),
                (186.0, -65.0),
                (176.0, -80.0),
            ],
        };
        assert_eq!(
            tiles
                .iter()
                .map(|tile| (tile.instance.position[1], tile.instance.z_adjust))
                .collect::<Vec<_>>(),
            expected,
            "interval={interval}, phobos={phobos}, align={align}"
        );
    }
}
