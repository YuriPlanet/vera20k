//! VERA extension: a random map's file made without the game's menus, for a
//! launcher's random-map room (docs/en/spawn.md, "Random maps"). The room
//! carries only the share code and the file's SHA-256, and every player makes
//! the file from the code, so it must come out byte for byte the same on
//! every machine: desktop `vera20k --generate-map` and the browser's
//! `generate_map()` both end in [`generate`].
//!
//! What keeps it the same: the options are the code's alone, read without
//! Ares, so Ares' Urban Areas box (whose foot picks draw the process Main
//! stream) never runs; VERA's own Urban Presence (`VeraUrban`) and Extras use
//! streams seeded by the map's seed; the generator draws only those streams;
//! and the preview's terrain variants, which the setup dialog draws from the
//! process frontend Main stream, draw from a Main stream seeded by that seed.
//! The game's own settings (VERA.INI's Ares setting and Options switches)
//! are not read: the files of the game folder, and of a mod when one is
//! chosen, decide.

use anyhow::{Context, Result, ensure};
use serde::Serialize;

use crate::map::rmg::RmgOptions;

/// The `[RandomMap]` key a `.SED` must name: without it the seed would be
/// the constructor's, which no player chose.
const SEED_KEY: &str = "Seed";
/// Widest `[Preview]` written; a wider one is halved until it fits. The
/// launcher and Choose Map show it scaled down, and the large sizes would
/// otherwise carry megabytes of preview.
const MAX_PREVIEW_WIDTH: u32 = 512;

/// The JSON a generation reports (docs/en/spawn.md, "Random maps").
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub(crate) struct RandomMapReport {
    /// The options' share code as this build writes it (with its version).
    pub code: String,
    /// SHA-256 of the file's bytes, lowercase hex.
    pub sha256: String,
    pub byte_length: usize,
    /// The options' seed; Fair Starts may have built the map from a later one.
    pub seed: u16,
    /// Start positions in the file, which is the options' player count.
    pub players: u32,
}

/// A generated map file and its report.
pub(crate) struct RandomMapFile {
    pub bytes: Vec<u8>,
    pub report: RandomMapReport,
}

/// Read a share code (`VR1-…`, any case) or `.SED` text with a
/// `[RandomMap]` section that names its `Seed`. Every option the Generate
/// Map dialog offers is accepted: theaters 0 to 3 (temperate, snow, urban,
/// desert), VERA's Urban Presence (`VeraUrban`, `UrbanPresence`), the
/// Neutral sliders and the Extras.
pub(crate) fn read_options(input: &str) -> Result<RmgOptions> {
    let text = input.trim();
    let options = if text
        .get(..4)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("VR1-"))
    {
        RmgOptions::default()
            .from_share_code(text, false)
            .map(|(options, _)| options)
            .context("the share code is damaged or cut short")?
    } else {
        // The INI reader drops a last line without a line feed, as the
        // game's does; text handed over by a launcher keeps it.
        let ini = crate::rules::ini_parser::IniFile::from_str(&format!("{text}\n"));
        let section = ini
            .section("RandomMap")
            .context("the input is neither a share code (VR1-…) nor .SED text with [RandomMap]")?;
        ensure!(
            section.is_present(SEED_KEY),
            "the .SED text names no [RandomMap] {SEED_KEY}"
        );
        let mut options = RmgOptions::default();
        options.apply_sed(&ini, false);
        options.normalize();
        options
    };
    ensure!(
        matches!(options.theater, 0..=3),
        "theater {} is not a random-map theater (0 temperate, 1 snow, 2 urban, 3 desert)",
        options.theater
    );
    Ok(options)
}

