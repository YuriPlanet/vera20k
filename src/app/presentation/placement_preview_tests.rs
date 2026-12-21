//! Unit and retail-coverage tests for building placement preview resolution.

use super::placement_preview::{PreviewShpStage, preview_body_shp_candidates, resolve_preview_shp};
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

#[test]
fn wall_preview_body_candidates_resolve_stock_and_aliased_walls() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(
            "[BuildingTypes]\n0=GAWALL\n1=CUSTOMWALL\n\
             [OverlayTypes]\n0=GAWALL\n\
             [GAWALL]\nWall=yes\n\
             [CUSTOMWALL]\nWall=yes\n",
        ),
        &IniFile::from_str(
            "[GAWALL]\nFoundation=1x1\nToOverlay=GAWALL\nNewTheater=yes\n\
             [CUSTOMWALL]\nFoundation=1x1\nToOverlay=GAWALL\n",
        ),
    )
    .expect("wall rules");

    let gawall = rules.object("GAWALL").expect("GAWALL");
    assert_eq!(
        preview_body_shp_candidates(&rules, "GAWALL", gawall, "TEM", "TEMPERATE", false),
        vec!["GTWALL.SHP", "GGWALL.SHP"]
    );
    assert_eq!(
        preview_body_shp_candidates(&rules, "GAWALL", gawall, "TEM", "TEMPERATE", true),
        vec!["GTWALL.SHP", "GGWALL.SHP", "GAWALL.SHP"]
    );

    let custom = rules.object("CUSTOMWALL").expect("CUSTOMWALL");
    let phobos_only =
        preview_body_shp_candidates(&rules, "CUSTOMWALL", custom, "TEM", "TEMPERATE", false);
    assert_eq!(phobos_only, vec!["CUSTOMWALL.SHP", "CGSTOMWALL.SHP"]);
    let vera_fallback =
        preview_body_shp_candidates(&rules, "CUSTOMWALL", custom, "TEM", "TEMPERATE", true);
    assert_eq!(
        vera_fallback,
        vec!["CUSTOMWALL.SHP", "CGSTOMWALL.SHP", "GAWALL.SHP"]
    );
}

#[test]
fn wide_multiframe_buildup_resolves_single_frame_within_device_limits() {
    // 100 frames of 100x60 would form a 10,000px horizontal strip (> 8192
    // integrated/Android GPU limit), but single-frame preview upload only needs
    // the 100x60 selected frame.
    let dir = std::env::temp_dir().join(format!("vera20k-preview-wide-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    std::fs::write(
        dir.join("GGWIDEMK.SHP"),
        synthetic_shp((100, 60), &[(100, 60); 100]),
    )
    .expect("write wide buildup shp");

    let assets = AssetManager::from_loose_root_for_test(&dir);
    let art_ini = IniFile::from_str("[GAWIDE]\nFoundation=2x2\nBuildup=GGWIDEMK\n");
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str("[BuildingTypes]\n0=GAWIDE\n[GAWIDE]\nStrength=100\n"),
        &art_ini,
    )
    .expect("wide rules");
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));

    let wide = rules.object("GAWIDE").expect("GAWIDE");
    let (resolved, _shp) =
        resolve_preview_shp(&assets, &rules, "GAWIDE", wide, "TEMPERATE", "TEM", true)
            .expect("wide buildup must resolve");
    assert_eq!(resolved.stage, PreviewShpStage::Buildup);
    assert_eq!(resolved.frame, 49);
    assert_eq!(resolved.full_strip_size, (10_000, 60));
    assert_eq!(resolved.frame_size, (100, 60));
    assert!(resolved.frame_size.0 <= 8_192 && resolved.frame_size.1 <= 8_192);

    let _ = std::fs::remove_dir_all(&dir);
}

fn player_buildable_buildings(
    rules: &RuleSet,
) -> Vec<(String, &crate::rules::object_type::ObjectType)> {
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
            out.push((object.id.clone(), object));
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
fn retail_all_buildable_buildings_resolve_placement_preview_across_theaters() {
    let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = load_startup_rules(&assets);
    let buildings = player_buildable_buildings(&rules);
    assert!(
        !buildings.is_empty(),
        "retail rules must expose player-buildable buildings"
    );
    let mut total_resolved = 0usize;
    let mut total_fallback = 0usize;
    let mut failures = Vec::new();
    let mut wide_over_8k = Vec::new();
    let mut wide_over_16k = Vec::new();

    for (theater_name, theater_ext) in crate::rules::theater::theater_names_and_extensions() {
        crate::map::theater::load_theater(&mut assets, theater_name)
            .unwrap_or_else(|| panic!("load theater {theater_name}"));
        assert!(
            crate::map::theater::load_theater_unit_and_iso_palettes(&assets, theater_name)
                .is_some(),
            "theater {theater_name} must provide unit palette"
        );
        let mut resolved_count = 0usize;
        let mut fallback_count = 0usize;
        let mut missing_count = 0usize;
        for (type_id, object) in &buildings {
            match resolve_preview_shp(
                &assets,
                &rules,
                type_id,
                object,
                theater_name,
                theater_ext,
                true,
            ) {
                Some((res, _)) if res.frame_size.0 > 0 && res.frame_size.1 > 0 => {
                    if res.full_strip_size.0 > 16_384 {
                        wide_over_16k.push(format!(
                            "{theater_name}/{type_id}: {} full={}x{} frame={}x{}",
                            res.file,
                            res.full_strip_size.0,
                            res.full_strip_size.1,
                            res.frame_size.0,
                            res.frame_size.1,
                        ));
                    } else if res.full_strip_size.0 > 8_192 {
                        wide_over_8k.push(format!(
                            "{theater_name}/{type_id}: {} full={}x{} frame={}x{}",
                            res.file,
                            res.full_strip_size.0,
                            res.full_strip_size.1,
                            res.frame_size.0,
                            res.frame_size.1,
                        ));
                    }
                    match res.stage {
                        PreviewShpStage::WallOverlayFallback => {
                            fallback_count += 1;
                        }
                        PreviewShpStage::CustomShape
                        | PreviewShpStage::Buildup
                        | PreviewShpStage::Body => {
                            resolved_count += 1;
                        }
                    }
                }
                Some((res, _)) => {
                    missing_count += 1;
                    failures.push(format!(
                        "{theater_name}/{type_id}: empty selected frame {}/{} in {:?} ({})",
                        res.frame, res.frame_count, res.stage, res.file
                    ));
                }
                None => {
                    missing_count += 1;
                    failures.push(format!(
                        "{theater_name}/{type_id}: missing (wall={}, to_overlay={:?})",
                        object.wall, object.to_overlay
                    ));
                }
            }
        }
        eprintln!(
            "[YR/{theater_name}] buildings={} resolved={resolved_count} fallback={fallback_count} missing={missing_count}",
            buildings.len()
        );
        total_resolved += resolved_count;
        total_fallback += fallback_count;
    }
    eprintln!(
        "[YR/TOTAL] pairs={} resolved={total_resolved} fallback={total_fallback} missing={}",
        buildings.len() * crate::rules::theater::THEATER_DEFS.len(),
        failures.len()
    );
    eprintln!("[YR/WIDE_OVER_8K] count={}", wide_over_8k.len());
    eprintln!("[YR/WIDE_OVER_16K] count={}", wide_over_16k.len());
    assert!(
        failures.is_empty(),
        "unresolved retail placement previews:\n{}",
        failures.join("\n")
    );
}
