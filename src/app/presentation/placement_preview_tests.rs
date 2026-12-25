//! Which shape and frame a building's placement preview draws.

use super::placement_preview::{building_preview_shp, custom_preview_shp};
use crate::assets::asset_manager::AssetManager;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;

/// Minimal uncompressed SHP(TS) builder for unit tests: each entry is
/// `(frame_width, frame_height)`.
fn synthetic_shp(canvas: (u16, u16), frames: &[(u16, u16)]) -> Vec<u8> {
    let header_len = 8 + frames.len() * 24;
    let mut out = Vec::with_capacity(header_len);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&canvas.0.to_le_bytes());
    out.extend_from_slice(&canvas.1.to_le_bytes());
    out.extend_from_slice(&(frames.len() as u16).to_le_bytes());

    let mut data_offset = header_len as u32;
    let mut pixel_blobs = Vec::new();
    for &(fw, fh) in frames {
        let byte_len = usize::from(fw) * usize::from(fh);
        let offset = if byte_len == 0 { 0 } else { data_offset };
        out.extend_from_slice(&0u16.to_le_bytes()); // x
        out.extend_from_slice(&0u16.to_le_bytes()); // y
        out.extend_from_slice(&fw.to_le_bytes());
        out.extend_from_slice(&fh.to_le_bytes());
        out.push(0); // uncompressed
        out.extend_from_slice(&[0u8; 3]); // pad
        out.extend_from_slice(&0u32.to_le_bytes()); // radar color
        out.extend_from_slice(&0u32.to_le_bytes()); // zero
        out.extend_from_slice(&offset.to_le_bytes());
        if byte_len > 0 {
            pixel_blobs.push(vec![1u8; byte_len]);
            data_offset += byte_len as u32;
        }
    }
    for blob in pixel_blobs {
        out.extend_from_slice(&blob);
    }
    out
}

/// The frames of `type_id`'s preview with only `files` in the game folder, and
/// the size of the first one. `None` where no shape loads.
fn preview_of(
    label: &str,
    files: &[(&str, &[(u16, u16)])],
    rules: &RuleSet,
    type_id: &str,
    vera_fallbacks: bool,
) -> Option<(std::ops::Range<usize>, Option<(u16, u16)>)> {
    let dir = std::env::temp_dir().join(format!(
        "vera20k-placement-preview-{label}-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    for (name, frames) in files {
        std::fs::write(dir.join(name), synthetic_shp((100, 60), frames)).expect("write shp");
    }
    let assets = AssetManager::from_loose_root_for_test(&dir);
    let preview = building_preview_shp(
        &assets,
        rules,
        type_id,
        rules.object(type_id).expect("building type"),
        "TEMPERATE",
        "TEM",
        vera_fallbacks,
    );
    std::fs::remove_dir_all(&dir).expect("remove temp dir");
    preview.map(|preview| {
        let drawn = preview.shp.frames[preview.frames.clone()].first();
        let size = drawn.map(|frame| (frame.frame_width, frame.frame_height));
        (preview.frames, size)
    })
}

#[test]
fn a_wall_without_its_own_art_previews_its_overlay_only_for_the_vera_option() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=GAWALL\n1=CUSTOMWALL\n\
             [OverlayTypes]\n0=GAWALL\n\
             [GAWALL]\nWall=yes\n\
             [CUSTOMWALL]\nWall=yes\n",
        ),
        &IniFile::from_str(
            "[GAWALL]\nFoundation=1x1\nToOverlay=GAWALL\n\
             [CUSTOMWALL]\nFoundation=1x1\nToOverlay=GAWALL\n",
        ),
    )
    .expect("wall rules");
    let overlay: &[(&str, &[(u16, u16)])] = &[("GAWALL.SHP", &[(60, 30); 4])];
    let first = Some((0..1, Some((60, 30))));
    assert_eq!(
        preview_of("wall-off", overlay, &rules, "CUSTOMWALL", false),
        None
    );
    assert_eq!(
        preview_of("wall-on", overlay, &rules, "CUSTOMWALL", true),
        first
    );

    let own: &[(&str, &[(u16, u16)])] = &[
        ("GAWALL.SHP", &[(60, 30); 4]),
        ("CUSTOMWALL.SHP", &[(50, 20)]),
    ];
    assert_eq!(
        preview_of("wall-own", own, &rules, "CUSTOMWALL", true),
        Some((0..1, Some((50, 20))))
    );
}

