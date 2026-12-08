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
    pub fn insert_for_test(&mut self, type_id: &str, art: RubbleArt) {
        self.art.insert(type_id.to_ascii_uppercase(), art);
    }
}
