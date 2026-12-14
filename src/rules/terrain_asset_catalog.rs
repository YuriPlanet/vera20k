//! GPU-independent native TerrainType/terrain-spawner SHP metadata.
//!
//! TerrainTypeClass::ReadINI @ 0x0071DEA0 also reads frame 0's raw SHP-header
//! RGB before its per-pass RadarColor override. The same owner binds that
//! derived type value and the raw frame counts used by TerrainClass::AI.

use std::collections::{BTreeMap, HashMap};
use std::hash::{Hash, Hasher};

use crate::assets::asset_manager::AssetManager;
use crate::assets::picture_file::PictureFrames;
use crate::assets::shp_file::ShpFile;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniSection;
use crate::rules::terrain_object_type::TerrainObjectType;

/// TerrainReadINI71DF9C loads non-theater Image.SHP only on a fresh read.
/// TypeLoad71E218 -> ObjectLoadSHP5F923E leaves it null; InitTheater71DCA0
/// reconstructs only theater shapes. This resource phase is not simulation state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum TerrainAssetLoadPhase {
    #[default]
    Fresh,
    Saved,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct TerrainShapeBinding {
    filename: Option<String>,
    /// Immutable physical timing metadata for the already saved per-ID timer.
    /// Only IsAnimated/SpawnsTiberium types have this gameplay projection.
    frame_count: Option<u16>,
}

/// One asset result per Terrain type. Filenames represent native shape residency;
/// the timing projection remains independent of saved presentation reconstruction.
/// Rebinding from the same typed rules/assets replaces every derived entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TerrainAssetCatalog {
    bindings: BTreeMap<String, TerrainShapeBinding>,
    /// VERA: the game-folder files whose resource-spawner shape, or
    /// picture, has another frame count than the copy a retail install reads
    /// (`retail_sources::FolderFiles`); not hashed.
    folder_files: std::collections::BTreeSet<String>,
}

impl Hash for TerrainAssetCatalog {
    fn hash<H: Hasher>(&self, state: &mut H) {
        // Preserve the former BTreeMap<String,u16> timing fold. A false-theater
        // static image disappearing on native load must not reject its save as
        // different gameplay rules merely because presentation is rebuilt.
        self.bindings
            .values()
            .filter(|binding| binding.frame_count.is_some())
            .count()
            .hash(state);
        for (name, binding) in &self.bindings {
            if let Some(count) = binding.frame_count {
                name.hash(state);
                count.hash(state);
            }
        }
    }
}

