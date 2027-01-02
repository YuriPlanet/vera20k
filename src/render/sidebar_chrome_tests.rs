//! Focused tests for sidebar chrome asset authority and retail provenance.

use std::path::PathBuf;

use super::{
    SidebarSideRoute, SidebarThemeRoute, build_gclock_cpu_atlas, resolve_sidebar_asset_in_order,
};
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::assets::mix_archive::MixArchive;
use crate::assets::mix_hash::mix_hash;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::render::sidebar_chrome::SidebarTheme;

fn retail_ra2_dir() -> PathBuf {
    std::env::var_os("RA2_DIR")
        .map(PathBuf::from)
        .or_else(|| {
            crate::test_fixture::game_config()
                .ok()
                .map(|config| config.paths.ra2_dir)
        })
        .expect("set RA2_DIR or provide VERA.INI for the ignored retail test")
}

fn test_mix(name: &str, body: &[u8]) -> MixArchive {
    let mut data = Vec::new();
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&(body.len() as u32).to_le_bytes());
    data.extend_from_slice(&mix_hash(name).to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&(body.len() as u32).to_le_bytes());
    data.extend_from_slice(body);
    MixArchive::from_bytes(data).expect("synthetic MIX")
}

#[test]
fn side_route_prefers_md_then_base_then_neutral() {
    let md = test_mix("piece.shp", b"md");
    let base = test_mix("piece.shp", b"base");
    let neutral = test_mix("piece.shp", b"neutral");
    let resolved = resolve_sidebar_asset_in_order(
        [
            ("sidec02md.mix", &md),
            ("sidec02.mix", &base),
            ("sidenc02.mix", &neutral),
        ],
        "piece.shp",
    )
    .expect("MD winner");
    assert_eq!(resolved.archive_name, "sidec02md.mix");
    assert_eq!(resolved.bytes, b"md");

    let unrelated_md = test_mix("other.shp", b"other");
    let resolved = resolve_sidebar_asset_in_order(
        [
            ("sidec02md.mix", &unrelated_md),
            ("sidec02.mix", &base),
            ("sidenc02.mix", &neutral),
        ],
        "piece.shp",
    )
    .expect("base fallback");
    assert_eq!(resolved.archive_name, "sidec02.mix");
    assert_eq!(resolved.bytes, b"base");

    let unrelated_base = test_mix("other.shp", b"other");
    let resolved = resolve_sidebar_asset_in_order(
        [
            ("sidec02md.mix", &unrelated_md),
            ("sidec02.mix", &unrelated_base),
            ("sidenc02.mix", &neutral),
        ],
        "piece.shp",
    )
    .expect("neutral fallback");
    assert_eq!(resolved.archive_name, "sidenc02.mix");
    assert_eq!(resolved.bytes, b"neutral");
}

#[test]
fn non_ares_clock_uses_valid_mod_art_ahead_of_the_named_side() {
    use crate::assets::asset_manager::test_support::{
        TestDirectory, audio_test_install, make_new_format_mix_bytes,
    };

    let install = audio_test_install("sidebar-clock-stock");
    let addon = TestDirectory::new("sidebar-clock-mod");
    let mut shape = [0u8; 33];
    for offset in [2, 4, 6, 12, 14] {
        shape[offset] = 1;
    }
    shape[28] = 32;
    shape[32] = 1;
    let side = make_new_format_mix_bytes("GCLOCK2.SHP", &shape);
    install.write_mix("ra2.mix", "sidec01.mix", &side);
    shape[32] = 2;
    addon.write_mix("expandmd01.mix", "GCLOCK2.SHP", &shape);
    std::fs::write(addon.path().join("GCLOCK2.SHP"), b"bad loose SHP").unwrap();

    let assets = AssetManager::with_mod(
        install.path(),
        Some(addon.path()),
        MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let route = SidebarSideRoute::for_theme(&assets, SidebarTheme::Allied);
    let palette = Palette::from_bytes(&[0; 768]).unwrap();
    let clock = build_gclock_cpu_atlas(route, "GCLOCK2.SHP", &palette).unwrap();
    assert_eq!(clock.source_archive, "expandmd01.mix");
    assert_eq!(clock.indices, [2]);
}

#[test]
#[ignore = "requires the configured stock retail RA2/YR install"]
fn retail_in_game_shell_art_preserves_side_route_and_frame_transparency() {
    let assets = AssetManager::new(&retail_ra2_dir(), MediaArchiveMode::STOCK_DIGITAL)
        .expect("load retail asset stack");
    // Independent stock MIX/SHP reads: both SIDE2B canvases are 168x50;
    // SIDEBTTN has three 125x25 frames, with 28 skipped pixels per Allied
    // frame and none per Soviet frame. Yuri shares the Soviet generic art
    // and SIDEBAR.PAL, not the RADARYURI.PAL used by its radar.
    for (theme, archive, skipped_pixels) in [
        (SidebarTheme::Allied, "sidec01.mix", 28),
        (SidebarTheme::Soviet, "sidec02.mix", 0),
        (SidebarTheme::Yuri, "sidec02.mix", 0),
    ] {
        let route = SidebarSideRoute::for_theme(&assets, theme);
        for name in ["SIDE2B.SHP", "SIDEBTTN.SHP", "SIDEBAR.PAL"] {
            assert_eq!(route.resolve(name).expect(name).archive_name, archive);
        }
        let palette = super::decode_sidebar_palette(route.resolve("SIDEBAR.PAL").unwrap().bytes)
            .expect("native sidebar palette");
        let art = super::in_game_shell::load(route, &palette);
        let tile = art.panel_tile.as_ref().expect("SIDE2B frame zero");
        assert_eq!((tile.width, tile.height), (168, 50));
        assert!(
            tile.rgba
                .as_chunks::<4>()
                .0
                .iter()
                .all(|pixel| pixel[3] == 255)
        );
        for button in &art.buttons {
            let button = button.as_ref().expect("SIDEBTTN frame");
            assert_eq!((button.width, button.height), (125, 25));
            assert_eq!(
                button
                    .rgba
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|pixel| pixel[3] == 0)
                    .count(),
                skipped_pixels,
            );
        }
        for states in art.buttons.windows(2) {
            assert_ne!(
                states[0].as_ref().unwrap().rgba,
                states[1].as_ref().unwrap().rgba
            );
        }
    }
}