#[test]
fn a_preview_is_the_last_buildup_frame_or_else_the_body() {
    let art = IniFile::from_str("[GAWIDE]\nFoundation=2x2\nBuildup=GGWIDEMK\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[BuildingTypes]\n0=GAWIDE\n[GAWIDE]\nStrength=100\n"),
        &art,
    )
    .expect("building rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));

    // One frame is drawn of a buildup whose frames side by side (10,000
    // pixels) pass the texture limit of many devices.
    let body: (&str, &[(u16, u16)]) = ("GGWIDE.SHP", &[(70, 40); 2]);
    assert_eq!(
        preview_of(
            "buildup",
            &[("GGWIDEMK.SHP", &[(100, 60); 100]), body],
            &rules,
            "GAWIDE",
            true
        ),
        Some((49..50, Some((100, 60))))
    );
    assert_eq!(
        preview_of("body", &[body], &rules, "GAWIDE", true),
        Some((0..1, Some((70, 40))))
    );
    // A buildup without a picture is a blank preview, not a missing one.
    assert_eq!(
        preview_of(
            "blank",
            &[("GGWIDEMK.SHP", &[(0, 0); 2]), body],
            &rules,
            "GAWIDE",
            true
        ),
        Some((0..1, Some((0, 0))))
    );
    assert_eq!(
        preview_of(
            "no-frames",
            &[("GGWIDEMK.SHP", &[]), body],
            &rules,
            "GAWIDE",
            true
        ),
        Some((0..0, None))
    );
}

#[test]
fn a_buildup_that_is_the_body_previews_the_body_only_for_the_vera_option() {
    let art = IniFile::from_str("[GAGATE]\nFoundation=1x3\nBuildup=GAGATE\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[BuildingTypes]\n0=GAGATE\n[GAGATE]\nStrength=100\n"),
        &art,
    )
    .expect("gate rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));

    // Closed at frame 0, open at the middle frame a buildup would end on.
    let files: &[(&str, &[(u16, u16)])] = &[(
        "GGGATE.SHP",
        &[(70, 40), (60, 30), (50, 20), (70, 40), (60, 30), (50, 20)],
    )];
    assert_eq!(
        preview_of("gate-off", files, &rules, "GAGATE", false),
        Some((2..3, Some((50, 20))))
    );
    assert_eq!(
        preview_of("gate-on", files, &rules, "GAGATE", true),
        Some((0..1, Some((70, 40))))
    );
}

#[test]
fn a_shared_fallback_only_counts_when_it_is_the_loaded_body() {
    let art = IniFile::from_str("[UXART]\nFoundation=1x1\nBuildup=UGART\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[BuildingTypes]\n0=SHARED\n[SHARED]\nImage=UXART\n"),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let files: &[(&str, &[(u16, u16)])] = &[
        ("UXART.SHP", &[(55, 30)]),
        ("UGART.SHP", &[(10, 10), (20, 10), (10, 10), (20, 10)]),
    ];
    assert_eq!(
        preview_of("distinct-buildup", files, &rules, "SHARED", true),
        Some((1..2, Some((20, 10))))
    );
    assert_eq!(
        preview_of("shared-buildup", &files[1..], &rules, "SHARED", true),
        Some((0..1, Some((10, 10))))
    );
}

