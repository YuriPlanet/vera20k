//! BuildingType rubble art: which SHP frames a destroyed `LeaveRubble=yes`
//! building leaves on its foundation, bound GPU-free from the active
//! theater's assets so graphical and headless matches share it.
//!
//! Native: `BuildingTypeClass` `0x0045F160` (body) and `0x0045F1D0` (shadow)
//! answer for a type whose `LeaveRubble` byte (`+0x1768`) is set. A separate
//! art `Rubble=` shape (`+0x14F4`, loaded by `BuildingTypeClass::
//! LoadVisualAssets @ 0x0045F230`) draws its body frame 0.
//! The separate shape shadow selector writes `count/2` but returns false
//! (`0x0045F218..0x0045F22C`), so that arm emits no shadow.
//! Otherwise the type's own image (`vt+0x9C`) draws frame 3 and shadow
//! `count/2 + 3`, where `count` is the SHP header's signed frame word (`+6`)
//! and `count/2` is halved toward zero; an image with `count/2 <= 3` leaves no
//! rubble. The answer gates both the
//! destruction write (`BuildingClass::AfterDestruction @ 0x00441F60`) and the
//! cell draws (`CellClass::DrawOverlay_Body @ 0x0047F6A0`,
//! `DrawOverlay_Shadow @ 0x0047F510`).
//!
//! RESIDUALS:
//! - The art `Rubble=` body arm is not bound. No retail art section sets it,
//!   so it is dormant in stock data. A custom key currently retains the
//!   own-image selection and can differ in destruction, body and shadow.
//!
//! ## Dependency rules
//! - Part of rules/; depends on assets/ only.

use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use crate::assets::asset_manager::AssetManager;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;

/// The main-image body frame `0x0045F160` selects.
pub const RUBBLE_BODY_FRAME: u16 = 3;

/// One rubble-leaving building type's bound art.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RubbleArt {
    /// The SHP file the type's image resolved to (the building's own draw
    /// resolves the same name), or the picture file when its art declares
    /// `Picture=` (docs/en/picture-model-art.md).
    pub shp: String,
    pub body_frame: u16,
    /// Physical frame selected by BuildingType45F1D0 for this own image.
    pub shadow_frame: u16,
    /// VERA-only (docs/en/picture-model-art.md): the body art's `Picture=`
    /// declaration when `shp` names its picture, which the renderers draw
    /// at its `PictureSize=`; None for an SHP. Presentation only, so the
    /// hash below leaves it out.
    pub picture: Option<crate::rules::art_data::PictureDecl>,
}

// Rules' simulation-config hash already includes this catalog because its
// body admission controls AfterDestruction. Retain that established projection:
// the newly bound shadow frame changes presentation only, not replay rules.
impl Hash for RubbleArt {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.shp.hash(state);
        self.body_frame.hash(state);
    }
}

/// The main-image arm's body frame from the SHP's raw frame word, or `None`
/// when the image is too short to carry rubble (`0x0045F160`).
pub fn rubble_body_frame(raw_frames: i16) -> Option<u16> {
    // Signed division: halved toward zero.
    let half = i32::from(raw_frames) / 2;
    (half > 3).then_some(RUBBLE_BODY_FRAME)
}

/// Own-image shadow selector at `BuildingTypeClass @ 0x0045F1D0`.
/// It shares the body's admission and selects the physical shadow half + 3.
fn rubble_shadow_frame(raw_frames: i16) -> Option<u16> {
    rubble_body_frame(raw_frames).map(|body| (i32::from(raw_frames) / 2 + i32::from(body)) as u16)
}

/// Rubble art of every `LeaveRubble=yes` building type whose image the active
/// theater resolves to a long enough SHP. Keys are uppercase type IDs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RubbleAssetCatalog {
    art: BTreeMap<String, RubbleArt>,
    /// VERA: the game-folder files whose LeaveRubble image (SHP or
    /// picture) is long enough where the copy a retail install reads is
    /// not, or the reverse (`retail_sources::FolderFiles`); not hashed.
    folder_files: std::collections::BTreeSet<String>,
}

