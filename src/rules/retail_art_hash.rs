// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! VERA: shipped retail art verification for refused multiplayer starts.
//!
//! `RuleSet::file_input_folder_files` names loose files and extra archives in
//! the game folder that alter what `RuleSet::file_inputs_hash` certifies, while
//! leaving the five shipped retail archives (`langmd.mix`, `language.mix`,
//! `expandmd01.mix`, `ra2md.mix`, `ra2.mix`) to the original-install check.
//! `retail_sources::original_files` checks only those archives' INI rules, not
//! their picture and model entries.
//!
//! When a multiplayer start is refused (`AgreementMismatch`), this module binds
//! stock Yuri's Revenge 1.001 rules and art for the match's theater against an
//! isolated view of the player's shipped archives alone—ignoring loose files,
//! custom maps, mode overrides and room INIs—and compares the resulting
//! `RuleSet::file_inputs_hash` with the expected retail digest for that
//! theater. That detects repacked, edited or incomplete shipped archives
//! without false positives on custom maps or cosmetic packs.

use std::collections::BTreeSet;

use crate::assets::asset_manager::AssetManager;
use crate::assets::mix_archive::MixArchive;
use crate::rules::ares_switch;
use crate::rules::art_data::{ArtRegistry, art_native_crc};
use crate::rules::asset_binding::bind_rules_asset_closure;
use crate::rules::native_ini_hash::NativeIniCrcs;
use crate::rules::native_processing::RulesLayerStack;
use crate::rules::retail_sources::{
    SHIPPED_ARCHIVES, registered_retail, select_game_ini, shipped_nested_archive,
};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase;
use crate::rules::theater::{THEATER_DEFS, TheaterDef};

/// Expected stock Yuri's Revenge 1.001 `RuleSet::file_inputs_hash` for each
/// retail theater when bound against unmodified shipped retail archives alone.
/// Language archives (`langmd.mix`, `language.mix`) contribute no entries to
/// these digests, so every localized retail install shares the same values.
const ORIGINAL_THEATER_ART_HASHES: &[(&str, u64)] = &[
    ("TEMPERATE", 0xa228_ea38_21ec_00c3),
    ("SNOW", 0x2835_c7d1_268a_de85),
    ("URBAN", 0x4518_8137_e5e5_3428),
    ("LUNAR", 0xeae8_3c25_fa01_e49a),
    ("DESERT", 0xeae8_3c25_fa01_e49a),
    ("NEWURBAN", 0xef7a_a7c1_0290_60df),
];

/// Return the canonical `(name, TheaterDef, expected_hash)` for a retail
/// theater, or `None` for custom theater names.
fn retail_theater(name: &str) -> Option<(&'static str, &'static TheaterDef, u64)> {
    let &(canonical, ref def) = THEATER_DEFS
        .iter()
        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(name))?;
    let &(_, expected) = ORIGINAL_THEATER_ART_HASHES
        .iter()
        .find(|(candidate, _)| candidate.eq_ignore_ascii_case(canonical))?;
    Some((canonical, def, expected))
}

fn archive_leaf(source: &str) -> &str {
    source.rsplit(" -> ").next().unwrap_or(source).trim()
}

fn is_any_theater_archive(source: &str) -> bool {
    let leaf = archive_leaf(source);
    THEATER_DEFS.iter().any(|(_, def)| {
        def.mix_archives
            .iter()
            .any(|archive| leaf.eq_ignore_ascii_case(archive))
    })
}

fn is_sidebar_archive(source: &str) -> bool {
    let lower = archive_leaf(source).to_ascii_lowercase();
    lower.starts_with("sidec") || lower.starts_with("sidenc")
}