#[test]
fn upgrade_previews_use_the_installed_animations_theater_lookup() {
    let art = IniFile::from_str("[GAUP]\nNewTheater=no\nStart=1\nLoopCount=1\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=HOST\n1=UPGRADE\n[Animations]\n0=GAUP\n\
             [HOST]\nUpgrades=1\n[UPGRADE]\nImage=GAUP\nPowersUpBuilding=HOST\n",
        ),
        &art,
    )
    .unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let files: &[(&str, &[(u16, u16)])] = &[
        ("GAUP.SHP", &[(10, 10), (20, 10)]),
        ("GTUP.SHP", &[(30, 10), (40, 10)]),
    ];
    assert_eq!(
        preview_of("anim-preferred", files, &rules, "UPGRADE", true),
        Some((1..2, Some((20, 10))))
    );
    assert_eq!(
        preview_of("body-only", files, &rules, "UPGRADE", false),
        Some((0..1, Some((30, 10))))
    );
    assert_eq!(
        preview_of("anim-missing", &files[1..], &rules, "UPGRADE", true),
        Some((1..2, Some((40, 10))))
    );
}

#[test]
fn an_upgrade_previews_the_frame_its_host_shows_only_for_the_vera_option() {
    let art = IniFile::from_str(
        "[UGHELD]\nStart=3\nLoopStart=3\nLoopEnd=3\nLoopCount=-1\n\
         [UGLEADIN]\nStart=0\nLoopStart=4\nLoopEnd=4\nLoopCount=-1\n\
         [UGONCE]\nStart=2\nLoopStart=1\nLoopEnd=5\n\
         [UGALIAS]\nImage=UGSHARED\nStart=5\nLoopStart=5\nLoopEnd=5\nLoopCount=-1\n\
         [UGPAST]\nStart=9\nLoopStart=9\nLoopEnd=9\nLoopCount=-1\n\
         [UGSELF]\nBuildup=UGSELF\nStart=4\nLoopStart=4\nLoopEnd=4\nLoopCount=-1\n\
         [UGMADE]\nBuildup=UGMADEMK\nStart=4\nLoopStart=4\nLoopEnd=4\nLoopCount=-1\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=HOST\n1=HELD\n2=LEADIN\n3=ONCE\n4=ALIAS\n5=PAST\n\
             6=PINNED\n7=PLAIN\n8=SELF\n9=MADE\n\
             [Animations]\n0=UGHELD\n1=UGLEADIN\n2=UGONCE\n3=UGALIAS\n4=UGPAST\n\
             5=UGSELF\n6=UGMADE\n\
             [HOST]\nUpgrades=1\n\
             [HELD]\nImage=UGHELD\nPowersUpBuilding=HOST\n\
             [LEADIN]\nImage=UGLEADIN\nPowersUpBuilding=HOST\n\
             [ONCE]\nImage=UGONCE\nPowersUpBuilding=HOST\n\
             [ALIAS]\nImage=UGALIAS\nPowersUpBuilding=HOST\n\
             [PAST]\nImage=UGPAST\nPowersUpBuilding=HOST\n\
             [PINNED]\nImage=UGHELD\nPowersUpBuilding=HOST\nPlacementPreview.ShapeFrame=1\n\
             [PLAIN]\nImage=UGHELD\n\
             [SELF]\nImage=UGSELF\nPowersUpBuilding=HOST\n\
             [MADE]\nImage=UGMADE\nPowersUpBuilding=HOST\n",
        ),
        &art,
    )
    .expect("upgrade rules");
    rules.install_art_data(ArtRegistry::from_ini(&art));

    let frames: &[(u16, u16)] = &[(10, 10), (11, 10), (12, 10), (13, 10), (14, 10), (15, 10)];
    let files: &[(&str, &[(u16, u16)])] = &[
        ("UGHELD.SHP", frames),
        ("UGLEADIN.SHP", frames),
        ("UGONCE.SHP", frames),
        ("UGSHARED.SHP", frames),
        ("UGPAST.SHP", frames),
        ("UGSELF.SHP", frames),
        ("UGMADE.SHP", frames),
        ("UGMADEMK.SHP", frames),
    ];
    for (type_id, off, on) in [
        ("HELD", 0, 3),
        ("LEADIN", 0, 4),
        ("ONCE", 0, 2),
        ("ALIAS", 0, 5),
        // Held inside the art, as every preview frame is.
        ("PAST", 0, 5),
        // A buildup that is the upgrade's own body gives way to its frame; a
        // buildup of its own keeps its last frame.
        ("SELF", 2, 4),
        ("MADE", 2, 2),
        // `PlacementPreview.ShapeFrame=` and other buildings are unaffected.
        ("PINNED", 1, 1),
        ("PLAIN", 0, 0),
    ] {
        for (vera_fallbacks, frame) in [(false, off), (true, on)] {
            assert_eq!(
                preview_of("upgrade", files, &rules, type_id, vera_fallbacks),
                Some((frame..frame + 1, Some(frames[frame]))),
                "{type_id}, fallbacks {vera_fallbacks}"
            );
        }
    }
}

