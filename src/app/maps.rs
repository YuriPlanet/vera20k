//! The maps the menus offer (`AppState::maps`): the scenario catalog that
//! Choose Map and the setup pages list, the game types (`MPModes`), the
//! online map library and VERA's own map pictures. All four are read at
//! start-up and live for the whole run.
//!
//! The parts keep their state private and change only through the
//! operations here. What a change means for the pages, such as the rows a
//! kept map moved ([`CatalogRemap`]), comes back as data for the caller to
//! apply ([`crate::app::shell_maps`]).

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use crate::app::map_library::{LibraryNews, MapLibrary, OnlineMap};
use crate::app::map_picture::MapPictures;
use crate::app::scenario_catalog::ScenarioCatalog;
use crate::assets::asset_manager::AssetManager;
use crate::map::preview::DecodedPreview;
use crate::skirmish_modes::SkirmishGameMode;
use crate::ui::skirmish_shell::{ChooseMapModalLayout, ChooseMapModalState, ChooseMapPromptKind};
use crate::util::time::Instant;

/// The maps the menus offer, in four parts.
pub struct Maps {
    /// Scenario records and their projected shell map entries (F11): one
    /// owner, projection re-derived on every mutation so indices cannot drift.
    catalog: ScenarioCatalog,
    /// MPModes rows used by the native Choose Map modal.
    modes: SkirmishModes,
    /// The online map library's catalog and Choose Map's map download.
    library: MapLibrary,
    /// VERA's own map pictures for the setup screens' previews.
    pictures: MapPictures,
}

/// The game types (`MPModes`) the menus list, read once at start-up and
/// never changed.
pub struct SkirmishModes {
    rows: Vec<SkirmishGameMode>,
}

impl SkirmishModes {
    /// The rows in `MPModes` order.
    pub fn rows(&self) -> &[SkirmishGameMode] {
        &self.rows
    }
}

/// The catalog rows a kept map moved: an existing local row won over the
/// superseded Online row for the same bytes, which left the catalog.
/// Every index into the catalog the menus hold moves with it, in one step
/// (`shell_maps::remap_catalog_rows`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CatalogRemap {
    /// The Online row that left, numbered as before the keep.
    removed: usize,
    /// The local row that won, numbered as after it.
    index: usize,
}

impl CatalogRemap {
    /// The Online row `removed` left; the local row `index` won.
    pub fn new(removed: usize, index: usize) -> Self {
        Self { removed, index }
    }

    /// Where the catalog row `old`, numbered as before the keep, is now:
    /// the removed Online row's place is the local row's, and each row
    /// after it moves up one.
    pub fn row(self, old: usize) -> usize {
        if old == self.removed {
            self.index
        } else {
            old - usize::from(old > self.removed)
        }
    }
}

/// What keeping a downloaded or received map did to the catalog.
pub struct KeptRow {
    /// The kept file.
    pub path: PathBuf,
    /// The kept file's row.
    pub index: usize,
    /// The Online row for these bytes before the keep, if there was one.
    pub online: Option<usize>,
    /// Set when the keep removed that Online row.
    pub remap: Option<CatalogRemap>,
    /// The Online row's star moved to the kept file's row.
    pub stars_moved: bool,
}

impl Maps {
    /// The catalog and the game types start-up read; the library and the
    /// pictures start empty.
    pub fn new(catalog: ScenarioCatalog, modes: Vec<SkirmishGameMode>) -> Self {
        Self {
            catalog,
            modes: SkirmishModes { rows: modes },
            library: MapLibrary::default(),
            pictures: MapPictures::default(),
        }
    }

    pub fn catalog(&self) -> &ScenarioCatalog {
        &self.catalog
    }

    /// Install the catalog and game types loaded after the first frame.
    pub fn install_startup(&mut self, catalog: ScenarioCatalog, modes: Vec<SkirmishGameMode>) {
        self.catalog = catalog;
        self.modes = SkirmishModes { rows: modes };
    }

    /// The game types in `MPModes` order.
    pub fn modes(&self) -> &[SkirmishGameMode] {
        self.modes.rows()
    }

    pub fn library(&self) -> &MapLibrary {
        &self.library
    }

    pub fn pictures(&self) -> &MapPictures {
        &self.pictures
    }

    /// The library entry behind the catalog row `record_index`, if that row
    /// is an Online one.
    pub fn online_map(&self, record_index: usize) -> Option<&OnlineMap> {
        self.library
            .online_map(self.catalog.records().get(record_index)?)
    }

    /// A new language, or the String Keys switch, changed what the maps'
    /// title labels answer.
    pub fn relabel(&mut self, csf: &crate::assets::csf_file::CsfFile) {
        crate::map::scenario_sources::relabel_records(&mut self.catalog.records_mut(), csf);
    }

    /// Create Random Map's OK: the catalog's one random-map row, listed and
    /// highlighted in `chooser` ([`ChooseMapModalState::create_random_map`]).
    /// The row's index, or `None` when the chooser refuses a random map.
    pub fn create_random_map(
        &mut self,
        chooser: &mut ChooseMapModalState,
        display_name: &str,
        player_capacity: i32,
        layout: &ChooseMapModalLayout,
    ) -> Option<usize> {
        // F11: the catalog's mutation guard re-projects the shell map entries
        // on drop, so the loadable-map projection can never drift from the
        // records — the old hand-patch by name-position is gone.
        let mut records = self.catalog.records_mut();
        chooser.create_random_map(
            &mut records,
            self.modes.rows(),
            display_name,
            player_capacity,
            layout,
        )
    }

