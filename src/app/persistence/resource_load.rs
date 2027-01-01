//! Incoming resource preparation for the shared saved-game restore.
//!
//! Native LoadContent67E730 restores Rules675210 and Mouse5BDF70 before
//! hierarchy/postload. Saved VERA records carry these existing owners' inputs;
//! they never replay Full_Init, INI layering, map objects or AI installation.

use super::{CommittedLoadPresentation, PreparedLoad, PreparedLoadError, SaveRepository};
use crate::app::input::state::PreparedSavedLocalView;
use crate::app::loading::{init, init_helpers};
use crate::app::process_assets::ProcessAssets;
use crate::assets::asset_manager::AssetManager;
use crate::map::terrain::{TerrainGrid, build_terrain_grid_from_resolved};
use crate::map::theater::{self, BridgeMiddleTiles};
use crate::map::tile_variant_selector::TileVariantSelectorCache;
use crate::rules::native_processing::ProcessedRulesLayers;
use crate::rules::process_owner::NativeRulesProcessOwner;
use crate::sim::rng::MainRng;
use crate::sim::runtime::{SimResources, SimRuntime};
use crate::sim::snapshot::player_restore::StagedPlayerSave;
use crate::sim::snapshot::scenario_resources::SavedMapMetadata;
use crate::sim::world::Simulation;
use crate::ui::sidebar::power_bar_anim::PowerBarAnimState;

/// Borrowed preparation capabilities. The fallible candidate lends only the
/// required outgoing owners and publishes no mutations before commit.
pub(crate) struct SavedGamePreparationView<'a> {
    pub(crate) repository: &'a SaveRepository,
    pub(crate) current_simulation: Option<&'a Simulation>,
    pub(crate) frontend_main: &'a MainRng,
    pub(crate) rules_owner: &'a NativeRulesProcessOwner,
    pub(crate) tile_cache: &'a TileVariantSelectorCache,
    pub(crate) lighting: &'a crate::app::presentation::lighting::MatchLighting,
    pub(crate) load_clock: &'a dyn Fn() -> u64,
}

pub(crate) struct PreparedSavedGame {
    candidate: PreparedSavedResources,
    presentation: init::PresentationLoadAssets,
    terrain_grid: Option<TerrainGrid>,
}

/// Move-only candidate before GPU allocation. Production and the connected
/// retail restore tests use this exact preparation phase.
struct PreparedSavedResources {
    world: PreparedLoad,
    resources: SimResources,
    processed_rules: ProcessedRulesLayers,
    map: SavedMapMetadata,
    local_view: PreparedSavedLocalView,
    power_bar_anim: PowerBarAnimState,
    radar_events: crate::render::radar::ClientRadarEvents,
    radar_housing: Option<crate::sim::snapshot::saved_local_view::SavedRadarHousing>,
    credits_counter: Option<i32>,
    lighting: crate::map::lighting::SavedCellLighting,
    scheme_normal_rgb: [i32; 3],
    tile_cache: TileVariantSelectorCache,
    theater: theater::TheaterData,
    elapsed_clock: crate::app::match_runtime::frame_pacer::ScenarioElapsedClock,
    saved_laser_trails: Option<crate::sim::snapshot::SavedLaserTrails>,
}

pub(crate) struct CommittedSavedGame {
    pub(crate) map: SavedMapMetadata,
    pub(crate) presentation: init::PresentationLoadAssets,
    pub(crate) terrain_grid: Option<TerrainGrid>,
    pub(crate) local_view: PreparedSavedLocalView,
    pub(crate) power_bar_anim: PowerBarAnimState,
    pub(crate) radar_events: crate::render::radar::ClientRadarEvents,
    pub(crate) radar_housing: Option<crate::sim::snapshot::saved_local_view::SavedRadarHousing>,
    pub(crate) credits_counter: Option<i32>,
    pub(crate) details: CommittedLoadPresentation,
    pub(crate) elapsed_clock: crate::app::match_runtime::frame_pacer::ScenarioElapsedClock,
    pub(crate) saved_laser_trails: Option<crate::sim::snapshot::SavedLaserTrails>,
}

impl PreparedSavedResources {
    fn terrain_atlas(
        &self,
        assets: &AssetManager,
        grid: &TerrainGrid,
        gpu: &crate::render::gpu::GpuContext,
        batch: &crate::render::batch::BatchRenderer,
    ) -> Option<crate::render::tile_atlas::TileAtlas> {
        init_helpers::build_tile_atlas(
            assets,
            &self.theater.lookup,
            &self.theater.iso_palette,
            self.theater.extension,
            grid,
            self.resources.rules.combat_damage.terrain_deformation,
            gpu,
            batch,
        )
    }
}