#[test]
fn upgrade_previews_follow_the_animation_counter_and_direction() {
    let units = IniFile::from_str(
        "[BuildingTypes]\n0=HOST\n1=UPGRADE\n[Animations]\n0=UPART\n\
         [HOST]\nUpgrades=1\n[UPGRADE]\nImage=UPART\nPowersUpBuilding=HOST\n",
    );
    let frames = [(10, 10), (11, 10), (12, 10), (13, 10), (14, 10), (15, 10)];
    for (settings, expected) in [
        // The animation counter keeps the low byte. Both 0 and 1 play once.
        ("LoopCount=256", 1),
        ("LoopCount=257", 1),
        ("LoopCount=258", 2),
        ("LoopCount=-1\nPingPong=yes", 1),
        ("Reverse=yes\nLoopEnd=3\nLoopCount=1", 3),
        ("Reverse=yes\nLoopEnd=3\nLoopCount=-1", 4),
        ("Reverse=yes\nLoopEnd=-1\nEnd=4\nLoopCount=2", 5),
        ("Reverse=yes\nShadow=yes\nLoopCount=256", 3),
    ] {
        let art = IniFile::from_str(&format!("[UPART]\nStart=1\nLoopStart=2\n{settings}\n"));
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&units, &art).unwrap();
        let mut registry = ArtRegistry::from_ini(&art);
        registry.bind_anim_frame_count_for_test("UPART", frames.len() as i32);
        rules.install_art_data(registry);
        let files: &[(&str, &[(u16, u16)])] = &[("UPART.SHP", &frames)];
        assert_eq!(
            preview_of("playback", files, &rules, "UPGRADE", true),
            Some((expected..expected + 1, Some(frames[expected]))),
            "{settings}"
        );
    }
}