/// Build an isolated [`AssetManager`] over the player's shipped retail
/// startup stack plus `theater`'s shipped nested archives, excluding loose
/// files, extra archives, mods, room INIs, other theaters and sidebars.
fn shipped_theater_assets(assets: &AssetManager, theater: &TheaterDef) -> AssetManager {
    let mut archives: Vec<(String, MixArchive)> = registered_retail(assets)
        .into_iter()
        .filter(|(source, _, _)| !is_any_theater_archive(source) && !is_sidebar_archive(source))
        .map(|(source, _, archive)| (source.to_owned(), archive.into_owned()))
        .collect();
    for &mix_name in theater.mix_archives {
        if let Some(archive) = shipped_nested_archive(assets, mix_name) {
            archives.push((mix_name.to_owned(), archive));
        }
    }
    AssetManager::from_archives_only(archives)
}

/// Pure `RuleSet` scheduler roots for a bare theater (no map tile animations),
/// matching `map::resolved_terrain::scheduler_anim_roots(rules, &[])`.
fn bare_scheduler_anim_roots(rules: &RuleSet) -> Vec<String> {
    let overlay_registry = rules.overlay_registry();
    let mut roots = BTreeSet::new();
    roots.extend(
        rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.trim().to_ascii_uppercase())
            .filter(|name| !name.is_empty()),
    );
    let wake = rules.general.wake.name.trim().to_ascii_uppercase();
    if !wake.is_empty() {
        roots.insert(wake);
    }
    roots.extend(
        [
            rules.crate_rules.wood_crate_img.as_deref(),
            rules.crate_rules.crate_img.as_deref(),
            rules.crate_rules.water_crate_img.as_deref(),
        ]
        .into_iter()
        .flatten()
        .filter_map(|name| overlay_registry.id_for_name(name))
        .filter_map(|id| overlay_registry.flags(id))
        .filter_map(|flags| flags.cell_anim.as_deref())
        .map(|name| name.trim().to_ascii_uppercase())
        .filter(|name| !name.is_empty()),
    );
    roots.extend(
        (0..overlay_registry.len())
            .filter_map(|index| crate::rules::overlay_types::OverlayId::try_from(index).ok())
            .filter_map(|id| overlay_registry.flags(id))
            .filter(|flags| flags.tiberium)
            .filter_map(|flags| flags.cell_anim.as_deref())
            .map(str::to_ascii_uppercase),
    );
    roots.into_iter().collect()
}

/// Outcome of computing the shipped-archive baseline art hash for one theater.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ShippedArtProbe {
    /// No shipped archives are loaded at all (synthetic fixture), or the
    /// theater is not a retail YR theater.
    NotApplicable,
    /// Shipped `rulesmd.ini` or `artmd.ini` itself is not the retail YR 1.001
    /// copy, so any art-hash difference belongs to rules/patch diagnostics
    /// rather than art archives.
    NonOriginalInis,
    /// Shipped INIs match retail YR 1.001 and `actual` was computed against
    /// `expected`.
    Compared { actual: u64, expected: u64 },
    /// Shipped archives are loaded, yet stock rules/art could not even be read
    /// or bound from them (e.g. a broken or stripped shipped archive).
    Unreadable(String),
}

fn probe_shipped_theater_art(assets: &AssetManager, theater_name: &str) -> ShippedArtProbe {
    if crate::util::ra2_launch::enabled() {
        return ShippedArtProbe::NotApplicable;
    }
    let Some((canonical, theater, expected)) = retail_theater(theater_name) else {
        return ShippedArtProbe::NotApplicable;
    };
    if !SHIPPED_ARCHIVES
        .iter()
        .any(|name| assets.archive_with_source(name).is_some())
    {
        return ShippedArtProbe::NotApplicable;
    }
    let shipped = shipped_theater_assets(assets, theater);
    probe_isolated_shipped_store(&shipped, canonical, theater, expected)
}

