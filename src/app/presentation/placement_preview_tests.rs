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
    wall_overlay_fallback: bool,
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
        wall_overlay_fallback,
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
    let mut failures = Vec::new();
    for (theater_name, theater_ext) in crate::rules::theater::theater_names_and_extensions() {
        crate::map::theater::load_theater(&mut assets, theater_name)
            .unwrap_or_else(|| panic!("load theater {theater_name}"));
        assert!(
            crate::map::theater::load_theater_unit_and_iso_palettes(&assets, theater_name)
                .is_some(),
            "theater {theater_name} must provide a unit palette"
        );
        for object in &buildings {
            let preview = building_preview_shp(
                &assets,
                &rules,
                &object.id,
                object,
                theater_name,
                theater_ext,
                false,
            );
            let drawn = preview
                .as_ref()
                .and_then(|preview| preview.shp.frames[preview.frames.clone()].first());
            if !drawn.is_some_and(|frame| frame.frame_width > 0 && frame.frame_height > 0) {
                failures.push(format!("{theater_name}/{}", object.id));
            }
        }
    }
    assert!(failures.is_empty(), "no preview: {}", failures.join(", "));
}
