// Copyright (c) 2026 Halvor Nikolai Rusten and VERA20K contributors.
// SPDX-License-Identifier: GPL-3.0-only
// Additional GPLv3 Section 7 terms apply where applicable; see LEGAL.md.

//! Engine-side player-save resource preparation and world restoration.
//!
//! Single owner of the GPU-free, client-free player-save restore path shared
//! by `app::persistence::resource_load` (which adds local-view/UI hydration
//! and GPU allocation) and `sim::snapshot::release_save_tests` (which proves
//! every frozen player save migrates, restores, ticks and re-saves cleanly
//! without compiling `app` or `net`).

use crate::assets::asset_manager::AssetManager;
use crate::map::resolved_terrain::{ResolvedTerrainGrid, SavedTerrainError, SharedCellDummy};
use crate::map::theater::{self, TheaterData};
use crate::map::tile_variant_selector::TileVariantSelectorCache;
use crate::rules::asset_binding::{bind_rules_art_metadata, bind_rules_asset_closure};
use crate::rules::error::RulesError;
use crate::rules::native_processing::ProcessedRulesLayers;
use crate::rules::process_owner::NativeRulesProcessOwner;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_asset_catalog::TerrainAssetLoadPhase;
use crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig;
use crate::sim::production::FactoryRestoreError;
use crate::sim::rng::{MainRng, SimRng};
use crate::sim::runtime::SimResources;
use crate::sim::snapshot::migration::{self, CONVERTED_RULES_HASH, MigrationError};
use crate::sim::snapshot::saved_local_view::SavedLocalView;
use crate::sim::snapshot::scenario_resources::{SavedMapMetadata, SavedScenarioResources};
use crate::sim::snapshot::{
    GameSnapshot, PlayerSaveCells, SavedLaserTrails, SavedSidebarOrder, SavedTacticalView,
    SnapshotError, SnapshotMapRestoreOutput, SnapshotRestoreError,
};
use crate::sim::world::{Simulation, SnapshotProcessState};

