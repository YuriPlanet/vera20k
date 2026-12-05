use super::test_support::{audio_test_install, make_new_format_mix_bytes};
use super::*;

#[test]
fn inspection_lists_required_failures_and_keeps_later_readable_archives() {
    let directory = audio_test_install("inspect-required");
    for name in ["cachemd.mix", "mapsmd03.mix", "movmd03.mix"] {
        std::fs::remove_file(directory.path().join(name)).unwrap();
    }
    std::fs::write(directory.path().join("cameo.mix"), b"bad").unwrap();

    let (assets, issues) =
        AssetManager::inspect_install(directory.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    // Missing MOVMD03 falls through to MOVIES03 in mount_startup_movie_media;
    // the optional issue names that final attempted fallback archive.
    assert_eq!(
        issues
            .iter()
            .map(|issue| (issue.name.as_str(), issue.required))
            .collect::<Vec<_>>(),
        [
            ("cachemd.mix", true),
            ("cameo.mix", true),
            ("mapsmd03.mix", false),
            ("movies03.mix", false)
        ]
    );
    assert!(issues[1].detail.contains("Invalid MIX archive"));
    assert!(assets.archive("multimd.mix").is_some());
    assert!(matches!(
        AssetManager::new(directory.path(), MediaArchiveMode::STOCK_DIGITAL),
        Err(AssetError::AssetNotFound { name }) if name == "cachemd.mix"
    ));

    // Only the test-only FailFast policy still refuses missing media.
    let mut manager = AssetManager::from_ini_probe_root(directory.path()).unwrap();
    assert!(
        manager
            .mount_native_map_media(MediaArchiveMode::STOCK_DIGITAL)
            .is_err()
    );
    assert!(
        manager
            .mount_native_movie_media(MediaArchiveMode::STOCK_DIGITAL)
            .is_err()
    );
}

#[test]
fn startup_continues_without_map_and_movie_media() {
    let directory = audio_test_install("no-media");
    for name in ["mapsmd03.mix", "multimd.mix", "movmd03.mix"] {
        std::fs::remove_file(directory.path().join(name)).unwrap();
    }
    assert!(AssetManager::new(directory.path(), MediaArchiveMode::STOCK_DIGITAL).is_ok());
    assert!(AssetManager::new(directory.path(), MediaArchiveMode::CdWildcard).is_ok());

    let (_, issues) =
        AssetManager::inspect_install(directory.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    assert_eq!(
        issues
            .iter()
            .map(|issue| (issue.name.as_str(), issue.required))
            .collect::<Vec<_>>(),
        [
            ("mapsmd03.mix", false),
            ("multimd.mix", false),
            ("movies03.mix", false)
        ]
    );
}

#[test]
fn inspection_accepts_nested_required_archives_without_optional_music() {
    let directory = audio_test_install("inspect-nested");
    std::fs::remove_file(directory.path().join("cachemd.mix")).unwrap();
    let nested = make_new_format_mix_bytes("inside.bin", b"nested data");
    directory.write_mix("ra2md.mix", "cachemd.mix", &nested);

    let (assets, issues) =
        AssetManager::inspect_install(directory.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    assert!(issues.is_empty(), "{issues:?}");
    let source = assets.resolve_ref("inside.bin").unwrap();
    assert_eq!(source.source_archive, "ra2md.mix -> cachemd.mix");
    assert_eq!(source.bytes, b"nested data");
    assert!(assets.archive("thememd.mix").is_none());
    assert!(assets.archive("theme.mix").is_none());
    let ordinary = AssetManager::new(directory.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    assert_eq!(
        assets.loaded_archive_names(),
        ordinary.loaded_archive_names()
    );
}

#[test]
fn inspection_reports_optional_corruption_and_both_cd_media_boundaries() {
    let directory = audio_test_install("inspect-optional");
    std::fs::write(directory.path().join("thememd.mix"), b"bad").unwrap();
    let (_, issues) =
        AssetManager::inspect_install(directory.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    assert_eq!(issues.len(), 1);
    assert_eq!(issues[0].name, "thememd.mix");
    assert!(!issues[0].required);
    let ordinary = AssetManager::new(directory.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    assert!(ordinary.archive("thememd.mix").is_none());

    // Standalone media admission retains its strict error contract even when
    // ordinary startup treats that same optional named archive as a warning.
    std::fs::write(directory.path().join("maps03.mix"), b"bad").unwrap();
    let mut media = AssetManager::from_ini_probe_root(directory.path()).unwrap();
    assert!(
        media
            .mount_native_map_media(MediaArchiveMode::STOCK_DIGITAL)
            .is_err()
    );
    assert!(AssetManager::new(directory.path(), MediaArchiveMode::STOCK_DIGITAL).is_ok());
    std::fs::remove_file(directory.path().join("maps03.mix")).unwrap();

    for name in ["mapsmd03.mix", "movmd03.mix"] {
        std::fs::remove_file(directory.path().join(name)).unwrap();
    }
    let (_, issues) =
        AssetManager::inspect_install(directory.path(), MediaArchiveMode::CdWildcard).unwrap();
    assert_eq!(
        issues
            .iter()
            .map(|issue| (issue.name.as_str(), issue.required))
            .collect::<Vec<_>>(),
        [
            ("MAPSMD*.MIX", false),
            ("thememd.mix", false),
            ("MOVMD*.MIX", false)
        ]
    );
}

/// With no mod selected, startup ignores an installation's Ares archive.
/// A selected mod keeps Load_Bootstrap_AresMIX (0x0053029E), its own copy first.
#[test]
fn only_a_selected_mod_mounts_ares_mix() {
    let directory = audio_test_install("ships-ares");
    let mode = MediaArchiveMode::STOCK_DIGITAL;
    let assets = AssetManager::new(directory.path(), mode).unwrap();
    assert!(!assets.ships_ares());
    directory.write_mix("ares.mix", "probe.csf", b"ares");
    let assets = AssetManager::new(directory.path(), mode).unwrap();
    assert!(!assets.ships_ares());
    assert!(assets.get_ref("probe.csf").is_none());
    let (inspected, _) = AssetManager::inspect_install(directory.path(), mode).unwrap();
    assert!(!inspected.ships_ares());

    let mod_dir = super::test_support::TestDirectory::new("ares-mod");
    let assets = AssetManager::with_mod(directory.path(), Some(mod_dir.path()), mode).unwrap();
    assert!(assets.ships_ares());
    assert_eq!(assets.get_ref("probe.csf"), Some(&b"ares"[..]));
    mod_dir.write_mix("ARES.MIX", "probe.csf", b"mod ares");
    let assets = AssetManager::with_mod(directory.path(), Some(mod_dir.path()), mode).unwrap();
    assert_eq!(assets.get_ref("probe.csf"), Some(&b"mod ares"[..]));
}

#[test]
fn configured_archive_names_mount_in_the_existing_slots() {
    let directory = audio_test_install("configured-archives");
    directory.write_mix("expandmd01.mix", "unrelated.bin", b"fixture");
    let names = ArchiveNames {
        expansion_prefix: "addon".into(),
        map_prefix: "arenas".into(),
        multiplayer: "network-assets.mix".into(),
        theme: "music_assets.mix".into(),
        movie_prefix: "videos".into(),
    };
    for name in [
        "arenas03.mix",
        "network-assets.mix",
        "music_assets.mix",
        "videos03.mix",
    ] {
        directory.write_mix(name, "unrelated.bin", b"fixture");
    }
    directory.write_mix("addon01.mix", "priority.bin", b"lower");
    directory.write_mix("addon99.mix", "priority.bin", b"higher");
    let assets = AssetManager::with_mod_and_ares(
        directory.path(),
        None,
        MediaArchiveMode::STOCK_DIGITAL,
        crate::util::ares_launch::AresSetting::Auto,
        &names,
    )
    .unwrap();
    for name in [
        "addon99.mix",
        "addon01.mix",
        "arenas03.mix",
        "network-assets.mix",
        "music_assets.mix",
        "videos03.mix",
    ] {
        assert!(assets.archive(name).is_some(), "{name}");
    }
    for name in ["expandmd01.mix", "mapsmd03.mix", "multimd.mix"] {
        assert!(assets.archive(name).is_none(), "{name}");
    }
    assert_eq!(assets.get_ref("priority.bin"), Some(&b"higher"[..]));
    assert_eq!(assets.archive_names(), &names);
}

#[test]
fn missing_configured_media_keeps_the_native_base_fallbacks() {
    let directory = audio_test_install("configured-media-fallback");
    directory.write_mix("maps03.mix", "map.bin", b"base map");
    directory.write_mix("movies03.mix", "movie.bin", b"base movie");
    let names = ArchiveNames {
        map_prefix: "arenas".into(),
        movie_prefix: "videos".into(),
        ..Default::default()
    };
    let assets = AssetManager::with_mod_and_ares(
        directory.path(),
        None,
        MediaArchiveMode::STOCK_DIGITAL,
        crate::util::ares_launch::AresSetting::Auto,
        &names,
    )
    .unwrap();
    assert_eq!(assets.get_ref("map.bin"), Some(&b"base map"[..]));
    assert_eq!(assets.get_ref("movie.bin"), Some(&b"base movie"[..]));
    assert!(assets.archive("mapsmd03.mix").is_none());
    assert!(assets.archive("movmd03.mix").is_none());
}

/// YR 1.001 supplies a bare derrick body for the separate pump, as well as
/// updated score-screen artwork. RA2's own dialog and gameplay files still win.
#[test]
fn ra2_uses_patch_graphics_after_base_and_mod_art_even_for_later_theaters() {
    use crate::map::source::test_support::make_new_format_mix_bytes as mix;
    let dir = audio_test_install("ra2-patch-art");
    let mod_dir = super::test_support::TestDirectory::new("ra2-patch-art-mod");
    let base_urban = mix(&[("later.shp", b"urban")]);
    let new_urban = mix(&[("cnoild.shp", b"arm painted on body")]);
    let installed_yr = mix(&[
        ("dialogn.pal", b"old palette"),
        ("later.shp", b"old fallback"),
        ("mod.shp", b"installed fallback"),
        ("loose.shp", b"installed fallback"),
        ("map.ini", b"old ini"),
    ]);
    let write = |name: &str, data: &[u8]| std::fs::write(dir.path().join(name), data).unwrap();
    write("ra2.mix", &mix(&[("isourb.mix", &base_urban)]));
    write(
        "ra2md.mix",
        &mix(&[("isoubn.mix", &new_urban), ("genermd.mix", &installed_yr)]),
    );
    write("local.mix", &mix(&[("pudlgbgn.shp", b"RA2 dialog")]));
    write(
        "expandmd01.mix",
        &mix(&[
            ("CNOILD.SHP", b"bare body"),
            ("dialogn.pal", b"patch palette"),
            ("pudlgbgn.shp", b"YR dialog"),
            ("bar.pcx", b"patch only"),
            ("later.shp", b"patched fallback"),
            ("mod.shp", b"patched fallback"),
            ("loose.shp", b"patched fallback"),
            ("map.ini", b"YR map"),
            ("rules.ini", b"YR rules"),
            ("patchonly.yrm", b"YR map"),
        ]),
    );
    mod_dir.write_mix("sidec01md.mix", "mod.shp", b"mod art");
    std::fs::write(mod_dir.path().join("loose.shp"), b"loose art").unwrap();

    struct Reset;
    impl Drop for Reset {
        fn drop(&mut self) {
            crate::util::ra2_launch::clear_override();
        }
    }
    let _reset = Reset;
    crate::util::ra2_launch::set_override(true);
    let mut assets = AssetManager::with_mod(
        dir.path(),
        Some(mod_dir.path()),
        MediaArchiveMode::STOCK_DIGITAL,
    )
    .unwrap();
    let source = |assets: &AssetManager, name: &str| {
        assets.resolve_ref(name).unwrap().source_archive.to_owned()
    };
    assert_eq!(source(&assets, "CnOiLd.ShP"), "expandmd01.mix");
    assert_eq!(source(&assets, "PUDLGBGN.SHP"), "local.mix");
    assert_eq!(source(&assets, "DIALOGN.PAL"), "expandmd01.mix");
    assert_eq!(assets.get_ref("bar.pcx"), Some(b"patch only".as_slice()));
    assert_eq!(assets.get_ref("loose.shp"), Some(b"loose art".as_slice()));
    assert_eq!(assets.get_ref("map.ini"), Some(b"old ini".as_slice()));
    assert!(!assets.contains("rules.ini"));
    assert!(!assets.contains("patchonly.yrm"));
    assert_eq!(
        assets
            .base_asset_candidates("dialogn.pal", 128)
            .map(|(data, _)| data)
            .collect::<Vec<_>>(),
        [b"patch palette".as_slice(), b"old palette".as_slice()]
    );
    assert_eq!(
        assets.get_ref("later.shp"),
        Some(b"patched fallback".as_slice())
    );

    let pending = assets.theater_archives_unmounted(&["isourb.mix"]);
    assert_eq!(
        assets
            .resolve_ref_with_unmounted("later.shp", &pending)
            .unwrap()
            .1,
        b"urban"
    );
    drop(pending);
    assets
        .activate_theater_archives("URBAN", &["isourb.mix"])
        .unwrap();
    assert_eq!(source(&assets, "later.shp"), "ra2.mix -> isourb.mix");
    assert_eq!(
        assets
            .base_asset_candidates("later.shp", 128)
            .next()
            .unwrap()
            .0,
        b"urban"
    );
    assets
        .activate_theater_archives("NEWURBAN", &["isoubn.mix"])
        .unwrap();
    assert_eq!(source(&assets, "CNOILD.SHP"), "expandmd01.mix");
    assert_eq!(source(&assets, "later.shp"), "expandmd01.mix");
    assets.load_nested("sidec01md.mix").unwrap();
    assert_eq!(assets.get_ref("mod.shp"), Some(b"mod art".as_slice()));
    assert!(assets.mod_supplies("mod.shp"));

    drop(assets);
    std::fs::remove_file(dir.path().join("expandmd01.mix")).unwrap();
    let mut without = AssetManager::new(dir.path(), MediaArchiveMode::STOCK_DIGITAL).unwrap();
    without
        .activate_theater_archives("NEWURBAN", &["isoubn.mix"])
        .unwrap();
    assert_eq!(
        without.get_ref("cnoild.shp"),
        Some(b"arm painted on body".as_slice())
    );
    assert!(!without.contains("bar.pcx"));
}