/// The art alone, as the derived fold was before the files were noted.
impl Hash for RubbleAssetCatalog {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.art.hash(state);
    }
}

impl RubbleAssetCatalog {
    /// VERA: the game-folder files that change which types leave rubble.
    pub(crate) fn folder_files(&self) -> impl Iterator<Item = &str> {
        self.folder_files.iter().map(String::as_str)
    }

    /// VERA: which types leave rubble and the body frame each takes, without
    /// the name of the SHP that supplied it or its shadow frame: what
    /// `RuleSet::file_inputs_hash` folds of this catalog.
    pub(crate) fn fold_admissions(&self, state: &mut impl Hasher) {
        self.art.len().hash(state);
        for (id, art) in &self.art {
            id.hash(state);
            art.body_frame.hash(state);
        }
    }

    pub fn bind(
        rules: &RuleSet,
        asset_manager: &AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> Self {
        let mut catalog = Self::default();
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let frame_word = |bytes: &[u8]| {
            bytes
                .get(6..8)
                .map(|word| i16::from_le_bytes([word[0], word[1]]))
        };
        for object in rules
            .all_objects()
            .filter(|object| object.category == ObjectCategory::Building && object.leave_rubble)
        {
            let (shp, raw, picture) = if let Some((section, decl)) = rules
                .art()
                .resolve_declared_picture(&object.id, &object.image)
            {
                // VERA-only (docs/en/picture-model-art.md): the body picture's
                // frame count stands in for the SHP header's `+6`; the SHP is
                // never opened, and a missing picture leaves no rubble.
                let facts = rules
                    .art()
                    .picture_header(section, decl, asset_manager, theater_name);
                // Named when its rubble is not the retail body SHP's.
                let image = rules
                    .art()
                    .resolve_effective_image_id(&object.id, &object.image);
                folder.note_stand_in(
                    facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                    facts.as_ref().and_then(|facts| {
                        rubble_body_frame(i16::try_from(facts.frames).unwrap_or(i16::MAX))
                    }),
                    crate::rules::art_data::building_body_shp_candidates(
                        Some(rules.art()),
                        &object.image,
                        &image,
                        theater_ext,
                        theater_name,
                    ),
                    |bytes| frame_word(bytes).and_then(rubble_body_frame),
                    &mut catalog.folder_files,
                );
                let Some(facts) = facts else {
                    continue;
                };
                (
                    facts.file,
                    i16::try_from(facts.frames).unwrap_or(i16::MAX),
                    Some(decl.clone()),
                )
            } else {
                let image = rules
                    .art()
                    .resolve_effective_image_id(&object.id, &object.image);
                let Some((shp, data)) = crate::rules::art_data::building_body_shp_candidates(
                    Some(rules.art()),
                    &object.image,
                    &image,
                    theater_ext,
                    theater_name,
                )
                .into_iter()
                .find_map(|candidate| {
                    let data = folder.read_noting(
                        &candidate,
                        |bytes| frame_word(bytes).and_then(rubble_body_frame),
                        &mut catalog.folder_files,
                    )?;
                    Some((candidate, data))
                }) else {
                    continue;
                };
                let Some(raw) = frame_word(data) else {
                    continue;
                };
                (shp, raw, None)
            };
            let Some(body_frame) = rubble_body_frame(raw) else {
                continue;
            };
            catalog.art.insert(
                object.id.to_ascii_uppercase(),
                RubbleArt {
                    shp,
                    body_frame,
                    shadow_frame: rubble_shadow_frame(raw).expect("same own-image admission"),
                    picture,
                },
            );
        }
        catalog
    }

    /// `type_id`'s rubble art, or `None` when it leaves no rubble.
    pub fn art(&self, type_id: &str) -> Option<&RubbleArt> {
        crate::util::native_string::with_ascii_uppercase(type_id, |key| self.art.get(key))
    }

    /// Every bound rubble art, in type-ID order.
    pub fn iter(&self) -> impl Iterator<Item = &RubbleArt> {
        self.art.values()
    }

    /// The browser build's [`Self::iter`] with each art's upper-case
    /// building type id, so the atlases can take the match's types alone.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub fn iter_by_type(&self) -> impl Iterator<Item = (&str, &RubbleArt)> {
        self.art.iter().map(|(id, art)| (id.as_str(), art))
    }