#[test]
fn original_n1_tables_drive_sidebar_palette_and_skip_alpha() {
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Packet {
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        raw: Vec<u8>,
        rgb: Vec<u8>,
        words: Vec<u16>,
    }
    let packet: Packet = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/palette.json",
    ))
    .unwrap();
    for c in packet.cases {
        let p = super::decode_sidebar_palette(&c.raw).unwrap();
        assert_eq!(p.colors().len(), c.words.len());
        for (i, color) in p.colors().iter().enumerate() {
            let native = c.words[i];
            let actual = ((u16::from(color.r) >> 3) << 11)
                | ((u16::from(color.g) >> 2) << 5)
                | (u16::from(color.b) >> 3);
            assert_eq!(actual, native, "palette index{i}");
            assert_eq!(color.a, 255, "index-zero suppression belongs to SHP");
            assert_eq!(
                crate::render::palette_light::PaletteLight::plain(1, 1000).rgb565(
                    c.rgb[i * 3..i * 3 + 3].try_into().unwrap(),
                    i as u8,
                    127
                ),
                native
            );
        }
    }
}

/// LoadSHPs 0x006A5AB7..0x006A5BDB finds the observer strip's pictures
/// outside the side archives (retail LOCALMD.MIX), with their palettes.
#[test]
#[ignore = "requires the configured stock retail RA2/YR install"]
fn retail_observer_art_finds_every_background_and_flag() {
    let assets = AssetManager::new(&retail_ra2_dir(), MediaArchiveMode::STOCK_DIGITAL)
        .expect("load retail asset stack");
    let mix = assets.archive("sidec01.mix").expect("sidec01.mix");
    let art = super::observer_art::load(SidebarThemeRoute {
        assets: &assets,
        mix,
        mix_name: "sidec01.mix",
        ares: false,
    });
    for side in 0..3 {
        assert!(art.background(side).is_some(), "side {side}");
    }
    for country in (-3..=9).filter(|&country| country != -1) {
        assert!(art.flag(country).is_some(), "flag {country}");
    }
    assert!(art.flag(-1).is_none());
}

