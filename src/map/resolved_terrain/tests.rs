use super::build::{
    TerrainBuildProjection, TileMetadata, apply_canonical_land_to_metadata,
    apply_land_type_semantics, apply_selected_presentation_metadata,
    canonical_ramp_from_slope_type, classify_overlay_effects, cliff_back_normal_reclass_applies,
    height_in_pixels_from_tmp, materialize_map_load_cells, merge_tmp_file_metadata,
    merge_tmp_metadata, ordinary_variant_selection_enabled,
};
use super::cliffs::DestroyableCliffFamily;
use super::tubes::{AUTO_TUBE_DIRECTIONS, build_auto_low_bridge_tubes};
use super::*;
use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};
use crate::assets::mix_hash::mix_hash;
use crate::assets::tmp_file::TmpTile;
use crate::map::overlay::TerrainObject;
use crate::map::tube_facts::TubeSource;
use crate::rules::ini_parser::IniFile;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::terrain_rules::TerrainRules;
use crate::util::native_random::TestStream;
use crate::util::save_codec;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub struct Gsi0404AssetDirectory(PathBuf);

impl Gsi0404AssetDirectory {
    fn new() -> Self {
        static NEXT_DIRECTORY: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let sequence = NEXT_DIRECTORY.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system clock follows Unix epoch")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "vera20k-gsi-04-04-{}-{nonce}-{sequence}",
            std::process::id()
        ));
        std::fs::create_dir(&path).expect("create GSI-04.04 asset directory");
        Self(path)
    }

    fn path(&self) -> &Path {
        &self.0
    }

    fn write(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.0.join(name), bytes).expect("write GSI-04.04 asset fixture");
    }
}

impl Drop for Gsi0404AssetDirectory {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn gsi_04_04_mix_bytes(entry_name: &str, body: &[u8]) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&0u16.to_le_bytes());
    data.extend_from_slice(&1u16.to_le_bytes());
    data.extend_from_slice(&(body.len() as u32).to_le_bytes());
    data.extend_from_slice(&mix_hash(entry_name).to_le_bytes());
    data.extend_from_slice(&0u32.to_le_bytes());
    data.extend_from_slice(&(body.len() as u32).to_le_bytes());
    data.extend_from_slice(body);
    data
}

fn gsi_04_04_asset_manager_with_loose_tmp(
    tmp_filename: &str,
    tmp_bytes: &[u8],
) -> (Gsi0404AssetDirectory, AssetManager) {
    let directory = Gsi0404AssetDirectory::new();
    let empty_mix = gsi_04_04_mix_bytes("gsi0404.bin", b"fixture");
    for name in [
        "ra2md.mix",
        "ra2.mix",
        "cachemd.mix",
        "cache.mix",
        "localmd.mix",
        "local.mix",
        "conqmd.mix",
        "conquer.mix",
        "cameomd.mix",
        "cameo.mix",
        "mapsmd03.mix",
        "multimd.mix",
        "movmd03.mix",
    ] {
        directory.write(name, &empty_mix);
    }
    directory.write(tmp_filename, tmp_bytes);
    let manager = AssetManager::new(
        directory.path(),
        MediaArchiveMode::Numbered { media_index: 2 },
    )
    .expect("construct synthetic retail archive stack");
    (directory, manager)
}

pub fn gsi_04_02_last_tiles_tmp_bytes(
    terrain_type: u8,
    radar_left: [u8; 3],
    radar_right: [u8; 3],
) -> Vec<u8> {
    let mut data = Vec::new();
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&1u32.to_le_bytes());
    data.extend_from_slice(&8u32.to_le_bytes());
    data.extend_from_slice(&4u32.to_le_bytes());
    data.extend_from_slice(&20u32.to_le_bytes());
    data.extend_from_slice(&[0u8; 40]);
    data.push(3);
    data.push(terrain_type);
    data.push(0);
    data.extend_from_slice(&radar_left);
    data.extend_from_slice(&radar_right);
    data.extend_from_slice(&[0u8; 3]);
    data.extend(1u8..=16);
    data
}