impl PreparedSavedGame {
    pub(crate) fn from_repository(
        view: SavedGamePreparationView<'_>,
        assets: &mut AssetManager,
        path: &std::path::Path,
        gpu: &crate::render::gpu::GpuContext,
        batch: &crate::render::batch::BatchRenderer,
        detail_level: u32,
    ) -> Result<Self, PreparedLoadError> {
        let bytes = view
            .repository
            .read(path)
            .map_err(PreparedLoadError::ReadFile)?;
        assets.prepare_saved_load(|assets| {
            Self::prepare(&bytes, &view, assets, gpu, batch, detail_level)
        })
    }

    fn prepare_resources(
        bytes: &[u8],
        view: &SavedGamePreparationView<'_>,
        assets: &mut AssetManager,
    ) -> Result<PreparedSavedResources, PreparedLoadError> {
        let mut staged = StagedPlayerSave::load_for_player(bytes, vera20k_core::sim_drivers())?;
        let elapsed_clock =
            crate::app::match_runtime::frame_pacer::ScenarioElapsedClock::from_saved_accumulator(
                staged.saved_resources().map().elapsed_buckets(),
                (view.load_clock)(),
            );
        let mut saved_view = staged.take_local_view()?;
        let lighting = saved_view.take_lighting().ok_or(
            crate::sim::snapshot::saved_local_view::SavedLocalViewError::InvalidLighting {
                field: "missing Cell values",
            },
        )?;
        let power_bar_anim = PowerBarAnimState::from_saved(saved_view.take_power_bar().ok_or(
            crate::sim::snapshot::saved_local_view::SavedLocalViewError::MissingPowerBar,
        )?)?;
        let credits_counter = saved_view.take_credits_counter();
        let radar_housing = saved_view.take_radar_housing();
        let radar_events = crate::render::radar::ClientRadarEvents::from_saved(
            saved_view
                .take_radar_events()
                .ok_or(crate::render::radar::SavedRadarEventsError::Missing)?,
        )?;
        // MouseLoad5BDF70 preserves the four strip lists; no-init5BE9B0
        // resets their progress only. Hydration is fallible and borrows no
        // outgoing projection, so a rejected save cannot replace its order.
        let prepared = staged.prepare_world_with(
            saved_view,
            view.current_simulation,
            view.frontend_main,
            view.rules_owner,
            view.tile_cache,
            assets,
            |saved| {
                crate::app::input::camera::validate_saved_tactical_view(saved)
                    .map_err(PreparedLoadError::TacticalView)
            },
            |saved_sidebar_order, simulation, rules| {
                crate::app::sidebar_projection::prepare_saved_order(
                    saved_sidebar_order,
                    simulation,
                    rules,
                )
                .map_err(PreparedLoadError::SidebarOrder)
            },
        )?;
        let saved_laser_trails = prepared.saved_laser_trails;
        let theater_name = prepared.simulation.session().theater().to_owned();
        let local_view = PreparedSavedLocalView::new(
            prepared.local_view,
            &prepared.simulation,
            &prepared.resources.rules,
        )?;
        crate::app::presentation::lighting::validate_saved_lighting(
            &lighting,
            &prepared.simulation,
        )?;
        let world = PreparedLoad {
            simulation: prepared.simulation,
            map_restore: prepared.map_restore,
            sinking_waterlines: prepared.sinking_waterlines,
            anim_intensities: prepared.anim_intensities,
            tactical_view: prepared.tactical_view,
            sidebar_order: prepared.saved_sidebar_order,
        };
        // Shared user-load preparation reselected the incoming effects'
        // lighting before refreshing Anim conversions. The one Cell refresh
        // is staged below; outgoing process palettes remain unchanged.
        let scheme_normal_rgb = view
            .lighting
            .normal_scheme_for_user_load(view.current_simulation, &theater_name);
        Ok(PreparedSavedResources {
            world,
            resources: prepared.resources,
            processed_rules: prepared.processed_rules,
            map: prepared.map,
            local_view,
            power_bar_anim,
            radar_events,
            radar_housing,
            credits_counter,
            lighting,
            scheme_normal_rgb,
            tile_cache: prepared.tile_cache,
            theater: prepared.theater,
            elapsed_clock,
            saved_laser_trails,
        })
    }

