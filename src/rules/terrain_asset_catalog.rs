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
    /// Match the incoming save before applying any updates on load.
    /// Terrain images follow the saved path in both load passes.
    VerifySaved,
    /// Rebuild the playable world after validating a save.
    Saved,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct TerrainShapeBinding {
    filename: Option<String>,
    /// Immutable physical timing metadata for the already saved per-ID timer.
    /// [`frames_reach_the_simulation`] names the types whose frame count the
    /// simulation reads.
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
            // `IsAnimated` type that does not spawn Tiberium, and a
            // `HasCrumblingFrames` type ends its collapse at `Frames / 2`.
            // Bind the count for both so the simulation sees it.
            let frames_reach_simulation = frames_reach_the_simulation(terrain);
            let frame_count = |bytes: &[u8]| ShpFile::frame_count_from_bytes(bytes).ok();
            let count = match picture {
                Some((section, decl)) => {
                    let facts = art.picture_header(section, decl, asset_manager, theater_name);
                    let count = facts
                        .as_ref()
                        .map(|facts| facts.frames.clamp(0, i32::from(u16::MAX)) as u16);
                    // Only a frame count the simulation reads is named when it
                    // is not the retail SHP's.
                    if frames_reach_simulation {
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
                    // The simulation reads `Frames` for every animated Terrain
                    // (Phobos resets the Stage on it) and for a type whose
                    // collapse ends at `Frames / 2`.
                    let bytes = if frames_reach_simulation {
                        folder.read_noting(&filename, frame_count, &mut catalog.folder_files)
                    } else {
                        asset_manager.get_ref(&filename)
                    };
                    bytes.and_then(frame_count)
                }
            };
            if frames_reach_simulation && count.is_none() {
                log::warn!(
                    "Terrain type [{name}] has no valid SHP {filename}; no validated frame count is available"
                );
            }
            catalog.bindings.insert(
                name,
                TerrainShapeBinding {
                    filename: (count.is_some()
                        && terrain.shape_requested()
                        && (phase == TerrainAssetLoadPhase::Fresh || terrain.uses_theater_shape()))
                    .then_some(filename),
                    frame_count: frames_reach_simulation.then_some(count).flatten(),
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

/// Whether a Terrain type's SHP frame count changes what the simulation plays.
///
/// Every `IsAnimated` type does: Phobos `TerrainClass_AI_Animated @ 0x71C84D`
/// restarts its Stage at `Frames / (2 * (HasDamagedFrames + 1))` (stock only
/// restarts a `SpawnsTiberium` spawner at its midpoint), and the block's own
/// midpoint spread reads the same count. A type with `HasCrumblingFrames` does
/// too, because `TerrainClass_AI_Crumbling @ 0x71C812` ends the collapse at
/// `Frames / 2` whatever its art does.
pub(crate) fn frames_reach_the_simulation(terrain: &TerrainObjectType) -> bool {
    terrain.is_animated || terrain.has_crumbling_frames
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::frames_reach_the_simulation;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::terrain_object_type::TerrainObjectType;

    fn terrain(name: &str) -> TerrainObjectType {
        let ini = IniFile::from_str(&format!("[{name}]\n"));
        TerrainObjectType::from_ini_section(name, ini.section_or_empty(name))
    }

    #[test]
    fn only_types_whose_frames_the_simulation_reads_keep_a_count() {
        assert!(!frames_reach_the_simulation(&terrain("PLAIN")));

        let mut static_crumbling = terrain("CRUMBLE");
        static_crumbling.has_crumbling_frames = true;
        assert!(frames_reach_the_simulation(&static_crumbling));

        let mut animated = terrain("ANIMATED");
        animated.is_animated = true;
        assert!(frames_reach_the_simulation(&animated));
    }
}