    /// Skirmish map hot reload: a fresh scan's records replace the catalog,
    /// preserving any active generated random-map sentinel row (`RandMap.Sed`),
    /// and the library's rows join them again
    /// ([`Self::append_online_records`]).
    pub fn replace_catalog(
        &mut self,
        mut records: Vec<crate::map::skirmish_scenarios::SkirmishScenarioRecord>,
    ) {
        use crate::map::skirmish_scenarios::SkirmishScenarioKind;

        let has_sentinel = records
            .iter()
            .any(|record| record.kind == SkirmishScenarioKind::RandomMapSentinel);
        if !has_sentinel
            && let Some(mut sentinel) = self
                .catalog
                .records()
                .iter()
                .find(|record| record.kind == SkirmishScenarioKind::RandomMapSentinel)
                .cloned()
        {
            sentinel.source_ordinal = records.len();
            records.push(sentinel);
        }
        self.catalog = ScenarioCatalog::from_records(records);
    }

    /// Starts the library's reads once the player is online, and takes the
    /// catalog and its categories as they arrive.
    pub fn poll_library(
        &mut self,
        config: &crate::app::config::Config,
        assets: Option<&AssetManager>,
        online: bool,
    ) -> LibraryNews {
        self.library
            .poll_reads(&mut self.catalog, config, assets, online)
    }

    /// Skirmish map hot reload: adds the library's missing rows to the rebuilt
    /// catalog and presents maps already on disk under their playable local
    /// names; true when a star moved to a local row. A library poll does the
    /// same when the library's catalog arrives ([`Self::poll_library`]).
    pub fn append_online_records(
        &mut self,
        config: &crate::app::config::Config,
        assets: Option<&AssetManager>,
    ) -> bool {
        self.library
            .append_online_records(&mut self.catalog, config, assets)
    }

    /// The running download, once it has ended: the map's SHA-256 and its
    /// bytes, or why it failed.
    pub fn take_finished_download(&mut self) -> Option<(String, anyhow::Result<Vec<u8>>)> {
        self.library.take_finished_download()
    }

    /// Download in Use Map's box: fetch the Online map of the catalog row
    /// `record_index` while the box waits. What the box says next, or
    /// `None` when that row is no Online map.
    pub fn start_download(
        &mut self,
        record_index: Option<usize>,
    ) -> Option<ChooseMapPromptKind> {
        let map = record_index
            .and_then(|index| self.online_map(index))
            .cloned()?;
        Some(self.library.start_download(map))
    }

    /// Cancel in the box, or the box closing: drop a running download.
    pub fn cancel_download(&mut self) {
        self.library.cancel_download();
    }

    /// The stars from earlier runs, read as Choose Map opens
    /// ([`MapLibrary::read_favorites`]).
    pub fn read_favorites(
        &mut self,
        config: &crate::app::config::Config,
    ) -> BTreeSet<String> {
        self.library.read_favorites(config)
    }

    /// Star or unstar a map. The library owns the stars; saving them is
    /// [`MapLibrary::save_favorites`].
    pub fn set_favorite(&mut self, key: String, starred: bool) {
        self.library.set_favorite(key, starred);
    }

    /// Keeps a downloaded or received map in VERA's Maps folder `maps_dir`
    /// ([`crate::map::source::keep_received_map`]) and lists it: the
    /// library row for these bytes becomes the kept file's row, and a file
    /// that no row names yet gets one.
    pub fn keep_map(
        &mut self,
        maps_dir: &Path,
        ra2_dir: &Path,
        assets: Option<&AssetManager>,
        host_file: &str,
        bytes: &[u8],
    ) -> anyhow::Result<KeptRow> {
        self.library.keep(
            &mut self.catalog,
            maps_dir,
            ra2_dir,
            assets,
            host_file,
            bytes,
        )
    }

    /// The kept picture of the catalog's map `map_index`, or, when the screen
    /// draws pictures (`draw`), a run that draws it
    /// ([`MapPictures::picture_for_map`]).
    pub fn picture_for_map(
        &mut self,
        config: &crate::app::config::Config,
        mods: &crate::app::mods::Mods,
        process_assets: &crate::app::process_assets::ProcessAssets,
        map_index: usize,
        draw: bool,
    ) -> Option<DecodedPreview> {
        self.pictures
            .picture_for_map(config, mods, process_assets, &self.catalog, map_index, draw)
    }

    /// Takes a finished picture run and starts the next while the menus show
    /// (`menus_shown`). The next poll, and whether a new picture was drawn.
    pub fn poll_pictures(
        &mut self,
        platform: &crate::app::PlatformState,
        settings: &crate::app::persistence::options_profile::RetailOptionsProfile,
        menus_shown: bool,
    ) -> (Option<Instant>, bool) {
        #[cfg(target_os = "android")]
        {
            self.pictures.poll_helper(platform, settings, menus_shown)
        }
        #[cfg(not(target_os = "android"))]
        {
            self.pictures.poll(platform, settings, menus_shown)
        }
    }

    /// Stop the picture run as the game quits
    /// ([`crate::app::map_picture::stop_for_exit`]).
    pub fn stop_pictures_for_exit(&mut self) {
        crate::app::map_picture::stop_for_exit(&mut self.pictures);
    }
}