    fn prepare(
        bytes: &[u8],
        view: &SavedGamePreparationView<'_>,
        assets: &mut AssetManager,
        gpu: &crate::render::gpu::GpuContext,
        batch: &crate::render::batch::BatchRenderer,
        detail_level: u32,
    ) -> Result<Self, PreparedLoadError> {
        let candidate = Self::prepare_resources(bytes, view, assets)?;
        let PreparedSavedResources {
            world,
            resources,
            map,
            theater,
            lighting,
            scheme_normal_rgb,
            ..
        } = &candidate;
        let rules = &resources.rules;
        let theater_name = &world.simulation.session().theater();
        let terrain = world
            .simulation
            .resolved_terrain()
            .expect("prepared world terrain");
        let terrain_grid =
            build_terrain_grid_from_resolved(terrain, BridgeMiddleTiles::from_theater(theater));
        let csf = Some(
            init::load_csf(assets)
                .map_err(|error| PreparedLoadError::Resources(error.to_string()))?,
        );
        #[cfg(not(target_os = "horizon"))]
        let tile_atlas = candidate.terrain_atlas(assets, &terrain_grid, gpu, batch);
        #[cfg(target_os = "horizon")]
        let tile_atlas = None;
        let manifest = init_helpers::build_presentation_manifest(
            &world.simulation,
            assets,
            gpu,
            batch,
            theater.extension,
            theater_name,
            Some(rules),
            map.house_colors(),
            Some(&theater.unit_palette),
            Some(&theater.iso_palette),
        )
        .map_err(|error| PreparedLoadError::Resources(format!("{error:#}")))?;
        let overlays = crate::app::frontend::skirmish::build_overlay_presentation(
            terrain.has_high_bridge_tiles(),
            &world.map_restore.occupied_overlays,
            map.terrain_objects(),
            assets,
            gpu,
            batch,
            theater.extension,
            theater_name,
            rules,
            map.house_colors(),
            Some(&theater.iso_palette),
            Some(&theater.unit_palette),
            Some(&theater.tiberium_palette),
            // The browser build's: rubble for the match's building types alone.
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            Some(&crate::render::sprite_atlas_demand::sim_match_object_types(
                &world.simulation,
                rules,
            )),
        );
        let mut presentation = init_helpers::finish_presentation_assets(
            false,
            gpu,
            batch,
            assets,
            &world.simulation,
            rules,
            terrain,
            map.lighting(),
            detail_level,
            tile_atlas,
            manifest,
            overlays,
            map.house_colors().clone(),
            csf,
        )
        .map_err(|error| PreparedLoadError::Resources(error.to_string()))?;
        presentation
            .lighting_grid
            .stage_saved_local_lighting(lighting, *scheme_normal_rgb);
        Ok(Self {
            candidate,
            presentation,
            terrain_grid: Some(terrain_grid),
        })
    }

    /// Horizon defers the large terrain allocation until the old map is gone.
    #[cfg(target_os = "horizon")]
    pub(crate) fn with_terrain_atlas(
        mut self,
        assets: &AssetManager,
        gpu: &crate::render::gpu::GpuContext,
        batch: &crate::render::batch::BatchRenderer,
    ) -> Result<Self, PreparedLoadError> {
        let grid = self.terrain_grid.as_ref().expect("prepared terrain grid");
        self.presentation.tile_atlas = self.candidate.terrain_atlas(assets, grid, gpu, batch);
        if gpu.device_lost().is_some() {
            return Err(PreparedLoadError::Resources(
                "graphics device lost while preparing saved game".into(),
            ));
        }
        Ok(self)
    }

    pub(crate) fn native_tiberium_stats(
        &self,
    ) -> crate::sim::ore_growth::NativeTiberiumRebuildStats {
        self.candidate.world.native_tiberium_stats()
    }

    /// Synchronous commit follows preparation without any intervening process
    /// mutation. Retain the live cache/dummy identities and rebind both grids;
    /// no outgoing rules, map cache or UI projection survives by accident.
    pub(crate) fn commit_into(
        self,
        process: &mut ProcessAssets,
        process_main: &MainRng,
        runtime: &mut crate::app::match_runtime::sim_host::SimHost,
    ) -> CommittedSavedGame {
        let PreparedSavedResources {
            world,
            mut resources,
            processed_rules,
            map,
            local_view,
            power_bar_anim,
            radar_events,
            radar_housing,
            credits_counter,
            tile_cache,
            elapsed_clock,
            saved_laser_trails,
            ..
        } = self.candidate;
        let dummy = process.shared_cell_dummy.clone();
        let (owner, cache, _) = process.native_rules_mut_with_tile_cache();
        cache
            .adopt_prepared(tile_cache)
            .expect("synchronous saved-load selector adoption");
        owner
            .expect("prepared process Rules owner")
            .install_saved_scenario_rules(processed_rules);
        let selector = cache.selector();
        let (mut simulation, details) = world.into_committed(dummy.clone(), process_main);
        simulation.bind_tile_variant_selector(selector.clone());
        let template = resources
            .terrain_template
            .as_mut()
            .expect("prepared saved terrain");
        template.bind_shared_cell_dummy(dummy);
        template.bind_tile_variant_selector(selector);
        runtime.install(Some(SimRuntime {
            simulation,
            resources: resources.into(),
        }));
        CommittedSavedGame {
            map,
            presentation: self.presentation,
            terrain_grid: self.terrain_grid,
            local_view,
            power_bar_anim,
            radar_events,
            radar_housing,
            credits_counter,
            details,
            elapsed_clock,
            saved_laser_trails,
        }
    }
}

#[cfg(all(test, tests_app))]
#[path = "resource_load_tests.rs"]
mod tests;