impl TerrainAssetCatalog {
    pub fn bind(
        terrain_types: &mut HashMap<String, TerrainObjectType>,
        art: &ArtRegistry,
        asset_manager: &AssetManager,
        theater_ext: &str,
        phase: TerrainAssetLoadPhase,
    ) -> Self {
        let theater_name = crate::rules::theater::theater_names_and_extensions()
            .find(|(_, ext)| ext.eq_ignore_ascii_case(theater_ext))
            .map_or("", |(name, _)| name);
        let mut image_colors = BTreeMap::<String, Option<[u8; 3]>>::new();
        for terrain in terrain_types.values_mut() {
            let mut current = [0; 3];
            for read in &terrain.radar_color_read_passes {
                if let Some(image) = &read.image {
                    let image_color = *image_colors
                        .entry(image.to_ascii_uppercase())
                        .or_insert_with(|| {
                            // VERA-only (docs/en/picture-model-art.md): a declared
                            // picture's frame 0 mean colour stands in for the
                            // SHP header's.
                            #[cfg(not(all(
                                feature = "wasm",
                                target_arch = "wasm32",
                                target_os = "unknown"
                            )))]
                            if let Some((section, decl)) = art.resolve_declared_picture(image, "") {
                                return art
                                    .find_picture(section, decl, theater_name, |file| {
                                        asset_manager.get_ref(file)
                                    })
                                    .and_then(|(_, bytes)| PictureFrames::decode(bytes).ok())
                                    .and_then(|picture| picture.mean_color(0));
                            }
                            // The browser build's: the picture read for this
                            // colour alone, not kept by its archive in wasm
                            // memory, which never shrinks (every terrain type's
                            // picture, not only the map's).
                            #[cfg(all(
                                feature = "wasm",
                                target_arch = "wasm32",
                                target_os = "unknown"
                            ))]
                            if let Some((section, decl)) = art.resolve_declared_picture(image, "") {
                                return art
                                    .find_picture(section, decl, theater_name, |file| {
                                        asset_manager.get_shared(file)
                                    })
                                    .and_then(|(_, bytes)| PictureFrames::decode(&bytes).ok())
                                    .and_then(|picture| picture.mean_color(0));
                            }
                            // TerrainTypeReadINI71DF9E..71DFC0 uses ImageFile.SHP
                            // exactly; theater shapes have not been reloaded yet.
                            asset_manager
                                .get_ref(&format!("{image}.SHP"))
                                .and_then(|bytes| {
                                    ShpFile::frame_radar_color_from_bytes(bytes, 0).ok()
                                })
                        });
                    if let Some(image_color) = image_color {
                        current = image_color;
                    }
                }
                if let Some(raw) = read.radar_color.as_deref() {
                    current = IniSection::read_color_rgb_value(raw, current);
                }
            }
            // Saved Type fields retain these historical read results. Loading
            // reconstructs presentation without performing another Rules read.
            terrain.radar_color = current;
        }

        let mut catalog = Self::default();
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        for terrain in terrain_types.values() {
            let Some(name) = canonical_type_id(&terrain.name) else {
                continue;
            };
            let filename = terrain.shape_filename(theater_ext);
            // VERA-only (docs/en/picture-model-art.md): a type whose art declares
            // `Picture=` counts the picture's frames; its SHP is never opened.
            let picture = terrain.declared_picture(art);
            // Phobos `AnimationLength` also reads image frames for an
            // `IsAnimated` type that does not spawn Tiberium. Bind that count
            // for every animated type so the simulation's default half or
            // damaged-frame quarter is available when the switch is on.
            let animated = terrain.is_animated;
            let frame_count = |bytes: &[u8]| ShpFile::frame_count_from_bytes(bytes).ok();
            let count = match picture {
                Some((section, decl)) => {
                    let facts = art.picture_header(section, decl, asset_manager, theater_name);
                    let count = facts
                        .as_ref()
                        .map(|facts| facts.frames.clamp(0, i32::from(u16::MAX)) as u16);
                    if animated {
                        folder.note_stand_in(
                            facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                            count,
                            [&filename],
                            frame_count,
                            &mut catalog.folder_files,
                        );
                    }
                    count
                }
                None => {
                    // An animated type's frame count reaches the simulation.
                    let bytes = if animated {
                        folder.read_noting(&filename, frame_count, &mut catalog.folder_files)
                    } else {
                        asset_manager.get_ref(&filename)
                    };
                    bytes.and_then(frame_count)
                }
            };
            if animated && count.is_none() {
                log::warn!(
                    "Animated terrain [{name}] has no valid SHP {filename}; no validated animation length is available"
                );
            }
            catalog.bindings.insert(
                name,
                TerrainShapeBinding {
                    filename: (count.is_some()
                        && terrain.shape_requested()
                        && (phase == TerrainAssetLoadPhase::Fresh || terrain.uses_theater_shape()))
                    .then_some(filename),
                    frame_count: animated.then_some(count).flatten(),
                },
            );
        }
        catalog
    }

    /// VERA: the game-folder files that change a spawner's frame count.
    pub(crate) fn folder_files(&self) -> impl Iterator<Item = &str> {
        self.folder_files.iter().map(String::as_str)
    }

    /// Literal unsigned SHP count used by the retained per-ID Terrain timer.
    pub fn frame_count(&self, name: &str) -> Option<u16> {
        canonical_type_id(name).and_then(|name| self.bindings.get(&name)?.frame_count)
    }

    /// Resident shape after fresh or saved resource binding. The atlas consumes
    /// this result; it cannot select another image or invent a fallback.
    pub fn shape_filename(&self, name: &str) -> Option<&str> {
        canonical_type_id(name).and_then(|name| self.bindings.get(&name)?.filename.as_deref())
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, name: &str, frame_count: u16) {
        if let Some(name) = canonical_type_id(name) {
            self.bindings.entry(name).or_default().frame_count = Some(frame_count);
        }
    }
}

fn canonical_type_id(name: &str) -> Option<String> {
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_ascii_uppercase())
}