fn probe_isolated_shipped_store(
    shipped: &AssetManager,
    canonical: &str,
    theater: &TheaterDef,
    expected: u64,
) -> ShippedArtProbe {
    let _ares_way = ares_switch::read_ares_way(false);
    let rules_ini = match select_game_ini(shipped, "rulesmd.ini", false) {
        Ok(selected) => selected.ini,
        Err(error) => return ShippedArtProbe::Unreadable(format!("rulesmd.ini: {error}")),
    };
    let art_ini = match select_game_ini(shipped, "artmd.ini", false) {
        Ok(selected) => selected.ini,
        Err(error) => return ShippedArtProbe::Unreadable(format!("artmd.ini: {error}")),
    };
    let (expected_rules_crc, expected_art_crc) = NativeIniCrcs::original_rules_and_art_crcs();
    if rules_ini.native_crc() != expected_rules_crc || art_native_crc(&art_ini) != expected_art_crc
    {
        return ShippedArtProbe::NonOriginalInis;
    }
    let processed = match RulesLayerStack::new(rules_ini).process_with_fixed_art(&art_ini) {
        Ok(processed) => processed,
        Err(error) => return ShippedArtProbe::Unreadable(format!("rules process: {error}")),
    };
    let mut rules = match RuleSet::from_processed_rules(&processed) {
        Ok(rules) => rules,
        Err(error) => return ShippedArtProbe::Unreadable(format!("rules build: {error}")),
    };
    rules.install_art_data(ArtRegistry::from_ini(&art_ini));
    rules.populate_anim_frame_dims(shipped, theater.extension, canonical);
    let roots = bare_scheduler_anim_roots(&rules);
    if let Err(error) = bind_rules_asset_closure(
        &mut rules,
        &roots,
        &[],
        shipped,
        theater.extension,
        canonical,
        TerrainAssetLoadPhase::Fresh,
    ) {
        return ShippedArtProbe::Unreadable(format!("asset closure: {error}"));
    }
    ShippedArtProbe::Compared {
        actual: rules.file_inputs_hash(),
        expected,
    }
}