#[test]
#[ignore = "requires the configured stock retail RA2/YR install"]
fn retail_modal_backgrounds_use_ui_palette_for_every_theme_and_size() {
    let mut assets = AssetManager::new(&retail_ra2_dir(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    // The stock pass runs first, before any Side MIX group is registered.
    for ares in [false, true] {
        for (theme, mix_index, archive_name, names, palette_name, old_palette_name) in [
            (
                SidebarTheme::Allied,
                1,
                "sidec01.mix",
                ("BKGDLG.SHP", "BKGDMD.SHP", "BKGDSM.SHP"),
                "UIBKGD.PAL",
                "SIDEBAR.PAL",
            ),
            (
                SidebarTheme::Soviet,
                2,
                "sidec02.mix",
                ("BKGDLG.SHP", "BKGDMD.SHP", "BKGDSM.SHP"),
                "UIBKGD.PAL",
                "SIDEBAR.PAL",
            ),
            (
                SidebarTheme::Yuri,
                2,
                "sidec02md.mix",
                ("BKGDLGY.SHP", "BKGDMDY.SHP", "BKGDSMY.SHP"),
                "UIBKGDY.PAL",
                "RADARYURI.PAL",
            ),
        ] {
            // When Ares plays in the game (`RuleSet::ares`), sidebar palettes
            // resolve through the Side MIX group that scenario start registers
            // (534FA0); install it as play does.
            if ares {
                assert!(assets.activate_sidebar_archives(mix_index).unwrap());
            }
            let archive = assets.archive(archive_name).unwrap();
            let (entries, _, identity) = super::in_game_shell::load_backgrounds(
                SidebarThemeRoute {
                    assets: &assets,
                    mix: archive,
                    mix_name: archive_name,
                    ares,
                },
                names,
                super::SidebarArtNames::for_yuri(theme == SidebarTheme::Yuri).background_palette,
            )
            .unwrap();
            assert_eq!(identity.logical_name, palette_name);
            let (raw_palette, palette_source) = if ares {
                let resolved = assets.resolve_ref(palette_name).unwrap();
                (resolved.bytes, resolved.source_archive)
            } else {
                (archive.get_by_name(palette_name).unwrap(), archive_name)
            };
            assert_eq!(identity.source_archive.as_deref(), Some(palette_source));
            let old_palette =
                super::decode_sidebar_palette(archive.get_by_name(old_palette_name).unwrap())
                    .unwrap();
            for (name, entry) in [names.0, names.1, names.2].into_iter().zip(entries) {
                let entry = entry.unwrap();
                let shp = ShpFile::from_bytes(archive.get_by_name(name).unwrap()).unwrap();
                let frame = &shp.frames[0];
                assert_eq!((frame.frame_x, frame.frame_y), (0, 0));
                assert_eq!(
                    (frame.frame_width, frame.frame_height),
                    (shp.width, shp.height)
                );
                assert_eq!(entry.rgba.len(), frame.pixels.len() * 4);
                // Compare every production pixel to the retail palette triplet's
                // original72ADE0 six-bit expansion and N=1 RGB565 store. The shared
                // converter arithmetic also has native palette.json coverage above.
                for (&index, rgba) in frame.pixels.iter().zip(entry.rgba.as_chunks::<4>().0) {
                    assert_eq!(rgba[3], if index == 0 { 0 } else { 255 });
                    if index == 0 {
                        continue;
                    }
                    let p = &raw_palette[index as usize * 3..][..3];
                    let expected = ((u16::from(p[0]) >> 1) << 11)
                        | (u16::from(p[1]) << 5)
                        | (u16::from(p[2]) >> 1);
                    let actual = ((u16::from(rgba[0]) >> 3) << 11)
                        | ((u16::from(rgba[1]) >> 2) << 5)
                        | (u16::from(rgba[2]) >> 3);
                    assert_eq!(actual, expected, "{archive_name}/{name}, index{index}");
                }
                let old = super::render_shp(&shp, &old_palette, 0).unwrap();
                assert_ne!(
                    entry.rgba, old.rgba,
                    "{archive_name}/{name}: old radar palette must differ"
                );
            }
        }
    }
}

/// The housing's GPU replay of each history, read back.
#[test]
#[ignore = "requires the configured original stock retail archives and a wgpu adapter"]
fn retail_radar_histories_match_original_4912b0_stores() {
    use crate::util::sha256::sha256_hex;
    use serde::Deserialize;
    #[derive(Deserialize)]
    struct Packet {
        cases: Vec<Case>,
    }
    #[derive(Deserialize)]
    struct Case {
        archive: String,
        name: String,
        palette: String,
        source_sha256: String,
        decoded_frame_sha256: Vec<String>,
        zero_counts: Vec<usize>,
        sequences: Vec<Sequence>,
    }
    #[derive(Deserialize)]
    struct Sequence {
        name: String,
        frames: Vec<usize>,
        output_rgb565_sha256: Vec<String>,
    }
    let packet: Packet = serde_json::from_str(crate::test_fixture::text(
        "tools/sidebar_oracle/radar_surface.json",
    ))
    .unwrap();
    let assets = AssetManager::new(&retail_ra2_dir(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    let gpu = crate::render::terrain_draw_gpu_tests::Gpu::new();
    let batch = crate::render::batch::BatchRenderer::new_with_device(
        &gpu.device,
        &gpu.queue,
        wgpu::TextureFormat::Rgba8UnormSrgb,
    );
    for c in packet.cases {
        let archive = assets.archive(&c.archive).unwrap();
        let raw = archive.get_by_name(&c.name).unwrap();
        assert_eq!(sha256_hex(raw), c.source_sha256);
        let shp = ShpFile::from_bytes(raw).unwrap();
        let palette =
            super::decode_sidebar_palette(archive.get_by_name(&c.palette).unwrap()).unwrap();
        let frames: Vec<_> = (0..shp.frames.len())
            .map(|i| super::render_shp(&shp, &palette, i).unwrap().rgba)
            .collect();
        for (i, f) in shp.frames.iter().enumerate() {
            assert_eq!(sha256_hex(&f.pixels), c.decoded_frame_sha256[i]);
            assert_eq!(
                f.pixels.iter().filter(|&&p| p == 0).count(),
                c.zero_counts[i]
            );
            assert_eq!(
                frames[i]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] == 0)
                    .count(),
                c.zero_counts[i]
            );
        }
        assert!(
            c.zero_counts[12..].iter().all(|&n| n == 0),
            "closing overwrites minimap before first zero frame"
        );
        for seq in c.sequences {
            let mut radar = crate::render::radar::anim::RadarAnimState::new(
                &gpu.device,
                &gpu.queue,
                &batch,
                frames.clone(),
                168,
                110,
            )
            .unwrap();
            for (step, (&frame, expected)) in
                seq.frames.iter().zip(&seq.output_rgb565_sha256).enumerate()
            {
                if step == 0 {
                    assert_eq!(frame, 0);
                } else {
                    let previous = seq.frames[step - 1];
                    assert_eq!(
                        frame.abs_diff(previous),
                        1,
                        "one native draw per history step"
                    );
                    let _ = radar.set_has_radar(frame > previous);
                    radar.tick(1, (step as u64 - 1) * 64);
                }
                let mut encoder = gpu.device.create_command_encoder(&Default::default());
                radar.encode_paints(&gpu.device, &gpu.queue, &batch, &mut encoder);
                let read = gpu.read(&mut encoder, radar.texture().view.texture());
                let shown = gpu.finish(encoder, &[read], [168, 110]).remove(0);
                let bytes: Vec<u8> = shown
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .flat_map(|p| {
                        (((u16::from(p[0]) >> 3) << 11)
                            | ((u16::from(p[1]) >> 2) << 5)
                            | (u16::from(p[2]) >> 3))
                            .to_le_bytes()
                    })
                    .collect();
                assert_eq!(
                    sha256_hex(&bytes),
                    *expected,
                    "{} {} frame{}",
                    c.archive,
                    seq.name,
                    frame
                );
            }
        }
    }
}

#[test]
fn fourth_side_gets_its_sidebar_without_ares() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::RulesLayerStack;
    use crate::rules::ruleset::RuleSet;
    let ini = IniFile::from_str("[Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n");
    let processed = RulesLayerStack::new(ini).process().unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    assert!(!rules.ares());
    assert_eq!(super::ares_sidebar_config(&rules, 3), Some((1, false)));
    assert_eq!(super::ares_sidebar_config(&rules, 0), None);
}

/// One Ares key in a map turns Ares on without `ares.mix`, so no side's sidebar
/// data is read. The first three sides draw the stock sidebar; asking for MIX
/// index 0 instead failed the match load.
#[test]
fn a_map_key_alone_keeps_the_stock_sidebar() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;
    let mut layers = RulesLayerStack::new(IniFile::from_str(
        "[Sides]\nGDI=x\nNod=x\nThirdSide=x\nCivilian=x\nMutant=x\n\
         [VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n",
    ));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[GUN]\nProjectileRange=8\n"),
    );
    let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
    assert!(rules.ares());
    for side in 0..3 {
        assert_eq!(super::ares_sidebar_config(&rules, side), None, "{side}");
    }
    for side in 3..5 {
        assert_eq!(
            super::ares_sidebar_config(&rules, side),
            Some((1, false)),
            "{side}"
        );
    }
}