/// Resolve the mode and all generation inputs through the same owners used
/// by the process probe and ordinary Skirmish setup.
fn prepare_generation(
    assets: &mut crate::assets::asset_manager::AssetManager,
    rules: &crate::rules::process_owner::NativeRulesProcessOwner,
    options: &RmgOptions,
) -> Result<super::shell_random_map::PreparedRandomMapGeneration> {
    use super::shell_random_map::{RandomMapRulesPreparation, prepare_random_map_generation};
    let modes = crate::skirmish_modes::skirmish_modes_from_assets(assets)?;
    let mode = crate::skirmish_modes::default_skirmish_mode(&modes)
        .context("the selected mode catalog has no Skirmish game mode")?;
    ensure!(
        mode.random_maps_allowed,
        "GameMode={} in {} does not allow random maps",
        mode.id,
        assets.ini_roots().modes()
    );
    let mode_rules =
        crate::rules::retail_sources::select_mode_ini(assets, Some(&mode.override_file))
            .map_err(anyhow::Error::msg)
            .with_context(|| {
                format!(
                    "could not read GameMode={} rules ({})",
                    mode.id, mode.override_file
                )
            })?;
    prepare_random_map_generation(
        assets,
        options,
        RandomMapRulesPreparation::NetworkAgreement(Some(rules)),
        mode_rules.as_ref(),
    )
    .context("the random map's theater or rules are unavailable")
}

/// Generate the map `options` describe from the loaded game files and Rules
/// owner, as a multiplayer map file named `Random Map <seed>` for 2 to its
/// start count, with its preview and start header.
pub(crate) fn generate(
    assets: &mut crate::assets::asset_manager::AssetManager,
    rules: &crate::rules::process_owner::NativeRulesProcessOwner,
    options: &RmgOptions,
) -> Result<RandomMapFile> {
    let prepared = prepare_generation(assets, rules, options)?;
    let run = crate::map::rmg::build::generate_map(
        options,
        &prepared.settings,
        &prepared.resolved_inputs,
        &prepared.blocks,
        &crate::map::rmg::build::GenerationObjects::tech(&prepared.tech_types, prepared.ares),
    );
    let generated = run.map();
    ensure!(
        generated.unfilled_start_slots == 0,
        "the map has no room for {} of its {} players; try another seed or a larger size",
        generated.unfilled_start_slots,
        options.num_players
    );
    let seed = options.seed_u16();
    // The selector's table is the only draw the preview makes; a fresh
    // cache draws it from this seeded stream instead of the process's.
    let mut main = crate::sim::rng::MainRng::new(u64::from(seed)).draws();
    let preview = super::shell_random_map::rasterise_random_map(
        &generated.map_file,
        // No baked markers: the start header numbers the starts.
        &[],
        prepared.preview_inputs(),
        Some(assets),
        &mut main,
        &mut Default::default(),
    )
    .map(|mut image| {
        while image.width > MAX_PREVIEW_WIDTH {
            image = image.halved();
        }
        image
    });
    let starts = crate::app::loading::composition::scenario_start_staging(
        &generated.map_file,
        &generated.start_waypoints,
    )
    .preview_source_bounds();
    let players = generated.start_waypoints.len() as u32;
    let bytes = crate::map::map_export::multiplayer_map_text(
        &generated.map_file,
        &format!("Random Map {seed}"),
        2,
        players,
        preview
            .as_ref()
            .map(|image| crate::map::map_export::ExportPreview {
                width: image.width,
                height: image.height,
                rgba: &image.rgba,
            }),
        starts.as_ref(),
    )
    .into_bytes();
    Ok(RandomMapFile {
        report: RandomMapReport {
            code: options.share_code(false),
            sha256: crate::util::sha256::sha256_hex(&bytes),
            byte_length: bytes.len(),
            seed,
            players,
        },
        bytes,
    })
}