pub fn gsi_04_02_last_tiles_theater() -> TheaterData {
    synthetic_lat_theater_from_ini(
        b"[General]\nRoughTile=2\nClearToRoughLat=3\n\
          [TileSet0000]\nTilesInSet=3\nFileName=base\nSetName=Clear\n\
          [TileSet0001]\nTilesInSet=5\nLastTilesInSet=2\nFileName=old\nSetName=Clear\n\
          [TileSet0002]\nTilesInSet=1\nFileName=rough\nSetName=Rough\n\
          [TileSet0003]\nTilesInSet=16\nFileName=lat\nSetName=Rough LAT\n",
    )
}

pub fn gsi_04_02_asset_manager_with_loose_tmps(
    files: &[(&str, &[u8])],
) -> (Gsi0404AssetDirectory, AssetManager) {
    let directory = Gsi0404AssetDirectory::new();
    let empty_mix = gsi_04_04_mix_bytes("gsi0402.bin", b"fixture");
    for name in [
        "ra2md.mix",
        "ra2.mix",
        "cachemd.mix",
        "cache.mix",
        "localmd.mix",
        "local.mix",
        "conqmd.mix",
        "conquer.mix",
        "cameomd.mix",
        "cameo.mix",
        "mapsmd03.mix",
        "multimd.mix",
        "movmd03.mix",
    ] {
        directory.write(name, &empty_mix);
    }
    for &(name, bytes) in files {
        directory.write(name, bytes);
    }
    let manager = AssetManager::new(
        directory.path(),
        MediaArchiveMode::Numbered { media_index: 2 },
    )
    .expect("construct compatibility-translation asset stack");
    (directory, manager)
}

pub fn make_map(
    cells: Vec<MapCell>,
    overlays: Vec<OverlayEntry>,
    terrain_objects: Vec<TerrainObject>,
) -> MapFile {
    MapFile {
        header: crate::map::map_file::MapHeader {
            theater: "TEMPERATE".to_string(),
            fill: "Clear".to_string(),
            level: 0,
            width: 4,
            height: 4,
            local_left: 0,
            local_top: 0,
            local_width: 4,
            local_height: 4,
        },
        basic: crate::map::basic::BasicSection::default(),
        ranking: crate::map::ranking::RankingSection::default(),
        preview: crate::map::preview::PreviewSection::default(),
        cells,
        iso_map_pack_lookups: Vec::new(),
        entities: Vec::new(),
        overlays,
        authored_overlay_packs: crate::map::map_file::AuthoredOverlayPackSlot::empty(),
        smudges: Vec::new(),
        terrain_objects,
        waypoints: HashMap::new(),
        tags: HashMap::new(),
        triggers: HashMap::new(),
        events: HashMap::new(),
        actions: HashMap::new(),
        local_variables: HashMap::new(),
        special_flags: crate::map::basic::SpecialFlagsSection::default(),
        ini: IniFile::from_str(""),
    }
}

mod cliff_back_tests;
mod grid_allocation_tests;
mod overlay_land_tests;
mod road_slope_tests;
mod tile_anims_tests;
mod tile_presentation_tests;
mod tubes_tests;

fn synthetic_theater_with_wood_bridge_set() -> TheaterData {
    let ini = b"[TileSet0000]\nTilesInSet=10\nFileName=clear\nSetName=Clear\n\n\
                [TileSet0001]\nTilesInSet=20\nFileName=wood\nSetName=Wood Bridge\n";
    let lookup = crate::map::theater::parse_tileset_ini(ini, "tem").unwrap();
    let empty_palette = crate::assets::pal_file::Palette::from_bytes(&[0u8; 768])
        .expect("768-byte zero palette parses");
    TheaterData {
        lookup,
        iso_palette: empty_palette.clone(),
        unit_palette: empty_palette.clone(),
        tiberium_palette: empty_palette,
        extension: "tem",
        ini_data: Vec::new(),
        bridge_set: None,
        wood_bridge_set: Some(1),
        slope_set_pieces: None,
        high_bridge_rim_tiles: crate::map::bridge_rim_tiles::HighBridgeRimTiles::ABSENT,
        tunnels: None,
        track_tunnels: None,
        dirt_tunnels: None,
        dirt_track_tunnels: None,
        automatic_tube_bases: [-1; 4],
        cliff_ranges: crate::map::theater::TheaterCliffRanges::default(),
        rmg_tiles: crate::map::theater::RmgTileKeys::default(),
        ice_sets: None,
        terrain_files: crate::map::theater::TerrainFiles::GameFolder,
    }
}