/// Only the side's own MIX group holds the beacons' pictures. The stock sidebar,
/// which the first three sides keep when one Ares key turns Ares on, leaves the
/// group off the ordinary file search. A side whose own group lacks them
/// borrows no other side's.
#[test]
fn every_game_reads_beacon_files_from_its_sides_mix_group() {
    use crate::assets::asset_manager::test_support::audio_test_install;
    use crate::assets::mix_archive::test_support::make_new_format_mix_bytes;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::rules::ruleset::RuleSet;

    const FILES: [&str; 2] = ["PBEACON.SHP", "RDRBEACN.SHP"];
    let install = audio_test_install("beacon-side-files");
    let group = |side: &[u8]| make_new_format_mix_bytes(&FILES.map(|name| (name, side)));
    let (allied, soviet) = (group(b"Allied"), group(b"Soviet"));
    let fourth = make_new_format_mix_bytes(&[("OTHER.SHP", b"Fourth".as_slice())]);
    let groups = make_new_format_mix_bytes(&[
        ("sidec01.mix", allied.as_slice()),
        ("sidec02.mix", soviet.as_slice()),
        ("sidec04.mix", fourth.as_slice()),
    ]);
    std::fs::write(install.path().join("ra2.mix"), groups).unwrap();

    let stock = || {
        RulesLayerStack::new(IniFile::from_str(
            "[Sides]\nGDI=x\nNod=x\nThirdSide=x\nCivilian=x\nMutant=x\n\
             [VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n",
        ))
    };
    let mut one_key = stock();
    one_key.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[GUN]\nProjectileRange=8\n"),
    );
    let npatch = RulesLayerStack::new(IniFile::from_str(
        "[General]\nNPatch=yes\n[Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourthSide=x\n\
         [FourthSide]\nSidebar.MixFileIndex=4\n",
    ));
    let stock_sides: &[(i32, Option<&[u8]>)] = &[
        (0, Some(b"Allied")),
        (1, Some(b"Soviet")),
        (2, Some(b"Soviet")),
    ];
    // `ordinary`: whether the ordinary search has the files.
    for (game, layers, ares, ordinary, sides) in [
        ("stock", stock(), false, false, stock_sides),
        ("one Ares key", one_key, true, false, stock_sides),
        (
            "ares.mix",
            stock().with_ares_mix(true),
            true,
            true,
            stock_sides,
        ),
        ("NPatch alone", npatch, false, false, &[(3, None)][..]),
    ] {
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        assert_eq!(rules.ares(), ares, "{game}");
        for &(side, expected) in sides {
            let mut assets =
                AssetManager::new(install.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
            // The arm `build_sidebar_chrome_set` takes, without its pictures.
            let config = super::ares_sidebar_config(&rules, side);
            if let Some((mix_index, _)) = config {
                assert!(assets.activate_sidebar_archives(mix_index).unwrap());
            }
            let sidebar = super::SidebarChromeSet {
                atlases: Vec::new(),
                missing: Vec::new(),
                ares: config.is_some(),
                layouts: Default::default(),
                gdi_positions: [true, false, false],
            };
            for name in FILES {
                assert_eq!(
                    assets.get_ref(name).is_some(),
                    ordinary,
                    "{game}, side {side}: {name} in the ordinary search"
                );
                assert_eq!(
                    super::side_mix_file(&assets, side, Some(&sidebar), name),
                    expected,
                    "{game}, side {side}: {name}"
                );
            }
        }
    }
}