/// Whether the player's shipped retail archives (`ra2md.mix`, `ra2.mix`,
/// `expandmd01.mix`, `langmd.mix`, `language.mix`) have altered or missing
/// simulation-relevant art/model entries for `theater_name` relative to an
/// unmodified Yuri's Revenge 1.001 install.
pub fn shipped_art_differs(assets: &AssetManager, theater_name: &str) -> bool {
    match probe_shipped_theater_art(assets, theater_name) {
        ShippedArtProbe::NotApplicable | ShippedArtProbe::NonOriginalInis => false,
        ShippedArtProbe::Compared { actual, expected } if actual == expected => false,
        ShippedArtProbe::Compared { actual, expected } => {
            let missing: Vec<&str> = ["expandmd01.mix", "ra2md.mix", "ra2.mix"]
                .into_iter()
                .filter(|name| assets.archive_with_source(name).is_none())
                .collect();
            if missing.is_empty() {
                log::warn!(
                    "Shipped retail art for theater {theater_name} differs from unmodified \
                     Yuri's Revenge 1.001 ({actual:016x} != {expected:016x})"
                );
            } else {
                log::warn!(
                    "Shipped retail art for theater {theater_name} differs from unmodified \
                     Yuri's Revenge 1.001 ({actual:016x} != {expected:016x}; missing: {})",
                    missing.join(", ")
                );
            }
            true
        }
        ShippedArtProbe::Unreadable(reason) => {
            log::warn!(
                "Shipped retail art check for theater {theater_name} failed to read unmodified \
                 Yuri's Revenge 1.001 sources: {reason}"
            );
            true
        }
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::assets::mix_archive::MixArchive;

    fn synthetic_mix(entries: &[(&str, &[u8])]) -> MixArchive {
        let mut sorted: Vec<(i32, &[u8])> = entries
            .iter()
            .map(|&(name, data)| (crate::assets::mix_hash::mix_hash(name), data))
            .collect();
        sorted.sort_by_key(|(id, _)| *id);
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&(sorted.len() as u16).to_le_bytes());
        let data_size: u32 = sorted.iter().map(|(_, data)| data.len() as u32).sum();
        bytes.extend_from_slice(&data_size.to_le_bytes());
        let mut offset = 0u32;
        for &(id, data) in &sorted {
            bytes.extend_from_slice(&id.to_le_bytes());
            bytes.extend_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&(data.len() as u32).to_le_bytes());
            offset += data.len() as u32;
        }
        for &(_, data) in &sorted {
            bytes.extend_from_slice(data);
        }
        MixArchive::from_bytes(bytes).expect("synthetic MIX")
    }

    #[test]
    fn synthetic_store_without_shipped_archives_never_flags_edited_art() {
        let empty = AssetManager::from_archives_only(Vec::new());
        assert_eq!(
            probe_shipped_theater_art(&empty, "TEMPERATE"),
            ShippedArtProbe::NotApplicable
        );
        assert!(!shipped_art_differs(&empty, "TEMPERATE"));
    }

    #[test]
    fn unknown_custom_theater_never_flags_edited_art() {
        let store =
            AssetManager::from_archives_only(vec![("ra2md.mix".to_owned(), synthetic_mix(&[]))]);
        assert_eq!(
            probe_shipped_theater_art(&store, "VOLCANIC"),
            ShippedArtProbe::NotApplicable
        );
        assert!(!shipped_art_differs(&store, "VOLCANIC"));
    }

    #[test]
    fn shipped_archive_without_rules_is_unreadable_and_non_original_inis_do_not_claim_art() {
        let broken =
            AssetManager::from_archives_only(vec![("ra2md.mix".to_owned(), synthetic_mix(&[]))]);
        assert!(matches!(
            probe_shipped_theater_art(&broken, "TEMPERATE"),
            ShippedArtProbe::Unreadable(_)
        ));
        assert!(shipped_art_differs(&broken, "TEMPERATE"));

        let edited_inis = AssetManager::from_archives_only(vec![(
            "ra2md.mix".to_owned(),
            synthetic_mix(&[
                ("rulesmd.ini", b"[General]\nName=Edited\n"),
                ("artmd.ini", b"[E1]\nImage=E1\n"),
            ]),
        )]);
        assert_eq!(
            probe_shipped_theater_art(&edited_inis, "TEMPERATE"),
            ShippedArtProbe::NonOriginalInis
        );
        assert!(!shipped_art_differs(&edited_inis, "TEMPERATE"));
    }

    #[test]
    fn ra2_launch_mode_never_flags_edited_art() {
        struct ResetRa2Override;
        impl Drop for ResetRa2Override {
            fn drop(&mut self) {
                crate::util::ra2_launch::clear_override();
            }
        }
        let _reset = ResetRa2Override;
        crate::util::ra2_launch::set_override(true);
        let broken =
            AssetManager::from_archives_only(vec![("ra2md.mix".to_owned(), synthetic_mix(&[]))]);
        assert_eq!(
            probe_shipped_theater_art(&broken, "TEMPERATE"),
            ShippedArtProbe::NotApplicable
        );
        assert!(!shipped_art_differs(&broken, "TEMPERATE"));
    }

    fn one_frame_shp_bytes() -> [u8; 32] {
        let mut bytes = [0u8; 32];
        bytes[2..4].copy_from_slice(&10u16.to_le_bytes());
        bytes[4..6].copy_from_slice(&10u16.to_le_bytes());
        bytes[6..8].copy_from_slice(&1u16.to_le_bytes());
        bytes
    }

    #[test]
    fn retail_shipped_art_hashes_match_and_ignore_language_archives() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        for nested in [
            "isotemp.mix",
            "isosnow.mix",
            "isourb.mix",
            "isodesmd.mix",
            "isolunmd.mix",
            "isoubnmd.mix",
        ] {
            assert!(
                shipped_nested_archive(&assets, nested).is_some(),
                "expected shipped nested theater archive {nested}"
            );
        }
        let without_language = |theater: &TheaterDef| {
            let mut archives: Vec<(String, MixArchive)> = registered_retail(&assets)
                .into_iter()
                .filter(|(source, _, _)| {
                    !is_any_theater_archive(source)
                        && !is_sidebar_archive(source)
                        && !source.to_ascii_lowercase().starts_with("langmd.mix")
                        && !source.to_ascii_lowercase().starts_with("language.mix")
                })
                .map(|(source, _, archive)| (source.to_owned(), archive.into_owned()))
                .collect();
            for &mix_name in theater.mix_archives {
                if let Some(archive) = shipped_nested_archive(&assets, mix_name) {
                    archives.push((mix_name.to_owned(), archive));
                }
            }
            AssetManager::from_archives_only(archives)
        };
        for &(canonical, ref def) in THEATER_DEFS {
            let ShippedArtProbe::Compared { actual, expected } =
                probe_shipped_theater_art(&assets, canonical)
            else {
                panic!("expected Compared for {canonical}");
            };
            assert_eq!(actual, expected, "theater {canonical}");

            // Language archives contribute nothing to simulation art hashes.
            let no_lang_store = without_language(def);
            assert_eq!(
                probe_isolated_shipped_store(&no_lang_store, canonical, def, expected),
                ShippedArtProbe::Compared { actual, expected },
                "language archives changed file_inputs_hash for {canonical}"
            );
        }

        // Mounting a theater plus live-match overlays (neutral, sidebar, pinned names)
        // gives the exact same hash and `shipped_art_differs` stays false on an
        // unmodified retail install.
        let mut mounted = assets.clone();
        let (_, temp_def) = &THEATER_DEFS[0];
        mounted
            .activate_theater_archives("TEMPERATE", temp_def.mix_archives)
            .expect("activate retail theater");
        let _ = mounted.register_neutral_archives();
        let _ = mounted.activate_sidebar_archives(1);
        let pinned = crate::assets::asset_manager::PinnedNames::new(
            ["gtpowrmk.shp"],
            [(
                "pinned.mix".to_owned(),
                std::borrow::Cow::Owned(synthetic_mix(&[("gtpowrmk.shp", &one_frame_shp_bytes())])),
            )],
        );
        mounted.pin_names(Some(pinned));
        assert!(
            !shipped_art_differs(&mounted, "TEMPERATE"),
            "live post-load unmodified retail install should match"
        );
    }

    #[test]
    fn retail_shipped_art_detects_missing_base_master_and_ignores_extra_archives() {
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let one_frame_shp = one_frame_shp_bytes();

        // Strip ra2.mix (and anything nested in it) while keeping expandmd01.mix and ra2md.mix:
        // rulesmd.ini and artmd.ini remain unmodified YR 1.001, yet base RA2 SHPs/VXLs disappear.
        let without_ra2: Vec<(String, MixArchive)> = assets
            .registered_archives()
            .filter(|(source, _)| !source.to_ascii_lowercase().starts_with("ra2.mix"))
            .map(|(source, archive)| (source.to_owned(), archive.clone()))
            .collect();
        let broken = AssetManager::from_archives_only(without_ra2);
        assert!(
            shipped_art_differs(&broken, "TEMPERATE"),
            "missing ra2.mix should be detected as altered/missing shipped art"
        );

        // Unpatched YR 1.000 (missing expandmd01.mix only, intact ra2md.mix and ra2.mix)
        // yields NonOriginalInis so patch-1.001 guidance handles it instead of art notice.
        let unpatched: Vec<(String, MixArchive)> = assets
            .registered_archives()
            .filter(|(source, _)| !source.to_ascii_lowercase().starts_with("expandmd01.mix"))
            .map(|(source, archive)| (source.to_owned(), archive.clone()))
            .collect();
        let unpatched_store = AssetManager::from_archives_only(unpatched);
        assert_eq!(
            probe_shipped_theater_art(&unpatched_store, "TEMPERATE"),
            ShippedArtProbe::NonOriginalInis
        );
        assert!(!shipped_art_differs(&unpatched_store, "TEMPERATE"));

        // Repacked expandmd01.mix keeping unmodified YR 1.001 rulesmd.ini and artmd.ini
        // while altering a simulation-relevant buildup SHP (gtpowrmk.shp) must be detected.
        let expand_mix = assets
            .archive_with_source("expandmd01.mix")
            .expect("retail expandmd01.mix")
            .1;
        let mut expand_entries: Vec<(&str, &[u8])> = vec![(
            "rulesmd.ini",
            expand_mix
                .get_by_name("rulesmd.ini")
                .expect("retail expandmd01.mix rulesmd.ini"),
        )];
        if let Some(artmd) = expand_mix.get_by_name("artmd.ini") {
            expand_entries.push(("artmd.ini", artmd));
        }
        expand_entries.push(("gtpowrmk.shp", &one_frame_shp));
        let repacked_expand = synthetic_mix(&expand_entries);
        let with_edited_expand: Vec<(String, MixArchive)> = assets
            .registered_archives()
            .map(|(source, archive)| {
                if source.eq_ignore_ascii_case("expandmd01.mix") {
                    (source.to_owned(), repacked_expand.clone())
                } else {
                    (source.to_owned(), archive.clone())
                }
            })
            .collect();
        let edited_expand_store = AssetManager::from_archives_only(with_edited_expand);
        assert!(
            matches!(
                probe_shipped_theater_art(&edited_expand_store, "TEMPERATE"),
                ShippedArtProbe::Compared { actual, expected } if actual != expected
            ),
            "edited buildup SHP inside expandmd01.mix must mismatch expected art hash"
        );
        assert!(
            shipped_art_differs(&edited_expand_store, "TEMPERATE"),
            "edited buildup SHP inside expandmd01.mix must be detected"
        );

        // Edited nested shipped archive (ra2md.mix -> conqmd.mix) must be detected.
        let with_edited_nested: Vec<(String, MixArchive)> = assets
            .registered_archives()
            .map(|(source, archive)| {
                if source.eq_ignore_ascii_case("ra2md.mix -> conqmd.mix") {
                    (
                        source.to_owned(),
                        synthetic_mix(&[("gtpowrmk.shp", &one_frame_shp)]),
                    )
                } else {
                    (source.to_owned(), archive.clone())
                }
            })
            .collect();
        let edited_nested_store = AssetManager::from_archives_only(with_edited_nested);
        assert!(
            matches!(
                probe_shipped_theater_art(&edited_nested_store, "TEMPERATE"),
                ShippedArtProbe::Compared { actual, expected } if actual != expected
            ),
            "edited nested shipped archive must mismatch expected art hash"
        );
        assert!(
            shipped_art_differs(&edited_nested_store, "TEMPERATE"),
            "edited nested shipped archive must be detected"
        );

        // An extra non-shipped archive or loose sub-archive overriding a shipped nested
        // archive must not make the shipped retail archives look edited.
        let mut with_extra = vec![
            (
                "expandmd99.mix".to_owned(),
                synthetic_mix(&[("gtpowrmk.shp", &one_frame_shp)]),
            ),
            (
                "isotemp.mix".to_owned(),
                synthetic_mix(&[("gtpowrmk.shp", &one_frame_shp)]),
            ),
        ];
        with_extra.extend(assets.registered_archives().map(|(source, archive)| {
            if source.eq_ignore_ascii_case("ra2md.mix -> conqmd.mix") {
                (
                    "conqmd.mix".to_owned(),
                    synthetic_mix(&[("gtpowrmk.shp", &one_frame_shp)]),
                )
            } else {
                (source.to_owned(), archive.clone())
            }
        }));
        let extra_store = AssetManager::from_archives_only(with_extra);
        assert!(
            !shipped_art_differs(&extra_store, "TEMPERATE"),
            "non-shipped expandmd99.mix and loose sub-archives must not trigger shipped-art mismatch"
        );
    }
}