pub fn synthetic_theater_from_ini(ini: &[u8]) -> TheaterData {
    let lookup = crate::map::theater::parse_tileset_ini(ini, "tem").unwrap();
    let empty_palette = crate::assets::pal_file::Palette::from_bytes(&[0u8; 768])
        .expect("768-byte zero palette parses");
    TheaterData {
        lookup,
        iso_palette: empty_palette.clone(),
        unit_palette: empty_palette.clone(),
        tiberium_palette: empty_palette,
        extension: "tem",
        ini_data: ini.to_vec(),
        bridge_set: None,
        wood_bridge_set: None,
        slope_set_pieces: None,
        high_bridge_rim_tiles: crate::map::bridge_rim_tiles::HighBridgeRimTiles::ABSENT,
        tunnels: None,
        track_tunnels: None,
        dirt_tunnels: None,
        dirt_track_tunnels: None,
        automatic_tube_bases: [-1; 4],
        cliff_ranges: crate::map::theater::TheaterCliffRanges::default(),
        rmg_tiles: crate::map::theater::RmgTileKeys::default(),
        ice_sets: None,
        terrain_files: crate::map::theater::TerrainFiles::GameFolder,
    }
}

/// [`synthetic_theater_from_ini`] with the RMG/LAT globals theater init
/// resolves from its `[General]` section.
fn synthetic_lat_theater_from_ini(ini: &[u8]) -> TheaterData {
    let mut theater = synthetic_theater_from_ini(ini);
    let parsed = IniFile::from_bytes(ini).expect("synthetic theater INI parses");
    theater.rmg_tiles = crate::map::theater::resolve_rmg_tile_keys(
        &theater.lookup,
        parsed.section("General"),
        None,
    );
    theater
}

fn synthetic_automatic_shell_theater() -> TheaterData {
    let mut theater = synthetic_theater_from_ini(
        b"[TileSet0000]\nTilesInSet=5\nFileName=tunnel\nSetName=Tunnels\n\n\
          [TileSet0001]\nTilesInSet=5\nFileName=track\nSetName=Track Tunnels\n\n\
          [TileSet0002]\nTilesInSet=5\nFileName=dirt\nSetName=Dirt Tunnels\n\n\
          [TileSet0003]\nTilesInSet=5\nFileName=dtunn\nSetName=Dirt Track Tunnels\n",
    );
    theater.tunnels = Some(0);
    theater.track_tunnels = Some(1);
    theater.dirt_tunnels = Some(2);
    theater.dirt_track_tunnels = Some(3);
    theater.automatic_tube_bases = [0, 5, 10, 15];
    theater
}

fn make_test_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
    test_flat_cell(rx, ry)
}

#[derive(Default)]
struct LoadRecalcTestEffects {
    tube_requests: Vec<AutomaticTubeRequest>,
    tube_allocation: Option<AutomaticTubeAllocation>,
    requests: Vec<TerrainTileAnimation>,
    fail: bool,
}

impl LoadCellRecalcEffects for LoadRecalcTestEffects {
    type Error = &'static str;

    fn allocate_automatic_tube(
        &mut self,
        request: AutomaticTubeRequest,
    ) -> Result<AutomaticTubeAllocation, Self::Error> {
        self.tube_requests.push(request);
        Ok(self
            .tube_allocation
            .unwrap_or(AutomaticTubeAllocation::AllocationNull))
    }

    fn construct_terrain_attached_anim(
        &mut self,
        request: &TerrainTileAnimation,
    ) -> Result<(), Self::Error> {
        self.requests.push(request.clone());
        if self.fail {
            Err("fixture failure")
        } else {
            Ok(())
        }
    }
}

include!("recalc_native_tests.rs");
include!("saved_terrain_tests.rs");