#[test]
fn chrome_shelves_stay_within_8192_when_vertical_strip_would_overflow() {
    // Representative mix of 157 sidebar chrome pieces (including large panels
    // and 31 synthesized 6-tab entries) whose 1-column sum exceeds 8192 px.
    let mut sizes = Vec::new();
    sizes.extend(std::iter::repeat_n((856, 96), 8));
    sizes.extend(std::iter::repeat_n((168, 420), 6));
    sizes.extend(std::iter::repeat_n((168, 84), 40));
    sizes.extend(std::iter::repeat_n((60, 48), 72));
    sizes.extend(std::iter::repeat_n((29, 24), 30));
    sizes.push((168, 420));
    let single_column_h: u32 = sizes.iter().map(|&(_, h)| h + super::CHROME_PADDING).sum();
    assert!(
        single_column_h > 8192,
        "fixture must overflow 1-column 8192"
    );

    let (shelf_cap, width, height) = super::plan_chrome_shelves(&sizes, 8192);
    assert_eq!(shelf_cap, 2048);
    assert!(width <= 2048, "width {width} exceeded 2048 shelf cap");
    assert!(height <= 8192, "height {height} exceeded 8192 GPU limit");

    let mut cursor = super::ChromeShelfCursor::new(shelf_cap);
    let mut rects = Vec::with_capacity(sizes.len());
    for &(w, h) in &sizes {
        let (x, y) = cursor.place(w, h);
        assert!(x + w <= width && y + h <= height);
        rects.push((x, y, w, h));
    }
    for i in 0..rects.len() {
        let (x1, y1, w1, h1) = rects[i];
        for &(x2, y2, w2, h2) in &rects[i + 1..] {
            let separated = x1 + w1 + super::CHROME_PADDING <= x2
                || x2 + w2 + super::CHROME_PADDING <= x1
                || y1 + h1 + super::CHROME_PADDING <= y2
                || y2 + h2 + super::CHROME_PADDING <= y1;
            assert!(separated, "rects overlapped or lacked padding");
        }
    }
}

#[test]
fn chrome_shelves_widen_to_max_dim_when_2048_shelf_overflows() {
    let sizes = vec![(512, 400); 48];
    let (shelf_cap, width, height) = super::plan_chrome_shelves(&sizes, 4096);
    assert_eq!(shelf_cap, 4096);
    assert!(width <= 4096);
    assert!(height <= 4096);
}