    /// Install one type's art directly (test fixtures without assets).
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn insert_for_test(&mut self, type_id: &str, art: RubbleArt) {
        self.art.insert(type_id.to_ascii_uppercase(), art);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    #[test]
    fn rubble_needs_more_than_three_body_frames() {
        assert_eq!(rubble_body_frame(7), None, "7/2 = 3");
        assert_eq!(rubble_body_frame(8), Some(3));
        assert_eq!(rubble_body_frame(9), Some(3), "odd counts halve down");
        assert_eq!(
            rubble_body_frame(-9),
            None,
            "a negative word halves toward zero"
        );
    }

    /// The production readers on retail `rulesmd.ini`/`artmd.ini`: the
    /// building flag, and the overlay AfterDestruction stamps by index.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_leave_rubble_and_rubble_overlay_index() {
        let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        for (id, leave) in [
            ("CAOUTP", true),
            ("CAWASH01", true),
            ("YAPPPT", false), // LeaveRubble=false
            ("GAPOWR", false), // unset: the constructor's false
        ] {
            assert_eq!(rules.object(id).unwrap().leave_rubble, leave, "{id}");
        }
        let registry =
            crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, Some(&art_ini));
        // AfterDestruction's literal `MOV [ESI+0x44],0xEF` (`0x0044202C`).
        let rubble = 0xEF;
        assert_eq!(registry.name(rubble), Some("RUBBLE_OVERLAY"));
        assert!(registry.flags(rubble).unwrap().is_rubble);
    }

    /// Bound from the retail archives: a civilian building's own image
    /// carries the rubble frame, and a non-LeaveRubble type binds nothing.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_rubble_art_binds_from_the_theater_image() {
        let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        let catalog = RubbleAssetCatalog::bind(&rules, &assets, "tem", "TEMPERATE");
        // The fixture registers no theater archive, so CAWASH01 resolves to
        // its generic-letter image (8 raw frames).
        assert_eq!(
            catalog.art("CAWASH01"),
            Some(&RubbleArt {
                shp: "CGWASH01.SHP".into(),
                body_frame: RUBBLE_BODY_FRAME,
                shadow_frame: 7,
                picture: None,
            })
        );
        assert!(catalog.art("GAPOWR").is_none());
    }
    /// A `LeaveRubble` building whose art declares `Picture=` leaves rubble
    /// by the picture's frame count, not its SHP's, and names the picture
    /// (docs/en/picture-model-art.md).
    #[test]
    fn a_declared_body_picture_decides_rubble_by_its_frames() {
        let root =
            std::env::temp_dir().join(format!("vera20k-rubble-picture-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut shp = vec![0_u8; 8];
        shp[6..8].copy_from_slice(&8_i16.to_le_bytes());
        for name in ["CAONE.SHP", "CGONE.SHP", "CATWO.SHP", "CGTWO.SHP"] {
            std::fs::write(root.join(name), &shp).unwrap();
        }
        let picture = |frames| crate::assets::picture_file::test_picture(4, 4, Some(frames));
        std::fs::write(root.join("one.png"), picture(8)).unwrap();
        std::fs::write(root.join("two.png"), picture(6)).unwrap();
        let assets = AssetManager::from_loose_root_for_test(&root);
        let ini = |text: &str| crate::rules::ini_parser::IniFile::from_str(text);
        let mut rules =
            RuleSet::from_ini(&ini("[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n\
             [BuildingTypes]\n0=CAONE\n1=CATWO\n\
             [CAONE]\nLeaveRubble=yes\n[CATWO]\nLeaveRubble=yes\n"))
            .unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&ini(
            "[CAONE]\nPicture=one.png\n[CATWO]\nPicture=two.png\n",
        )));
        let catalog = RubbleAssetCatalog::bind(&rules, &assets, "tem", "TEMPERATE");
        let _ = std::fs::remove_dir_all(&root);

        assert_eq!(
            catalog.art("CAONE"),
            Some(&RubbleArt {
                shp: "one.png".into(),
                body_frame: RUBBLE_BODY_FRAME,
                shadow_frame: 7,
                picture: Some(crate::rules::art_data::PictureDecl {
                    file: "one.png".into(),
                    size: None,
                }),
            })
        );
        assert!(
            catalog.art("CATWO").is_none(),
            "6/2 = 3 frames carry no rubble, though its SHP's 8 would"
        );
    }

    #[test]
    fn shadow_material_does_not_change_the_existing_simulation_config_hash() {
        let mut rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n0=RUIN\n",
        ))
        .unwrap();
        let mut art = RubbleArt {
            shp: "RUIN.SHP".into(),
            body_frame: 3,
            shadow_frame: 7,
            picture: None,
        };
        rules.set_building_rubble_art_for_test("RUIN", art.clone());
        let baseline = rules.simulation_config_hash();
        art.shadow_frame = 4096;
        rules.set_building_rubble_art_for_test("RUIN", art.clone());
        assert_eq!(
            rules.simulation_config_hash(),
            baseline,
            "presentation-only binding"
        );
        art.body_frame = 0;
        rules.set_building_rubble_art_for_test("RUIN", art);
        assert_ne!(
            rules.simulation_config_hash(),
            baseline,
            "existing rubble admission/material identity remains protected"
        );
    }

    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_cahse05_shadow_binding_matches_original_reader_and_selector() {
        let Some((ini, art_ini)) = crate::rules::retail_ini_fixture::retail_rules_and_art() else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let native =
            crate::test_fixture::json("tools/spatial_oracle/building_rubble_shadow_render.json");
        let mut rules = RuleSet::from_ini(&ini).unwrap();
        rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(&art_ini));
        let theater = crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        rules.bind_building_rubble_assets(&assets, theater.extension, "TEMPERATE");
        let art = rules.building_rubble_art("CAHSE05").unwrap();
        assert_eq!(art.shp, "CTHSE05.SHP");
        let original = &native["rows"][0];
        assert_eq!(
            u64::from(art.shadow_frame),
            original["draws"][0]["frame"].as_u64().unwrap()
        );
        let loaded = native["inputs"]["building"]["layers"][0]["loads"]
            .as_array()
            .unwrap()
            .iter()
            .find(|source| source["name"] == art.shp)
            .unwrap();
        assert_eq!(
            crate::util::sha256::sha256_hex(assets.get_ref(&art.shp).unwrap()),
            loaded["sha256"].as_str().unwrap()
        );
        let shp = crate::assets::shp_file::ShpFile::from_bytes(assets.get_ref(&art.shp).unwrap())
            .unwrap();
        let frame = &shp.frames[usize::from(art.shadow_frame)];
        assert_eq!(
            [
                frame.frame_x,
                frame.frame_y,
                frame.frame_width,
                frame.frame_height
            ],
            std::array::from_fn(|i| original["native_rect"][i].as_u64().unwrap() as u16)
        );
        let native_pixels: usize = native["shapes"][0]["mask_runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|run| run[2].as_u64().unwrap() as usize)
            .sum();
        assert_eq!(
            frame.pixels.iter().filter(|&&pixel| pixel != 0).count(),
            native_pixels
        );
        assert!(
            rules.building_rubble_art("GAPOWR").is_none(),
            "native constructor LeaveRubble=false"
        );
        assert!(
            rules.building_rubble_art("CAOUTP").is_none(),
            "physical temperate image has no rubble frame"
        );
    }
}