#[test]
fn spatial_rect_upgrade_terrain_replay_cells_regional_roundtrip() {
    let (width, height) = (5u16, 3u16);
    let cells = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| {
            let mut cell = test_flat_cell(x, y);
            cell.tileset_index = Some((x + y) as u16);
            cell.zone_type = (x % 4) as u8;
            cell.land_type = (y % 3) as u8;
            cell.filled_clear = x == width - 1;
            cell.ground_walk_blocked = y == height - 1;
            cell
        })
        .collect();
    let mut grid = ResolvedTerrainGrid::from_cells(width, height, cells);
    assert!(grid.enable_regional_storage(8));
    let summary = grid.regional_storage_summary();
    assert_eq!(summary.map(|(tile, _, _)| tile), Some(8));
    let before: Vec<_> = grid.cells().iter().cloned().collect();
    let before_hot: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| grid.hot_cell_at(x, y).expect("allocated hot cell"))
        .collect();
    assert_eq!(
        before_hot,
        (0..grid.cells().len())
            .map(|index| grid.hot_cell(index))
            .collect::<Vec<_>>()
    );
    let saved = grid.replay_cells();
    let bytes = save_codec::serialize(&saved).unwrap();
    let decoded: ReplayCells = save_codec::deserialize(&bytes).unwrap();
    {
        let cell = grid.cell_mut_for_test(width - 1, height - 1).unwrap();
        cell.zone_type = 7;
        cell.land_type = 9;
        cell.tileset_index = Some(42);
        cell.filled_clear = true;
        cell.ground_walk_blocked = true;
    }
    assert_ne!(grid.cells().iter().cloned().collect::<Vec<_>>(), before);
    let changed_hot = grid.hot_cell_at(width - 1, height - 1).expect("mutated hot cell");
    assert_ne!(changed_hot, before_hot[before_hot.len() - 1]);
    assert!(grid.resume_replay_cells(&decoded));
    assert_eq!(grid.cells().iter().cloned().collect::<Vec<_>>(), before);
    let restored_hot: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| grid.hot_cell_at(x, y).expect("restored hot cell"))
        .collect();
    assert_eq!(restored_hot, before_hot);
    assert_eq!(
        (0..grid.cells().len())
            .map(|index| grid.hot_cell(index))
            .collect::<Vec<_>>(),
        before_hot
    );
    assert_eq!(grid.regional_storage_summary(), summary);
    assert_eq!(grid.cells().len(), usize::from(width) * usize::from(height));
    let other = ResolvedTerrainGrid::from_cells(
        4,
        3,
        (0..3)
            .flat_map(|y| (0..4).map(move |x| test_flat_cell(x, y)))
            .collect(),
    );
    let wrong = other.replay_cells();
    assert!(!grid.resume_replay_cells(&wrong));
    assert_eq!(grid.cells().iter().cloned().collect::<Vec<_>>(), before);
    let after_wrong_hot: Vec<_> = (0..height)
        .flat_map(|y| (0..width).map(move |x| (x, y)))
        .map(|(x, y)| grid.hot_cell_at(x, y).expect("hot cell after refused shape"))
        .collect();
    assert_eq!(after_wrong_hot, before_hot);
    assert_eq!(
        (0..grid.cells().len())
            .map(|index| grid.hot_cell(index))
            .collect::<Vec<_>>(),
        before_hot
    );
    assert_eq!(grid.regional_storage_summary(), summary);
}

/// Land rows for the CliffBack fixtures: Clear and Road authored, every
/// SpeedType at the 1.0 default, and Rock unauthored, so the CliffBack Rock
/// takes the zero row: wheel-impassable, ground-blocked and unbuildable.
fn clear_and_road_rules() -> TerrainRules {
    TerrainRules::from_ini(&IniFile::from_str(
        "[Clear]\nBuildable=yes\n[Road]\nBuildable=yes\n",
    ))
}

fn anim_cell(rx: u16, ry: u16, tile_index: i32, sub_tile: u8, z: u8) -> MapCell {
    MapCell {
        legacy_ice_byte: 0,
        rx,
        ry,
        tile_index,
        sub_tile,
        z,
    }
}