#[test]
fn blit_entry_at_writes_pixels_and_round_trips_uv_origin() {
    let left = super::RenderedChromeEntry {
        rgba: vec![
            10, 20, 30, 255, 40, 50, 60, 255, 70, 80, 90, 255, 100, 110, 120, 255,
        ],
        indices: vec![0; 4],
        width: 2,
        height: 2,
    };
    let right = super::RenderedChromeEntry {
        rgba: vec![201, 202, 203, 255, 204, 205, 206, 255],
        indices: vec![0; 2],
        width: 2,
        height: 1,
    };
    let (shelf_cap, atlas_w, atlas_h) = super::plan_chrome_shelves(&[(2, 2), (2, 1)], 8192);
    let mut rgba = vec![0u8; (atlas_w * atlas_h * 4) as usize];
    let mut cursor = super::ChromeShelfCursor::new(shelf_cap);
    let (lx, ly) = cursor.place(left.width, left.height);
    let (rx, ry) = cursor.place(right.width, right.height);
    assert_eq!((lx, ly), (0, 0));
    assert_eq!((rx, ry), (2 + super::CHROME_PADDING, 0));

    let e_left = super::blit_entry_at(&mut rgba, atlas_w, atlas_h, lx, ly, &left);
    let e_right = super::blit_entry_at(&mut rgba, atlas_w, atlas_h, rx, ry, &right);
    assert_eq!((e_left.uv_origin[0] * atlas_w as f32).round() as u32, lx);
    assert_eq!((e_left.uv_origin[1] * atlas_h as f32).round() as u32, ly);
    assert_eq!((e_right.uv_origin[0] * atlas_w as f32).round() as u32, rx);
    assert_eq!((e_right.uv_origin[1] * atlas_h as f32).round() as u32, ry);
    let right_off = ((ry * atlas_w + rx) * 4) as usize;
    assert_eq!(&rgba[right_off..right_off + 8], &right.rgba[..]);
}

/// A tab picture's colour wins over its grey frame and dark shadow, a hue on
/// a band edge (teal, 180°) included; a picture of greys has none.
#[test]
fn art_accent_takes_the_pictures_main_hue() {
    let picture = |pixels: &[([u8; 3], usize)]| -> Vec<u8> {
        pixels
            .iter()
            .flat_map(|&(rgb, n)| std::iter::repeat_n([rgb[0], rgb[1], rgb[2], 255], n))
            .flatten()
            .collect()
    };
    let teal = picture(&[
        ([30, 200, 200], 60),
        ([120, 124, 128], 400),
        ([20, 20, 24], 200),
    ]);
    let red = picture(&[([210, 40, 30], 30)]);
    let accent = super::art_accent([teal.as_slice(), red.as_slice()]).expect("a colour");
    assert!(
        accent[1] > 0.7 && accent[2] > 0.7 && accent[0] < 0.3,
        "{accent:?}"
    );
    let grey = picture(&[([120, 124, 128], 400), ([200, 200, 200], 100)]);
    assert_eq!(super::art_accent([grey.as_slice()]), None);
    let transparent = vec![0u8; 4 * 100];
    assert_eq!(super::art_accent([transparent.as_slice()]), None);
}