/// Errors produced by engine-side saved resource and world preparation.
#[derive(Debug, thiserror::Error)]
pub enum PlayerSavePrepareError {
    #[error(transparent)]
    Snapshot(#[from] SnapshotError),
    #[error(transparent)]
    Migration(#[from] MigrationError),
    #[error(transparent)]
    Restore(SnapshotRestoreError),
    #[error(transparent)]
    FactoryState(#[from] FactoryRestoreError),
    #[error("saved game resources are unavailable: {0}")]
    Resources(String),
    #[error(transparent)]
    Rules(#[from] RulesError),
    #[error(transparent)]
    Terrain(#[from] SavedTerrainError),
}

impl From<SnapshotRestoreError> for PlayerSavePrepareError {
    fn from(error: SnapshotRestoreError) -> Self {
        match error {
            SnapshotRestoreError::Factory(source) => Self::FactoryState(source),
            other => Self::Restore(other),
        }
    }
}

/// Whether the game now open reads the files the save was made with. The Ares
/// answer comes first: it changes how the art INI parses, so the same file
/// read the other way has another digest.
fn check_same_game(
    rules_owner: &NativeRulesProcessOwner,
    processed: &ProcessedRulesLayers,
    fixed_art_hash: u64,
) -> Result<(), PlayerSavePrepareError> {
    rules_owner.check_saved_ares(processed)?;
    if fixed_art_hash != rules_owner.fixed_art().content_hash() {
        return Err(SnapshotError::ArtMismatch.into());
    }
    Ok(())
}

/// Project a save's retained rules and bind this game's art and assets.
fn bind_saved_rules(
    rules_owner: &NativeRulesProcessOwner,
    processed: &ProcessedRulesLayers,
    scheduler_anim_roots: &[String],
    phase: TerrainAssetLoadPhase,
    assets: &AssetManager,
    theater_extension: &str,
    theater_name: &str,
) -> Result<RuleSet, PlayerSavePrepareError> {
    let mut rules = rules_owner.project_saved_scenario_rules(processed)?;
    bind_rules_art_metadata(
        &mut rules,
        rules_owner.fixed_art(),
        assets,
        theater_extension,
        theater_name,
    );
    bind_rules_asset_closure(
        &mut rules,
        scheduler_anim_roots,
        &[],
        assets,
        theater_extension,
        theater_name,
        phase,
    )
    .map_err(|error| PlayerSavePrepareError::Resources(error.to_string()))?;
    Ok(rules)
}

/// The rules of a match that was saved and loaded `loads` times, made from
/// the rules `fresh` it began with. A load reads the images of its Types
/// again, which can change what the match runs on
/// ([`ProcessedRulesLayers::restore_object_image_loads`]), so a replay that
/// continues a saved game repeats it. `rules_owner` holds the fresh match's
/// processed rules.
pub fn rules_after_loads(
    rules_owner: &NativeRulesProcessOwner,
    fresh: &RuleSet,
    loads: u32,
    assets: &AssetManager,
    theater_name: &str,
) -> anyhow::Result<RuleSet> {
    use crate::util::save_codec;
    use anyhow::Context;

    let retained = rules_owner
        .saved_scenario_rules()
        .context("the match has no rules to load")?;
    let mut processed: ProcessedRulesLayers =
        save_codec::deserialize(&save_codec::serialize(retained)?)?;
    for _ in 0..loads {
        processed.restore_object_image_loads(theater_name)?;
    }
    let roots: Vec<String> = fresh.art().scheduler_anim_types().iter().cloned().collect();
    let extension = theater::theater_extension(theater_name)
        .with_context(|| format!("unknown theater {theater_name}"))?;
    Ok(bind_saved_rules(
        rules_owner,
        &processed,
        &roots,
        if loads == 0 {
            TerrainAssetLoadPhase::VerifySaved
        } else {
            TerrainAssetLoadPhase::Saved
        },
        assets,
        extension,
        theater_name,
    )?)
}

/// Decoded player-save envelope before theater/rules binding and world restore.
///
/// The app caller takes and validates client-only local-view fields before
/// calling [`Self::prepare_world_with`], preserving exact error precedence
/// while sharing one engine preparation owner.
pub struct StagedPlayerSave {
    snapshot: GameSnapshot,
    saved: SavedScenarioResources,
    local_view: Option<SavedLocalView>,
}

impl StagedPlayerSave {
    /// Decodes a player save with the drivers of the crates above
    /// (`vera20k_core::sim_drivers()`): the world restore needs the module
    /// driver to re-create the save's modules and the team scripts to take
    /// over its teams, and the match needs the commander driver to run its
    /// VERA AI commanders.
    pub fn load(
        bytes: &[u8],
        drivers: crate::sim::drivers::SimDrivers,
    ) -> Result<Self, PlayerSavePrepareError> {
        let mut snapshot = GameSnapshot::load_with_resources(bytes)?;
        snapshot.attach_drivers(drivers);
        let saved = snapshot
            .take_scenario_resources()
            .ok_or(SnapshotError::MissingScenarioResources)?;
        Ok(Self {
            snapshot,
            saved,
            local_view: None,
        })
    }

    /// Decode a player save for an ordinary load. A supported older layout is
    /// converted to this build's layout in memory; the source file is left
    /// untouched so a player can load old saves without choosing Convert first.
    pub fn load_for_player(
        bytes: &[u8],
        drivers: crate::sim::drivers::SimDrivers,
    ) -> Result<Self, PlayerSavePrepareError> {
        let header = GameSnapshot::read_metadata(bytes)?;
        if header.is_compatible() || !migration::supports(&header) {
            return Self::load(bytes, drivers);
        }
        log::info!(
            "Loading older-layout save {:?} ({:#010x}) into layout {:#010x} in memory",
            header.description,
            header.layout,
            migration::CURRENT
        );
        let converted = migration::migrate_named(bytes.to_vec(), &header.description)?;
        Self::load(&converted, drivers)
    }

    pub fn saved_resources(&self) -> &SavedScenarioResources {
        &self.saved
    }

    /// Extract the saved client local-view payload once, preserving
    /// `MissingLocalView` ordering with respect to the caller's load clock.
    pub fn take_local_view(&mut self) -> Result<SavedLocalView, SnapshotError> {
        if let Some(local_view) = self.local_view.take() {
            return Ok(local_view);
        }
        self.snapshot
            .take_local_view()
            .ok_or(SnapshotError::MissingLocalView)
    }

    /// Validate saved resources, bind theater/art/asset closures, and restore
    /// the candidate [`Simulation`] and [`SimResources`] without mutating any
    /// outgoing process owner.
    pub fn prepare_world(
        mut self,
        current_simulation: Option<&Simulation>,
        frontend_main: &MainRng,
        rules_owner: &NativeRulesProcessOwner,
        tile_cache: &TileVariantSelectorCache,
        assets: &mut AssetManager,
    ) -> Result<PreparedPlayerSave<Option<SavedSidebarOrder>>, PlayerSavePrepareError> {
        let local_view = self.take_local_view()?;
        self.prepare_world_with(
            local_view,
            current_simulation,
            frontend_main,
            rules_owner,
            tile_cache,
            assets,
            |_| Ok(()),
            |saved_sidebar_order, _, _| Ok(saved_sidebar_order),
        )
    }

    /// Engine preparation with client validation hooks run at their exact
    /// native/legacy error-precedence points: `validate_tactical_view` runs
    /// before `restore_player_world`, and `prepare_sidebar` runs after
    /// `restore_player_world` and before `bind_saved_template_assets`.
    pub fn prepare_world_with<S, E>(
        self,
        local_view: SavedLocalView,
        current_simulation: Option<&Simulation>,
        frontend_main: &MainRng,
        rules_owner: &NativeRulesProcessOwner,
        tile_cache: &TileVariantSelectorCache,
        assets: &mut AssetManager,
        validate_tactical_view: impl FnOnce(&SavedTacticalView) -> Result<(), E>,
        prepare_sidebar: impl FnOnce(Option<SavedSidebarOrder>, &Simulation, &RuleSet) -> Result<S, E>,
    ) -> Result<PreparedPlayerSave<S>, E>
    where
        E: From<PlayerSavePrepareError>,
    {
        let Self {
            mut snapshot,
            mut saved,
            local_view: _,
        } = self;
        let saved_laser_trails = snapshot.take_saved_laser_trails();
        check_same_game(rules_owner, saved.processed_rules(), saved.fixed_art_hash())?;
        saved
            .terrain()
            .validate()
            .map_err(PlayerSavePrepareError::from)?;
        if saved.terrain().dimensions()
            != (
                snapshot.session().map_width(),
                snapshot.session().map_height(),
            )
        {
            return Err(PlayerSavePrepareError::Resources(
                "saved terrain and scenario dimensions disagree".into(),
            )
            .into());
        }
        let theater_name = snapshot.session().theater().to_owned();
        let theater = theater::load_theater_with_bundled_ice(
            assets,
            &theater_name,
            saved.map().uses_bundled_ice(),
            false,
        )
        .map_err(|error| PlayerSavePrepareError::Resources(format!("{error:#}")))?
        .ok_or_else(|| {
            PlayerSavePrepareError::Resources(format!("cannot load theater {theater_name}"))
        })?;
        let rules = bind_saved_rules(
            rules_owner,
            saved.processed_rules(),
            saved.scheduler_anim_roots(),
            TerrainAssetLoadPhase::VerifySaved,
            assets,
            theater.extension,
            &theater_name,
        )?;
        // Asset-dependent simulation metadata participates in this digest.
        // Check the saved rules after binding the incoming assets. Ordinary
        // single-player loads keep their retained processed rules, but an
        // offline profile must still match its original digest. Rebuilding
        // terrain below can legitimately change that digest.
        let expected = rules.simulation_config_hash();
        if snapshot.rules_hash != expected && snapshot.rules_hash != CONVERTED_RULES_HASH {
            if rules.match_cheat().is_some() {
                return Err(PlayerSavePrepareError::from(SnapshotError::RulesMismatch {
                    expected,
                    found: snapshot.rules_hash,
                })
                .into());
            }
            if !rules.matches_save_without_newest_parts(snapshot.layout, snapshot.rules_hash) {
                log::warn!(
                    "Player save ({:#010x}) has rules digest {:#018x}, current digest is {:#018x}; \
                     loading its retained processed rules",
                    snapshot.layout,
                    snapshot.rules_hash,
                    expected
                );
            }
        }
        // Native family TypeLoad mutates retained image history after raw
        // fields arrive (Terrain71E211/18, Infantry5249AD/B4). Validate the
        // pre-load resource digest first, then derive the runtime projection
        // from this same incoming record. Outgoing authority remains borrowed.
        saved
            .restore_object_image_loads(&theater_name)
            .map_err(PlayerSavePrepareError::from)?;
        // OverlayLoad5FEB45 and MouseLoad5BE668 can replace the restored
        // shape policy. Refresh this immutable projection from the same
        // incoming record, rather than retaining its pre-load registry.
        let rules = bind_saved_rules(
            rules_owner,
            saved.processed_rules(),
            saved.scheduler_anim_roots(),
            TerrainAssetLoadPhase::Saved,
            assets,
            theater.extension,
            &theater_name,
        )?;
        // Only a live-value capture can run the native user-file Cell reset.
        // Baseline-only headless payloads remain on their separate adapter.
        let saved_land = saved
            .terrain()
            .user_load_land_values()
            .map_err(PlayerSavePrepareError::from)?;
        let (mut resources, processed_rules, map) = saved
            .into_restored_parts(rules, SharedCellDummy::fresh())
            .map_err(PlayerSavePrepareError::from)?;
        let terrain_speed = TerrainSpeedConfig::from_general(
            resources.rules.general.tracked_uphill,
            resources.rules.general.tracked_downhill,
            resources.rules.general.wheeled_uphill,
            resources.rules.general.wheeled_downhill,
        );
        let mut tile_cache = tile_cache.detached();
        let saved_sidebar_order = snapshot.sidebar_order().cloned();
        let tactical_view = snapshot.tactical_view().cloned();
        if let Some(saved) = tactical_view.as_ref() {
            validate_tactical_view(saved)?;
        }
        let mut sinking_waterlines = std::mem::take(&mut snapshot.sinking_waterlines);
        let mut anim_intensities = std::mem::take(&mut snapshot.anim_intensities);
        let (simulation, map_restore) = {
            let rules = &resources.rules;
            let overlay_types = rules.overlay_registry();
            let mut bind_loaded_cells =
                |terrain: &mut ResolvedTerrainGrid, main: &mut SimRng, size_width: i32| {
                    let mut draw = || main.next_u32();
                    let mut selector = tile_cache.begin_load(&mut draw);
                    terrain
                        .finish_loaded_assets(
                            &theater,
                            assets,
                            &rules.terrain_rules,
                            overlay_types,
                            true,
                            rules.general.cliff_back_impassability,
                            size_width,
                            &mut selector,
                        )
                        .map_err(|error| error.to_string())
                };
            let process = current_simulation.map_or(
                SnapshotProcessState::Cold(frontend_main),
                SnapshotProcessState::Live,
            );
            let terrain_template = resources
                .terrain_template
                .as_ref()
                .expect("saved terrain restored")
                .clone();
            snapshot
                .restore_player_world_after_digest_check(
                    process,
                    rules,
                    terrain_template,
                    terrain_speed,
                    PlayerSaveCells::Saved {
                        land: saved_land,
                        prepare_assets: &mut bind_loaded_cells,
                    },
                )
                .map_err(PlayerSavePrepareError::from)?
        };
        // A render cache can retain an outgoing ID until its next sweep. Only
        // restored entity identities may re-enter the new presentation owner;
        // do not infer +3CA from current height or from the sinking byte.
        sinking_waterlines.retain(|(id, _)| simulation.entities().contains(*id));
        anim_intensities.retain(|(id, _)| simulation.anim(*id).is_some());
        let sidebar_order = prepare_sidebar(saved_sidebar_order, &simulation, &resources.rules)?;
        {
            let SimResources {
                rules,
                terrain_template,
                ..
            } = &mut resources;
            terrain_template
                .as_mut()
                .expect("saved terrain restored")
                .bind_saved_template_assets(
                    &theater,
                    assets,
                    &rules.terrain_rules,
                    rules.overlay_registry(),
                    true,
                    rules.general.cliff_back_impassability,
                    tile_cache.selector(),
                )
                .map_err(PlayerSavePrepareError::from)?;
        }
        Ok(PreparedPlayerSave {
            simulation,
            map_restore,
            resources,
            processed_rules,
            map,
            tile_cache,
            theater,
            local_view,
            sinking_waterlines,
            anim_intensities,
            saved_sidebar_order: sidebar_order,
            tactical_view,
            saved_laser_trails,
        })
    }
}

/// Validated, cache-rebuilt player-save candidate ready for infallible commit.
pub struct PreparedPlayerSave<S = Option<SavedSidebarOrder>> {
    pub simulation: Simulation,
    pub map_restore: SnapshotMapRestoreOutput,
    pub resources: SimResources,
    pub processed_rules: ProcessedRulesLayers,
    pub map: SavedMapMetadata,
    pub tile_cache: TileVariantSelectorCache,
    pub theater: TheaterData,
    pub local_view: SavedLocalView,
    pub sinking_waterlines: Vec<(u64, i16)>,
    pub anim_intensities: Vec<(u64, i32)>,
    pub saved_sidebar_order: S,
    pub tactical_view: Option<SavedTacticalView>,
    /// Presentation-owned Phobos LaserTrail state stored on saved objects.
    pub saved_laser_trails: Option<SavedLaserTrails>,
}

/// Commit a restored player-save [`Simulation`] onto the live process dummy
/// and `MainRng`, matching `LoadGame67E6C4`'s post-validation handoff.
pub fn commit_restored_simulation(
    mut simulation: Simulation,
    live_dummy: SharedCellDummy,
    process_main: &MainRng,
) -> Simulation {
    let _canonical = live_dummy.attach_canonical();
    live_dummy.adopt_prepared_load_state(&simulation.effective_shared_cell_dummy());
    simulation.bind_shared_cell_dummy(live_dummy);
    simulation.install_fresh_process_main(process_main);
    // Original successful LoadGame67E6C4 publishes A8ED5C=1 after the
    // fallible content/read tail. Failed preparation never changes it.
    simulation.publish_scenario_started();
    // A loaded match draws its turns as a new match does
    // (`world::turn_streams`): a save does not carry the switch.
    simulation.separate_turn_streams(true);
    simulation
}

#[cfg(all(test, tests_sim_snapshot))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::process_owner::NativeScenarioRulesPrefix;

    /// One art INI with Ares syntax has two digests, with Ares and without.
    /// The refusal still names Ares, not other game files.
    #[test]
    fn an_ares_change_is_named_before_the_art_it_also_changes() {
        let owner = |ares: bool, art: &str| {
            let _ares_way = crate::rules::ares_switch::read_ares_way(ares);
            let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
                IniFile::empty(),
                None,
                IniFile::from_str(art),
                std::sync::Arc::default(),
                std::sync::Arc::default(),
            )
            .unwrap();
            owner
                .load_scenario(NativeScenarioRulesPrefix::NonCampaign(None), &IniFile::empty())
                .unwrap();
            owner
        };
        let art = "[BASE]\nHeight=4\n[TANK]:[BASE]\nVoxel=yes\n";
        let (stock, ares) = (owner(false, art), owner(true, art));
        assert_ne!(
            stock.fixed_art().content_hash(),
            ares.fixed_art().content_hash()
        );
        let check = |from: &NativeRulesProcessOwner, into: &NativeRulesProcessOwner| {
            let saved = from.saved_scenario_rules().unwrap();
            check_same_game(into, saved, from.fixed_art().content_hash())
        };
        assert!(check(&stock, &stock).is_ok());
        assert!(check(&ares, &ares).is_ok());
        for (from, into, with_ares) in [(&ares, &stock, true), (&stock, &ares, false)] {
            assert!(matches!(
                check(from, into),
                Err(PlayerSavePrepareError::Rules(RulesError::SavedAresMismatch {
                    saved_with_ares
                })) if saved_with_ares == with_ares
            ));
        }
        let other = owner(false, "[TANK]\nVoxel=yes\n");
        assert!(matches!(
            check(&other, &stock),
            Err(PlayerSavePrepareError::Snapshot(SnapshotError::ArtMismatch))
        ));
    }
}