/// Read `input` ([`read_options`]), load the game folder `config` names with
/// the selected `active_mod` (`mods::launch_mod`), and generate its map.
pub(crate) fn generate_from_game(
    config: &crate::util::config::GameConfig,
    active_mod: Option<crate::app::mods::ActiveMod>,
    input: &str,
) -> Result<RandomMapFile> {
    let options = read_options(input)?;
    let (mut process, _, _) = crate::app::spawn_probe::load_process_sources(
        config,
        Default::default(),
        crate::app::frontend::startup_options::RetailStartupOptions::default().media_archive_mode,
        active_mod,
        // The game's files decide, whatever the player's own setting.
        crate::util::ares_launch::AresSetting::Auto,
        crate::util::kratos_launch::KratosSetting::Auto,
        crate::util::phobos_launch::PhobosSetting::Auto,
        false,
    )?;
    let (assets, rules, _) = process.manager_and_rules_with_tile_cache();
    let assets = assets.context("the game files are not loaded")?;
    assets.open_for_play();
    generate(
        assets,
        rules.context("the game's rules are not loaded")?,
        &options,
    )
}

/// Desktop `--generate-map`: the game folder comes from VERA.INI as for
/// play, the mod from VERA.INI unless `--mod` or `--no-mod` chooses. The
/// file is written beside `output` first and then renamed over it, so no
/// reader sees part of one.
#[cfg(not(all(target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn run_desktop(
    input: &str,
    output: &std::path::Path,
    mod_switch: Option<&crate::app::mods::ModSwitch>,
) -> Result<RandomMapReport> {
    let mut config = crate::util::config::GameConfig::load()?;
    // RA2 Mode's theaters, as the game the launcher starts plays them.
    config.use_ra2_mode(
        crate::app::spawn_probe::existing_profile(config.paths.settings_dir()).ra2_mode(),
    );
    let map = generate_from_game(
        &config,
        crate::app::mods::launch_mod(&config.paths, mod_switch).map_err(anyhow::Error::msg)?,
        input,
    )?;
    let mut partial = output.as_os_str().to_owned();
    partial.push(".part");
    let partial = std::path::PathBuf::from(partial);
    std::fs::write(&partial, &map.bytes)
        .and_then(|()| std::fs::rename(&partial, output))
        .with_context(|| format!("could not write {}", output.display()))?;
    Ok(map.report)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    const SMALL_SED: &str = "[RandomMap]\nWidth=0\nHeight=0\nNumPlayers=2\nSeed=4242\nMapType=1\nTheater=0\nVeraFair=yes";
    /// Every dialog option except Base Room and Sea Access, with VERA's
    /// Urban Presence and all town and neutral Extras on the urban theater.
    const FULL_URBAN_SED: &str = "[RandomMap]\nWidth=0\nHeight=0\nNumPlayers=2\nSeed=2025\nMapType=1\n\
        Theater=2\nTime=2\nRegionSize=45\nRuggedness=30\nAccessibility=60\nWaterAmount=25\n\
        Tiberium=60\nTiberiumLayout=3\nVegetation=20\nUrbanPresence=40\nVeraUrban=yes\n\
        Resources=2\nVeraFair=no\nVeraTechBuildings=20\nVeraDerelicts=15\nVeraDamage=25\n\
        VeraCivilians=20\nVeraAnimals=10\nVeraWild=5\nVeraOreVariant=2\nVeraTownVariant=3\n\
        VeraMood=4\nVeraRuins=1\nVeraCountryside=1\nVeraLandmark=1\nVeraFences=1\n\
        VeraCentreGems=1\nVeraFairTech=1\nVeraRoads=1\nVeraTownStyle=1";
    /// Desert and the two Extras that search the seeds, with Fair Starts.
    const DESERT_SEARCH_SED: &str = "[RandomMap]\nWidth=0\nHeight=0\nNumPlayers=2\nSeed=909\nMapType=1\n\
        Theater=3\nVeraFair=yes\nVeraBaseRoom=1\nVeraSeaAccess=1";

    #[test]
    fn a_sed_reads_as_its_share_code_and_its_last_line_counts() {
        // SMALL_SED ends without a line feed: VeraFair must still be read.
        let from_sed = read_options(SMALL_SED).unwrap();
        assert!(from_sed.fair_starts);
        let code = from_sed.share_code(false);
        assert_eq!(read_options(&code.to_lowercase()).unwrap(), from_sed);
    }

    #[test]
    fn every_random_map_option_is_read_and_survives_its_share_code() {
        for theater in 0..=3 {
            let sed = SMALL_SED.replace("Theater=0", &format!("Theater={theater}"));
            let parsed = read_options(&sed).unwrap();
            assert_eq!(parsed.theater, theater);
            assert_eq!(read_options(&parsed.share_code(false)).unwrap(), parsed);
        }

        use crate::map::rmg::extras::Extra;
        let sed = "[RandomMap]\n\
            Width=1\nHeight=1\nNumPlayers=4\nSeed=1234\nMapType=2\nTheater=3\n\
            Time=2\nRegionSize=42\nRuggedness=58\nAccessibility=67\nWaterAmount=24\n\
            Tiberium=73\nTiberiumLayout=11\nVegetation=29\nResources=2\n\
            UrbanPresence=64\nVeraUrban=yes\nVeraFair=yes\n\
            VeraTechBuildings=17\nVeraDerelicts=22\nVeraDamage=33\n\
            VeraCivilians=44\nVeraAnimals=55\nVeraWild=66\n\
            VeraOreVariant=4\nVeraTownVariant=5\nVeraMood=3\nVeraRuins=2\n\
            VeraCountryside=1\nVeraLandmark=1\nVeraFences=1\nVeraCentreGems=2\n\
            VeraFairTech=1\nVeraRoads=1\nVeraBaseRoom=1\nVeraSeaAccess=1\nVeraTownStyle=1\n";
        let options = read_options(sed).unwrap();
        assert_eq!(options.width, 1);
        assert_eq!(options.height, 1);
        assert_eq!(options.num_players, 4);
        assert_eq!(options.seed, 1234);
        assert_eq!(options.map_type, 2);
        assert_eq!(options.theater, 3);
        assert_eq!(options.time, 2);
        assert_eq!(options.region_size, 42);
        assert_eq!(options.ruggedness, 58);
        assert_eq!(options.accessibility, 67);
        assert_eq!(options.water_amount, 24);
        assert_eq!(options.tiberium, 73);
        assert_eq!(options.tiberium_layout, 11);
        assert_eq!(options.vegetation, 29);
        assert_eq!(options.resources, 2);
        assert_eq!(options.urban_presence, 64);
        assert!(options.urban_enabled);
        assert!(options.fair_starts);
        assert_eq!(options.tech_building_amount, 17);
        assert_eq!(options.derelict_amount, 22);
        assert_eq!(options.damage_amount, 33);
        assert_eq!(options.civilian_amount, 44);
        assert_eq!(options.animal_amount, 55);
        assert_eq!(options.wild_amount, 66);
        for (extra, value) in [
            (Extra::OreVariant, 4),
            (Extra::TownVariant, 5),
            (Extra::Mood, 3),
            (Extra::Ruins, 2),
            (Extra::Countryside, 1),
            (Extra::Landmark, 1),
            (Extra::Fences, 1),
            (Extra::CentreGems, 2),
            (Extra::FairTech, 1),
            (Extra::Roads, 1),
            (Extra::BaseRoom, 1),
            (Extra::SeaAccess, 1),
            (Extra::TownStyle, 1),
        ] {
            assert_eq!(options.extras.get(extra), value, "{}", extra.key());
        }
        let code = options.share_code(false);
        assert_eq!(read_options(&code.to_lowercase()).unwrap(), options);
    }

    #[test]
    fn unreadable_inputs_and_unsupported_theaters_are_refused() {
        let refused = |sed: &str| read_options(sed).unwrap_err().to_string();
        let unseeded = SMALL_SED.replace("Seed=4242\n", "");
        assert!(refused(&unseeded).contains("Seed"));
        assert!(read_options("VR1-ABCDE").is_err());
        assert!(refused("not a random map").contains("neither a share code"));
        let unknown = SMALL_SED.replace("Theater=0", "Theater=4");
        let error = refused(&unknown);
        assert!(error.contains("theater 4"));
        assert!(error.contains("0 temperate, 1 snow, 2 urban, 3 desert"));
    }

    /// The process sources of the retail install `RA2_DIR` names, loaded as
    /// the CLI loads them.
    fn retail_process() -> Option<crate::app::process_assets::ProcessAssets> {
        let (retail, _) = crate::rules::retail_ini_fixture::retail_assets()?;
        let root = std::env::temp_dir().join(format!("vera-random-map-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(
            root.join("VERA.INI"),
            format!("[Paths]\nGameDir={}\n", retail.display()),
        )
        .unwrap();
        let config =
            crate::util::config::GameConfig::load_from(&root, &root.join("vera20k")).unwrap();
        let (process, _, _) = crate::app::spawn_probe::load_process_sources(
            &config,
            Default::default(),
            crate::app::frontend::startup_options::RetailStartupOptions::default()
                .media_archive_mode,
            None,
            crate::util::ares_launch::AresSetting::Auto,
            crate::util::kratos_launch::KratosSetting::Auto,
            crate::util::phobos_launch::PhobosSetting::Auto,
            false,
        )
        .unwrap();
        Some(process)
    }

    fn generate_in(
        process: &mut crate::app::process_assets::ProcessAssets,
        input: &str,
    ) -> RandomMapFile {
        let (assets, rules, _) = process.manager_and_rules_with_tile_cache();
        generate(
            assets.unwrap(),
            rules.unwrap(),
            &read_options(input).unwrap(),
        )
        .unwrap()
    }

    /// The files every machine must write. A change to the generator, the
    /// preview or the writer changes these; so would a platform that builds
    /// another map, which is what rooms cannot survive.
    #[test]
    #[ignore = "slow; requires the retail install (RA2_DIR)"]
    fn generated_files_are_the_same_every_time_and_match_their_golden_digests() {
        let Some(mut process) = retail_process() else {
            return;
        };
        for (sed, sha256) in [
            (
                SMALL_SED,
                "0066181512d1026974f4341beeb009a564097ef43f086c050fa8758a527e618b",
            ),
            (
                "[RandomMap]\nWidth=1\nHeight=1\nNumPlayers=4\nSeed=777\nMapType=3\nTheater=1\nVeraFair=yes\n",
                "7c80e6340fc06c4e7b41bcc842052d2d2a2043d2e353aaea198031ba6913728f",
            ),
            (
                "[RandomMap]\nWidth=0\nHeight=0\nNumPlayers=3\nSeed=31\nMapType=0\nTheater=0\nWaterAmount=60\n",
                "96ec6b682d358acbca37aac15f511be7efdbd55f04b965a4bd71b95867259cab",
            ),
            (
                "[RandomMap]\nWidth=0\nHeight=0\nNumPlayers=4\nSeed=7\nMapType=2\nTheater=0\nWaterAmount=50\n",
                "a10ea7a50b230cdcc37a8e4e5715970a8d502ada912342621eb674c47a34e47e",
            ),
            (
                FULL_URBAN_SED,
                "12c4af6f05d6f5753ca6d7b4cd006d869627206fff14c21e8bfa93bbcfd42fa1",
            ),
            (
                DESERT_SEARCH_SED,
                "14b6b612f31cf810bd1eabc54a329d707e0d2117ff085235f8835e8c33ca6ebc",
            ),
        ] {
            let first = generate_in(&mut process, sed);
            let again = generate_in(&mut process, sed);
            assert!(first.bytes == again.bytes, "{sed}: two runs differ");
            // The code the report carries makes the same file.
            let from_code = generate_in(&mut process, &first.report.code);
            assert!(first.bytes == from_code.bytes, "{sed}: its code differs");
            assert_eq!(first.report.sha256, sha256, "{sed}");
        }
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn selected_mode_rules_reach_generation_and_its_random_map_gate() {
        let Some((retail, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let owner = crate::rules::retail_ini_fixture::retail_rules_owner(&assets);
        let startup = owner.startup_compatibility_projection().unwrap();
        let stock = startup.neutral_tech_buildings();
        assert!(
            stock.len() > 1,
            "retail must provide more than one neutral tech building"
        );
        let selected_type = &stock[0];
        let root = crate::map::source::test_support::TestDirectory::new("rmg-selected-mode");
        let mod_dir = root.path().join("Mods").join("Catalog");
        std::fs::create_dir_all(&mod_dir).unwrap();
        std::fs::write(mod_dir.join("mod.ini"), "[Files]\nModes=custom-modes.ini\n").unwrap();
        // FreeForAll-only catalogs are eligible too; no Battle row is invented.
        let roster = "[FreeForAll]\n12=GUI:Custom,STT:Custom,selected-mode.ini,standard,true\n";
        std::fs::write(mod_dir.join("custom-modes.ini"), roster).unwrap();
        std::fs::write(
            mod_dir.join("selected-mode.ini"),
            format!("[AI]\nNeutralTechBuildings={selected_type}\n"),
        )
        .unwrap();
        root.write(
            "VERA.INI",
            format!("[Paths]\nGameDir={}\nMod=Catalog\n", retail.display()).as_bytes(),
        );
        let config =
            crate::util::config::GameConfig::load_from(root.path(), &root.path().join("vera20k"))
                .unwrap();
        let load = || {
            crate::app::spawn_probe::load_process_sources(
                &config,
                Default::default(),
                crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
                crate::app::mods::launch_mod(&config.paths, None).unwrap(),
                crate::util::ares_launch::AresSetting::Auto,
                crate::util::kratos_launch::KratosSetting::Auto,
                crate::util::phobos_launch::PhobosSetting::Auto,
                false,
            )
            .unwrap()
            .0
        };
        let options = read_options(SMALL_SED).unwrap();
        let mut process = load();
        let (assets, rules, _) = process.manager_and_rules_with_tile_cache();
        let prepared = prepare_generation(assets.unwrap(), rules.unwrap(), &options).unwrap();
        assert_eq!(
            prepared
                .tech_types
                .iter()
                .map(|ty| ty.name.as_str())
                .collect::<Vec<_>>(),
            [selected_type.as_str()]
        );
        std::fs::write(
            mod_dir.join("custom-modes.ini"),
            roster.replace(",true", ",false"),
        )
        .unwrap();
        let mut refused = load();
        let (assets, rules, _) = refused.manager_and_rules_with_tile_cache();
        let error = prepare_generation(assets.unwrap(), rules.unwrap(), &options)
            .err()
            .expect("selected mode refuses random maps");
        assert!(error.to_string().contains("GameMode=12"));
        assert!(error.to_string().contains("does not allow random maps"));
    }

    /// Draws towns of generated maps as small isometric pictures for a person
    /// to look at: ground by kind, buildings by footprint, trees and foots.
    /// `VERA_TOWN_DUMP` names the folder (the temp folder's `vera-towns`
    /// otherwise), `VERA_TOWN_SEEDS` the seeds (comma-separated),
    /// `VERA_TOWN_SED` more `[RandomMap]` keys (`VeraTownStyle=1` for planned
    /// towns), `VERA_TOWN_SCALE` the pixels a cell and `VERA_TOWN_BLOCKS`
    /// lists the road pieces and the town catalogue.
    #[test]
    #[ignore = "picture tool; requires the retail install (RA2_DIR)"]
    fn town_layout_pictures() {
        let Some(mut process) = retail_process() else {
            return;
        };
        let dir = std::env::var_os("VERA_TOWN_DUMP")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::env::temp_dir().join("vera-towns"));
        std::fs::create_dir_all(&dir).unwrap();
        let seeds = std::env::var("VERA_TOWN_SEEDS").unwrap_or_else(|_| "101,202".into());
        let extra = std::env::var("VERA_TOWN_SED").unwrap_or_default();
        // Keys the extra text leaves out; the INI reader keeps a key's first
        // value.
        let base = "Width=2\nHeight=2\nNumPlayers=4\nMapType=3\nTheater=0\nWaterAmount=10\n\
                    UrbanPresence=60";
        for seed in seeds.split(',').filter_map(|value| value.trim().parse::<u16>().ok()) {
            let sed = format!("[RandomMap]\nSeed={seed}\nVeraUrban=yes\n{extra}\n{base}\n");
            let ini = crate::rules::ini_parser::IniFile::from_str(&sed);
            let mut options = RmgOptions::default();
            options.apply_sed(&ini, false);
            options.normalize();
            let (assets, rules, _) = process.manager_and_rules_with_tile_cache();
            let prepared = prepare_generation(assets.unwrap(), rules.unwrap(), &options).unwrap();
            let run = crate::map::rmg::build::generate_map(
                &options,
                &prepared.settings,
                &prepared.resolved_inputs,
                &prepared.blocks,
                &crate::map::rmg::build::GenerationObjects::tech(
                    &prepared.tech_types,
                    prepared.ares,
                ),
            );
            let path = dir.join(format!("town-{seed}.png"));
            draw_town_picture(&prepared, &run.map().map_file, &path);
            eprintln!("wrote {}", path.display());
        }
    }

    fn draw_town_picture(
        prepared: &super::super::shell_random_map::PreparedRandomMapGeneration,
        map: &crate::map::map_file::MapFile,
        path: &std::path::Path,
    ) {
        use crate::map::entities::EntityCategory;
        use crate::map::rmg::phases::shore::TileBlocks;
        let scale = std::env::var("VERA_TOWN_SCALE")
            .ok()
            .and_then(|value| value.parse::<i64>().ok())
            .unwrap_or(4)
            .clamp(1, 16);
        let ids = &prepared.resolved_inputs.ids;
        if std::env::var_os("VERA_TOWN_BLOCKS").is_some() {
            for entry in &prepared.settings.vera_urban.structures {
                eprintln!(
                    "catalog {} {:?}",
                    entry.name,
                    entry.footprint.as_ref().map(|f| f.len())
                );
            }
            for entry in &prepared.settings.vera_urban.props {
                eprintln!("prop {}", entry.name);
            }
            for (label, base, count) in [
                ("roads", ids.paved_roads, 21),
                ("ends", ids.paved_road_ends, 4),
                ("medians", ids.medians, 14),
                ("misc", ids.misc_pave, 14),
                ("pave", ids.pave, 1),
            ] {
                for k in 0..count {
                    if let Some(block) = prepared.blocks.block(base + k) {
                        let holes: String = block
                            .subtiles
                            .iter()
                            .map(|sub| if sub.is_some() { '#' } else { '.' })
                            .collect();
                        eprintln!("{label}+{k}: {}x{} {holes}", block.width, block.height);
                    }
                }
            }
        }
        let (mut min_sx, mut max_sx, mut max_sy) = (i64::MAX, i64::MIN, 0i64);
        for cell in &map.cells {
            let sx = i64::from(cell.rx) - i64::from(cell.ry);
            min_sx = min_sx.min(sx);
            max_sx = max_sx.max(sx);
            max_sy = max_sy.max(i64::from(cell.rx) + i64::from(cell.ry));
        }
        let min_sy = map
            .cells
            .iter()
            .map(|c| i64::from(c.rx) + i64::from(c.ry))
            .min()
            .unwrap_or(0);
        let width = ((max_sx - min_sx + 3) * scale) as u32;
        let height = ((max_sy - min_sy + 3) * scale / 2) as u32;
        let mut image = image::RgbImage::from_pixel(width, height, image::Rgb([0, 0, 0]));
        let mut plot = |rx: i64, ry: i64, color: [u8; 3], inset: i64| {
            let sx = (rx - ry - min_sx) * scale;
            let sy = (rx + ry - min_sy) * scale / 2;
            for dy in inset..scale - inset {
                for dx in 2 * inset..2 * scale - 2 * inset {
                    let (x, y) = (sx + dx, sy + dy);
                    if x >= 0 && y >= 0 && (x as u32) < width && (y as u32) < height {
                        image.put_pixel(x as u32, y as u32, image::Rgb(color));
                    }
                }
            }
        };
        let in_span =
            |tile: i32, base: i32, span: i32| base >= 0 && tile >= base && tile < base + span;
        for cell in &map.cells {
            let tile = cell.tile_index;
            let mut color = if ids.is_paved_road(tile) || ids.is_paved_road_end(tile) {
                [55, 55, 60]
            } else if in_span(tile, ids.medians, 14) {
                [150, 140, 70]
            } else if ids.is_misc_pave(tile) {
                [175, 170, 160]
            } else if ids.is_pave(tile) {
                [140, 138, 132]
            } else if in_span(tile, ids.water_base, 14) {
                [40, 70, 150]
            } else if ids.is_open_ground(tile) {
                [70, 110, 55]
            } else {
                [120, 95, 70]
            };
            let lift = i32::from(cell.z) * 6;
            for c in &mut color {
                *c = (i32::from(*c) + lift).min(255) as u8;
            }
            plot(i64::from(cell.rx), i64::from(cell.ry), color, 0);
        }
        let catalog = &prepared.settings.vera_urban;
        let footprint = |name: &str| -> Vec<(i16, i16)> {
            catalog
                .structures
                .iter()
                .chain(&catalog.props)
                .chain(&catalog.farms)
                .chain(&catalog.landmarks)
                .chain(&catalog.derelicts)
                .find(|s| s.name.eq_ignore_ascii_case(name))
                .and_then(|s| s.footprint.clone())
                .or_else(|| {
                    prepared
                        .tech_types
                        .iter()
                        .find(|t| t.name.eq_ignore_ascii_case(name))
                        .map(|t| t.footprint.clone())
                })
                .unwrap_or_else(|| vec![(0, 0)])
        };
        for overlay in &map.overlays {
            plot(
                i64::from(overlay.rx),
                i64::from(overlay.ry),
                [200, 170, 40],
                1,
            );
        }
        for object in &map.terrain_objects {
            plot(i64::from(object.rx), i64::from(object.ry), [20, 160, 40], 1);
        }
        for entity in &map.entities {
            let (x, y) = (i64::from(entity.cell_x), i64::from(entity.cell_y));
            match entity.category {
                EntityCategory::Structure => {
                    let hash = entity
                        .type_id
                        .bytes()
                        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(u32::from(b)));
                    let color = [
                        150 + (hash % 100) as u8,
                        60 + (hash / 100 % 120) as u8,
                        40 + (hash / 12000 % 80) as u8,
                    ];
                    let cells = footprint(&entity.type_id);
                    let single = cells.len() == 1;
                    for (dx, dy) in cells {
                        let c = if single { [230, 220, 90] } else { color };
                        plot(x + i64::from(dx), y + i64::from(dy), c, 0);
                    }
                }
                EntityCategory::Infantry => plot(x, y, [255, 255, 255], 1),
                _ => plot(x, y, [230, 60, 60], 1),
            }
        }
        for waypoint in map.waypoints.values() {
            for d in -1..=1 {
                plot(
                    i64::from(waypoint.rx) + d,
                    i64::from(waypoint.ry),
                    [255, 0, 255],
                    0,
                );
                plot(
                    i64::from(waypoint.rx),
                    i64::from(waypoint.ry) + d,
                    [255, 0, 255],
                    0,
                );
            }
        }
        image.save(path).unwrap();
    }
}