#[test]
fn six_tab_bay_geometry_tracks_stock_phobos_and_custom_layouts() {
    use crate::rules::ini_parser::IniFile;
    use crate::ui::match_layout::{MatchLayout, MatchLayoutFile};
    use crate::ui::sidebar::{SidebarChromeLayoutSpec, SidebarPart};

    // Stock GDI (Allied) and Nod (Soviet/Yuri) position tables, including
    // Repair/Sell button origins for upper-rim overlap patching.
    let gdi = super::six_tab_bay_geometry_full(MatchLayout::original(true), SidebarTheme::Allied)
        .expect("horizontal GDI tabs");
    assert_eq!((gdi.tab_x, gdi.tab_y, gdi.pitch), (26, 39, 29));
    assert_eq!(
        (gdi.repair_origin, gdi.sell_origin),
        (Some((20, 8)), Some((84, 8)))
    );

    let nod = super::six_tab_bay_geometry_full(MatchLayout::original(false), SidebarTheme::Soviet)
        .expect("horizontal Nod tabs");
    assert_eq!((nod.tab_x, nod.tab_y, nod.pitch), (20, 39, 32));
    assert_eq!(
        (nod.repair_origin, nod.sell_origin),
        (Some((33, 7)), Some((85, 7)))
    );

    // Cross-table position combinations must stay aligned with
    // `SidebarChromeLayoutSpec::for_theme_and_positions(...).six_tab_rects`
    // regardless of tab SHP width.
    for (theme, gdi_positions, tab_size) in [
        (SidebarTheme::Allied, false, [32.0, 28.0]),
        (SidebarTheme::Allied, true, [32.0, 28.0]),
        (SidebarTheme::Soviet, true, [28.0, 27.0]),
        (SidebarTheme::Soviet, false, [28.0, 27.0]),
        (SidebarTheme::Yuri, true, [29.0, 28.0]),
    ] {
        let layout = MatchLayout::original(gdi_positions);
        let geom = super::six_tab_bay_geometry_full(layout, theme)
            .expect("horizontal cross-table tabs");
        let spec = SidebarChromeLayoutSpec::for_theme_and_positions(theme, gdi_positions);
        let rects = spec.six_tab_rects(spec.place(SidebarPart::Tabs), Some(tab_size));
        assert_eq!(rects[0].x.round() as u32, geom.tab_x);
        assert_eq!(rects[0].y.round() as u32, geom.tab_y);
        let expected_bay_w = geom.pitch * 3 + tab_size[0] as u32;
        let actual_bay_w: u32 = rects.iter().map(|r| r.w.round() as u32).sum();
        assert_eq!(actual_bay_w, expected_bay_w);
    }

    // Custom horizontal `veraui.ini` tab bay coordinates (all four tabs on one
    // horizontal row with uniform pitch) are honoured verbatim and match `six_tab_rects`.
    let ini = IniFile::from_str(
        "[Layouts]\nDefault=Custom\n\
         [Custom.Tabs]\nX=12\nY=44\n\
         [Custom.Buildings]\nX=2\nY=1\n\
         [Custom.Defenses]\nX=32\nY=1\n\
         [Custom.Infantry]\nX=62\nY=1\n\
         [Custom.Vehicles]\nX=92\nY=1\n",
    );
    let layouts = MatchLayoutFile::from_ini(&ini);
    let custom = layouts.for_side(None, false).expect("custom layout");
    assert_eq!(
        super::six_tab_bay_geometry(custom, SidebarTheme::Soviet),
        Some((14, 45, 30)),
    );
    assert_eq!(
        super::six_tab_art_geometry(custom, MatchLayout::original(false), SidebarTheme::Soviet),
        super::six_tab_bay_geometry_full(custom, SidebarTheme::Soviet),
        "a layout that holds six tabs keeps its own bay"
    );
    let mut custom_spec = SidebarChromeLayoutSpec::for_theme(SidebarTheme::Soviet);
    custom.apply_to_sidebar(&mut custom_spec);
    let custom_rects = custom_spec.six_tab_rects(
        custom_spec.place(SidebarPart::Tabs),
        Some([30.0, 26.0]),
    );
    assert_eq!(custom_rects[0].x.round() as u32, 14);
    assert_eq!(custom_rects[0].y.round() as u32, 45);

    // Non-horizontal layouts (vertical, 2x2 grid, off-row 3rd/4th tab,
    // overlapping, reversed) disable 6-tab synthesis consistently with `has_horizontal_tabs`.
    for (name, body) in [
        (
            "vertical",
            "[Custom.Tabs]\nX=12\nY=44\n\
             [Custom.Buildings]\nX=0\nY=0\n\
             [Custom.Defenses]\nX=0\nY=30\n\
             [Custom.Infantry]\nX=0\nY=60\n\
             [Custom.Vehicles]\nX=0\nY=90\n",
        ),
        (
            "grid_2x2",
            "[Custom.Tabs]\nX=20\nY=39\n\
             [Custom.Buildings]\nX=0\nY=0\n\
             [Custom.Defenses]\nX=32\nY=0\n\
             [Custom.Infantry]\nX=0\nY=28\n\
             [Custom.Vehicles]\nX=32\nY=28\n",
        ),
        (
            "third_off_row",
            "[Custom.Tabs]\nX=20\nY=39\n\
             [Custom.Buildings]\nX=0\nY=0\n\
             [Custom.Defenses]\nX=32\nY=0\n\
             [Custom.Infantry]\nX=64\nY=3\n\
             [Custom.Vehicles]\nX=96\nY=0\n",
        ),
        (
            "overlapping_reversed",
            "[Custom.Tabs]\nX=20\nY=39\n\
             [Custom.Buildings]\nX=0\nY=0\n\
             [Custom.Defenses]\nX=32\nY=0\n\
             [Custom.Infantry]\nX=16\nY=0\n\
             [Custom.Vehicles]\nX=64\nY=0\n",
        ),
    ] {
        let ini_str = format!("[Layouts]\nDefault=Custom\n{body}");
        let bad_ini = IniFile::from_str(&ini_str);
        let bad_layouts = MatchLayoutFile::from_ini(&bad_ini);
        let bad_layout = bad_layouts.for_side(None, false).expect(name);
        let mut spec = SidebarChromeLayoutSpec::for_theme(SidebarTheme::Soviet);
        bad_layout.apply_to_sidebar(&mut spec);
        assert!(
            !spec.has_horizontal_tabs(),
            "{name}: spec.has_horizontal_tabs() must reject layout"
        );
        assert_eq!(
            super::six_tab_bay_geometry_full(bad_layout, SidebarTheme::Soviet),
            None,
            "{name}: six_tab_bay_geometry_full must return None"
        );
        // Its art still exists, for a match that plays under another layout:
        // by the side's own table, whichever theme its pictures are.
        for (gdi_positions, expected) in [(false, (20, 39, 32)), (true, (26, 39, 29))] {
            let original = MatchLayout::original(gdi_positions);
            for theme in [SidebarTheme::Allied, SidebarTheme::Soviet] {
                let art = super::six_tab_art_geometry(bad_layout, original, theme).expect(name);
                assert_eq!((art.tab_x, art.tab_y, art.pitch), expected, "{name}");
            }
        }
    }

    // Negative combined Tabs+Buildings coordinates fall back safely (never clamped to 0),
    // while cancelling negative offsets and zero origin stay aligned.
    for (name, body, expected) in [
        (
            "neg_tabs_x",
            "[Custom.Tabs]\nX=-4\nY=39\n\
             [Custom.Buildings]\nX=0\nY=0\n\
             [Custom.Defenses]\nX=32\nY=0\n\
             [Custom.Infantry]\nX=64\nY=0\n\
             [Custom.Vehicles]\nX=96\nY=0\n",
            None,
        ),
        (
            "neg_tabs_y",
            "[Custom.Tabs]\nX=20\nY=-2\n\
             [Custom.Buildings]\nX=0\nY=0\n\
             [Custom.Defenses]\nX=32\nY=0\n\
             [Custom.Infantry]\nX=64\nY=0\n\
             [Custom.Vehicles]\nX=96\nY=0\n",
            None,
        ),
        (
            "zero_origin",
            "[Custom.Tabs]\nX=0\nY=0\n\
             [Custom.Buildings]\nX=0\nY=0\n\
             [Custom.Defenses]\nX=32\nY=0\n\
             [Custom.Infantry]\nX=64\nY=0\n\
             [Custom.Vehicles]\nX=96\nY=0\n",
            Some((0u32, 0u32, 32u32)),
        ),
        (
            "cancelling_neg_tabs_x",
            "[Custom.Tabs]\nX=-4\nY=39\n\
             [Custom.Buildings]\nX=4\nY=0\n\
             [Custom.Defenses]\nX=36\nY=0\n\
             [Custom.Infantry]\nX=68\nY=0\n\
             [Custom.Vehicles]\nX=100\nY=0\n",
            Some((0, 39, 32)),
        ),
        (
            "cancelling_neg_bldg_x",
            "[Custom.Tabs]\nX=20\nY=39\n\
             [Custom.Buildings]\nX=-4\nY=0\n\
             [Custom.Defenses]\nX=28\nY=0\n\
             [Custom.Infantry]\nX=60\nY=0\n\
             [Custom.Vehicles]\nX=92\nY=0\n",
            Some((16, 39, 32)),
        ),
    ] {
        let ini_str = format!("[Layouts]\nDefault=Custom\n{body}");
        let test_ini = IniFile::from_str(&ini_str);
        let test_layouts = MatchLayoutFile::from_ini(&test_ini);
        let test_layout = test_layouts.for_side(None, false).expect(name);
        let mut spec = SidebarChromeLayoutSpec::for_theme(SidebarTheme::Soviet);
        test_layout.apply_to_sidebar(&mut spec);
        assert_eq!(
            spec.has_horizontal_tabs(),
            expected.is_some(),
            "{name}: spec.has_horizontal_tabs() mismatch"
        );
        assert_eq!(
            super::six_tab_bay_geometry(test_layout, SidebarTheme::Soviet),
            expected,
            "{name}: six_tab_bay_geometry mismatch"
        );
        if let Some((ex, ey, _)) = expected {
            let rects = spec.six_tab_rects(spec.place(SidebarPart::Tabs), Some([32.0, 28.0]));
            assert_eq!(rects[0].x.round() as u32, ex, "{name}: rect x mismatch");
            assert_eq!(rects[0].y.round() as u32, ey, "{name}: rect y mismatch");
        }
    }

    // Negative Repair or Sell coordinates skip local roof-seam patching for that
    // button (None instead of clamping to 0) without disabling valid 6-tab geometry.
    let neg_btn_ini = IniFile::from_str(
        "[Layouts]\nDefault=Custom\n\
         [Custom.Repair]\nX=-4\nY=7\n\
         [Custom.Sell]\nX=85\nY=-3\n",
    );
    let neg_btn_layouts = MatchLayoutFile::from_ini(&neg_btn_ini);
    let neg_btn_layout = neg_btn_layouts.for_side(None, false).expect("neg btn");
    let neg_btn_geom = super::six_tab_bay_geometry_full(neg_btn_layout, SidebarTheme::Soviet)
        .expect("valid horizontal tabs remain enabled when only Repair/Sell is negative");
    assert_eq!(
        (neg_btn_geom.tab_x, neg_btn_geom.tab_y, neg_btn_geom.pitch),
        (20, 39, 32)
    );
    assert_eq!(neg_btn_geom.repair_origin, None);
    assert_eq!(neg_btn_geom.sell_origin, None);
}