/// The building's own art draws where this is `None`.
#[test]
fn a_custom_shape_that_does_not_load_leaves_the_buildings_own_art() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[BuildingTypes]\n0=LOADS\n1=BLANK\n2=BROKEN\n3=MISSING\n4=UNSET\n\
         [LOADS]\nPlacementPreview.Shape=pv~~~\nPlacementPreview.ShapeFrame=1\n\
         [BLANK]\nPlacementPreview.Shape=blank.shp\n\
         [BROKEN]\nPlacementPreview.Shape=broken\n\
         [MISSING]\nPlacementPreview.Shape=missing\n\
         [UNSET]\nStrength=100\n",
    ))
    .expect("building rules");
    let dir = std::env::temp_dir().join(format!(
        "vera20k-placement-preview-custom-{}",
        std::process::id()
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    for (name, bytes) in [
        ("PVTEM.SHP", synthetic_shp((100, 60), &[(10, 10); 3])),
        ("BLANK.SHP", synthetic_shp((100, 60), &[])),
        ("BROKEN.SHP", vec![0u8; 3]),
    ] {
        std::fs::write(dir.join(name), bytes).expect("write shp");
    }
    let assets = AssetManager::from_loose_root_for_test(&dir);
    for (type_id, frames) in [
        ("LOADS", Some(1..2)),
        ("BLANK", Some(0..0)),
        ("BROKEN", None),
        ("MISSING", None),
        ("UNSET", None),
    ] {
        let object = rules.object(type_id).expect("building type");
        let preview = custom_preview_shp(&assets, object, "TEM");
        assert_eq!(preview.map(|preview| preview.frames), frames, "{type_id}");
    }
    std::fs::remove_dir_all(&dir).expect("remove temp dir");
}

fn player_buildable_buildings(rules: &RuleSet) -> Vec<&crate::rules::object_type::ObjectType> {
    let mut playable_mask = 0u32;
    for index in 0..32u16 {
        let Some(name) = rules.country_name(crate::rules::ruleset::CountryIdx(index)) else {
            break;
        };
        if rules.country_multiplay(name) && !rules.country_multiplay_passive(name) {
            playable_mask |= 1u32 << index;
        }
    }
    let mut out = Vec::new();
    let mut index = 0i32;
    while let Some(object) = rules.building_type_at(index) {
        index += 1;
        if !(0..=10).contains(&object.tech_level) {
            continue;
        }
        let owner_mask = object.owner_mask(rules);
        let required = object.required_houses_mask(rules);
        let forbidden = object.forbidden_houses_mask(rules);
        let mut eligible = owner_mask & playable_mask;
        if required != u32::MAX {
            eligible &= required;
        }
        if forbidden != u32::MAX {
            eligible &= !forbidden;
        }
        if eligible != 0 {
            out.push(object);
        }
    }
    out
}

fn load_startup_rules(assets: &AssetManager) -> RuleSet {
    let audio = crate::rules::audio_sources::AudioDefinitions::select(assets);
    let sources = crate::rules::retail_sources::RetailRulesSources::select(assets)
        .expect("select startup rules sources");
    let fixed_art = sources.artmd.ini.clone();
    let owner = sources
        .into_owner(
            std::sync::Arc::clone(audio.sounds()),
            std::sync::Arc::clone(audio.eva()),
        )
        .expect("build cold rules owner");
    let processed = owner
        .startup_compatibility_projection()
        .expect("project startup rules");
    let mut rules = RuleSet::from_processed_rules(&processed).expect("build RuleSet");
    rules.install_art_data(ArtRegistry::from_ini(&fixed_art));
    rules
}

#[test]
#[ignore = "requires retail YR assets via RA2_DIR; scans every player-buildable building across all theaters"]
fn every_retail_player_building_has_a_placement_preview_in_every_theater() {
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = load_startup_rules(&assets);
    let buildings = player_buildable_buildings(&rules);
    assert!(!buildings.is_empty(), "retail rules list player buildings");
    let mut checked = 0;
    let mut failures = Vec::new();
    // No retail building that a player can build needs a fallback.
    let mut changed = Vec::new();
    for (theater_name, theater_ext) in crate::rules::theater::theater_names_and_extensions() {
        crate::map::theater::load_theater(&mut assets, theater_name)
            .unwrap_or_else(|| panic!("load theater {theater_name}"));
        assert!(
            crate::map::theater::load_theater_unit_and_iso_palettes(&assets, theater_name)
                .is_some(),
            "theater {theater_name} must provide a unit palette"
        );
        for object in &buildings {
            let [preview, with_fallbacks] = [false, true].map(|vera_fallbacks| {
                building_preview_shp(
                    &assets,
                    &rules,
                    &object.id,
                    object,
                    theater_name,
                    theater_ext,
                    vera_fallbacks,
                )
                .map(|preview| {
                    let canvas = (preview.shp.width, preview.shp.height);
                    let count = preview.shp.frames.len();
                    let drawn = preview.shp.frames[preview.frames.clone()]
                        .first()
                        .map(|frame| {
                            (
                                (frame.frame_x, frame.frame_y),
                                (frame.frame_width, frame.frame_height),
                                frame.pixels.clone(),
                            )
                        });
                    (canvas, count, preview.frames, drawn)
                })
            });
            checked += 1;
            let name = format!("{theater_name}/{}", object.id);
            if with_fallbacks != preview {
                changed.push(name.clone());
            }
            let drawn = preview.and_then(|(_, _, _, drawn)| drawn);
            if !drawn.is_some_and(|(_, (width, height), _)| width > 0 && height > 0) {
                failures.push(name);
            }
        }
    }
    eprintln!(
        "{checked} previews, {} missing, {} changed by a fallback",
        failures.len(),
        changed.len()
    );
    assert!(failures.is_empty(), "no preview: {}", failures.join(", "));
    assert!(changed.is_empty(), "fallback used: {}", changed.join(", "));
}