/// 19x13 tile8 regional storage has six physical tiles (3 columns, 2 rows).
/// Mutations cover both sides of every seam and the last row/column; the
/// replay checks keep the native `ReplayCells` len-only wire contract and
/// prove cold, hot and regional storage stay untouched on a wrong-length
/// replay. A same-length 13x19 replay cannot be rejected by the native
/// len-only wire; shape/world identity rejection belongs to
/// `spatial_core::terrain_snapshot::SpatialTerrainSnapshot`.
#[test]
fn spatial_rect_upgrade_terrain_replay_cells_multi_tile_19x13_tile8() {
    use crate::rules::terrain_rules::SpeedCostProfile;

    const WIDTH: u16 = 19;
    const HEIGHT: u16 = 13;
    const TILE: u16 = 8;
    const CELL_COUNT: usize = (WIDTH as usize) * (HEIGHT as usize);
    const TILE_COUNT: usize = 6;
    const TARGETS: [(u16, u16); 18] = [
        (7, 4),
        (8, 4),
        (15, 10),
        (16, 10),
        (3, 7),
        (3, 8),
        (17, 7),
        (0, 12),
        (9, 12),
        (17, 12),
        (18, 0),
        (18, 6),
        (18, 11),
        (0, 0),
        (6, 6),
        (14, 1),
        (12, 9),
        (18, 12),
    ];

    let index_of = |x: u16, y: u16| usize::from(y) * usize::from(WIDTH) + usize::from(x);
    assert_eq!(index_of(18, 12), CELL_COUNT - 1);

    let cells: Vec<ResolvedTerrainCell> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| {
            let mut cell = test_flat_cell(x, y);
            cell.tileset_index = Some((x * 3 + y) as u16);
            cell.filled_clear = (x + y) % 2 == 0;
            cell.land_type = ((x + 2 * y) % 5) as u8;
            cell.zone_type = ((x + 3 * y) % 8) as u8;
            cell.ground_walk_blocked = (x * 5 + y) % 7 == 0;
            cell.speed_costs = if (x + y) % 3 == 0 {
                SpeedCostProfile::ZERO
            } else {
                SpeedCostProfile::default()
            };
            cell
        })
        .collect();
    assert_eq!(cells.len(), CELL_COUNT);

    let mut grid = ResolvedTerrainGrid::from_cells(WIDTH, HEIGHT, cells);
    assert!(grid.enable_regional_storage(TILE));
    let summary = grid.regional_storage_summary();
    assert_eq!(summary, Some((TILE, TILE_COUNT, CELL_COUNT)));

    let before_cells: Vec<ResolvedTerrainCell> = grid.cells().iter().cloned().collect();
    let before_hot: Vec<HotTerrainCell> = (0..CELL_COUNT).map(|i| grid.hot_cell(i)).collect();
    let before_hot_at: Vec<HotTerrainCell> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| grid.hot_cell_at(x, y).expect("allocated multi-tile hot cell"))
        .collect();
    assert_eq!(before_hot_at, before_hot);
    for (index, cold) in before_cells.iter().enumerate() {
        assert_eq!(before_hot[index], HotTerrainCell::of(cold));
    }

    let saved = grid.replay_cells();
    let bytes = save_codec::serialize(&saved).expect("serialize multi-tile replay cells");
    let decoded: ReplayCells =
        save_codec::deserialize(&bytes).expect("deserialize multi-tile replay cells");

    for &(x, y) in &TARGETS {
        let index = index_of(x, y);
        let cell = grid.cell_mut_for_test(x, y).expect("multi-tile target cell exists");
        assert_eq!((cell.rx, cell.ry), (x, y));
        cell.tileset_index = Some(300 + index as u16);
        cell.filled_clear = !cell.filled_clear;
        cell.land_type = (cell.land_type + 1) % 8;
        cell.zone_type = (cell.zone_type + 1) % 8;
        cell.ground_walk_blocked = !cell.ground_walk_blocked;
        cell.speed_costs = if cell.speed_costs == SpeedCostProfile::ZERO {
            SpeedCostProfile::default()
        } else {
            SpeedCostProfile::ZERO
        };
        assert_ne!(grid.cells()[index], before_cells[index]);
        let changed_hot = grid.hot_cell(index);
        assert_ne!(
            changed_hot, before_hot[index],
            "target {x},{y} hot must change"
        );
        assert_eq!(grid.hot_cell_at(x, y), Some(changed_hot));
        assert_eq!(changed_hot, HotTerrainCell::of(&grid.cells()[index]));
    }

    let mutated_cells: Vec<ResolvedTerrainCell> = grid.cells().iter().cloned().collect();
    assert_ne!(mutated_cells, before_cells);
    let target_indices: Vec<usize> = TARGETS.iter().map(|&(x, y)| index_of(x, y)).collect();
    for index in 0..CELL_COUNT {
        let expected_cold = if target_indices.contains(&index) {
            &mutated_cells[index]
        } else {
            &before_cells[index]
        };
        assert_eq!(grid.cells()[index], *expected_cold);
        let hot = grid.hot_cell(index);
        assert_eq!(hot, HotTerrainCell::of(expected_cold));
        let x = (index % usize::from(WIDTH)) as u16;
        let y = (index / usize::from(WIDTH)) as u16;
        assert_eq!(grid.hot_cell_at(x, y), Some(hot));
    }
    assert_eq!(grid.regional_storage_summary(), summary);

    let before_refresh_hot: Vec<HotTerrainCell> =
        (0..CELL_COUNT).map(|i| grid.hot_cell(i)).collect();
    grid.refresh_hot_cells();
    let refreshed_hot: Vec<HotTerrainCell> = (0..CELL_COUNT).map(|i| grid.hot_cell(i)).collect();
    assert_eq!(before_refresh_hot, refreshed_hot);
    for (index, cold) in mutated_cells.iter().enumerate() {
        assert_eq!(refreshed_hot[index], HotTerrainCell::of(cold));
    }
    let refreshed_hot_at: Vec<HotTerrainCell> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| grid.hot_cell_at(x, y).expect("refreshed hot cell"))
        .collect();
    assert_eq!(refreshed_hot_at, refreshed_hot);
    assert_eq!(grid.regional_storage_summary(), summary);

    // Wrong-length replays (shorter and longer) must be refused before any
    // mutable access to cold storage, hot column or regional layout.
    let wrong_short = ResolvedTerrainGrid::from_cells(
        18,
        13,
        (0..13)
            .flat_map(|y| (0..18).map(move |x| test_flat_cell(x, y)))
            .collect(),
    );
    let wrong_long = ResolvedTerrainGrid::from_cells(
        20,
        13,
        (0..13)
            .flat_map(|y| (0..20).map(move |x| test_flat_cell(x, y)))
            .collect(),
    );
    let writes_before_wrong = grid.cells().writes();
    for wrong in [wrong_short.replay_cells(), wrong_long.replay_cells()] {
        assert!(!grid.resume_replay_cells(&wrong));
        assert_eq!(
            grid.cells().iter().cloned().collect::<Vec<_>>(),
            mutated_cells
        );
        assert_eq!(
            (0..CELL_COUNT)
                .map(|i| grid.hot_cell(i))
                .collect::<Vec<_>>(),
            refreshed_hot
        );
        assert_eq!(
            (0..HEIGHT)
                .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
                .map(|(x, y)| grid.hot_cell_at(x, y).expect("hot cell after refused replay"))
                .collect::<Vec<_>>(),
            refreshed_hot
        );
        assert_eq!(grid.regional_storage_summary(), summary);
        assert_eq!(grid.cells().writes(), writes_before_wrong);
        assert!(grid.enable_regional_storage(TILE));
        assert_eq!(grid.cells().writes(), writes_before_wrong);
    }

    assert!(grid.resume_replay_cells(&decoded));
    assert_eq!(
        grid.cells().iter().cloned().collect::<Vec<_>>(),
        before_cells
    );
    let restored_hot: Vec<HotTerrainCell> = (0..CELL_COUNT).map(|i| grid.hot_cell(i)).collect();
    assert_eq!(restored_hot, before_hot);
    let restored_hot_at: Vec<HotTerrainCell> = (0..HEIGHT)
        .flat_map(|y| (0..WIDTH).map(move |x| (x, y)))
        .map(|(x, y)| grid.hot_cell_at(x, y).expect("restored hot cell"))
        .collect();
    assert_eq!(restored_hot_at, before_hot);
    for (index, cold) in grid.cells().iter().enumerate() {
        assert_eq!(restored_hot[index], HotTerrainCell::of(cold));
    }
    assert_eq!(grid.regional_storage_summary(), summary);
    assert_eq!(grid.cells().len(), CELL_COUNT);
}
