//! art.ini parsing and art-resolution helpers.
//!
//! This module is intentionally split into three layers:
//! - explicit rules/art data resolution
//! - original-engine filename conventions we intentionally keep
//! - repo-only fallback hooks that stay outside this module
//!
//! `ArtRegistry` owns only parsed metadata and exact ID/section lookups.
//! Filename candidate generation lives in free functions below so render code can
//! use convention helpers without re-mixing them into metadata resolution.

use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::assets::shp_file::ShpFile;
use crate::rules::flh::Flh;
use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::native_processing::anim_type_runtime_keys;
use crate::rules::object_type::{BuildingHiddenOccupancyProfile, HIDDEN_OCCUPY_SLOT_COUNT};
use crate::util::lookup_hash::{LookupMap, LookupSet};
use crate::util::native_string::with_ascii_uppercase;
use crate::util::native_x87::NativeF64Bits;
use crate::util::pixel_conversion::PixelConversionBounds;

/// A war factory's unload art, read by `BuildingTypeClass::LoadVisualAssets
/// @ 0x0045F230` from the image section of the art INI: each a 0x40-byte
/// ReadString, empty by default, plus `.SHP`, looked up like `Buildup=`
/// (theater letter, then `G`; [`theater_shp_names`]). Names are kept without
/// the extension. Stock: `[GAWEAP]`, `[NAWEAP]`, `[YAWEAP]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FactoryDoorArt {
    /// `DeployingAnim=` (`+0x14E4`, `0x0045F31D`): the body while the factory
    /// unloads.
    pub deploying: Option<String>,
    /// `RoofDeployingAnim=` (`+0x14FC`, `0x0045F3FA`): the body while a
    /// JumpJet or BalloonHover product leaves.
    pub roof_deploying: Option<String>,
    /// `UnderDoorAnim=` (`+0x14EC`, `0x0045F55A`): drawn after the bib while
    /// the factory unloads.
    pub under_door: Option<String>,
    /// `UnderRoofDoorAnim=` (`+0x1504`, `0x0045F706`): the roof variant of
    /// `under_door`.
    pub under_roof_door: Option<String>,
}

impl FactoryDoorArt {
    fn read(section: &IniSection) -> Self {
        let name = |key| section.read_name(key, 0x40).map(str::to_owned);
        Self {
            deploying: name("DeployingAnim"),
            roof_deploying: name("RoofDeployingAnim"),
            under_door: name("UnderDoorAnim"),
            under_roof_door: name("UnderRoofDoorAnim"),
        }
    }

    /// Every name, for atlas loading.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        [
            &self.deploying,
            &self.roof_deploying,
            &self.under_door,
            &self.under_roof_door,
        ]
        .into_iter()
        .flatten()
        .map(String::as_str)
    }
}

/// VERA-only, experimental (`docs/en/picture-model-art.md`): an art section's
/// `Picture=` and `PictureSize=`. A section with one draws and counts its
/// frames from the picture and never opens its SHP.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct PictureDecl {
    /// `Picture=`: the PNG or APNG file name as written.
    pub file: String,
    /// `PictureSize=W,H`: the frame canvas in game pixels. None takes the
    /// picture's own size (1x art).
    pub size: Option<[i32; 2]>,
}

/// What the simulation takes from a declared picture where it takes an SHP
/// header's words ([`ArtRegistry::picture_header`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PictureFacts {
    /// The candidate file that was read.
    pub file: String,
    /// The frame count, shadow frames included (header `+6`).
    pub frames: i32,
    /// The frame canvas in game pixels (header `+2`, `+4`).
    pub size: [i32; 2],
}

/// The largest `PictureSize=` side.
const PICTURE_SIZE_MAX: i32 = 4096;

/// `section`'s `PictureSize=W,H`, each side 1 to [`PICTURE_SIZE_MAX`]; a
/// value out of range is reported and read as none. The one reader of the
/// key: a `Picture=` section's canvas ([`PictureDecl::size`]) and the
/// canvas of the interface picture named by the section
/// (`render::interface_picture`) both come from it.
pub fn read_picture_size(section_name: &str, section: &IniSection) -> Option<[i32; 2]> {
    section.read_name("PictureSize", 0x40)?;
    let size = section
        .read_int_fields_complete::<2>("PictureSize", 0x40)
        .filter(|size| {
            size.iter()
                .all(|side| (1..=PICTURE_SIZE_MAX).contains(side))
        });
    if size.is_none() {
        log::warn!(
            "[{section_name}] PictureSize= needs two sizes from 1 to {PICTURE_SIZE_MAX}; \
             the picture's own size is used"
        );
        crate::rules::art_problems::report(
            section_name,
            "PictureSize=",
            &format!("needs two sizes from 1 to {PICTURE_SIZE_MAX}"),
            "the picture's own size is used",
        );
    }
    size
}

/// `section`'s [`PictureDecl`], if it declares `Picture=`; `size` is its
/// [`read_picture_size`].
fn parse_picture_decl(section: &IniSection, size: Option<[i32; 2]>) -> Option<PictureDecl> {
    let file = section.read_name("Picture", 0x104)?.to_owned();
    Some(PictureDecl { file, size })
}

/// VERA-only, experimental (`docs/en/picture-model-art.md`): an art section's
/// `Model=` and `ModelSize=`. A section with one draws its voxel parts from
/// the model and never opens its VXL or HVA.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ModelDecl {
    /// `Model=`: the binary glTF (`.glb`) file name as written.
    pub file: String,
    /// `ModelSize=L`: the `body` node's rest length along its forward axis,
    /// in leptons; the whole model scales by the same factor.
    pub size: i32,
    /// `ModelVoxels=X,Y`: the VXL main section's `size_x`, `size_y` the
    /// model stands in for (`asset export-model` prints them). When set, the
    /// simulation's tilt half sizes come from them as from that VXL, and
    /// `ModelSize=` only scales the drawing.
    pub voxels: Option<[u8; 2]>,
}

/// The largest `ModelSize=`: six cells, so the body's length stays within the
/// 255 voxels a VXL section's size byte holds
/// ([`crate::rules::voxel_asset_catalog::model_tilt_half_sizes`]).
pub const MODEL_SIZE_MAX: i32 = 6 * 256;

/// `section`'s [`ModelDecl`], if it declares `Model=` with a valid
/// `ModelSize=`. A `Model=` without one is refused, logged, and the section
/// keeps its VXL path.
fn parse_model_decl(section_name: &str, section: &IniSection) -> Option<ModelDecl> {
    let file = section.read_name("Model", 0x104)?.to_owned();
    let size = section
        .read_int_value("ModelSize")
        .filter(|size| (1..=MODEL_SIZE_MAX).contains(size));
    let Some(size) = size else {
        log::warn!(
            "[{section_name}] Model={file} needs ModelSize= from 1 to {MODEL_SIZE_MAX} leptons; \
             the model is not used"
        );
        crate::rules::art_problems::report(
            section_name,
            "ModelSize=",
            &format!("must be 1 to {MODEL_SIZE_MAX} leptons with Model={file}"),
            "the VXL is used",
        );
        return None;
    };
    let voxels = section.read_name("ModelVoxels", 0x40).and_then(|_| {
        let voxels = section
            .read_int_fields_complete::<2>("ModelVoxels", 0x40)
            .and_then(|[x, y]| Some([u8::try_from(x).ok()?, u8::try_from(y).ok()?]))
            .filter(|voxels| voxels.iter().all(|&side| side > 0));
        if voxels.is_none() {
            log::warn!(
                "[{section_name}] ModelVoxels= needs two sizes from 1 to 255; \
                 the tilt follows ModelSize="
            );
            crate::rules::art_problems::report(
                section_name,
                "ModelVoxels=",
                "needs two sizes from 1 to 255",
                "the tilt follows ModelSize=",
            );
        }
        voxels
    });
    Some(ModelDecl { file, size, voxels })
}

/// VERA-only, experimental (docs/en/picture-model-art.md): the art keys that
/// only choose what is drawn. What the simulation takes from the art they
/// name (frame counts, admission, `ModelVoxels=`'s tilt half sizes) enters
/// `RuleSet::file_inputs_hash`, which a network start certifies, so a peer
/// with picture or model art agrees with one without when those agree: the
/// multiplayer digest and the room CRC of the art INI leave them out
/// ([`art_multiplayer_digest`], [`art_native_crc`]), and a section holding
/// nothing else is no art section to the simulation ([`sim_art_section`]).
pub const VERA_ART_KEYS: &[&str] = &[
    "Picture",
    "PictureSize",
    "CameoPicture",
    "AltCameoPicture",
    "Model",
    "ModelSize",
    "ModelVoxels",
];

/// Whether `section` holds VERA's drawing keys ([`VERA_ART_KEYS`]) and
/// nothing else: a section a picture or model pack adds for a type the
/// original art gives none.
pub fn vera_only_section(section: &IniSection) -> bool {
    let mut keys = section.physical_keys().peekable();
    keys.peek().is_some() && keys.all(|key| VERA_ART_KEYS.contains(&key))
}

/// The art INI's section `name` as the simulation reads it: None for a
/// section with only VERA's drawing keys ([`vera_only_section`]), as for a
/// missing one.
pub fn sim_art_section<'a>(art: &'a IniFile, name: &str) -> Option<&'a IniSection> {
    art.section(name)
        .filter(|section| !vera_only_section(section))
}

/// The art INI's multiplayer digest (`IniFile::multiplayer_digest`) without
/// VERA's drawing keys ([`VERA_ART_KEYS`]), and without the sections that
/// leaves empty: art packs agree with the original art.
pub fn art_multiplayer_digest(art: &IniFile) -> String {
    art.multiplayer_digest_without(VERA_ART_KEYS)
}

/// The art INI's CRC a network room compares (`IniFile::native_crc`,
/// `0x00679EC0`) over the same entries as [`art_multiplayer_digest`]: art
/// packs open the original art's rooms. Retail art holds none of
/// [`VERA_ART_KEYS`], so its CRC is GetCRC's.
pub fn art_native_crc(art: &IniFile) -> u32 {
    art.native_crc_without(VERA_ART_KEYS)
}

/// Phobos `OccupierMuzzleFlashes` grows with a building's
/// `MaxNumberOccupants`. The stock art type holds ten; VERA reads this many so
/// a Phobos building can address its higher slots. An authored count above
/// this keeps the last readable slot set.
pub const MUZZLE_FLASH_SLOTS: usize = 64;

/// Per-object art configuration parsed from an art.ini section.
#[derive(Debug, Clone)]
pub struct ArtEntry {
    /// Image filename override (from art.ini `Image=` key).
    /// None means use the section name as the filename base.
    pub image: Option<String>,
    /// VERA-only, experimental: `Picture=` and `PictureSize=`.
    pub picture: Option<PictureDecl>,
    /// VERA-only, experimental: `PictureSize=`, with or without `Picture=`:
    /// also the canvas of the interface picture this section is named for
    /// ([`ArtRegistry::picture_size`]).
    pub picture_size: Option<[i32; 2]>,
    /// VERA-only, experimental: `Model=` and `ModelSize=`.
    pub model: Option<ModelDecl>,
    /// Sidebar cameo/image override from `Cameo=`.
    pub cameo: Option<String>,
    /// Alternate sidebar cameo/image override from `AltCameo=`.
    pub alt_cameo: Option<String>,
    /// Ares 3.0 TechnoType art read1003E81F..1003E856, from ImageFile. Read
    /// in every Rules mode; only Ares' sidebar draws it.
    pub cameo_pcx: Option<String>,
    pub alt_cameo_pcx: Option<String>,
    /// VERA-only, experimental (`docs/en/picture-model-art.md`): `CameoPicture=`
    /// and `AltCameoPicture=`, PNG cameos drawn in place of the SHP or PCX
    /// ones.
    pub cameo_picture: Option<String>,
    pub alt_cameo_picture: Option<String>,
    /// Ares TechnoTypeExt+0x11C `CameoPalette` (CustomPalette, read from
    /// ImageFile by 1003DFB0 after InitialPayload.Nums): the palette file a
    /// nonempty read names, `~~~` standing for the theater extension.
    /// StripClass_Draw_Main (Ares.dll 1005E390, hook 0x6A9A2A) draws the SHP
    /// cameo with it when it loads, else CAMEO.PAL.
    pub cameo_palette: Option<String>,
    /// Replace 2nd char of filename with theater-specific letter.
    pub new_theater: bool,
    /// Use theater file extension (e.g., `.tem`) instead of `.shp`.
    /// Set by `Theater=yes` in art.ini. Distinct from `NewTheater=`.
    pub theater: bool,
    pub scorch: bool,
    pub crater: bool,
    pub force_big_craters: bool,
    /// The middle frame's width, `AnimTypeClass+0x29C`: `AnimClass::Middle @
    /// 0x00424F00` sizes its scorch or crater from the frame at `+0x298`,
    /// the raw SHP frame count halved (`Load_Image 0x00427B50`), through
    /// `0x0069E7E0`. 30 with no image (`0x00424F57`). Bound by
    /// `populate_anim_frame_dims` for anims with a Scorch/Crater flag.
    pub frame_width: u16,
    /// The middle frame's height, `AnimTypeClass+0x2A0`. See `frame_width`.
    pub frame_height: u16,
    /// Render as VXL+HVA model (true) or SHP sprite (false).
    pub voxel: bool,
    /// Optional voxel turret/barrel alignment offset. Phobos reads the ART
    /// key as a partial three-axis coordinate; stock games use X only.
    pub turret_offset: [i32; 3],
    /// Extra Y pixel offset for sprite rendering.
    pub y_draw_offset: i32,
    /// Extra X pixel offset for sprite rendering.
    pub x_draw_offset: i32,
    /// `UseTurretShadow=` (default false): draw the turret/shadow variant for
    /// this type; presentation-only and inert when absent.
    pub use_turret_shadow: bool,
    /// `Weapon1TurretLocked=` (default false): presentation flag that locks the
    /// primary turret while firing; gameplay rules are unchanged.
    pub weapon1_turret_locked: bool,
    /// Building animation overlays (ActiveAnim, IdleAnim, etc.).
    pub building_anims: Vec<BuildingAnimConfig>,
    /// All21 native records exist even when their selected names are empty.
    pub building_anim_power: [BuildingAnimPowerFlags; 21],
    /// Signed GateStages (BuildingType+16F8): constructor45E1F0 defaults to9;
    /// art ReadInt4612D1 preserves signed32 values used by body frame43EF90.
    pub building_gate_stages: i32,
    /// Signed start/count/rate triples for AnimIdle, AnimActive, AnimAux1,
    /// AnimAux2. Native4615CA..4617B8 partially assigns each scanf triple.
    pub building_body_ranges: [[i32; 3]; 4],
    /// `Buildup=` (BuildingType `+0xE5C`, a 16-byte ReadString, empty by
    /// default): the build-up SHP's name without its extension
    /// (`rules::buildup_asset_catalog`).
    pub buildup: Option<String>,
    /// Present ART Foundation resolved by native474DA0's fixed table.
    /// Missing retains the caller's current index; a present unknown is0.
    pub foundation: Option<u8>,
    /// BibShape: separate SHP for the ground-level pad/bib under a building.
    pub bib_shape: Option<String>,
    /// A war factory's unload art ([`FactoryDoorArt`]).
    pub factory_door: FactoryDoorArt,
    /// Custom palette override from art.ini `Palette=`.
    /// Stored as a palette base name without `.pal`.
    pub palette: Option<String>,
    /// Infantry animation sequence definition name (e.g., "ConSequence").
    /// Points to a `[ConSequence]`-style section in art.ini with frame layouts.
    pub sequence: Option<String>,
    /// `SecondSpawnOffset=` (`TechnoTypeClass+0xDB0`): the same art read's
    /// coordinate read of the image section (`0x0071602E..0x00716058`,
    /// `Read3Int @ 0x00529CA0`), default the constructor's zeros
    /// (`0x0071175F..0x00711773`). A spawn launch hands it to GetFLH as the
    /// base while the owner's burst index is nonzero (`0x006B7448`). Stock:
    /// only `[BSUB]`, `-70,0,0`.
    pub second_spawn_offset: Flh,
    /// Fixed building primary fire screen-pixel offset.
    /// Used by non-turret buildings before converting the pixel delta to world leptons.
    pub primary_fire_pixel_offset: Option<(i32, i32)>,
    /// Fixed building secondary fire screen-pixel offset.
    pub secondary_fire_pixel_offset: Option<(i32, i32)>,
    /// Building GetFLH adds the selected base Techno FLH to the unmirrored
    /// primary pixel offset (PrimaryFireDualOffset +1764, 4538ED..45395A).
    pub primary_fire_dual_offset: bool,
    /// Building fire is held behind the SpecialAnim before weapon emission.
    pub is_anim_delayed_fire: bool,
    /// Phobos `IsAnimDelayedBurst=` (BuildingType ART, default true): a
    /// building's later burst shots skip the `IsAnimDelayedFire=` charge and
    /// fire immediately. Native `BuildingClass::Mission_Attack_AnimDelayedFire`
    /// hook `0x0044B630` reads the current burst index and jumps to `FireAt`
    /// (`0x0044B6C4`) for every shot after the first when this is false.
    pub is_anim_delayed_burst: bool,
    /// BuildingType+16A8, ART ReadBool461169, constructor45E0BA false.
    pub silo_damage: bool,
    /// Phobos `Refinery.UseNormalActiveAnim=` (BuildingType ART, default
    /// false): a refinery with it fills the ordinary `IdleAnim`/`ActiveAnim`
    /// slots at opening and keeps them as storage changes, instead of showing
    /// one storage-tier active anim. Read by
    /// `BuildingTypeExt::LoadFromINIFile`; consumed by the hooks at
    /// `0x445FE4` and `0x450DAA` (`src/Ext/Building/Hooks.Refinery.cpp`).
    pub refinery_use_normal_active_anim: bool,
    /// Phobos `AircraftDockingDir.DefaultToPoseDir=` (BuildingType ART): an
    /// optional per-building override of the global `[AudioVisual]` switch.
    /// `None` inherits the rules INI value; `Some(false)` makes an aircraft
    /// with no explicit docking direction use the building's current facing.
    pub phobos_aircraft_docking_dir_default_to_pose_dir: Option<bool>,
    /// Phobos `ZShapePointMove.OnBuildup=` (BuildingType ART, default false):
    /// keep the `ZShapePointMove` origin during the Construction and Selling
    /// buildups, which the original skips at `0x0043D712` after the mission
    /// compares at `0x0043D6E5`. Read by
    /// `BuildingTypeExt::LoadFromINIFile`; consumed by the hook at
    /// `0x43D6E5` (`src/Ext/Building/Hooks.cpp`, Apply `0x43D6EF`). The draw
    /// owner reads it only when `RuleSet::phobos()` is on.
    pub z_shape_point_move_on_buildup: bool,
    /// Signed number of Building AI visits used by the delayed-fire latch.
    pub delayed_fire_delay: i32,
    /// SHP vehicle: walk animation frame count per facing (from `WalkFrames=`).
    pub walk_frames: Option<u16>,
    /// SHP vehicle: firing animation frame count per facing (from `FiringFrames=`).
    pub firing_frames: Option<u16>,
    /// SHP vehicle: standing animation frame count per facing (from `StandingFrames=`).
    pub standing_frames: Option<u16>,
    /// SHP vehicle: number of facing directions (from `Facings=`, default 8).
    pub shp_facings: u8,
    /// Signed building brightness addition (ExtraLight= in art.ini).
    /// DrawBody 0043D824 adds signed BuildingType+1548 to top-cell brightness
    /// for the body and Buildup alike; the gate branch 0043D644 omits it. It
    /// is separate from NormalZAdjust.
    /// Retail values: GADPSA=350, GAICBM=-100.
    pub extra_light: i32,
    /// BuildingType +0x1702, art parser 004612B4: use the cell ISO Convert.
    pub terrain_palette: bool,
    /// `UseBuffer=` (TechnoType `+0xDAC`): constructor `0x00710AF0` writes
    /// false; `TechnoTypeClass::ReadINI` (`0x0071576F..0x0071578D`) reads it
    /// with ReadBool (`0x005295F0`) from the ART INI under the type's own ID,
    /// not its `Image=`, the current byte as default. Read through
    /// [`ArtRegistry::use_buffer`]; it selects the depth-tested voxel raster.
    pub use_buffer: bool,
    /// `DisableVoxelCache=` (TechnoType `+0xDBE`) and `DisableShadowCache=`
    /// (`+0xDBF`): the constructor writes false to both (`0x00711658`,
    /// `0x0071165E`); ReadINI reads them like `UseBuffer=`, with ReadBool
    /// under the type's own ID, the current byte as default (`0x00715967`,
    /// `0x0071598B`). Read through [`ArtRegistry::disable_voxel_cache`] and
    /// [`ArtRegistry::disable_shadow_cache`]: they key a part or shadow draw
    /// -1 (`0x00706806`, `0x00706C33`).
    pub disable_voxel_cache: bool,
    pub disable_shadow_cache: bool,
    /// `CanBeHidden=` (TechnoType `+0x724`): constructor `0x00711229` writes
    /// true; ReadINI (`0x007121EB..0x00712202`) reads it the same way as
    /// `UseBuffer=`, with ReadBool from the ART INI under the type's own ID.
    /// Projected onto `ObjectType::can_be_hidden`.
    pub can_be_hidden: bool,
    /// `QueueingCell=` (BuildingType+0x1618/+0x161C): `ReadMinMax @ 0x00529880`
    /// on the ARTMD section at `0x00461506`, default `(0, 0)`. Mission_Harvest
    /// adds the low words to the dock's NW cell for the waiting miner's staging
    /// search (`0x0073ED25..0x0073ED3B`). GAREFN/NAREFN: `4,1`.
    pub queueing_cell: [i32; 2],
    /// `DockingOffset%d` pads by slot index, up to the last one present in
    /// the ART section, within the contact limit. An absent slot before
    /// it is a zero pad. The art→rules merge in
    /// [`crate::rules::ruleset`] is what applies `NumberOfDocks`-aware sizing —
    /// see `ObjectType::pads` for the merged shape.
    pub pads: Vec<crate::rules::object_type::DockPad>,
    /// Pixel offsets where fire/smoke overlays appear when building health < ConditionYellow.
    /// Parsed from DamageFireOffset0=X,Y .. DamageFireOffset7=X,Y in art.ini. Max 8.
    pub damage_fire_offsets: Vec<DamageFireOffset>,
    /// Building height in cell-height units (from `Height=` in art.ini).
    /// BuildingType Dimension2 (464AF0) uses Height * 104 world leptons for Z;
    /// its X/Y dimensions independently use the foundation's 256-lepton cells.
    pub height: i32,
    /// Fire port pixel offsets for garrison muzzle flashes.
    /// Parsed from `MuzzleFlash0=X,Y` through `MuzzleFlash9=X,Y` in art.ini.
    /// Each entry is a screen-space offset from the building's center.
    pub muzzle_flash_positions: Vec<(i32, i32)>,
    /// Valid cells from art.ini AddOccupy1..8, scanned by slot number.
    /// Signed offsets from the building's origin (rx, ry) — negative = west/north.
    pub add_occupy: [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT],
    /// Valid cells from art.ini RemoveOccupy1..8, scanned by slot number.
    pub remove_occupy: [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT],
    /// Middle integer of `Deploy=<start>,<frames>,<rate>` in the infantry
    /// sequence section referenced by `sequence`. `None` when the sequence
    /// is undefined or doesn't have a `Deploy` entry. Drives the per-type
    /// Deploying-phase duration via `sim::deploy::compute_anim_ticks`.
    pub deploy_frames: Option<u16>,
    /// Middle integer of `Undeploy=<start>,<frames>,<rate>` in the sequence.
    pub undeploy_frames: Option<u16>,
    /// Middle integer of `DeployedFire=<start>,<frames>,<rate>` in the sequence.
    pub deployed_fire_frames: Option<u16>,
    /// `ZShapePointMove=X,Y` (`BuildingTypeClass +0x1530/+0x1534`): pixel
    /// shift of the BUILDNGZ z-shape a building body writes its depth through
    /// (`BuildingClass_DrawBody 0x0043D6EF..0x0043D77A`). Retail sets it on
    /// ten tall structures; default 0,0.
    pub z_shape_point_move: (i32, i32),
    /// `NormalZAdjust=` (`BuildingTypeClass +0x1520`, read at `0x004613A6`):
    /// the building body's own Z term before the height lift is cancelled.
    /// Retail sets it only on GAFSDF (-10); default 0.
    pub normal_z_adjust: i32,
    /// `DoubleThick=` (`BuildingTypeClass +0x16B1`): the constructor
    /// (`0x0045E0F0`) writes false and `BuildingTypeClass::ReadINI`
    /// (`0x0046112F..0x00461146`) reads it with ReadBool from this ART
    /// section, the current byte as default. The AnimType key of the same
    /// name is [`AnimTypeRuntimeConfig::double_thick`]. A warping building of
    /// such a type draws at 75% translucency, not 50%.
    pub building_double_thick: bool,
    /// Phobos `TurretShadow=` (TechnoType ART, default inherits
    /// `[AudioVisual] DrawTurretShadow`): the type also draws a stencil
    /// shadow of its turret and barrel.
    pub phobos_turret_shadow: Option<bool>,
    /// Phobos `ShadowIndices=` (TechnoType ART): the VXL section indices whose
    /// stencils make up the body shadow. Empty keeps the stock single
    /// `ShadowIndex=` section.
    pub phobos_shadow_indices: Vec<i32>,
    /// Phobos `ShadowIndex.Frame=` (TechnoType ART, default 0): the HVA frame
    /// the `ShadowIndex=` section's stencil samples.
    pub phobos_shadow_index_frame: i32,
    /// Phobos `ShadowIndices.Frame=` (TechnoType ART): the HVA frame per
    /// `ShadowIndices=` entry, in order. A missing entry, or -1, samples the
    /// frame the shadow is drawn for: the body's on an aircraft, and frame
    /// zero on a unit, whose stencil the native draw always sampled at zero.
    pub phobos_shadow_indices_frames: Vec<i32>,
    /// Phobos `ShadowSizeCharacteristicHeight=` (TechnoType ART): the flight
    /// height `[AudioVisual] HeightShadowScaling` divides by, in place of the
    /// type's own `JumpjetHeight=`/`FlightLevel=`.
    pub phobos_shadow_size_characteristic_height: Option<i32>,
    /// Kratos `ExtraFireFLHData` (TechnoType ART, `ExtraFireEffect.cpp:72`):
    /// the fallback launch FLH when the attachment's rules FLH is disabled.
    pub kratos_extra_fire_flh: crate::rules::kratos_attach_effect::KratosExtraFireFlhArt,
    /// Phobos `LaserTrail.Types=` (ART): projectile and VoxelAnim trail type
    /// indices, resolved against [`ArtRegistry::laser_trails`]. VERA also
    /// reads the same ART key on a VoxelAnim's image section; Phobos's
    /// Rules-side `[VoxelAnimType] LaserTrail.Types` remains the fallback.
    pub laser_trail_types: Vec<u32>,
    /// Phobos `LaserTrailN.Type/FLH/IsOnTurret=` (TechnoType ART): per-slot
    /// trails in ascending slot order, stopped at the first missing or
    /// unresolvable `.Type`.
    pub laser_trail_attachments: Vec<crate::rules::laser_trail_type::LaserTrailAttachment>,
}

impl ArtEntry {
    /// `TurretOffset` in the space the active game uses. Phobos reads the ART
    /// key as a three-axis coordinate; stock gamemd keeps its original X
    /// scalar, so a stock game ignores authored Y and Z.
    pub fn effective_turret_offset(&self, phobos: bool) -> [i32; 3] {
        if phobos {
            self.turret_offset
        } else {
            [self.turret_offset[0], 0, 0]
        }
    }
}

/// One native building-damage-fire art offset.
///
/// The source pair remains available for z-adjust. The world delta is bound once
/// during rules initialization so authoritative simulation never performs float
/// coordinate conversion.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DamageFireOffset {
    pub pixel_x: i32,
    pub pixel_y: i32,
    pub world_dx: i32,
    pub world_dy: i32,
}

/// Which category of building animation this is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BuildingAnimKind {
    Active,
    Idle,
    Super,
    Special,
    Production,
}

/// Animation name plus the frame-timing metadata from that animation section.
#[derive(Debug, Clone, Hash)]
pub struct BuildingAnimVariantConfig {
    pub anim_type: String,
    pub loop_start: u16,
    pub loop_end: u16,
    pub loop_count: i32,
    pub rate: u16,
    pub start_frame: u16,
    pub ping_pong: bool,
}

/// One `Translucency.KeyframeN=` entry as Phobos `KeyframeDataEntry` stores it:
/// the percentage is kept as raw `f64` bits so [`AnimTypeRuntimeConfig`] keeps
/// its `Eq`/manual `Hash` shape, and the value is already mapped through
/// `TranslucencyLevel`'s 0/25/50/75 operator (other integers become 0).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PhobosTranslucencyKeyframe {
    percentage_bits: u64,
    level: u8,
}

impl PhobosTranslucencyKeyframe {
    pub fn percentage(self) -> f64 {
        f64::from_bits(self.percentage_bits)
    }

    pub const fn level(self) -> u8 {
        self.level
    }
}

/// One authored keyframe before Phobos `animLength` (the AnimType End) is
/// known. `Absolute` is a frame index against End; an ART section that omits
/// `End=` only learns its End when the SHP header binds, so the raw inputs
/// stay here and [`PhobosTranslucencyAnimation::resolve_absolute`] rebuilds
/// the active percentages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PhobosTranslucencyKeyframeSource {
    percentage_bits: Option<u64>,
    absolute: Option<i32>,
    value: i32,
}

/// A Phobos `Animatable<TranslucencyLevel>` keyframe curve:
/// `Translucency.KeyframeN.{Percentage,Absolute,Value}`,
/// `Translucency.Keyframe.ResetValues` and `Translucency.Interpolation`.
/// `base` is `Some(level)` when the plain base key was parsed (only stored for
/// `Translucency.Cloaked`, whose `HasValues()` distinguishes an absent base
/// from an explicit zero); the ordinary `Translucency=` base comes from the
/// stock [`AnimTypeRuntimeConfig::translucency`] field.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct PhobosTranslucencyAnimation {
    keyframes: Vec<PhobosTranslucencyKeyframe>,
    interpolation_linear: bool,
    base: Option<u8>,
    sources: Vec<PhobosTranslucencyKeyframeSource>,
}

impl PhobosTranslucencyAnimation {
    pub fn keyframes(&self) -> &[PhobosTranslucencyKeyframe] {
        &self.keyframes
    }

    /// Rebuild the active percentages after the bound AnimType End changes.
    fn resolve_absolute(&mut self, absolute_length: i32) {
        self.keyframes = resolve_phobos_translucency_keyframes(&self.sources, absolute_length);
    }

    pub const fn interpolation_linear(&self) -> bool {
        self.interpolation_linear
    }

    pub const fn base(&self) -> Option<u8> {
        self.base
    }

    /// Phobos `Animatable::HasValues()`: any keyframe, or a base value that was
    /// parsed.
    pub fn has_values(&self) -> bool {
        !self.keyframes.is_empty() || self.base.is_some()
    }
}

/// Native-like metadata used by app-side `AnimClass` runtime slices.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimTypeRuntimeConfig {
    /// False means the allocated native type has never completed ART ReadINI.
    /// It retains constructor bounds. Only a reached saved type load can
    /// supply an image without this ART read.
    pub art_body_read: bool,
    /// ObjectType::ReadINI @ 0x005F933B reads Image from the exact AnimType
    /// section with a 25-byte buffer and the constructor's type ID default.
    /// Keep this animation value separate from generic object-art resolution.
    pub image: String,
    /// Inherited ObjectType::ReadINI AlphaImage value (`+0x213`, 25 bytes),
    /// distinct from Image and present only for a type whose ART body was read.
    pub alpha_image: String,
    pub start: i32,
    pub loop_start: i32,
    pub loop_end: i32,
    pub end: i32,
    /// Whether `End=` was explicitly present. Explicit zero differs from omission.
    pub explicit_end: Option<i32>,
    /// Whether `LoopEnd=` was explicitly present.
    pub explicit_loop_end: Option<i32>,
    /// Signed SHP frame count read from header offset +6 during asset binding.
    pub raw_shp_frame_count: Option<i32>,
    /// YR resolver427C62's raw-count/2, or the largest frame when bound by
    /// RA2's named constructor. InitTheater can later replace just the image.
    pub middle_frame: Option<i32>,
    /// Signed SHP height read from header offset +4 during asset binding:
    /// `MOVSX [image+4]`, as `LightningStorm::CreateCloudBolt` reads its first
    /// bolt's image (`0x0053A16B`).
    pub raw_shp_height: Option<i32>,
    pub loop_count: i32,
    pub rate_logic_frames: u16,
    pub normalized: bool,
    pub tiberium_chain_reaction: bool,
    pub is_tiberium: bool,
    pub hide_if_no_ore: bool,
    /// Phobos `AnimTypeExt::HideIfNoOre_Threshold` (`src/Ext/AnimType/Body.h`,
    /// read as a `Valueable<int>` with constructor default 0): the smallest
    /// contained tiberium value at which a `HideIfNoOre=` anim still draws.
    /// Read in every build; only a game with Phobos on uses it.
    pub hide_if_no_ore_threshold: i32,
    /// Fixed ARTMD `IsAnimatedTiberium=`, AnimType+0x360: constructor427530
    /// defaults false; ReadINI427D00 retains the prior bool on absent input.
    /// AnimAI4243BC checks the shifted virtual cell's CellAnim identity and
    /// marks a mismatch inactive. After user load, the separate refresh4261D0
    /// uses every flagged Anim's stored Location to select the resource's
    /// ColorScheme Convert, including inactive and attached entries.
    pub is_animated_tiberium: bool,
    pub tiberium_spread_radius: i32,
    /// The Type references (`TiberiumSpawnType=`, `Spawns=`, `Warhead=`,
    /// `SpawnsParticle=`, `Next=`, `BounceAnim=`, `ExpireAnim=`,
    /// `TrailerAnim=`) are the upper-cased stored IDs the ordered Rules
    /// processor's factories answered (`AnimTypeReferences`).
    pub tiberium_spawn_type: Option<String>,
    /// Raw `MakeInfantry=` index. Native defaults to -1 and treats every
    /// other value as enabling the AnimClass cell-occupation lifecycle.
    pub make_infantry: i32,
    /// Phobos `AnimTypeExt::MakeInfantryOwner` (`OwnerHouseKind`, default
    /// `Victim`): the House a `MakeInfantry=` animation takes.
    pub phobos_make_infantry_owner: crate::rules::ares_warhead::HouseSelector,
    /// Ares AnimTypeExt+8 `MakeInfantryOwner` (Valueable<OwnerHouseKind>,
    /// constructor Invoker; LoadFromINI 1000A4B0), the House
    /// AnimTypeExt::SetMakeInfOwner (1000A5F0) gives the anim.
    pub ares_make_infantry_owner: crate::rules::ares_warhead::HouseSelector,
    /// Ares AnimTypeExt+0xC `CustomPalette` (CustomPalette, Temperate
    /// mode): the palette file a nonempty read names, `~~~` standing for
    /// the theater extension (`CustomPalette::LoadFromINI`, 1000A4B0 after
    /// MakeInfantryOwner). AnimClass_Draw_SetPalette (Ares.dll 1000ACE0,
    /// hook 0x4232CE) draws the anim with it, and
    /// BulletClass_Draw_SetAnimPalette (1001A7B0, hook 0x468379) a bullet
    /// whose Image names this AnimType; `CustomPalettes` (Ares branch) in the sprite
    /// atlas loads it for both.
    pub(crate) ares_custom_palette: Option<String>,
    /// Phobos `AnimTypeExt::Palette` (`Body.cpp:81`) reads the same
    /// `CustomPalette=` key unconditionally while Phobos plays; its
    /// `CustomPalette` is constructed in `PaletteMode::Temperate`
    /// (`Body.h:88`), whose `CreateConvert` is a 53-row Convert
    /// (`Utilities/Constructs.cpp:104-108`). Kept apart from
    /// `ares_custom_palette` so the Ares-way reader and its switch accounting
    /// stay unchanged; the raw read is unrecorded (`phobos_shared_key_read`),
    /// so the key does not turn Phobos on by itself.
    pub(crate) phobos_custom_palette: Option<String>,
    /// Phobos `CreateUnit=` + `CreateUnit.Owner` (default `Victim`) +
    /// `CreateUnit.RemapAnim` (default no): `Some` when the animation names a
    /// unit type, which overrides the owner kind and permits remap.
    pub phobos_create_unit: Option<(crate::rules::ares_warhead::HouseSelector, bool)>,
    /// Phobos `CreateUnit.InheritFacings=` (`New/Type/Affiliated/CreateUnitTypeClass.cpp:9`):
    /// only a create-unit anim with this key stores the destroyed body facing.
    pub phobos_create_unit_inherit_facings: bool,
    /// Phobos `CreateUnit.InheritTurretFacings=` (same source, line 10): only a
    /// create-unit anim with this key stores the destroyed turret facing.
    pub phobos_create_unit_inherit_turret_facings: bool,
    /// Phobos `CreateUnit=` resolved TechnoType; `None` for an absent key,
    /// `none`/`<default>` or an unknown name.
    pub phobos_create_unit_type: Option<crate::rules::superweapon_type::TechnoTypeReference>,
    /// Phobos `CreateUnit.Mission=` (default Guard).
    pub phobos_create_unit_mission: crate::rules::mission_data::MissionType,
    /// Phobos `CreateUnit.AIMission=` (nullable; overrides Mission for
    /// non-human owners when set).
    pub phobos_create_unit_ai_mission: Option<crate::rules::mission_data::MissionType>,
    /// Phobos `CreateUnit.Facing=` (0..=255, default 0).
    pub phobos_create_unit_facing: u8,
    /// Phobos `CreateUnit.RandomFacing=` (default yes).
    pub phobos_create_unit_random_facing: bool,
    /// Phobos `CreateUnit.RequireOwner=` (default no).
    pub phobos_create_unit_require_owner: bool,
    /// Phobos `CreateUnit.AlwaysSpawnOnGround=` (default no).
    pub phobos_create_unit_always_spawn_on_ground: bool,
    /// Phobos `CreateUnit.SpawnParachutedInAir=` (default no).
    pub phobos_create_unit_spawn_parachuted_in_air: bool,
    /// Phobos `CreateUnit.ConsiderPathfinding=` (default no).
    pub phobos_create_unit_consider_pathfinding: bool,
    /// Phobos `CreateUnit.SpawnHeight=` (default -1).
    pub phobos_create_unit_spawn_height: i32,
    /// Phobos `CreateUnit.SpawnAnim=`: resolved AnimType IDs (random pick).
    pub phobos_create_unit_spawn_anim: Vec<String>,
    /// Phobos `AttachedSystem=`: resolved ParticleSystemType ID, or `None`.
    pub phobos_attached_system: Option<String>,
    /// Phobos `VisibleTo=` (default All).
    pub phobos_visible_to: crate::rules::phobos_shields::AffectedHouse,
    /// Phobos `VisibleTo.ConsiderInvokerAsOwner=` (default no).
    pub phobos_visible_to_consider_invoker_as_owner: bool,
    /// Phobos `RestrictVisibilityIfCloaked=` (default no).
    pub phobos_restrict_visibility_if_cloaked: bool,
    /// Phobos `DetachOnCloak=` (default yes).
    pub phobos_detach_on_cloak: bool,
    pub bouncer: bool,
    pub spawns: Option<String>,
    pub spawn_count: i32,
    pub running_frames: i32,
    /// art.ini `Damage=`, `AnimTypeClass+0x2A8`.
    ///
    /// gamemd-derived: `AnimTypeClass::ReadINI @ 0x00427D00` reads it through
    /// `CCINIClass::ReadDouble` into `param_1[0xaa]` (= byte offset `0x2A8`), so
    /// this is a **double**, not an integer — the stock population is dominated
    /// by fractional values such as `.003`. The constructor
    /// (`AnimTypeClass::AnimTypeClass @ 0x00427530`, `param_1[0xaa]/[0xab] = 0`)
    /// leaves it `0.0` when the key is absent, and the read passes the current
    /// value back as its own default.
    ///
    /// The per-frame damage arm at
    /// `AnimClass::AI 0x00424507..0x0042464C` accumulates this into
    /// `AnimClass+0x188`, which the constructor seeds to **`1.0`**
    /// (`0x00421FA4` zeroes the low dword, `0x00421FC8` writes `0x3FF00000` to
    /// the high dword), so the first armed frame always emits at least one
    /// point. `Simulation::visit_anim` consumes it after a due frame advance.
    pub damage: NativeF64Bits,
    /// art.ini `Warhead=`, `AnimTypeClass+0x330`, resolved by
    /// `WarheadTypeClass::FindOrAllocate`. Stock per-frame damage selects
    /// `[CombatDamage] C4Warhead`/`FlameDamage2`, leaving this to Bouncer
    /// landings. Ares AnimClass_Update_DamageDelay1000B179 also uses it for
    /// ordinary damage, before falling back to the stock selection.
    pub warhead: Option<String>,
    /// art.ini `DamageRadius=`, `AnimTypeClass+0x334`. Bouncer-landing only.
    pub damage_radius: i32,
    /// art.ini `Elasticity=`, `AnimTypeClass+0x310`, a `ReadDouble`.
    /// Constructor default `0x3FE99999_A0000000` — the single-precision `0.8f`
    /// widened, **not** the nearest double to 0.8.
    pub elasticity: NativeF64Bits,
    /// art.ini `MinZVel=`, `AnimTypeClass+0x318`, a `ReadDouble`.
    /// Constructor default `0x400C0000_00000000` = **3.5**.
    pub min_z_vel: NativeF64Bits,
    /// art.ini `MaxXYVel=`, `AnimTypeClass+0x328`, a `ReadDouble`.
    /// Constructor default `0x402E0000_00000000` = **15.0**.
    pub max_xy_vel: NativeF64Bits,
    /// art.ini `IsMeteor=`, `AnimTypeClass+0x356`. Shares the constructor's
    /// `BounceClass` fork with `Bouncer=`, launched as a meteor
    /// (`sim::anim_class::anim_constructor_draws`).
    pub is_meteor: bool,
    /// art.ini `IsVeins=`, `AnimTypeClass+0x355`. Zero stock sections author it.
    pub is_veins: bool,
    /// art.ini `IsFlamingGuy=`, `AnimTypeClass+0x354`. Gates
    /// `AnimClass::BounceAI @ 0x00425670` — the flaming-infantry runner — from
    /// `AnimClass::AI`'s third statement. One stock section (`FLAMEGUY`).
    pub is_flaming_guy: bool,
    /// art.ini `Scorch=`, `AnimTypeClass+0x36B`, read by
    /// `AnimClass::Middle @ 0x00424F00`.
    pub scorch: bool,
    /// art.ini `Crater=`, `AnimTypeClass+0x36D`, read by
    /// `AnimClass::Middle @ 0x00424F00`.
    pub crater: bool,
    /// art.ini `ForceBigCraters=`, `AnimTypeClass+0x36E`, read by
    /// `AnimClass::Middle @ 0x00424F00`.
    pub force_big_craters: bool,
    /// art.ini `Sticky=`, `AnimTypeClass+0x36F`.
    pub sticky: bool,
    /// art.ini `PsiWarning=`, `AnimTypeClass+0x373`, read by `AnimClass::AI`.
    pub psi_warning: bool,
    /// art.ini `DoubleThick=`, `AnimTypeClass+0x368`.
    pub double_thick: bool,
    /// art.ini `Flamer=`, `AnimTypeClass+0x36C`. Zero stock sections author it.
    pub flamer: bool,
    /// art.ini `SpawnsParticle=`, `AnimTypeClass+0x2CC`, resolved by
    /// `ParticleTypeClass::FindOrCreate`. Read by
    /// `AnimClass::Middle @ 0x00424F00`, `NumParticles` times.
    ///
    /// Unlike every other key in this parser, `ReadINI` writes the field
    /// **only when the key is present** (`0x00427D00`: the store sits inside
    /// the `if (ReadString != 0)` arm), so an absent key keeps the
    /// constructor's `-1`. `None` here is that `-1`, or the factory's `-1`
    /// for `<none>`.
    pub spawns_particle: Option<String>,
    /// art.ini `NumParticles=`, `AnimTypeClass+0x2D0`.
    pub num_particles: i32,
    /// Ares AnimTypeExt+0x18/+0x1C `SpawnsParticle.RangeMinimum` and
    /// `SpawnsParticle.RangeMaximum` (Valueable<Leptons>, constructor 0;
    /// LoadFromINI 1000A4B0 through 1000A5D0): either nonzero spreads the
    /// SpawnsParticle particles around the anim (`Simulation::anim_middle`).
    pub ares_spawns_particle_range: [i32; 2],
    /// Ares AnimTypeExt+0x24 `Damage.Delay` (Valueable<int>, constructor 0):
    /// above zero, an anim whose `Damage=` is at least 1 delivers its whole
    /// Damage once every this many frames.
    pub ares_damage_delay: i32,
    /// Ares AnimTypeExt+0x20 `Weapon` (Valueable<WeaponTypeClass*>, Find
    /// only, constructor null): the weapon whose bullet the anim's damage
    /// detonates instead of the area damage. The ordered Rules processor
    /// resolves it with the ART body (`AnimTypeReferences`).
    pub ares_weapon: Option<String>,
    /// Phobos `AnimTypeExt::Layer_UseObjectLayer` (`Nullable<bool>`, unset by
    /// default): when set for an attached animation, `true` uses the parent's
    /// current layer and `false` uses the animation type's own `Layer=`. Unset
    /// keeps stock's Ground layer for attached animations.
    pub phobos_layer_use_object_layer: Option<bool>,
    /// Phobos `AnimTypeExt::AttachedAnimPosition` (enum byte, Default = 0):
    /// `Default` keeps the stock owner-relative location; `Center` anchors at
    /// the parent's visual coordinates; `Ground` also pins the Z coordinate to
    /// the cell floor height.
    pub phobos_attached_anim_position: AttachedAnimPosition,
    /// Phobos `AnimTypeExt::Weapon` (`Valueable<WeaponTypeClass*>`,
    /// `Read<true>`): a non-null weapon detonated at the animation's
    /// coordinates with the applied damage instead of area damage. Read on
    /// every pass regardless of Ares; the field is consumed only while
    /// `rules.phobos()` is on.
    pub phobos_weapon: Option<String>,
    /// Phobos `AnimTypeExt::Damage_Delay` (`Valueable<int>`, default 0), in
    /// animation frames. Shared with Ares's `Damage.Delay` only when Phobos is
    /// off; it does not by itself enable Phobos. Read with Phobos's
    /// `Valueable<int>` parser (`Parser<int, 1>`).
    pub phobos_damage_delay: i32,
    /// Phobos `AnimTypeExt::Damage_DealtByInvoker` (`Nullable<bool>`): overrides
    /// `[CombatDamage] AnimDamage.DealtByInvoker` for this animation.
    pub phobos_damage_dealt_by_invoker: Option<bool>,
    /// Phobos `AnimTypeExt::Damage_ApplyOncePerLoop` (`Valueable<bool>`,
    /// default false): deliver damage only on the animation's first damage
    /// frame each loop instead of every frame / every `Damage.Delay` frames.
    pub phobos_damage_apply_once_per_loop: bool,
    /// Phobos `AnimTypeExt::Damage_ApplyFirepowerMult` (`Nullable<bool>`):
    /// overrides `[CombatDamage] AnimDamage.ApplyFirepowerMult` for this
    /// animation.
    pub phobos_damage_apply_firepower_mult: Option<bool>,
    /// Kratos `[AnimType] Damage.Delay=` (AnimDamageData, default 0): frames
    /// between Kratos anim damage packets.
    pub kratos_damage_delay: i32,
    /// Kratos `[AnimType] Damage.InitDelay=` (default `Damage.Delay`),
    /// read once when the animation's Kratos damage status first updates.
    pub kratos_damage_init_delay: i32,
    /// Kratos `[AnimType] Damage.KillByCreater=` (default no): the anim's
    /// creator gets kill credit and an animation owned by its creator cannot
    /// hurt it.
    pub kratos_damage_kill_by_creater: bool,
    /// Kratos `[AnimType] Warhead.PlayAnim=` (default no): play the stock
    /// damage animation selected for the warhead after a Kratos warhead hit.
    pub kratos_warhead_play_anim: bool,
    /// Kratos `[AnimType] Weapon=` raw value when it is not an empty or
    /// `none` value; `<none>` stays present so the lookup fails without
    /// falling back to `Warhead=`, as in Kratos's `IsNotNone`.
    pub kratos_weapon: Option<String>,
    /// Kratos `[AnimType] Weapon.AllowDamage=` (default no): use the weapon's
    /// Damage instead of the animation's Damage.
    pub kratos_weapon_allow_damage: bool,
    /// art.ini `ShouldFogRemove=`, `AnimTypeClass+0x374`.
    /// Constructor default **true**.
    pub should_fog_remove: bool,
    /// art.ini `ShouldUseCellDrawer=`, `AnimTypeClass+0x35C`.
    /// Constructor default **true**.
    pub should_use_cell_drawer: bool,
    pub detail_level: i32,
    pub next: Option<String>,
    pub bounce_anim: Option<String>,
    pub expire_anim: Option<String>,
    pub trailer_anim: Option<String>,
    pub trailer_seperation: i32,
    pub random_loop_delay: Option<(i32, i32)>,
    pub random_rate_logic_frames: Option<(u16, u16)>,
    pub y_draw_offset: i32,
    pub z_adjust: i32,
    pub y_sort_adjust: i32,
    pub layer: AnimLayer,
    pub flat: bool,
    pub tiled: bool,
    /// Raw art.ini `Translucency=` value; zero when omitted.
    pub translucency: i32,
    /// Raw art.ini `TranslucencyDetailLevel=` value; zero when omitted.
    pub translucency_detail_level: i32,
    pub translucent: bool,
    /// art.ini `AltPalette=`. gamemd's animation draw path picks the palette in a
    /// cascade: an explicit per-instance palette wins, otherwise the global
    /// ANIM.PAL conversion is used — except when this flag is set, which swaps in
    /// the first colour scheme's converted unit palette instead. **31** stock
    /// art.ini sections set it — every one of them `yes` — including the Battle
    /// Bunker, the `CABUNK0x` bunkers, the Weather Storm clouds and the squid
    /// grapple; 23 of the 31 are also declared in `[Animations]`. (Derived by
    /// section-scanning `artmd.ini` with the exact spelling `AltPalette`;
    /// gamemd's `CCINIClass` key lookup is case-sensitive, so only that spelling
    /// counts. The doc previously said 41, which no scan of the retail file
    /// reproduces.)
    pub alt_palette: bool,
    /// art.ini `UseNormalLight=`. The retail art.ini documents this as "does this
    /// anim always draw at 100% brightness? (def=no)", and gamemd's animation draw
    /// matches: it initialises the shape's brightness argument to full
    /// (1000 = 1.0) and, in each of that function's branches, only replaces it
    /// with a scalar read off the animation's cell when this flag is clear. So a
    /// set flag makes the animation ignore map lighting entirely rather than
    /// merely brightening it. At least one further native site reads the same
    /// gate outside that function and was not traced, and the branch taken when
    /// an animation instance carries its own palette convert takes brightness
    /// from an instance field rather than a cell scalar — its stock reachability
    /// is UNCHECKED.
    /// 43 stock sections set it, all the explosion/fire/flash families —
    /// `TWLT*`, `S_BANG*`, `S_BRNL*`, `S_CLSN*`, `S_TUMU*`, `BURN-S/M/L`, `FIRE3`,
    /// `EXPLOSML/MED/LRG/LB`, `BRRLEXP*`, `CRIVEXP*`, `APOCEXP`, `VTEXPLOD`,
    /// `KTSTLEXP`, `PULSEFX1/2`, `EMP_FX01`, `BEHIND`.
    pub use_normal_light: bool,
    pub shadow: bool,
    pub ping_pong: bool,
    pub reverse: bool,
    /// The sound `AnimClass::Start @ 0x00424CE0` plays (AnimType +2F8),
    /// and the one `AnimClass::UnInit @ 0x004255B0` plays (+2FC). Only the
    /// rules processor sets them (`AnimTypeReferences`), from `StartSound=`
    /// else `Report=`, and `StopSound=`, resolved against SOUNDMD.
    pub start_sound: Option<String>,
    pub stop_sound: Option<String>,
    /// Tiberian Sun's `BounceSound=` and `ExpireSound=` (Firestorm 2.0
    /// AnimType +180/+184), which a `Bouncer=` chunk plays where it bounces
    /// and where it comes down on dry ground. gamemd reads neither, so only
    /// an ART section that sets one plays it; the rules processor resolves
    /// them as it does `StopSound=`. See docs/en/ts-anim-sounds.md.
    pub bounce_sound: Option<String>,
    pub expire_sound: Option<String>,
    /// Kratos `[AnimType] WakeAnimOnWater=`: `None` keeps `[General] Wake=`;
    /// an authored name (including one no AnimType resolves) replaces it.
    pub kratos_wake_anim_on_water: Option<String>,
    /// Kratos `[AnimType] ExpireAnimOnWater=`: `None` keeps the stock
    /// `SplashList=` choice; an authored name replaces it.
    pub kratos_expire_anim_on_water: Option<String>,
    /// Phobos `AnimTypeExt` fire/water keys (`src/Ext/AnimType/Body.cpp`,
    /// `LoadFromINIFile`). Read in every ART body; only a game with Phobos on
    /// consumes them.
    pub phobos_constrain_fire_anims_to_cell_spots: bool,
    /// `Nullable<LandTypeFlags>`: `None` selects the `Scorch=`-dependent
    /// default (`Water|Rock|Beach|Ice` for a scorch, none otherwise).
    pub phobos_fire_anim_disallowed_land_types: Option<u16>,
    /// `Nullable<bool>`: `None` selects `Scorch=` (true for scorch, false
    /// otherwise).
    pub phobos_attach_fire_anims_to_parent: Option<bool>,
    /// `Nullable<int>`: `None` selects `1 + Flamer`.
    pub phobos_small_fire_count: Option<i32>,
    pub phobos_small_fire_anims: Vec<String>,
    pub phobos_small_fire_chances: Vec<crate::util::native_x87::NativeF64Bits>,
    pub phobos_small_fire_distances: Vec<crate::util::native_x87::NativeF64Bits>,
    pub phobos_large_fire_count: i32,
    pub phobos_large_fire_anims: Vec<String>,
    pub phobos_large_fire_chances: Vec<crate::util::native_x87::NativeF64Bits>,
    pub phobos_large_fire_distances: Vec<crate::util::native_x87::NativeF64Bits>,
    pub phobos_explode_on_water: bool,
    pub phobos_warhead_detonate: bool,
    pub phobos_wake_anim: Vec<String>,
    /// `NullableVector<AnimTypeClass*>`: `Some` replaces the global
    /// `[CombatDamage] SplashList=` even when it resolves empty.
    pub phobos_splash_anims: Option<Vec<String>>,
    pub phobos_splash_anims_pick_random: bool,
    pub phobos_extra_shadow: bool,
    /// Phobos `AnimTypeExt::Crater_DestroyTiberium` (`Nullable<bool>`):
    /// `None` inherits `[General] AnimCraterDestroyTiberium=`.
    pub phobos_crater_destroy_tiberium: Option<bool>,
    /// Phobos `AnimTypeExt::DetachedReport` (`ValueableIdx<VocClass>`, default
    /// -1): one-shot `VocClass::PlayAt` cue played by `AnimClass::Start`
    /// (`0x424CF1`) independently of the anim's `StartSound=` handle.
    pub phobos_detached_report: Option<String>,
    /// `AltPalette.ApplyLighting=` (Phobos, default false): selects the lit
    /// shade-count colour-scheme twin (`+1` parity in `ColorScheme::Array`).
    pub phobos_alt_palette_apply_lighting: bool,
    /// `AltPalette.UseInvokerFallback=` (Phobos `Nullable<bool>`): overrides
    /// `[AudioVisual] AnimRemapUseInvokerFallback=` for an ownerless AltPalette
    /// anim.
    pub phobos_alt_palette_use_invoker_fallback: Option<bool>,
    /// `TheaterPalette=` (Phobos `Nullable<bool>`): overrides the runtime
    /// cell-weather palette choice.
    pub phobos_theater_palette: Option<bool>,
    /// `Tiled.Interval=` (Phobos int, default 0): positive values replace the
    /// tiled column row height with this many pixels.
    pub phobos_tiled_interval: i32,
    /// `Tiled.AlignToCenter=` (Phobos bool, default false): omits the half-row
    /// offset and uses `height` alone as the per-row Z step.
    pub phobos_tiled_align_to_center: bool,
    /// `Translucency` Phobos keyframe curve (`Translu` keyframes override the
    /// stock `Translucency=` base only while Phobos is active).
    pub phobos_translucency: PhobosTranslucencyAnimation,
    /// `Translucency.Cloaked` Phobos keyframe/base curve; `has_values()` gates
    /// its override while the attached Techno is cloaking or cloaked.
    pub phobos_translucency_cloaked: PhobosTranslucencyAnimation,
}

/// Every field folds in declaration order, as the derive did, and the Ares
/// fields follow only when one is set. Only a read the Ares way sets them, so
/// a stock game's configuration hash is unchanged.
impl std::hash::Hash for AnimTypeRuntimeConfig {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let Self {
            art_body_read,
            image,
            alpha_image,
            start,
            loop_start,
            loop_end,
            end,
            explicit_end,
            explicit_loop_end,
            raw_shp_frame_count,
            middle_frame,
            raw_shp_height,
            loop_count,
            rate_logic_frames,
            normalized,
            tiberium_chain_reaction,
            is_tiberium,
            hide_if_no_ore,
            hide_if_no_ore_threshold,
            is_animated_tiberium,
            tiberium_spread_radius,
            tiberium_spawn_type,
            make_infantry,
            // Hashed in `RuleSet::hash_building_slot_config` only when
            // `rules.phobos()` is on, so stock and Ares-only games stay
            // unaffected by `MakeInfantryOwner=` / `CreateUnit=`, including
            // the two `CreateUnit.Inherit…Facings` flags.
            phobos_make_infantry_owner: _,
            ares_make_infantry_owner,
            ares_custom_palette,
            phobos_custom_palette: _,
            phobos_create_unit: _,
            phobos_create_unit_inherit_facings: _,
            phobos_create_unit_inherit_turret_facings: _,
            phobos_create_unit_type: _,
            phobos_create_unit_mission: _,
            phobos_create_unit_ai_mission: _,
            phobos_create_unit_facing: _,
            phobos_create_unit_random_facing: _,
            phobos_create_unit_require_owner: _,
            phobos_create_unit_always_spawn_on_ground: _,
            phobos_create_unit_spawn_parachuted_in_air: _,
            phobos_create_unit_consider_pathfinding: _,
            phobos_create_unit_spawn_height: _,
            phobos_create_unit_spawn_anim: _,
            phobos_attached_system: _,
            phobos_visible_to: _,
            phobos_visible_to_consider_invoker_as_owner: _,
            phobos_restrict_visibility_if_cloaked: _,
            phobos_detach_on_cloak: _,
            bouncer,
            spawns,
            spawn_count,
            running_frames,
            damage,
            warhead,
            damage_radius,
            elasticity,
            min_z_vel,
            max_xy_vel,
            is_meteor,
            is_veins,
            is_flaming_guy,
            scorch,
            crater,
            force_big_craters,
            sticky,
            psi_warning,
            double_thick,
            flamer,
            spawns_particle,
            num_particles,
            ares_spawns_particle_range,
            ares_damage_delay,
            ares_weapon,
            // Phobos anim fields are hashed by `RuleSet` only when Phobos is
            // on; Ares-only and stock games must keep their old digest.
            phobos_layer_use_object_layer: _,
            phobos_attached_anim_position: _,
            phobos_weapon: _,
            phobos_damage_delay: _,
            phobos_damage_dealt_by_invoker: _,
            phobos_damage_apply_once_per_loop: _,
            phobos_damage_apply_firepower_mult: _,
            // Kratos anim damage state is hashed by `RuleSet` only when
            // Kratos's anim damage takeover is active.
            kratos_damage_delay: _,
            kratos_damage_init_delay: _,
            kratos_damage_kill_by_creater: _,
            kratos_warhead_play_anim: _,
            kratos_weapon: _,
            kratos_weapon_allow_damage: _,
            should_fog_remove,
            should_use_cell_drawer,
            detail_level,
            next,
            bounce_anim,
            expire_anim,
            trailer_anim,
            trailer_seperation,
            random_loop_delay,
            random_rate_logic_frames,
            y_draw_offset,
            z_adjust,
            y_sort_adjust,
            layer,
            flat,
            tiled,
            translucency,
            translucency_detail_level,
            translucent,
            alt_palette,
            use_normal_light,
            shadow,
            ping_pong,
            reverse,
            start_sound,
            stop_sound,
            bounce_sound,
            expire_sound,
            kratos_wake_anim_on_water,
            kratos_expire_anim_on_water,
            phobos_constrain_fire_anims_to_cell_spots: _,
            phobos_fire_anim_disallowed_land_types: _,
            phobos_attach_fire_anims_to_parent: _,
            phobos_small_fire_count: _,
            phobos_small_fire_anims: _,
            phobos_small_fire_chances: _,
            phobos_small_fire_distances: _,
            phobos_large_fire_count: _,
            phobos_large_fire_anims: _,
            phobos_large_fire_chances: _,
            phobos_large_fire_distances: _,
            phobos_explode_on_water: _,
            phobos_warhead_detonate: _,
            phobos_wake_anim: _,
            phobos_splash_anims: _,
            phobos_splash_anims_pick_random: _,
            phobos_extra_shadow: _,
            phobos_crater_destroy_tiberium: _,
            phobos_detached_report: _,
            phobos_alt_palette_apply_lighting: _,
            phobos_alt_palette_use_invoker_fallback: _,
            phobos_theater_palette: _,
            phobos_tiled_interval: _,
            phobos_tiled_align_to_center: _,
            phobos_translucency: _,
            phobos_translucency_cloaked: _,
        } = self;
        art_body_read.hash(state);
        image.hash(state);
        alpha_image.hash(state);
        start.hash(state);
        loop_start.hash(state);
        loop_end.hash(state);
        end.hash(state);
        explicit_end.hash(state);
        explicit_loop_end.hash(state);
        raw_shp_frame_count.hash(state);
        middle_frame.hash(state);
        raw_shp_height.hash(state);
        loop_count.hash(state);
        rate_logic_frames.hash(state);
        normalized.hash(state);
        tiberium_chain_reaction.hash(state);
        is_tiberium.hash(state);
        hide_if_no_ore.hash(state);
        // Phobos `HideIfNoOre.Threshold=`: zero is the constructor default and
        // leaves the stock `== 0` test, so an absent key adds nothing and a
        // stock game keeps its configuration identity.
        if *hide_if_no_ore_threshold != 0 {
            b"phobos-hide-if-no-ore-threshold-v1".hash(state);
            hide_if_no_ore_threshold.hash(state);
        }
        is_animated_tiberium.hash(state);
        tiberium_spread_radius.hash(state);
        tiberium_spawn_type.hash(state);
        make_infantry.hash(state);
        bouncer.hash(state);
        spawns.hash(state);
        spawn_count.hash(state);
        running_frames.hash(state);
        damage.hash(state);
        warhead.hash(state);
        damage_radius.hash(state);
        elasticity.hash(state);
        min_z_vel.hash(state);
        max_xy_vel.hash(state);
        is_meteor.hash(state);
        is_veins.hash(state);
        is_flaming_guy.hash(state);
        scorch.hash(state);
        crater.hash(state);
        force_big_craters.hash(state);
        sticky.hash(state);
        psi_warning.hash(state);
        double_thick.hash(state);
        flamer.hash(state);
        spawns_particle.hash(state);
        num_particles.hash(state);
        should_fog_remove.hash(state);
        should_use_cell_drawer.hash(state);
        detail_level.hash(state);
        next.hash(state);
        bounce_anim.hash(state);
        expire_anim.hash(state);
        trailer_anim.hash(state);
        trailer_seperation.hash(state);
        random_loop_delay.hash(state);
        random_rate_logic_frames.hash(state);
        y_draw_offset.hash(state);
        z_adjust.hash(state);
        y_sort_adjust.hash(state);
        layer.hash(state);
        flat.hash(state);
        tiled.hash(state);
        translucency.hash(state);
        translucency_detail_level.hash(state);
        translucent.hash(state);
        alt_palette.hash(state);
        use_normal_light.hash(state);
        shadow.hash(state);
        ping_pong.hash(state);
        reverse.hash(state);
        start_sound.hash(state);
        stop_sound.hash(state);
        // No retail ART sets the Tiberian Sun sounds.
        if bounce_sound.is_some() || expire_sound.is_some() {
            bounce_sound.hash(state);
            expire_sound.hash(state);
        }
        if kratos_wake_anim_on_water.is_some() || kratos_expire_anim_on_water.is_some() {
            b"kratos-water-anims-v1".hash(state);
            kratos_wake_anim_on_water.hash(state);
            kratos_expire_anim_on_water.hash(state);
        }
        if *ares_make_infantry_owner != crate::rules::ares_warhead::HouseSelector::Invoker
            || ares_custom_palette.is_some()
            || *ares_spawns_particle_range != [0, 0]
            || *ares_damage_delay != 0
            || ares_weapon.is_some()
        {
            ares_make_infantry_owner.hash(state);
            ares_custom_palette.hash(state);
            ares_spawns_particle_range.hash(state);
            ares_damage_delay.hash(state);
            ares_weapon.hash(state);
        }
    }
}

/// Phobos `AttachedAnimPosition` (BYTE enum; Default = 0).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum AttachedAnimPosition {
    /// Parent's logical location / stock owner-relative anchor.
    #[default]
    Default,
    /// Parent's visual center as returned by its `GetCoords`.
    Center,
    /// Parent's visual center, pinned to the cell floor height on Z.
    Ground,
}

impl AttachedAnimPosition {
    /// Phobos `detail::read<AttachedAnimPosition>` (`AnimType/Body.cpp:222`):
    /// case-insensitive `default`, `center`/`centre`, `ground`; absent, empty or
    /// invalid text keeps the current value.
    pub fn from_ini(section: &IniSection) -> Self {
        section.read_string_with(
            "AttachedAnimPosition",
            2048,
            Self::Default,
            |current, value| {
                if value.eq_ignore_ascii_case("default") {
                    Self::Default
                } else if value.eq_ignore_ascii_case("center")
                    || value.eq_ignore_ascii_case("centre")
                {
                    Self::Center
                } else if value.eq_ignore_ascii_case("ground") {
                    Self::Ground
                } else {
                    current
                }
            },
        )
    }
}

/// Display layer used by native object submission.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AnimLayer {
    Ground,
    Top,
    Other(i32),
}

impl AnimLayer {
    pub fn from_ini(section: &IniSection) -> Self {
        // AnimType ctor4276D4 defaults Air3. Reader427DF2 ->477050 uses
        // ReadString(capacity128), then the five-name table81DA78 at48E050.
        // Numeric and unknown tokens resolve to -1, not a numeric layer.
        match section
            .read_string("Layer", "Air", 0x80)
            .to_ascii_lowercase()
            .as_str()
        {
            "underground" => Self::Other(0),
            "surface" => Self::Other(1),
            "ground" => Self::Ground,
            "air" => Self::Other(3),
            "top" => Self::Top,
            _ => Self::Other(-1),
        }
    }
}

/// Configuration for a building animation overlay (ActiveAnim, IdleAnim, etc.).
#[derive(Debug, Clone)]
pub struct BuildingAnimConfig {
    /// BuildingType native slot at F4C + 44 * slot (ReadINI4617C4..464727).
    pub native_slot: u8,
    pub anim_type: String,
    /// Animation for this slot when the building is damaged: `<Key>Damaged`,
    /// or the normal name when that is empty (`parse_building_anims`). `None`
    /// when both are empty, and for a PowerUp slot without its own damaged name.
    pub damaged_variant: Option<BuildingAnimVariantConfig>,
    /// Animation for this slot when a garrisoned building is healthy:
    /// `<Key>Garrisoned`, or the normal name when that is empty. Always `None`
    /// for PowerUp slots.
    pub garrisoned_variant: Option<BuildingAnimVariantConfig>,
    pub kind: BuildingAnimKind,
    /// True for the base key (e.g., `ActiveAnim`), false for suffixed variants
    /// (`ActiveAnimTwo`, `Three`, `Four`).  Used to gate the primary active anim
    /// on building ownership while letting secondary anims (flags) play always.
    pub is_primary: bool,
    pub x: i32,
    pub y: i32,
    pub y_sort: i32,
    pub z_adjust: i32,
    /// `<Key>DamagedZAdjust=`: the damaged variant's presentation Z offset
    /// (DeeZire writes `PreProductionAnimDamagedZAdjust=`).
    pub damaged_z_adjust: Option<i32>,
    /// `<Key>ZDamagedAdjust=`: the damaged-state Z adjustment spelling
    /// (DeeZire writes `ProductionAnimZDamagedAdjust=`).
    pub z_damaged_adjust: Option<i32>,
    pub loop_start: u16,
    pub loop_end: u16,
    pub loop_count: i32,
    pub rate: u16,
    pub start_frame: u16,
    pub ping_pong: bool,
}

// Saves and replays compare the simulation rules digest. Keep its original
// slot field order. Even a missing presentation offset would add an Option
// discriminant if this struct still derived Hash.
impl std::hash::Hash for BuildingAnimConfig {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        let Self {
            native_slot,
            anim_type,
            damaged_variant,
            garrisoned_variant,
            kind,
            is_primary,
            x,
            y,
            y_sort,
            z_adjust,
            damaged_z_adjust: _,
            z_damaged_adjust: _,
            loop_start,
            loop_end,
            loop_count,
            rate,
            start_frame,
            ping_pong,
        } = self;
        native_slot.hash(state);
        anim_type.hash(state);
        damaged_variant.hash(state);
        garrisoned_variant.hash(state);
        kind.hash(state);
        is_primary.hash(state);
        x.hash(state);
        y.hash(state);
        y_sort.hash(state);
        z_adjust.hash(state);
        loop_start.hash(state);
        loop_end.hash(state);
        loop_count.hash(state);
        rate.hash(state);
        start_frame.hash(state);
        ping_pong.hash(state);
    }
}

/// BuildingType F8C..F8F, stride44. Constructor45E3BE..45E416 seeds
/// Powered=true and the other three flags false; ReadINI has60 authored stores.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BuildingAnimPowerFlags {
    pub powered: bool,
    pub powered_light: bool,
    pub powered_effect: bool,
    pub powered_special: bool,
}

impl Default for BuildingAnimPowerFlags {
    fn default() -> Self {
        Self {
            powered: true,
            powered_light: false,
            powered_effect: false,
            powered_special: false,
        }
    }
}

pub fn read_building_anim_power(section: &IniSection, records: &mut [BuildingAnimPowerFlags; 21]) {
    for &(base, suffixes, first_slot) in BUILDING_ANIM_KEYS {
        for (ordinal, suffix) in suffixes.iter().enumerate() {
            let slot = usize::from(first_slot) + ordinal;
            // No power ReadINI stores exist for PowerUps, Pre/Production or Turret.
            if !matches!(slot, 3..=6 | 10..=20) {
                continue;
            }
            let key = format!("{base}{suffix}");
            let record = &mut records[slot];
            for (suffix, field) in [
                ("Powered", &mut record.powered),
                ("PoweredLight", &mut record.powered_light),
                ("PoweredEffect", &mut record.powered_effect),
                ("PoweredSpecial", &mut record.powered_special),
            ] {
                *field = section.read_bool(&format!("{key}{suffix}"), *field);
            }
        }
    }
}

/// Convert art.ini `Rate=` value to native game-logic frame delay.
///
/// gamemd stores `900 / INI_Rate` as the AnimType frame delay when
/// `Rate > 0`; `Rate <= 0` stores zero.
pub fn art_rate_to_logic_frames(ini_rate: i32) -> u16 {
    if ini_rate < 1 {
        return 0;
    }
    (900 / ini_rate as u32) as u16
}

/// AnimType `Rate=` (`AnimTypeClass::ReadINI`, `0x00427F66..0x00427F92`):
/// `ReadInt` with a -1 default. `None` (absent, or `-1`) keeps the current
/// frame delay; any other value replaces it with [`art_rate_to_logic_frames`].
pub fn read_anim_rate(section: &IniSection) -> Option<i32> {
    Some(section.read_int("Rate", -1)).filter(|&rate| rate != -1)
}

/// Convert art.ini `Rate=` value to milliseconds per frame.
///
/// This is an app/render convenience wrapper over the native logic-frame delay.
/// Garrison `OccupantAnim` playback uses `art_rate_to_logic_frames` directly so
/// the default remains one sim logic tick rather than a rounded wall-clock value.
pub fn art_rate_to_delay_ms(ini_rate: i32) -> u32 {
    let delay_frames: u32 = u32::from(art_rate_to_logic_frames(ini_rate));
    if delay_frames == 0 {
        return 0;
    }
    (delay_frames * 1000 / 15).max(1)
}

/// Draw-flag bits for an animation's translucency stage.
///
/// These are the low bits of the draw-flag word gamemd's shape drawer hands to
/// its blitter table. The table maps them to three fixed integer blends of the
/// 16-bit source and destination pixels — read out of the blitter scanline
/// routines themselves, not inferred from the key names:
///
/// | bits | blend                       | source weight |
/// |------|-----------------------------|---------------|
/// | 0x2  | `3*(src>>2) + (dst>>2)`      | 3/4           |
/// | 0x4  | `(src>>1)   + (dst>>1)`      | 1/2           |
/// | 0x6  | `(src>>2)   + 3*(dst>>2)`    | 1/4           |
///
/// **`Translucency=N` therefore reads as "N percent *transparent*".** The source
/// weight is `1 - N/100`, so `Translucency=25` is the *most* opaque of the three
/// and `Translucency=75` the faintest. Reading the key as "N percent opaque"
/// inverts every explosion, fire and wake in the game. `AnimClass::DrawIt`
/// picks the stage per draw (`crate::sim::anim_class::anim_translucency_selection`).
pub const ANIM_DRAW_BITS_OPAQUE: u32 = 0x0;
/// `Translucency=25` — source contributes three quarters.
pub const ANIM_DRAW_BITS_TRANSLUCENT_25: u32 = 0x2;
/// `Translucency=50` — source and destination contribute equally.
pub const ANIM_DRAW_BITS_TRANSLUCENT_50: u32 = 0x4;
/// `Translucency=75` — source contributes one quarter.
pub const ANIM_DRAW_BITS_TRANSLUCENT_75: u32 = 0x6;

/// Which palette an animation type's frames are baked/sampled against.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimDrawPalette {
    /// The global ANIM.PAL conversion — the default for animation draws.
    Anim,
    /// The first colour scheme's converted unit palette, selected by
    /// `AltPalette=yes`.
    Unit,
}

/// Palette an animation type draws through, per gamemd's draw-time cascade.
///
/// The native cascade tries, in order: a Tiberian Sun veins branch, a per-instance
/// cell-owned palette, an explicit per-instance palette override, and finally the
/// global ANIM.PAL conversion — with `AltPalette=yes` swapping the unit palette in
/// at that last step. Only the last step is decidable from the art type alone, and
/// it is the only one a stock skirmish reaches: the veins branch is Tiberian Sun
/// legacy with no stock YR trigger, and no stock art section sets the per-instance
/// flags the other two key on. Those are recorded as unmodelled rather than
/// approximated here.
pub const fn anim_draw_palette(config: &AnimTypeRuntimeConfig) -> AnimDrawPalette {
    if config.alt_palette {
        AnimDrawPalette::Unit
    } else {
        AnimDrawPalette::Anim
    }
}

/// Bits of a `CC_Draw_Shape` flag word that name the translucency family.
///
/// gamemd-derived: `AnimClass::DrawIt` loads the producer's whole flag word out
/// of `AnimClass+0x190` (`0x0042304B MOV EBX,[ESI+0x190]`) and then ORs the
/// selector INTO it — `0x00423075 OR EBX,0x6`, `0x0042307A OR EBX,0x4`, and the
/// same pattern for the `Translucency=`/`Translucent=` arms further down. So a
/// flag word carries the producer's bits (`0x600` for a trailer, `0x2600` for a
/// combat explosion) alongside the family, and the family must be read as a
/// masked field, never by matching the whole word.
pub const ANIM_DRAW_BITS_TRANSLUCENCY_MASK: u32 = 0x6;

/// Source-pixel weight implied by a set of translucency draw bits.
///
/// This is the renderer-facing form of the blitter table above: the weight the
/// native blend gives the incoming sprite pixel. Only
/// [`ANIM_DRAW_BITS_TRANSLUCENCY_MASK`] is consulted, so a caller may pass the
/// complete flag word; an unset family draws opaque. Float is correct here — it
/// is a colour-target blend factor consumed only by the render layer, never by
/// simulation math.
pub const fn anim_translucency_source_alpha(draw_bits: u32) -> f32 {
    match draw_bits & ANIM_DRAW_BITS_TRANSLUCENCY_MASK {
        ANIM_DRAW_BITS_TRANSLUCENT_25 => 0.75,
        ANIM_DRAW_BITS_TRANSLUCENT_50 => 0.5,
        ANIM_DRAW_BITS_TRANSLUCENT_75 => 0.25,
        _ => 1.0,
    }
}

/// Keys on an AnimType ART section that only Kratos' AnimType reader reads.
/// `Weapon=` and `Damage.Delay=` are shared with Ares' AnimType reader, so
/// they never decide the Kratos switch; a mod that only sets those keeps the
/// stock/Ares reading and needs `[General] Kratos=yes`.
const KRATOS_ANIM_ONLY_KEYS: [&str; 6] = [
    "Damage.InitDelay",
    "Damage.KillByCreater",
    "Warhead.PlayAnim",
    "Weapon.AllowDamage",
    "WakeAnimOnWater",
    "ExpireAnimOnWater",
];

fn anim_section_kratos_only_key(section: &IniSection) -> Option<&'static str> {
    // `peek_value` keeps this scan out of the reader recorder: only the
    // owning `kratos_read` calls in `parse_anim_runtime_config` mark reads.
    KRATOS_ANIM_ONLY_KEYS
        .into_iter()
        .find(|key| section.peek_value(key).is_some())
}

fn read_phobos_double_bits_list(
    section: &IniSection,
    key: &str,
) -> Vec<crate::util::native_x87::NativeF64Bits> {
    section
        .read_phobos_double_list(key)
        .unwrap_or_default()
        .into_iter()
        .map(|value| crate::util::native_x87::NativeF64Bits::from_bits(value.to_bits()))
        .collect()
}

fn parse_anim_runtime_config(section: &IniSection) -> AnimTypeRuntimeConfig {
    // The Ares AnimTypeExt keys are read only for Rules read the Ares way.
    let ares_way = crate::rules::ares_switch::ares_way();
    // `End=`/`LoopEnd=` stay unresolved until the image loads; `None` marks an
    // absent key.
    let kratos_damage_delay =
        crate::rules::kratos_switch::kratos_read(|| section.read_ares_int("Damage.Delay", 0));
    let kratos_damage_init_delay = crate::rules::kratos_switch::kratos_read(|| {
        section.read_ares_int("Damage.InitDelay", kratos_damage_delay)
    });
    let kratos_damage_kill_by_creater = crate::rules::kratos_switch::kratos_read(|| {
        section.read_bool("Damage.KillByCreater", false)
    });
    let kratos_warhead_play_anim =
        crate::rules::kratos_switch::kratos_read(|| section.read_bool("Warhead.PlayAnim", false));
    let kratos_weapon = crate::rules::kratos_switch::kratos_read(|| {
        section
            .read_name("Weapon", 2048)
            .filter(|name| {
                let value = name.trim();
                !value.is_empty() && !value.eq_ignore_ascii_case("none")
            })
            .map(str::to_owned)
    });
    let kratos_weapon_allow_damage =
        crate::rules::kratos_switch::kratos_read(|| section.read_bool("Weapon.AllowDamage", false));
    let explicit_end = section
        .is_present("End")
        .then(|| section.read_int("End", 0));
    let explicit_loop_end = section
        .is_present("LoopEnd")
        .then(|| section.read_int("LoopEnd", 0));
    // Phobos `CreateUnit=`: a nullable TechnoType reference plus the whole
    // `CreateUnit.*` scalar block. The type reference and the two resolved
    // lists are published by `AnimTypeReferences` after the Rules pass; this
    // reader records the keys as Phobos inputs and reads the scalars.
    let create_unit_block = crate::rules::phobos_switch::phobos_read(|| {
        let create_unit = section
            .read_name("CreateUnit", 0x80)
            .filter(|name| {
                !crate::rules::ini_parser::is_native_none_type_name(name)
                    && !name.eq_ignore_ascii_case("<default>")
            })
            .map(|_| {
                (
                    crate::rules::ares_warhead::HouseSelector::Victim
                        .read(section, "CreateUnit.Owner"),
                    section.read_ares_bool("CreateUnit.RemapAnim", false),
                )
            });
        use crate::rules::mission_data::MissionType;
        let inherit_create_unit_facings =
            create_unit.is_some() && section.read_ares_bool("CreateUnit.InheritFacings", false);
        let inherit_create_unit_turret_facings = create_unit.is_some()
            && section.read_ares_bool("CreateUnit.InheritTurretFacings", false);
        // `CreateUnitTypeClass::LoadFromINI` runs only while `CreateUnit`
        // resolved; the whole scalar block otherwise keeps its constructor
        // defaults and its keys are not read.
        let (
            mission,
            ai_mission,
            facing,
            random_facing,
            require_owner,
            always_spawn_on_ground,
            spawn_parachuted_in_air,
            consider_pathfinding,
            spawn_height,
        ) = if create_unit.is_some() {
            let mission = section.read_phobos_mission("CreateUnit.Mission", MissionType::Guard);
            let ai_mission = section.read_phobos_nullable_mission("CreateUnit.AIMission", None);
            let facing_raw = section.read_phobos_int("CreateUnit.Facing", 0);
            let facing = (0..=255)
                .contains(&facing_raw)
                .then_some(facing_raw as u8)
                .unwrap_or(0);
            (
                mission,
                ai_mission,
                facing,
                section.read_phobos_bool("CreateUnit.RandomFacing", true),
                section.read_phobos_bool("CreateUnit.RequireOwner", false),
                section.read_phobos_bool("CreateUnit.AlwaysSpawnOnGround", false),
                section.read_phobos_bool("CreateUnit.SpawnParachutedInAir", false),
                section.read_phobos_bool("CreateUnit.ConsiderPathfinding", false),
                section.read_phobos_int("CreateUnit.SpawnHeight", -1),
            )
        } else {
            (
                MissionType::Guard,
                None,
                0,
                true,
                false,
                false,
                false,
                false,
                -1,
            )
        };
        let visible_to = crate::rules::phobos_shields::read_affected_house(
            section,
            "VisibleTo",
            crate::rules::phobos_shields::AffectedHouse::ALL,
        );
        let visible_to_consider_invoker_as_owner =
            section.read_phobos_bool("VisibleTo.ConsiderInvokerAsOwner", false);
        let restrict_visibility_if_cloaked =
            section.read_phobos_bool("RestrictVisibilityIfCloaked", false);
        let detach_on_cloak = section.read_phobos_bool("DetachOnCloak", true);
        (
            create_unit,
            inherit_create_unit_facings,
            inherit_create_unit_turret_facings,
            mission,
            ai_mission,
            facing,
            random_facing,
            require_owner,
            always_spawn_on_ground,
            spawn_parachuted_in_air,
            consider_pathfinding,
            spawn_height,
            visible_to,
            visible_to_consider_invoker_as_owner,
            restrict_visibility_if_cloaked,
            detach_on_cloak,
        )
    });
    let (
        create_unit,
        inherit_create_unit_facings,
        inherit_create_unit_turret_facings,
        phobos_create_unit_mission,
        phobos_create_unit_ai_mission,
        phobos_create_unit_facing,
        phobos_create_unit_random_facing,
        phobos_create_unit_require_owner,
        phobos_create_unit_always_spawn_on_ground,
        phobos_create_unit_spawn_parachuted_in_air,
        phobos_create_unit_consider_pathfinding,
        phobos_create_unit_spawn_height,
        phobos_visible_to,
        phobos_visible_to_consider_invoker_as_owner,
        phobos_restrict_visibility_if_cloaked,
        phobos_detach_on_cloak,
    ) = create_unit_block;
    // Phobos `AnimTypeExt` fire and water-impact keys. Read inside
    // `phobos_read` so an ART-only mod key is recorded as a Phobos input.
    let (
        phobos_constrain_fire_anims_to_cell_spots,
        phobos_fire_anim_disallowed_land_types,
        phobos_attach_fire_anims_to_parent,
        phobos_small_fire_count,
        phobos_small_fire_anims,
        phobos_small_fire_chances,
        phobos_small_fire_distances,
        phobos_large_fire_count,
        phobos_large_fire_anims,
        phobos_large_fire_chances,
        phobos_large_fire_distances,
        phobos_explode_on_water,
        phobos_warhead_detonate,
        phobos_wake_anim,
        phobos_splash_anims,
        phobos_splash_anims_pick_random,
        phobos_extra_shadow,
        phobos_crater_destroy_tiberium,
        phobos_detached_report,
    ) = crate::rules::phobos_switch::phobos_read(|| {
        (
            section.read_phobos_bool("ConstrainFireAnimsToCellSpots", true),
            section.read_phobos_nullable_land_type_flags("FireAnimDisallowedLandTypes", None),
            section.read_phobos_nullable_bool("AttachFireAnimsToParent", None),
            section.read_phobos_nullable_int("SmallFireCount", None),
            crate::rules::voxel_anim_type::read_anim_name_list(section, "SmallFireAnims")
                .unwrap_or_default(),
            read_phobos_double_bits_list(section, "SmallFireChances"),
            read_phobos_double_bits_list(section, "SmallFireDistances"),
            section.read_phobos_int("LargeFireCount", 1),
            crate::rules::voxel_anim_type::read_anim_name_list(section, "LargeFireAnims")
                .unwrap_or_default(),
            read_phobos_double_bits_list(section, "LargeFireChances"),
            read_phobos_double_bits_list(section, "LargeFireDistances"),
            section.read_phobos_bool("ExplodeOnWater", false),
            section.read_phobos_bool("Warhead.Detonate", false),
            crate::rules::voxel_anim_type::read_anim_name_list(section, "WakeAnim")
                .unwrap_or_default(),
            match section.read_name("SplashAnims", 0x800) {
                Some(value) if value.eq_ignore_ascii_case("<default>") => None,
                _ => crate::rules::voxel_anim_type::read_anim_name_list(section, "SplashAnims"),
            },
            section.read_phobos_bool("SplashAnims.PickRandom", false),
            section.read_phobos_bool("ExtraShadow", true),
            section.read_phobos_nullable_bool("Crater.DestroyTiberium", None),
            section
                .read_name("DetachedReport", 2048)
                .map(str::to_ascii_uppercase),
        )
    });
    // Phobos animation appearance keys (AltPalette lighting/fallback,
    // TheaterPalette, Tiled geometry, and the Translucency keyframe curves).
    // All reads sit inside `phobos_read` so ART-only mods are recorded as
    // Phobos inputs; `Translucency=` itself stays a stock reader.
    let (
        phobos_alt_palette_apply_lighting,
        phobos_alt_palette_use_invoker_fallback,
        phobos_theater_palette,
        phobos_tiled_interval,
        phobos_tiled_align_to_center,
        phobos_translucency,
        phobos_translucency_cloaked,
    ) = crate::rules::phobos_switch::phobos_read(|| {
        let absolute_length = explicit_end.unwrap_or(0);
        (
            section.read_phobos_bool("AltPalette.ApplyLighting", false),
            section.read_phobos_nullable_bool("AltPalette.UseInvokerFallback", None),
            section.read_phobos_nullable_bool("TheaterPalette", None),
            section.read_phobos_int("Tiled.Interval", 0),
            section.read_phobos_bool("Tiled.AlignToCenter", false),
            read_phobos_translucency_animation(section, "Translucency", absolute_length, false),
            read_phobos_translucency_animation(
                section,
                "Translucency.Cloaked",
                absolute_length,
                true,
            ),
        )
    });
    AnimTypeRuntimeConfig {
        art_body_read: true,
        image: section.read_string("Image", &section.name, 0x19),
        alpha_image: section.read_object_alpha_image(""),
        start: section.read_int("Start", 0),
        loop_start: section.read_int("LoopStart", 0),
        loop_end: explicit_loop_end.unwrap_or(0),
        end: explicit_end.unwrap_or(0),
        explicit_end,
        explicit_loop_end,
        raw_shp_frame_count: None,
        middle_frame: None,
        raw_shp_height: None,
        loop_count: section.read_int("LoopCount", 0),
        rate_logic_frames: read_anim_rate(section)
            .map_or(DEFAULT_ART_RATE_LOGIC_FRAMES, art_rate_to_logic_frames),
        normalized: section.read_bool("Normalized", false),
        tiberium_chain_reaction: section.read_bool("TiberiumChainReaction", false),
        is_tiberium: section.read_bool("IsTiberium", false),
        hide_if_no_ore: section.read_bool("HideIfNoOre", false),
        // Phobos `AnimTypeExt::HideIfNoOre_Threshold` is a `Valueable<int>`
        // with constructor default 0. Read in every build; ART reads do not
        // decide the Phobos switch, so a mod that only sets this key asks for
        // Phobos with `[General] Phobos=yes`.
        hide_if_no_ore_threshold: section.read_phobos_int("HideIfNoOre.Threshold", 0),
        is_animated_tiberium: section.read_bool("IsAnimatedTiberium", false),
        tiberium_spread_radius: section.read_int("TiberiumSpreadRadius", 0),
        // The Type references (`TiberiumSpawnType=`, `Spawns=`, `Warhead=`,
        // `SpawnsParticle=`, `Next=`, `BounceAnim=`, `ExpireAnim=`,
        // `TrailerAnim=`) start null: the ordered Rules processor reads them
        // with the AnimType's ART body, and `RuleSet` hands them over through
        // [`ArtRegistry::apply_anim_type_references`].
        tiberium_spawn_type: None,
        make_infantry: section.read_int("MakeInfantry", -1),
        phobos_make_infantry_owner: crate::rules::ares_switch::not_ares_read(|| {
            crate::rules::ares_warhead::HouseSelector::Victim.read(section, "MakeInfantryOwner")
        }),
        ares_make_infantry_owner: if ares_way {
            crate::rules::ares_warhead::HouseSelector::Invoker.read(section, "MakeInfantryOwner")
        } else {
            crate::rules::ares_warhead::HouseSelector::Invoker
        },
        ares_custom_palette: if ares_way {
            crate::rules::ares_switch::ares_read(|| {
                section.read_name("CustomPalette", 2048).map(str::to_owned)
            })
        } else {
            None
        },
        phobos_custom_palette: crate::rules::phobos_switch::phobos_shared_key_read(|| {
            section.read_name("CustomPalette", 2048).map(str::to_owned)
        }),
        phobos_create_unit: create_unit,
        phobos_create_unit_inherit_facings: inherit_create_unit_facings,
        phobos_create_unit_inherit_turret_facings: inherit_create_unit_turret_facings,
        phobos_create_unit_type: None,
        phobos_create_unit_mission,
        phobos_create_unit_ai_mission,
        phobos_create_unit_facing,
        phobos_create_unit_random_facing,
        phobos_create_unit_require_owner,
        phobos_create_unit_always_spawn_on_ground,
        phobos_create_unit_spawn_parachuted_in_air,
        phobos_create_unit_consider_pathfinding,
        phobos_create_unit_spawn_height,
        phobos_create_unit_spawn_anim: Vec::new(),
        phobos_attached_system: None,
        phobos_visible_to,
        phobos_visible_to_consider_invoker_as_owner,
        phobos_restrict_visibility_if_cloaked,
        phobos_detach_on_cloak,
        bouncer: section.read_bool("Bouncer", false),
        spawns: None,
        spawn_count: section.read_int("SpawnCount", 0).min(SPAWN_COUNT_LIMIT),
        running_frames: section.read_int("RunningFrames", 0),
        // gamemd-derived: `AnimTypeClass::ReadINI @ 0x00427D00` reads these
        // through `CCINIClass::ReadDouble` and each defaults to the value the
        // constructor (`AnimTypeClass::AnimTypeClass @ 0x00427530`) left.
        damage: section.read_double_bits("Damage", ANIM_DAMAGE_DEFAULT),
        warhead: None,
        damage_radius: section.read_int("DamageRadius", 0),
        elasticity: section.read_double_bits("Elasticity", ANIM_ELASTICITY_DEFAULT),
        min_z_vel: section.read_double_bits("MinZVel", ANIM_MIN_Z_VEL_DEFAULT),
        max_xy_vel: section.read_double_bits("MaxXYVel", ANIM_MAX_XY_VEL_DEFAULT),
        is_meteor: section.read_bool("IsMeteor", false),
        is_veins: section.read_bool("IsVeins", false),
        is_flaming_guy: section.read_bool("IsFlamingGuy", false),
        scorch: section.read_bool("Scorch", false),
        crater: section.read_bool("Crater", false),
        force_big_craters: section.read_bool("ForceBigCraters", false),
        sticky: section.read_bool("Sticky", false),
        psi_warning: section.read_bool("PsiWarning", false),
        double_thick: section.read_bool("DoubleThick", false),
        flamer: section.read_bool("Flamer", false),
        spawns_particle: None,
        num_particles: section.read_int("NumParticles", 0).min(NUM_PARTICLES_LIMIT),
        // AnimTypeExt::LoadFromINIFile (1000A4B0) reads both Leptons through
        // INI_EX's double (1000A6D0: cells * 256), then Damage.Delay.
        ares_spawns_particle_range: if ares_way {
            [
                section.read_ares_leptons("SpawnsParticle.RangeMinimum", 0),
                section.read_ares_leptons("SpawnsParticle.RangeMaximum", 0),
            ]
        } else {
            [0, 0]
        },
        ares_damage_delay: if ares_way {
            section.read_ares_int("Damage.Delay", 0)
        } else {
            0
        },
        ares_weapon: None,
        // Phobos AnimTypeExt keys. `Layer.UseObjectLayer` is Nullable<bool>;
        // `Weapon` uses FindOrAllocate (`Read<true>`), so any non-none name is
        // kept for resolution through the weapon registry; the Damage keys use
        // the Phobos `TemplateDef` readers. Shared `Weapon=`/`Damage.Delay=`
        // do not open the Phobos switch by themselves.
        phobos_layer_use_object_layer: section
            .read_phobos_nullable_bool("Layer.UseObjectLayer", None),
        phobos_attached_anim_position: AttachedAnimPosition::from_ini(section),
        phobos_weapon: section.read_type_name("Weapon", 2048).map(str::to_owned),
        phobos_damage_delay: section.read_phobos_int("Damage.Delay", 0),
        phobos_damage_dealt_by_invoker: section
            .read_phobos_nullable_bool("Damage.DealtByInvoker", None),
        phobos_damage_apply_once_per_loop: section
            .read_phobos_bool("Damage.ApplyOncePerLoop", false),
        phobos_damage_apply_firepower_mult: section
            .read_phobos_nullable_bool("Damage.ApplyFirepowerMult", None),
        kratos_damage_delay,
        kratos_damage_init_delay,
        kratos_damage_kill_by_creater,
        kratos_warhead_play_anim,
        kratos_weapon,
        kratos_weapon_allow_damage,
        // Both constructor defaults are 1, not 0.
        should_fog_remove: section.read_bool("ShouldFogRemove", true),
        should_use_cell_drawer: section.read_bool("ShouldUseCellDrawer", true),
        detail_level: section.read_int("DetailLevel", 0),
        next: None,
        bounce_anim: None,
        expire_anim: None,
        trailer_anim: None,
        trailer_seperation: section.read_int("TrailerSeperation", 0),
        // ReadMinMax (`0x004280D4`) stores both ints as written
        // (+2DC/+2E0); `None` marks an absent key.
        random_loop_delay: section.is_present("RandomLoopDelay").then(|| {
            let [low, high] = section.read_minmax("RandomLoopDelay", [0, 0]);
            (low, high)
        }),
        random_rate_logic_frames: read_random_rate(section),
        y_draw_offset: section.read_int("YDrawOffset", 0),
        z_adjust: section.read_int("ZAdjust", 0),
        // AnimType ctor42765B initializes0; ReadINI428147 uses ReadInt5276D0.
        y_sort_adjust: section.read_int("YSortAdjust", 0),
        layer: AnimLayer::from_ini(section),
        flat: section.read_bool("Flat", false),
        tiled: section.read_bool("Tiled", false),
        translucency: section.read_int("Translucency", 0),
        translucency_detail_level: section.read_int("TranslucencyDetailLevel", 0),
        translucent: section.read_bool("Translucent", false),
        alt_palette: section.read_bool("AltPalette", false),
        // AnimTypeClass's constructor zeroes this field before the INI read and
        // the read passes the current field back as its own default, so an
        // omitted key leaves it false.
        use_normal_light: section.read_bool(
            "UseNormalLight",
            // DeeZire art also writes the transposed spelling in animation
            // sections; keep the exact stock key first and default false.
            section.read_bool("UseNormaLight", false),
        ),
        shadow: section.read_bool("Shadow", false),
        ping_pong: section.read_bool("PingPong", false),
        reverse: section.read_bool("Reverse", false),
        start_sound: None,
        stop_sound: None,
        bounce_sound: None,
        expire_sound: None,
        kratos_wake_anim_on_water: crate::rules::kratos_switch::kratos_read(|| {
            read_kratos_water_anim(section, "WakeAnimOnWater")
        }),
        kratos_expire_anim_on_water: crate::rules::kratos_switch::kratos_read(|| {
            read_kratos_water_anim(section, "ExpireAnimOnWater")
        }),
        phobos_constrain_fire_anims_to_cell_spots,
        phobos_fire_anim_disallowed_land_types,
        phobos_attach_fire_anims_to_parent,
        phobos_small_fire_count,
        phobos_small_fire_anims,
        phobos_small_fire_chances,
        phobos_small_fire_distances,
        phobos_large_fire_count,
        phobos_large_fire_anims,
        phobos_large_fire_chances,
        phobos_large_fire_distances,
        phobos_explode_on_water,
        phobos_warhead_detonate,
        phobos_wake_anim,
        phobos_splash_anims,
        phobos_splash_anims_pick_random,
        phobos_extra_shadow,
        phobos_crater_destroy_tiberium,
        phobos_detached_report,
        phobos_alt_palette_apply_lighting,
        phobos_alt_palette_use_invoker_fallback,
        phobos_theater_palette,
        phobos_tiled_interval,
        phobos_tiled_align_to_center,
        phobos_translucency,
        phobos_translucency_cloaked,
    }
}

/// Phobos `TranslucencyLevel::operator=(int)`: only exact 0/25/50/75 survive;
/// every other integer maps to the `None` level (0).
pub const fn translucency_level_from_int(value: i32) -> u8 {
    match value {
        25 => 25,
        50 => 50,
        75 => 75,
        _ => 0,
    }
}

/// Phobos `TranslucencyLevel(int, clamp=true)`: threshold clamp to 0/25/50/75.
pub const fn clamp_translucency_level(value: i32) -> u8 {
    if value >= 75 {
        75
    } else if value >= 50 {
        50
    } else if value >= 25 {
        25
    } else {
        0
    }
}

/// Phobos `Animatable<TranslucencyLevel>::Get(percentage)` over a parsed
/// [`PhobosTranslucencyAnimation`]. `base_fallback` is the level used when no
/// keyframes were authored (`Translucency=` stock base or the parsed
/// `Translucency.Cloaked` base). The lookup deliberately follows Phobos's
/// `lower_bound(entry.Percentage < percentage)` then `--it` shape, including
/// its empty default when the percentage is at or before the first keyframe
/// (except the single-`0.0` shortcut) and its truncation before the clamp.
pub fn phobos_translucency_value(
    animation: &PhobosTranslucencyAnimation,
    percentage: f64,
    base_fallback: u8,
) -> u8 {
    let keyframes = animation.keyframes();
    if keyframes.is_empty() {
        return base_fallback;
    }
    if keyframes.len() == 1 && keyframes[0].percentage() == 0.0 {
        return keyframes[0].level();
    }
    let lower = keyframes
        .iter()
        .position(|entry| !(entry.percentage() < percentage))
        .unwrap_or(keyframes.len());
    let Some(start) = lower.checked_sub(1).and_then(|i| keyframes.get(i)) else {
        return 0;
    };
    let mut level = start.level();
    if animation.interpolation_linear() {
        if let Some(next) = keyframes.get(lower) {
            let span = next.percentage() - start.percentage();
            let progress = if span == 0.0 {
                0.0
            } else {
                (percentage - start.percentage()) / span
            };
            let interpolated = f64::from(start.level())
                + (f64::from(next.level()) - f64::from(start.level())) * progress;
            level = clamp_translucency_level(interpolated as i32);
        }
    }
    level
}

/// Effective Phobos `Translucency`/`Translucency.Cloaked` level for one draw.
/// `current_frame / config.end` is the percentage Phobos passes to
/// `Animatable::Get`; `attached_cloaked` is true only for an attached Techno
/// in cloak state 1 (cloaking) or 2 (cloaked).
pub fn phobos_anim_translucency_level(
    config: &AnimTypeRuntimeConfig,
    current_frame: i32,
    attached_cloaked: bool,
) -> u8 {
    let percentage = f64::from(current_frame) / f64::from(config.end);
    if attached_cloaked && config.phobos_translucency_cloaked.has_values() {
        return phobos_translucency_value(
            &config.phobos_translucency_cloaked,
            percentage,
            config.phobos_translucency_cloaked.base().unwrap_or(0),
        );
    }
    phobos_translucency_value(
        &config.phobos_translucency,
        percentage,
        translucency_level_from_int(config.translucency),
    )
}

/// Read one Phobos `Animatable<TranslucencyLevel>` field. `require_parsed_fallback`
/// mirrors `Animatable::Read`'s template flag: `Translucency.Cloaked` passes
/// `true`, so an absent or non-integer base leaves `has_values()` false and the
/// cloaked curve does not override the ordinary `Translucency`. The ordinary
/// `Translucency` passes `false`; its base lives in the stock
/// [`AnimTypeRuntimeConfig::translucency`] field.
fn read_phobos_translucency_animation(
    section: &IniSection,
    base_key: &str,
    absolute_length: i32,
    require_parsed_fallback: bool,
) -> PhobosTranslucencyAnimation {
    let _reset_values =
        section.read_phobos_bool(&format!("{base_key}.Keyframe.ResetValues"), false);
    let sources = read_phobos_translucency_keyframe_sources(section, base_key);
    let keyframes = resolve_phobos_translucency_keyframes(&sources, absolute_length);
    let interpolation_linear = section
        .read_name(&format!("{base_key}.Interpolation"), 64)
        .is_some_and(|value| value.eq_ignore_ascii_case("linear"));
    let base = if keyframes.is_empty() && require_parsed_fallback {
        section
            .read_phobos_nullable_int(base_key, None)
            .map(translucency_level_from_int)
    } else {
        None
    };
    PhobosTranslucencyAnimation {
        keyframes,
        interpolation_linear,
        base,
        sources,
    }
}

fn read_phobos_translucency_keyframe_sources(
    section: &IniSection,
    base_key: &str,
) -> Vec<PhobosTranslucencyKeyframeSource> {
    // Bound external input: Phobos loops an unbounded vector but VERA must
    // never hang on a malformed ART file. 256 keyframes is far beyond any
    // real animation curve and keeps reading linear.
    const MAX_KEYFRAMES: usize = 256;
    let mut sources = Vec::new();
    for index in 0..MAX_KEYFRAMES {
        let prefix = format!("{base_key}.Keyframe{index}");
        let percentage_key = format!("{prefix}.Percentage");
        let absolute_key = format!("{prefix}.Absolute");
        if section.peek_value(&percentage_key).is_none()
            && section.peek_value(&absolute_key).is_none()
        {
            break;
        }
        let percentage_bits = section
            .read_phobos_nullable_double(&percentage_key, None)
            .map(f64::to_bits);
        let absolute = section.read_phobos_nullable_int(&absolute_key, None);
        let value = section.read_phobos_int(&format!("{prefix}.Value"), 0);
        sources.push(PhobosTranslucencyKeyframeSource {
            percentage_bits,
            absolute,
            value,
        });
    }
    sources
}

fn resolve_phobos_translucency_keyframes(
    sources: &[PhobosTranslucencyKeyframeSource],
    absolute_length: i32,
) -> Vec<PhobosTranslucencyKeyframe> {
    let mut keyframes: Vec<PhobosTranslucencyKeyframe> = Vec::new();
    for source in sources {
        let mut percentage = -1.0;
        let mut use_non_absolute = true;
        if absolute_length > 0 {
            if let Some(absolute) = source.absolute {
                percentage = f64::from(absolute) / f64::from(absolute_length);
                use_non_absolute = false;
            }
        }
        if use_non_absolute {
            match source.percentage_bits.map(f64::from_bits) {
                Some(value) if value >= 0.0 => percentage = value,
                // KeyframeDataEntry::Read rejects an entry without a valid
                // percentage, and KeyframeVector::Read stops there.
                _ => break,
            }
        }
        if !percentage.is_finite() || percentage < 0.0 {
            // Phobos fatally rejects negative/NaN percentages; VERA skips the
            // malformed entry and keeps every valid one.
            continue;
        }
        if keyframes
            .iter()
            .any(|entry| entry.percentage() == percentage)
        {
            continue;
        }
        keyframes.push(PhobosTranslucencyKeyframe {
            percentage_bits: percentage.to_bits(),
            level: translucency_level_from_int(source.value),
        });
    }
    keyframes.sort_by(|left, right| left.percentage_cmp(right));
    keyframes
}

impl PhobosTranslucencyKeyframe {
    fn percentage_cmp(self, other: &Self) -> std::cmp::Ordering {
        self.percentage()
            .partial_cmp(&other.percentage())
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}

/// Kratos `ExpireAnimData::LoadFromINI` replaces the stock water anim only
/// when `IsNotNone` accepts the value; `none` (and an empty value) falls back.
/// A non-`none` name that names no AnimType stays `Some` so the landing
/// spawns nothing instead of falling back.
fn read_kratos_water_anim(section: &IniSection, key: &str) -> Option<String> {
    section
        .read_name(key, 0x80)
        .filter(|name| !name.eq_ignore_ascii_case("none"))
        .map(str::to_owned)
}

/// VERA's bound on an AnimType's or VoxelAnimType's `SpawnCount=`. Each
/// bounce or expiry draws twice in `0..=SpawnCount` and spawns their sum of
/// child anims one at a time, so a value near `i32::MAX` freezes the match the
/// first time it fires; retail spawns at most 7 (`METSMALL`).
pub(crate) const SPAWN_COUNT_LIMIT: i32 = 256;

/// Upper bound on each Phobos `SmallFireCount=`/`LargeFireCount=` loop so a
/// malformed negative or huge value cannot spawn without limit.
pub const PHOBOS_FIRE_ANIM_COUNT_LIMIT: i32 = 64;

/// VERA's bound on `NumParticles=`: an anim with `SpawnsParticle=` births
/// that many particles at once, so a value near `i32::MAX` freezes the match
/// or exhausts memory the first time it plays; retail births at most 3
/// (`VIRUSD`).
pub(crate) const NUM_PARTICLES_LIMIT: i32 = 256;

/// `AnimTypeClass::AnimTypeClass @ 0x00427530` constructor defaults for the four
/// `ReadDouble` animation keys, taken from the literal dword pairs the
/// constructor stores.
///
/// - `Damage`   `param_1[0xaa] = 0; param_1[0xab] = 0`            -> `0.0`
/// - `Elasticity` `[0xc4] = 0xA0000000; [0xc5] = 0x3FE99999`      -> `0.8f` as f64
/// - `MinZVel`  `[0xc6] = 0; [0xc7] = 0x400C0000`                 -> `3.5`
/// - `MaxXYVel` `[0xca] = 0; [0xcb] = 0x402E0000`                 -> `15.0`
///
/// `Elasticity` is worth spelling out: `0x3FE99999_A0000000` is the **single**
/// precision `0.8f` (`0x3F4CCCCD`) widened, i.e. `0.800000011920929`, not the
/// nearest double to 0.8 (`0x3FE99999_99999999A`). That is consistent with the
/// authored path — `CCINIClass::ReadDouble` also parses `%f` and widens — so a
/// port that writes `0.8_f64` here starts every unauthored bouncer from a
/// different bit pattern than gamemd.
const ANIM_DAMAGE_DEFAULT: NativeF64Bits = NativeF64Bits::POSITIVE_ZERO;
const ANIM_ELASTICITY_DEFAULT: NativeF64Bits = NativeF64Bits::from_bits(0x3fe9_9999_a000_0000);
const ANIM_MIN_Z_VEL_DEFAULT: NativeF64Bits = NativeF64Bits::from_bits(0x400c_0000_0000_0000);
const ANIM_MAX_XY_VEL_DEFAULT: NativeF64Bits = NativeF64Bits::from_bits(0x402e_0000_0000_0000);

/// `RandomRate=` as `AnimTypeClass::ReadINI` stores it
/// (`0x00428772..0x004287DC`): `ReadMinMax` with `-1,-1` defaults, each
/// field that read something other than -1 becomes `900 / value` (0 when not
/// positive) over the constructor's 0 (`0x004275C0`), the max is floored at
/// 0 and the min clamped down to it. The constructor picks only when the max
/// is non-zero (`0x004221D5`), so `None` stands for a zero max.
fn read_random_rate(section: &IniSection) -> Option<(u16, u16)> {
    let [low, high] = section.read_minmax("RandomRate", [-1, -1]);
    let stored = |value: i32| match value {
        -1 => 0,
        value if value > 0 => 900 / value,
        _ => 0,
    };
    let high = stored(high).max(0);
    let low = stored(low).min(high);
    (high != 0).then_some((low as u16, high as u16))
}

/// Default native frame delay when art.ini section has no `Rate=` key.
pub const DEFAULT_ART_RATE_LOGIC_FRAMES: u16 = 1;

/// A `Turret=yes` SHP Unit's turret frames in its body SHP: one per 32-step
/// turret heading (`and eax, 0x1f` at `0x0073CCED`/`0x0073CCFE`).
pub const SHP_TURRET_FACING_FRAMES: u16 = 32;

/// Default ms-per-frame when art.ini section has no `Rate=` key.
/// Matches gamemd constructor default of 1 game frame at ~15fps.
pub const DEFAULT_ART_RATE_MS: u16 = 67;

/// Exact object-art resolution from rules + art metadata.
///
/// This is the data-driven layer only. It does not generate filenames.
#[derive(Debug, Clone)]
pub struct ResolvedObjectArt<'a> {
    /// Base art identity from rules `Image=` or the object type id.
    pub base_art_id: String,
    /// Final image id after art.ini `Image=` override.
    pub image_id: String,
    /// Section id whose metadata should be used for overlays/bibs/anims.
    #[cfg(test)]
    pub metadata_section_id: String,
    /// Parsed art entry for the metadata section, if present.
    pub entry: Option<&'a ArtEntry>,
}

fn docking_offsets(section: &IniSection) -> Vec<crate::rules::object_type::DockPad> {
    use crate::rules::object_type::{DOCK_CONTACT_LIMIT, DockPad};

    let mut pads = Vec::new();
    for key in section.keys() {
        let Some(suffix) = key.strip_prefix("DockingOffset") else {
            continue;
        };
        // Only canonical decimal keys match, so 03 and +3 cannot replace slot 3.
        if suffix.starts_with('+') || (suffix.len() > 1 && suffix.starts_with('0')) {
            continue;
        }
        let Ok(index) = suffix.parse::<usize>() else {
            continue;
        };
        if index < DOCK_CONTACT_LIMIT as usize
            && let Some([x, y, z]) = section.read_coord3_value(key)
        {
            if index >= pads.len() {
                pads.resize(
                    index + 1,
                    DockPad {
                        lepton_offset: (0, 0, 0),
                    },
                );
            }
            pads[index].lepton_offset = (x, y, z);
        }
    }
    pads
}

/// Lookup table for art.ini rendering data.
#[derive(Debug, Clone)]
pub struct ArtRegistry {
    /// Exact ART section -> its sole metadata entry. Both maps are only
    /// looked up, and draws look art up for every object each frame, so they
    /// take the lookup hasher.
    entries: LookupMap<String, ArtEntry>,
    /// Derived uppercase lookup -> exact entry key for legacy visual consumers.
    /// Rebuilt with entries; preserves their former last-wins folded lookup.
    entry_names: LookupMap<String, String>,
    /// VERA-only, experimental: the sections with only VERA's drawing keys
    /// ([`vera_only_section`]), kept out of `entries` so nothing the
    /// simulation reads finds them; only the picture, model and cameo
    /// declarations look here. Keyed as `entries` and `entry_names`.
    vera_entries: LookupMap<String, ArtEntry>,
    vera_entry_names: LookupMap<String, String>,
    /// section ID (uppercase) -> `CanHideThings=`. Missing sections default true.
    can_hide_things: HashMap<String, bool>,
    /// section ID (uppercase) -> `OccupyHeight=`, defaulting to art `Height=`.
    occupy_heights: HashMap<String, i32>,
    /// section ID (uppercase) -> generic AnimType runtime metadata. Every
    /// anim reads its type's here each frame, through an
    /// [`AnimConfigHandle`] the simulation keeps per interned name.
    anim_runtime_configs: AnimConfigs,
    /// `(ART section, deciding key)` for each section holding a key only
    /// Kratos' AnimType reader reads. `RuleSet::install_art_data` keeps the
    /// ones whose section is a registered AnimType for the automatic switch
    /// and logs the deciding key, since ART is parsed after the ordered Rules
    /// processing (`kratos_switch`).
    kratos_anim_keys: Vec<(String, String)>,
    /// Each native Anim slot's immutable image projection. Unlike orphan
    /// ART metadata, these requests came from the retained ProcessedType.
    anim_type_images: HashMap<String, crate::rules::object_image::ObjectImageState>,
    /// Whether Phobos plays in this game (`RuleSet::phobos`), set by
    /// `RuleSet::install_art_data`. Phobos-only ART keys and the shared
    /// `Weapon=`/`Damage.Delay=` keys only reach play through Phobos when it
    /// is true; Ares/Kratos keep their own reads.
    phobos: bool,
    /// Whether Kratos plays in this game (`RuleSet::kratos`), set by
    /// `RuleSet::install_art_data`; Kratos's reads of the shared keys count
    /// toward play only while it is true.
    kratos: bool,
    /// Fresh AnimType `(Theater, NewTheater)` after the Image and own ART reads.
    pub anim_theater_flags: HashMap<String, (bool, bool)>,
    /// Full deterministic Next/Trailer closure reachable from scheduler-owned roots.
    scheduler_anim_types: BTreeSet<String>,
    /// Derived from `anim_runtime_configs`: the keys whose anim, or an anim
    /// it can become or make, affects play
    /// ([`ArtRegistry::anim_presentation_only`]). Every writer of a config's
    /// play keys or `Next=`/`TrailerAnim=`/`ExpireAnim=`/`BounceAnim=`, and
    /// every insert, rebuilds it with
    /// [`ArtRegistry::refresh_anim_types_affecting_play`].
    anim_types_affecting_play: LookupSet<String>,
    /// VERA: by AnimType key, the game-folder files whose SHP frame count or
    /// bound middle frame differs from the retail copy (`retail_sources::FolderFiles`),
    /// and the ones whose image has another
    /// height: what its bound frame count, bounds and height came from.
    anim_folder_files: BTreeMap<String, AnimFolderFiles>,
    /// VERA: the game-folder files whose middle frame puts a smudging
    /// animation on the other side of [`smudge_frame_is_large`] than the
    /// retail copy's ([`Self::populate_anim_frame_dims`]).
    smudge_folder_files: BTreeSet<String>,
    /// Phobos `[LaserTrailTypes]` catalog plus each `[LaserTrailType]`
    /// settings, parsed before any ART entry so attachments and
    /// `LaserTrail.Types=` lists can store stable registry indices.
    laser_trails: crate::rules::laser_trail_type::LaserTrailRegistry,
}

/// An AnimType runtime config's place in its [`ArtRegistry`]: an index, so a
/// holder reads the config without hashing the name. Valid for every
/// registry with the [`ArtRegistry::anim_configs_serial`] of the one that
/// gave it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimConfigHandle(u32);

/// VERA: the game-folder files that change what one AnimType's bound SHPs
/// give ([`ArtRegistry::anim_folder_files`]).
#[derive(Debug, Clone, Default)]
struct AnimFolderFiles {
    /// Files that change the frame count or the bound middle frame.
    frames: BTreeSet<String>,
    /// Another image height than the retail copy's.
    height: BTreeSet<String>,
}

/// The one test the smudge pick makes of a scorching or cratering
/// animation's middle frame (`AnimClass::Middle`, as
/// `sim::smudge_grid::pick_smudge_candidate` ports it): wider than `0x3C` and
/// taller than `0x32` takes any smudge, else a 1x1 one.
pub const fn smudge_frame_is_large(width: i32, height: i32) -> bool {
    0x3C < width && 0x32 < height
}

/// The AnimType runtime configs, in the order their keys first arrived, and
/// each key's index. A config is never removed, so a key keeps its handle
/// while the registry lives; overwriting a key's config keeps it too.
#[derive(Debug, Clone)]
struct AnimConfigs {
    configs: Vec<AnimTypeRuntimeConfig>,
    /// Uppercase key -> its config's index. Only looked up.
    by_key: LookupMap<String, AnimConfigHandle>,
    /// Distinct for every key -> handle layout the process makes: taken anew
    /// when a registry is made and whenever a key is added, so a cache of
    /// handles (and of a name's absence) knows when it is stale. A clone
    /// keeps it, as its layout is the same.
    serial: u64,
}

fn next_anim_configs_serial() -> u64 {
    static SERIALS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    SERIALS.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1
}

impl Default for AnimConfigs {
    fn default() -> Self {
        Self {
            configs: Vec::new(),
            by_key: LookupMap::default(),
            serial: next_anim_configs_serial(),
        }
    }
}

impl AnimConfigs {
    fn handle(&self, key: &str) -> Option<AnimConfigHandle> {
        self.by_key.get(key).copied()
    }

    fn get(&self, key: &str) -> Option<&AnimTypeRuntimeConfig> {
        self.handle(key).map(|handle| self.by_handle(handle))
    }

    fn get_mut(&mut self, key: &str) -> Option<&mut AnimTypeRuntimeConfig> {
        let handle = self.handle(key)?;
        Some(&mut self.configs[handle.0 as usize])
    }

    /// A handle is valid only for the layout it came from ([`Self::serial`]):
    /// against another layout it reads another type's config, or panics past
    /// the end.
    fn by_handle(&self, handle: AnimConfigHandle) -> &AnimTypeRuntimeConfig {
        &self.configs[handle.0 as usize]
    }

    /// Store `config` under `key`, in the slot `key` already has.
    fn insert(&mut self, key: String, config: AnimTypeRuntimeConfig) {
        if let Some(slot) = self.get_mut(&key) {
            *slot = config;
        } else {
            self.add(key, config);
        }
    }

    /// `key`'s config, made by `make` when it has none.
    fn get_or_insert_with(
        &mut self,
        key: String,
        make: impl FnOnce() -> AnimTypeRuntimeConfig,
    ) -> &mut AnimTypeRuntimeConfig {
        let handle = match self.handle(&key) {
            Some(handle) => handle,
            None => self.add(key, make()),
        };
        &mut self.configs[handle.0 as usize]
    }

    /// Give `key`, which has no config, the next slot: a new layout.
    fn add(&mut self, key: String, config: AnimTypeRuntimeConfig) -> AnimConfigHandle {
        // An AnimType per ART section: an ART file of 2^32 sections cannot
        // be read into memory.
        let handle =
            AnimConfigHandle(u32::try_from(self.configs.len()).expect("fewer than 2^32 AnimTypes"));
        self.configs.push(config);
        self.by_key.insert(key, handle);
        self.serial = next_anim_configs_serial();
        handle
    }

    pub fn iter(&self) -> impl Iterator<Item = (&String, &AnimTypeRuntimeConfig)> {
        self.by_key
            .iter()
            .map(|(key, &handle)| (key, self.by_handle(handle)))
    }

    #[cfg(test)]
    fn values(&self) -> impl Iterator<Item = &AnimTypeRuntimeConfig> {
        self.configs.iter()
    }
}

/// An AnimType whose ART body was never read: the constructor's values, with
/// its own name as Image.
fn unread_anim_type_config(name: &str) -> AnimTypeRuntimeConfig {
    let mut config = parse_anim_runtime_config(&IniSection::new(name.to_owned()));
    config.art_body_read = false;
    config.image = name.to_owned();
    config
}

fn resolve_loaded_bounds(
    raw_count: i32,
    shadow: bool,
    explicit_end: Option<i32>,
    explicit_loop_end: Option<i32>,
) -> (i32, i32) {
    // The loader reads the header word signed (`MOVSX`, `0x00427C2D`) and
    // stores what it gets: a count of 0 gives End, LoopEnd and Middle 0, and
    // a word of 0x8000 and up a negative End. AnimClass::AI's frame tests are
    // signed (`JGE`, `0x004246A7..0x00424738`), so such an anim ends at its
    // first frame boundary.
    let header_end = header_end(raw_count, shadow);
    // Native copies the loader-derived End into LoopEnd before applying the
    // explicit INI End and LoopEnd keys. ReadINI stores both as written
    // (`0x00427FE8`, `0x0042801C`) and nothing checks them against the frame
    // count (`0x00427C1C..0x00427C5C`, AnimClass::AI `0x0042468C`): a frame
    // past the SHP draws nothing (`CC_Draw_Shape`, `0x0069E7F3`), as the
    // atlas holds no key for it.
    let loaded_end = explicit_end.unwrap_or(header_end);
    let loaded_loop_end = explicit_loop_end.unwrap_or(header_end);
    (loaded_end, loaded_loop_end)
}

/// The End the loader takes from a SHP header of `raw_count` frames: the back
/// half of a `Shadow=yes` SHP holds the shadow frames.
const fn header_end(raw_count: i32, shadow: bool) -> i32 {
    if shadow { raw_count / 2 } else { raw_count }
}

impl AnimTypeRuntimeConfig {
    /// Phobos `FireAnimDisallowedLandTypes.Get(Scorch ? DefaultDisallowed : None)`:
    /// Water (bit 2), Rock (3), Beach (6) and Ice (8) for a scorch anim.
    pub fn phobos_fire_disallowed_land_types(&self) -> u16 {
        self.phobos_fire_anim_disallowed_land_types
            .unwrap_or_else(|| {
                if self.scorch {
                    1 << 2 | 1 << 3 | 1 << 6 | 1 << 8
                } else {
                    0
                }
            })
    }

    /// Phobos `AttachFireAnimsToParent.Get(Scorch)`: defaults to the
    /// type's `Scorch=` flag.
    pub fn phobos_attach_fire_anims_to_parent(&self) -> bool {
        self.phobos_attach_fire_anims_to_parent
            .unwrap_or(self.scorch)
    }

    /// Phobos `SmallFireCount.Get(1 + Flamer)`, clamped to the fire spawn
    /// budget.
    pub fn phobos_small_fire_count(&self) -> usize {
        let count = self
            .phobos_small_fire_count
            .unwrap_or(1 + i32::from(self.flamer));
        count.clamp(0, PHOBOS_FIRE_ANIM_COUNT_LIMIT) as usize
    }

    /// Phobos `LargeFireCount`, clamped to the fire spawn budget.
    pub fn phobos_large_fire_count(&self) -> usize {
        self.phobos_large_fire_count
            .clamp(0, PHOBOS_FIRE_ANIM_COUNT_LIMIT) as usize
    }

    /// Whether any Phobos fire/water-impact key leaves its stock default and
    /// therefore makes the type simulation-relevant.
    pub(crate) fn phobos_fire_behavior_custom(&self) -> bool {
        !self.phobos_constrain_fire_anims_to_cell_spots
            || self.phobos_fire_anim_disallowed_land_types.is_some()
            || self.phobos_attach_fire_anims_to_parent.is_some()
            || self.phobos_small_fire_count.is_some()
            || !self.phobos_small_fire_anims.is_empty()
            || !self.phobos_small_fire_chances.is_empty()
            || !self.phobos_small_fire_distances.is_empty()
            || self.phobos_large_fire_count != 1
            || !self.phobos_large_fire_anims.is_empty()
            || !self.phobos_large_fire_chances.is_empty()
            || !self.phobos_large_fire_distances.is_empty()
            || self.phobos_explode_on_water
            || self.phobos_warhead_detonate
            || !self.phobos_wake_anim.is_empty()
            || self.phobos_splash_anims.is_some()
            || self.phobos_splash_anims_pick_random
    }

    /// AnimType `End` (`+0x2C0`), which `AnimClass::DrawIt`'s `Translucent=`
    /// ladder divides (`0x004230AC`). A bound type carries the loaded value;
    /// for one not yet bound, it is what binding would load from a SHP of
    /// `shp_frame_count` frames ([`resolve_loaded_bounds`]): an explicit `End=`,
    /// else the header count, halved for `Shadow=yes`.
    pub fn loaded_end(&self, shp_frame_count: i32) -> i32 {
        if self.raw_shp_frame_count.is_some() {
            return self.end;
        }
        self.explicit_end
            .unwrap_or(header_end(shp_frame_count, self.shadow))
    }

    /// Re-resolve `Absolute=` keyframe percentages once the bound End is
    /// known. Phobos `AnimTypeExt::Read` calls `Animatable::Read(..., End)` after
    /// `OwnerObject()->End` is resolved; VERA's ART parse precedes SHP header
    /// binding, so an omitted `End=` must use the bound value here.
    fn resolve_phobos_translucency_bounds(&mut self) {
        let end = self.end;
        self.phobos_translucency.resolve_absolute(end);
        self.phobos_translucency_cloaked.resolve_absolute(end);
    }

    /// Whether Kratos's anim damage takeover can make this type produce
    /// damage (its `Weapon=` arm, or its stock `Damage=`/`Warhead=` pair).
    pub fn kratos_anim_damage_candidate(&self) -> bool {
        self.kratos_weapon.is_some() || (self.damage.bits() & !(1 << 63) != 0)
    }

    /// The Ares `CustomPalette=` file an animation draws through, if it
    /// authored one. Ares resolves `~~~` against the active theater; the atlas
    /// loads the file itself, so this is the unresolved name.
    pub fn custom_palette(&self) -> Option<&str> {
        self.ares_custom_palette.as_deref()
    }

    /// The Phobos `AnimTypeExt::Palette` `CustomPalette=` name, read
    /// unconditionally in the ART file. Phobos only consumes it through its
    /// Tiled-draw hook (`0x004236F0`) and only while `phobos` is on; the name
    /// remains unresolved (`~~~` stands for the theater extension).
    pub fn phobos_custom_palette(&self) -> Option<&str> {
        self.phobos_custom_palette.as_deref()
    }

    /// Whether this type itself reads a key whose AnimClass effect reaches
    /// the simulation, or keeps unread constructor state; the keys are
    /// listed at [`ArtRegistry::anim_presentation_only`], which also follows
    /// its chain.
    fn affects_play(&self, phobos: bool, kratos: bool) -> bool {
        let damage = self.damage.bits() & !(1 << 63) != 0;
        let creates_unit = phobos && self.phobos_create_unit.is_some();
        let phobos_keys = phobos
            && (self.phobos_layer_use_object_layer.is_some()
                || self.phobos_attached_anim_position != AttachedAnimPosition::Default
                || self.phobos_weapon.is_some()
                || self.phobos_damage_delay != 0
                || self.phobos_damage_dealt_by_invoker.is_some()
                || self.phobos_damage_apply_once_per_loop
                || self.phobos_damage_apply_firepower_mult.is_some());
        !self.art_body_read
            || damage
            || self.ares_damage_delay != 0
            || self.ares_weapon.is_some()
            || phobos_keys
            || (kratos && self.kratos_anim_damage_candidate())
            || self.warhead.is_some()
            || self.spawns.is_some()
            || self.spawns_particle.is_some()
            || self.make_infantry != -1
            || creates_unit
            || self.scorch
            || self.crater
            || self.bouncer
            || self.is_meteor
            || self.is_tiberium
            || self.is_animated_tiberium
            || self.tiberium_chain_reaction
            || self.tiberium_spawn_type.is_some()
            || self.is_veins
            || self.hide_if_no_ore
            || self.flamer
            || self.sticky
            || self.psi_warning
            || self.is_flaming_guy
            || self.random_rate_logic_frames.is_some()
            || self.random_loop_delay.is_some()
            || self.kratos_wake_anim_on_water.is_some()
            || self.kratos_expire_anim_on_water.is_some()
            || self.phobos_fire_behavior_custom()
    }
}

/// Hardcoded filename prefixes that always receive `NewTheater` treatment
/// regardless of the `NewTheater=` INI key.
const NEW_THEATER_PREFIXES: &[&str] = &["GA", "GT", "NA", "NT", "CA", "CT"];

/// `repo-derived`: generic fallback letter used by original-style building art.
const NEW_THEATER_GENERIC_LETTER: char = 'G';

/// InfantryType ART prefix5246BE..52473A: four independent signed DWORDs
/// (`FireUp=`, `FireProne=`, `SecondaryFire=`, `SecondaryProne=`; not the
/// infantry sequences' `FireUp` action). Each ReadInt5276D0 receives its own
/// current field, with no clamp or cast; every reached pass reads them
/// ([`crate::rules::object_type::InfantryArt`]).
/// Original execution: tools/spatial_oracle/infantry_discharge_rules.json.
pub fn read_infantry_discharge_frames(section: &IniSection, frames: &mut [i32; 4]) {
    frames[0] = section.read_int("FireUp", frames[0]);
    frames[1] = section.read_int("FireProne", frames[1]);
    frames[2] = section.read_int("SecondaryFire", frames[2]);
    frames[3] = section.read_int("SecondaryProne", frames[3]);
}

/// Phobos `TechnoTypeExt::LoadFromINI` reads `LaserTrailN.Type`,
/// `LaserTrailN.FLH` and `LaserTrailN.IsOnTurret` from the ART image section,
/// starting at zero and stopping at the first missing or unresolvable `.Type`
/// (`Ext/TechnoType/Body.cpp`). FLH defaults to `(0,0,0)` and IsOnTurret to
/// `false`, as the empty `Valueable` defaults do in Phobos.
fn read_laser_trail_attachments(
    section: &IniSection,
    registry: &crate::rules::laser_trail_type::LaserTrailRegistry,
) -> Vec<crate::rules::laser_trail_type::LaserTrailAttachment> {
    use crate::rules::laser_trail_type::LaserTrailAttachment;
    crate::rules::phobos_switch::phobos_read(|| {
        let mut attachments = Vec::new();
        // Phobos (`Ext/TechnoType/Body.cpp`) scans from slot 0 until the first
        // missing or unresolvable `.Type`, with no per-object cap. Each hit
        // needs its own `.Type` entry, so the section's entry count is a
        // finite, file-derived upper bound even for malformed INIs.
        for slot in 0..=section.entry_count() {
            let type_key = format!("LaserTrail{slot}.Type");
            let Some(name) = section.read_name(&type_key, 2048).map(str::to_owned) else {
                break;
            };
            let Some(type_index) = registry.find(&name) else {
                break;
            };
            let flh = section.read_phobos_coord3(&format!("LaserTrail{slot}.FLH"), [0, 0, 0]);
            let on_turret =
                section.read_phobos_bool(&format!("LaserTrail{slot}.IsOnTurret"), false);
            attachments.push(LaserTrailAttachment {
                type_index,
                flh,
                on_turret,
            });
        }
        attachments
    })
}

impl ArtRegistry {
    /// Parse all sections from an art.ini IniFile into the registry.
    pub fn from_ini(ini: &IniFile) -> Self {
        let mut entries: LookupMap<String, ArtEntry> = LookupMap::default();
        let mut entry_names: LookupMap<String, String> = LookupMap::default();
        let mut vera_entries: LookupMap<String, ArtEntry> = LookupMap::default();
        let mut vera_entry_names: LookupMap<String, String> = LookupMap::default();
        let mut can_hide_things: HashMap<String, bool> = HashMap::new();
        let mut occupy_heights: HashMap<String, i32> = HashMap::new();
        let mut anim_runtime_configs = AnimConfigs::default();
        let mut kratos_anim_keys = Vec::new();
        let mut anim_theater_flags = HashMap::new();
        let laser_trails = crate::rules::laser_trail_type::LaserTrailRegistry::from_ini(ini);

        for section_name in ini.section_names() {
            let section = match ini.section(section_name) {
                Some(s) => s,
                None => continue,
            };

            // Text keys at their native buffers: BuildingType art `Image=`
            // (`0x0045F945`, `char[64]`), TechnoType art `Cameo=`/`AltCameo=`
            // (`0x00716C9C`, `0x00716D3F`, `char[256]`).
            let image: Option<String> = section.read_name("Image", 0x40).map(str::to_owned);
            let picture_size = read_picture_size(section_name, section);
            let picture = parse_picture_decl(section, picture_size);
            let model = parse_model_decl(section_name, section);
            let cameo: Option<String> = section.read_name("Cameo", 0x100).map(str::to_owned);
            let alt_cameo: Option<String> = section.read_name("AltCameo", 0x100).map(str::to_owned);
            let cameo_pcx = section.read_ares_pcx_filename("CameoPCX");
            let alt_cameo_pcx = section.read_ares_pcx_filename("AltCameoPCX");
            let cameo_picture = section.read_name("CameoPicture", 0x104).map(str::to_owned);
            let alt_cameo_picture = section
                .read_name("AltCameoPicture", 0x104)
                .map(str::to_owned);
            let cameo_palette = crate::rules::ares_switch::ares_read(|| {
                section.read_name("CameoPalette", 2048).map(str::to_owned)
            });
            let new_theater: bool = section.read_bool("NewTheater", false);
            let theater: bool = section.read_bool("Theater", false);
            let scorch: bool = section.read_bool("Scorch", false);
            let crater: bool = section.read_bool("Crater", false);
            let force_big_craters: bool = section.read_bool("ForceBigCraters", false);
            let voxel: bool = section.read_bool("Voxel", false);
            let turret_offset: [i32; 3] = section.read_phobos_coord3("TurretOffset", [0; 3]);
            let y_draw_offset: i32 = section.read_int("YDrawOffset", 0);
            let x_draw_offset: i32 = section.read_int("XDrawOffset", 0);
            let use_turret_shadow: bool = section.read_bool("UseTurretShadow", false);
            let weapon1_turret_locked: bool = section.read_bool("Weapon1TurretLocked", false);
            let building_anims: Vec<BuildingAnimConfig> = parse_building_anims(section, ini);
            let foundation = section
                .is_present("Foundation")
                .then(|| crate::rules::foundation::read_foundation(section, 0));
            let bib_shape: Option<String> = section.read_name("BibShape", 0x40).map(str::to_owned);
            let palette: Option<String> = section
                .read_name("Palette", 0x20)
                .map(str::to_ascii_lowercase);
            let sequence: Option<String> = section.read_name("Sequence", 0x20).map(str::to_owned);
            // Pull per-phase frame counts from the referenced sequence section
            // (e.g. GuardianGISequence::Deploy=300,15,0 -> deploy_frames=15).
            let sequence_frames = |key: &str| {
                let seq_section = ini.section(sequence.as_deref()?)?;
                if !seq_section.is_present(key) {
                    return None;
                }
                let entry = crate::rules::infantry_sequence::read_sequence(
                    seq_section,
                    key,
                    crate::rules::infantry_sequence::InfantrySequenceEntry::default(),
                );
                u16::try_from(entry.frames_per_facing).ok()
            };
            let (deploy_frames, undeploy_frames, deployed_fire_frames) = (
                sequence_frames("Deploy"),
                sequence_frames("Undeploy"),
                sequence_frames("DeployedFire"),
            );
            let second_spawn_offset = Flh::from(section.read_coord3("SecondSpawnOffset", [0; 3]));
            // ReadMinMax (`0x00461305`, `0x00461332`); `None` marks an absent key.
            let present_pair = |key: &str| {
                section.is_present(key).then(|| {
                    let [x, y] = section.read_minmax(key, [0, 0]);
                    (x, y)
                })
            };
            let primary_fire_pixel_offset = present_pair("PrimaryFirePixelOffset");
            let secondary_fire_pixel_offset = present_pair("SecondaryFirePixelOffset");
            let primary_fire_dual_offset = section.read_bool("PrimaryFireDualOffset", false);
            // BuildingTypeClass's constructor supplies false/0 and ReadINI
            // preserves the signed delay verbatim. The runtime consumer is
            // BuildingClass::Mission_Attack @ 0x0044ACF0.
            let is_anim_delayed_fire = section.read_bool("IsAnimDelayedFire", false);
            // Phobos `IsAnimDelayedBurst=`; absent means the original always
            // charges, including every shot of a burst.
            let is_anim_delayed_burst = crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("IsAnimDelayedBurst", true)
            });
            let delayed_fire_delay = section.read_int("DelayedFireDelay", 0);

            // SHP vehicle frame tags (only meaningful when Voxel=no for vehicles).
            let present_frames = |key: &str| {
                section
                    .is_present(key)
                    .then(|| section.read_int(key, 0).max(0) as u16)
            };
            let walk_frames: Option<u16> = present_frames("WalkFrames");
            let firing_frames: Option<u16> = present_frames("FiringFrames");
            let standing_frames: Option<u16> = present_frames("StandingFrames");
            let shp_facings: u8 = section.read_int("Facings", 8).clamp(1, 32) as u8;
            let anim_runtime_config = parse_anim_runtime_config(section);
            let laser_trail_types = crate::rules::phobos_switch::phobos_read(|| {
                laser_trails
                    .read_name_list(section, "LaserTrail.Types")
                    .unwrap_or_default()
            });
            let laser_trail_attachments = read_laser_trail_attachments(section, &laser_trails);
            if let Some(key) = anim_section_kratos_only_key(section) {
                kratos_anim_keys.push((section.name.clone(), key.to_owned()));
            }
            // ObjectType::ReadINI5F92D0 selects the one-hop Image25 ART.
            // This is a fresh AnimType: its base reader skips LoadSHP for
            // RTTI5 (428E50), and427D00 can read its own theater flags before
            // any shape resolves. Later Process reads depend on actual shape
            // success and remain outside this fresh metadata projection.
            let mut anim_image = crate::rules::object_image::ObjectImageState::new(&section.name);
            anim_image.read_ini(
                section,
                ini,
                crate::rules::object_image::ObjectImageKind::Animation,
                crate::rules::object_image::ImageTheater::Uninitialized,
            );
            anim_image.read_anim_theater_flags(section);
            let (anim_theater, anim_new_theater) = (anim_image.theater(), anim_image.new_theater());
            let extra_light: i32 = section.read_int("ExtraLight", 0);
            let queueing_cell = section.read_minmax("QueueingCell", [0, 0]);
            // The pad number is the aircraft's contact slot. Only inspect
            // authored keys here, then apply NumberOfDocks at rules binding.
            let pads = docking_offsets(section);
            // `DamageFireOffset%d=` (`0x0046039D..0x0046046B`): ReadMinMax over
            // a `0xFFFF,0xFFFF` sentinel, stopping at the first slot that
            // keeps it.
            let damage_fire_offsets: Vec<DamageFireOffset> = {
                const UNSET: [i32; 2] = [0xFFFF, 0xFFFF];
                let mut offsets = Vec::new();
                for i in 0..8 {
                    let [x, y] = section.read_minmax(&format!("DamageFireOffset{i}"), UNSET);
                    if [x, y] == UNSET {
                        break;
                    }
                    // Building damage fires convert it with
                    // `TacticalClass::IsometricPixelToWorld` (`0x0043C152` calls
                    // `0x006D2070`), whose one port takes every signed value.
                    let (world_dx, world_dy) =
                        PixelConversionBounds::isometric_pixel_to_leptons(x, y);
                    offsets.push(DamageFireOffset {
                        pixel_x: x,
                        pixel_y: y,
                        world_dx,
                        world_dy,
                    });
                }
                offsets
            };
            // An absent `Height=` leaves the BuildingTypeClass constructor's own
            // value, which is 2 — the ctor stores a literal 2 into the height
            // field, and ReadINI passes the current field as the INI default, so
            // a section that omits the key keeps it. 187 of the 568 stock art
            // sections carrying a `Foundation=` omit `Height=`, including every
            // garrisonable city building, so defaulting to 0 collapsed their
            // selection bracket box onto the ground plane and put their health
            // bar and pips at ground level instead of roof level.
            //
            // No stock art section authors `Height=0`, so this changes only the
            // absent case.
            let height: i32 = section.read_int("Height", 2);
            let can_hide: bool = section.read_bool("CanHideThings", true);
            // BuildingTypeClass reads Height first, then passes that resolved
            // field value as the default for OccupyHeight.
            let occupy_height: i32 = section.read_int("OccupyHeight", height);
            // `MuzzleFlash%d=` is ReadMinMax (`0x0046033F`) for every index
            // below MaxNumberOccupants (`0x00460285..0x00460382`): it reads
            // past a missing index, and (0xFFFF, 0xFFFF), the default, becomes
            // (0, 0). The stock type holds ten; Phobos' OccupierMuzzleFlashes
            // grows with MaxNumberOccupants. Read 64 slots for that extension;
            // an authored count above 64 keeps stock's ten-slot tail. No
            // retail type sets one above ten.
            let muzzle_flash_positions: Vec<(i32, i32)> = (0..MUZZLE_FLASH_SLOTS)
                .map(
                    |i| match section.read_minmax(&format!("MuzzleFlash{i}"), [0xFFFF, 0xFFFF]) {
                        [0xFFFF, 0xFFFF] => (0, 0),
                        [x, y] => (x, y),
                    },
                )
                .collect();
            let add_occupy = parse_numbered_cell_offsets(section, "AddOccupy");
            let remove_occupy = parse_numbered_cell_offsets(section, "RemoveOccupy");
            let [z_shape_x, z_shape_y] = section.read_minmax("ZShapePointMove", [0, 0]);
            let z_shape_point_move: (i32, i32) = (z_shape_x, z_shape_y);
            let normal_z_adjust: i32 = section.read_int("NormalZAdjust", 0);

            let section_key = section_name.to_uppercase();
            let vera_only = vera_only_section(section);
            if !vera_only {
                can_hide_things.insert(section_key.clone(), can_hide);
                occupy_heights.insert(section_key.clone(), occupy_height);
                anim_runtime_configs.insert(section_name.to_ascii_uppercase(), anim_runtime_config);
                anim_theater_flags.insert(section_key.clone(), (anim_theater, anim_new_theater));
            }
            let (entries, entry_names) = if vera_only {
                (&mut vera_entries, &mut vera_entry_names)
            } else {
                (&mut entries, &mut entry_names)
            };
            entry_names.insert(section_key, section_name.to_owned());
            entries.insert(
                section_name.to_owned(),
                ArtEntry {
                    image,
                    picture,
                    picture_size,
                    model,
                    cameo,
                    alt_cameo,
                    cameo_pcx,
                    alt_cameo_pcx,
                    cameo_picture,
                    alt_cameo_picture,
                    cameo_palette,
                    new_theater,
                    theater,
                    scorch,
                    crater,
                    force_big_craters,
                    frame_width: 30,
                    frame_height: 30,
                    voxel,
                    turret_offset,
                    y_draw_offset,
                    x_draw_offset,
                    use_turret_shadow,
                    weapon1_turret_locked,
                    building_anims,
                    building_anim_power: {
                        let mut records = [BuildingAnimPowerFlags::default(); 21];
                        read_building_anim_power(section, &mut records);
                        records
                    },
                    building_gate_stages: section.read_int("GateStages", 9),
                    building_body_ranges: ["AnimIdle", "AnimActive", "AnimAux1", "AnimAux2"]
                        .map(|key| read_building_body_range(section, key)),
                    buildup: Some(section.read_string("Buildup", "", 16))
                        .filter(|name| !name.is_empty()),
                    foundation,
                    bib_shape,
                    factory_door: FactoryDoorArt::read(section),
                    palette,
                    sequence,
                    second_spawn_offset,
                    primary_fire_pixel_offset,
                    secondary_fire_pixel_offset,
                    primary_fire_dual_offset,
                    is_anim_delayed_fire,
                    is_anim_delayed_burst,
                    silo_damage: section.read_bool("SiloDamage", false),
                    refinery_use_normal_active_anim: section
                        .read_bool("Refinery.UseNormalActiveAnim", false),
                    phobos_aircraft_docking_dir_default_to_pose_dir: section
                        .read_phobos_nullable_bool("AircraftDockingDir.DefaultToPoseDir", None),
                    z_shape_point_move_on_buildup: section
                        .read_bool("ZShapePointMove.OnBuildup", false),
                    delayed_fire_delay,
                    walk_frames,
                    firing_frames,
                    standing_frames,
                    shp_facings,
                    extra_light,
                    terrain_palette: section.read_bool("TerrainPalette", false),
                    use_buffer: section.read_bool("UseBuffer", false),
                    disable_voxel_cache: section.read_bool("DisableVoxelCache", false),
                    disable_shadow_cache: section.read_bool("DisableShadowCache", false),
                    can_be_hidden: section.read_bool("CanBeHidden", true),
                    queueing_cell,
                    pads,
                    damage_fire_offsets,
                    height,
                    muzzle_flash_positions,
                    add_occupy,
                    remove_occupy,
                    deploy_frames,
                    undeploy_frames,
                    deployed_fire_frames,
                    z_shape_point_move,
                    normal_z_adjust,
                    building_double_thick: section.read_bool("DoubleThick", false),
                    phobos_turret_shadow: section.read_phobos_nullable_bool("TurretShadow", None),
                    phobos_shadow_indices: section
                        .read_phobos_int_list("ShadowIndices")
                        .unwrap_or_default(),
                    phobos_shadow_index_frame: section.read_phobos_int("ShadowIndex.Frame", 0),
                    phobos_shadow_indices_frames: section
                        .read_phobos_int_list("ShadowIndices.Frame")
                        .unwrap_or_default(),
                    phobos_shadow_size_characteristic_height: section
                        .read_phobos_nullable_int("ShadowSizeCharacteristicHeight", None),
                    kratos_extra_fire_flh:
                        crate::rules::kratos_attach_effect::read_kratos_art_extra_fire_flh(section),
                    laser_trail_types,
                    laser_trail_attachments,
                },
            );
        }

        log::info!("ArtRegistry: {} entries loaded from art.ini", entries.len());
        let mut registry = ArtRegistry {
            entries,
            entry_names,
            vera_entries,
            vera_entry_names,
            can_hide_things,
            occupy_heights,
            anim_runtime_configs,
            kratos_anim_keys,
            anim_type_images: HashMap::new(),
            phobos: false,
            kratos: false,
            anim_theater_flags,
            scheduler_anim_types: BTreeSet::new(),
            anim_types_affecting_play: LookupSet::default(),
            anim_folder_files: BTreeMap::new(),
            smudge_folder_files: BTreeSet::new(),
            laser_trails,
        };
        registry.refresh_anim_types_affecting_play();
        registry
    }

    /// Create an empty registry (used when art.ini is unavailable).
    pub fn empty() -> Self {
        ArtRegistry {
            entries: LookupMap::default(),
            entry_names: LookupMap::default(),
            vera_entries: LookupMap::default(),
            vera_entry_names: LookupMap::default(),
            can_hide_things: HashMap::new(),
            occupy_heights: HashMap::new(),
            anim_runtime_configs: AnimConfigs::default(),
            kratos_anim_keys: Vec::new(),
            anim_type_images: HashMap::new(),
            phobos: false,
            kratos: false,
            anim_theater_flags: HashMap::new(),
            scheduler_anim_types: BTreeSet::new(),
            anim_types_affecting_play: LookupSet::default(),
            anim_folder_files: BTreeMap::new(),
            smudge_folder_files: BTreeSet::new(),
            laser_trails: crate::rules::laser_trail_type::LaserTrailRegistry::default(),
        }
    }

    /// Phobos `[LaserTrailTypes]` and per-type settings, shared by the
    /// presentation laser-trail owner.
    pub fn laser_trails(&self) -> &crate::rules::laser_trail_type::LaserTrailRegistry {
        &self.laser_trails
    }

    /// Look up art entry for an image ID (case-insensitive).
    pub fn get(&self, image_id: &str) -> Option<&ArtEntry> {
        folded_entry_name(&self.entry_names, image_id).and_then(|name| self.entries.get(name))
    }

    /// VERA-only, experimental (`docs/en/picture-model-art.md`, "Interface
    /// art"): `PictureSize=` of the section named `section`
    /// (case-insensitive), with or without `Picture=`.
    pub fn picture_size(&self, section: &str) -> Option<[i32; 2]> {
        // A section of only VERA's drawing keys sizes interface art too.
        self.declared_entry(section)?.1.picture_size
    }

    /// Native Foundation474DA0 uses exact section/key identity. The cached
    /// present value came from that shared reader during construction; missing
    /// retains its supplied current index. No visual case folding participates.
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_foundation(&self, section: &str, current: u8) -> u8 {
        self.entries
            .get(section)
            .and_then(|entry| entry.foundation)
            .unwrap_or(current)
    }

    /// Generic native-like AnimType runtime metadata for an art section.
    /// AnimType names match as `AnimTypeClass::FindOrAllocate` compares them
    /// (`_strcmpi`, `0x007C8D20`, whose C-locale path folds ASCII letters
    /// only), so the map is keyed and read with the ASCII uppercase, as the
    /// binders and the processing receipt write it.
    pub fn anim_runtime_config(&self, image_id: &str) -> Option<&AnimTypeRuntimeConfig> {
        with_ascii_uppercase(image_id, |key| self.anim_runtime_configs.get(key))
    }

    /// The first `(section, key)` on a section whose name is a registered
    /// AnimType, for the automatic Kratos switch and its deciding-input log
    /// when ART is installed after the Rules passes.
    pub fn kratos_anim_damage_key(
        &self,
        anim_type_names: &BTreeSet<String>,
    ) -> Option<(&str, &str)> {
        self.kratos_anim_keys.iter().find_map(|(section, key)| {
            with_ascii_uppercase(section, |name| anim_type_names.contains(name))
                .then_some((section.as_str(), key.as_str()))
        })
    }

    /// [`Self::kratos_anim_damage_key`] straight from an ART INI, without
    /// building the full registry. Startup rules use it so the multiplayer
    /// digest and rules parts see the same ART-only automatic switch that
    /// [`Self::from_ini`] later hands to `RuleSet::install_art_data`.
    pub fn kratos_anim_damage_key_in_ini<'a>(
        ini: &'a IniFile,
        anim_type_names: &BTreeSet<String>,
    ) -> Option<(&'a str, &'static str)> {
        ini.section_names().into_iter().find_map(|section_name| {
            let section = ini.section(section_name)?;
            let key = anim_section_kratos_only_key(section)?;
            with_ascii_uppercase(&section.name, |name| anim_type_names.contains(name))
                .then_some((section.name.as_str(), key))
        })
    }

    /// VERA: what an AnimType's SHP decides for the simulation once bound:
    /// its frame count and the End, LoopEnd and middle frame taken from it,
    /// for every type that affects play ([`Self::anim_presentation_only`]
    /// refuses it) and every type in `paced`, which a simulation owner
    /// waits on though it changes nothing but its picture; in name order.
    /// A type with no bound image folds as unbound. The other types' frames
    /// stay out, as a match presents them outside the simulation
    /// (`Simulation::effect_anim_constructor`), and so do the image's name,
    /// its size and every other field of a config: what
    /// `RuleSet::file_inputs_hash` folds of the animations.
    pub(crate) fn fold_anim_frame_bounds<'a>(
        &self,
        paced: impl IntoIterator<Item = &'a str>,
        state: &mut impl std::hash::Hasher,
    ) {
        use std::hash::Hash;
        let names = self.anims_read_for_play(paced);
        names.len().hash(state);
        for name in names {
            let bounds = self.anim_runtime_configs.get(&name).map(|config| {
                (
                    config.raw_shp_frame_count,
                    config.middle_frame,
                    config.end,
                    config.loop_end,
                )
            });
            (name, bounds).hash(state);
        }
    }

    /// The keys of the AnimTypes whose frames the simulation reads: every
    /// type that affects play and every one in `paced`.
    fn anims_read_for_play<'a>(
        &self,
        paced: impl IntoIterator<Item = &'a str>,
    ) -> BTreeSet<String> {
        let mut names: BTreeSet<String> = self.anim_types_affecting_play.iter().cloned().collect();
        names.extend(
            paced
                .into_iter()
                .filter(|name| !name.is_empty())
                .map(str::to_ascii_uppercase),
        );
        names
    }

    /// VERA: the game-folder files that change what the simulation reads of
    /// the animations: another frame count for an AnimType whose frames it
    /// reads ([`Self::fold_anim_frame_bounds`]'s types, with `paced` as
    /// there), another image height for every name in `measured` (the
    /// weather bolts whose height lifts the Lightning Storm clouds), and
    /// a smudging frame on the other side of the size test
    /// ([`Self::fold_smudge_frame_classes`]).
    pub(crate) fn anim_folder_files<'a>(
        &self,
        paced: impl IntoIterator<Item = &'a str>,
        measured: impl IntoIterator<Item = &'a str>,
    ) -> BTreeSet<&str> {
        let mut files: BTreeSet<&str> = self
            .anims_read_for_play(paced)
            .iter()
            .filter_map(|name| self.anim_folder_files.get(name))
            .flat_map(|files| &files.frames)
            .map(String::as_str)
            .collect();
        for name in measured {
            if let Some(entry) = self.anim_folder_files.get(&name.to_ascii_uppercase()) {
                files.extend(entry.height.iter().map(String::as_str));
            }
        }
        files.extend(self.smudge_folder_files.iter().map(String::as_str));
        files
    }

    /// VERA: for each animation whose middle frame leaves a smudge picked by
    /// its frame size, whether that frame is large
    /// ([`smudge_frame_is_large`]), the one thing the pick reads of it; in
    /// name order. `ForceBigCraters=` picks by the smudge's own size. What
    /// `RuleSet::file_inputs_hash` folds of the smudges.
    pub(crate) fn fold_smudge_frame_classes(&self, state: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.iter_entries()
            .filter(|(_, entry)| (entry.scorch || entry.crater) && !entry.force_big_craters)
            .map(|(name, entry)| {
                (
                    name,
                    smudge_frame_is_large(
                        i32::from(entry.frame_width),
                        i32::from(entry.frame_height),
                    ),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
            .hash(state);
    }

    /// The frame size each scorching or cratering animation took from its
    /// SHP's middle frame, which selects the smudge it leaves, with the keys
    /// that make it one, in name order.
    pub(crate) fn fold_smudge_anim_dims(&self, state: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.iter_entries()
            .filter(|(_, entry)| entry.scorch || entry.crater || entry.force_big_craters)
            .map(|(name, entry)| {
                (
                    name.to_string(),
                    (
                        entry.scorch,
                        entry.crater,
                        entry.force_big_craters,
                        entry.frame_width,
                        entry.frame_height,
                    ),
                )
            })
            .collect::<std::collections::BTreeMap<_, _>>()
            .hash(state);
    }

    /// The handle of the config [`Self::anim_runtime_config`] answers for
    /// `image_id`, matched the same way.
    pub fn anim_config_handle(&self, image_id: &str) -> Option<AnimConfigHandle> {
        with_ascii_uppercase(image_id, |key| self.anim_runtime_configs.handle(key))
    }

    /// The config `handle` names.
    ///
    /// A handle is valid only under the `&RuleSet` borrow it was read from:
    /// against a registry of another [`Self::anim_configs_serial`] it reads
    /// another type's config, or panics past the end. Callers that keep
    /// handles check that serial (`TypeHandleTable`).
    #[inline]
    pub fn anim_config(&self, handle: AnimConfigHandle) -> &AnimTypeRuntimeConfig {
        self.anim_runtime_configs.by_handle(handle)
    }

    /// The identity of this registry's name -> [`AnimConfigHandle`] layout:
    /// it changes when a registry is made and whenever an AnimType gains a
    /// config, so a cache of handles, and of names that have none, is current
    /// exactly while it matches. Editing a config keeps it, as handles still
    /// read the edited config.
    pub fn anim_configs_serial(&self) -> u64 {
        self.anim_runtime_configs.serial
    }

    /// Whether an anim of type `image_id` changes nothing but its own picture,
    /// so it may run as a presentation anim
    /// (`sim::anim_class::AnimConstructorInput::Presentation`). VERA-only.
    ///
    /// Such a type reads none of the keys whose AnimClass effects reach the
    /// simulation: `Damage=` and Ares `Damage.Delay`/`Weapon=`, `Warhead=`,
    /// `Spawns=`, `SpawnsParticle=`, `MakeInfantry=` and Phobos `CreateUnit=`,
    /// `Scorch=`/`Crater=`, `Bouncer=`, `IsMeteor=`, the tiberium and vein
    /// keys, `HideIfNoOre=`, `Flamer=`, `Sticky=`, `PsiWarning=` and the flaming
    /// guy; nor `RandomRate=` or `RandomLoopDelay=`, whose draws take the
    /// Scenario stream. Every anim it can become or make (`Next=`,
    /// `TrailerAnim=`, `ExpireAnim=`, `BounceAnim=`) must be one too. A type
    /// whose ART body was never read keeps constructor state and is refused.
    /// A name with no AnimType constructs nothing, in the simulation or out of
    /// it, so it counts as presentation only; so does a type that reaches
    /// itself again down its chain without meeting one that affects play.
    /// Record whether Phobos plays in this game and rebuild the play set:
    /// Phobos-only keys and the shared `Weapon=`/`Damage.Delay=` keys count
    /// toward play only while it does. `RuleSet::install_art_data` calls this
    /// after the rules switch is decided.
    /// Record which extension switches play in this game and rebuild the
    /// play set. Shared `Weapon=`/`Damage.Delay=` reads count toward play
    /// only while Phobos or Kratos plays; `RuleSet::install_art_data` calls
    /// this after both switches are decided.
    pub(crate) fn set_play_switches(&mut self, phobos: bool, kratos: bool) {
        if self.phobos != phobos || self.kratos != kratos {
            self.phobos = phobos;
            self.kratos = kratos;
            self.refresh_anim_types_affecting_play();
        }
    }

    pub fn anim_presentation_only(&self, image_id: &str) -> bool {
        with_ascii_uppercase(image_id, |key| {
            !self.anim_types_affecting_play.contains(key)
        })
    }

    /// Rebuild [`Self::anim_types_affecting_play`]: the types that affect
    /// play themselves, then, walking `Next=`/`TrailerAnim=`/`ExpireAnim=`/
    /// `BounceAnim=` backwards, every type that can become or make one. A
    /// link to a name with no AnimType leads nowhere. One pass over the
    /// configs and their links, whatever their chains or cycles.
    fn refresh_anim_types_affecting_play(&mut self) {
        // Child key (looked up as its ASCII uppercase, as the configs are
        // keyed) -> the types that name it.
        let mut parents: LookupMap<String, Vec<&str>> = LookupMap::default();
        let mut pending = Vec::new();
        for (key, config) in self.anim_runtime_configs.iter() {
            if config.affects_play(self.phobos, self.kratos) {
                pending.push(key.as_str());
            }
            for child in [
                &config.next,
                &config.trailer_anim,
                &config.expire_anim,
                &config.bounce_anim,
            ]
            .into_iter()
            .flatten()
            {
                parents
                    .entry(child.to_ascii_uppercase())
                    .or_default()
                    .push(key.as_str());
            }
        }
        let mut affecting: LookupSet<String> = pending.iter().map(|&key| key.to_owned()).collect();
        while let Some(key) = pending.pop() {
            for &parent in parents.get(key).into_iter().flatten() {
                if affecting.insert(parent.to_owned()) {
                    pending.push(parent);
                }
            }
        }
        self.anim_types_affecting_play = affecting;
    }

    /// Apply the canonical RulesClass processing receipt before asset binding.
    /// Building/weapon references allocated after the AnimType sweep retain
    /// constructor state even when a same-named ART section exists.
    pub fn apply_anim_type_read_states(&mut self, states: &[(String, bool)]) {
        // Read every ART template before publishing any constructor-only
        // slot, which must not overwrite a later twin's reached ART body.
        let configs: Vec<_> = states
            .iter()
            .map(|(name, read)| {
                if *read {
                    self.anim_runtime_config(name).cloned()
                } else {
                    Some(unread_anim_type_config(name))
                }
            })
            .collect();
        let keys = anim_type_runtime_keys(states.iter().map(|(name, _)| name.as_str()));
        for (key, config) in keys.zip(configs) {
            if let Some(config) = config {
                self.anim_runtime_configs
                    .insert(key.to_ascii_uppercase(), config);
            }
        }
        self.refresh_anim_types_affecting_play();
    }

    /// Install the process owner's image projection after the separate ART
    /// receipt. AnimTypeLoad428855 may supply requests while that receipt is
    /// still false; neither projection executes another reader or factory.
    pub(crate) fn apply_anim_type_image_states(
        &mut self,
        states: &[(String, crate::rules::object_image::ObjectImageState)],
    ) {
        self.anim_type_images.clear();
        let keys = anim_type_runtime_keys(states.iter().map(|(name, _)| name.as_str()));
        for (key, (_, image)) in keys.zip(states) {
            let key = key.to_ascii_uppercase();
            if let Some(config) = self.anim_runtime_configs.get_mut(&key) {
                config.image = image.image().to_owned();
            }
            self.anim_type_images.insert(key, image.clone());
        }
    }

    /// None is an unregistered resource consumer; Some(empty) is a real
    /// native AnimType whose image loader has not been reached.
    pub fn anim_image_loads(
        &self,
        name: &str,
    ) -> Option<&[crate::rules::object_image::ObjectImageLoad]> {
        self.anim_type_images
            .get(&name.to_ascii_uppercase())
            .map(|image| image.shp_loads())
    }

    /// Apply the canonical RulesClass processing receipt's AnimType references
    /// ([`AnimTypeReferences`]), in AnimType registry order. Each slot has the
    /// same identity as [`Self::apply_anim_type_read_states`]; a type whose
    /// ART body was never read carries the constructor's nulls.
    ///
    /// [`AnimTypeReferences`]: crate::rules::native_processing::AnimTypeReferences
    pub(crate) fn apply_anim_type_references(
        &mut self,
        states: &[(String, crate::rules::native_processing::AnimTypeReferences)],
    ) {
        let keys = anim_type_runtime_keys(states.iter().map(|(name, _)| name.as_str()));
        for (key, (_, references)) in keys.zip(states) {
            if let Some(config) = self.anim_runtime_configs.get_mut(&key.to_ascii_uppercase()) {
                references.apply_to(config);
            }
        }
        self.refresh_anim_types_affecting_play();
    }

    /// Animation types whose complete raw SHP ranges must be available to the
    /// scheduler-owned runtime.
    pub fn scheduler_anim_types(&self) -> &BTreeSet<String> {
        &self.scheduler_anim_types
    }

    /// The start (+2F8) and stop (+2FC) sound slots the rules processor
    /// would publish, for a raw fixture that skips it.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_anim_sounds_for_test(
        &mut self,
        name: &str,
        start: Option<&str>,
        stop: Option<&str>,
    ) {
        let config = self
            .anim_runtime_configs
            .get_mut(&name.to_ascii_uppercase())
            .expect("test animation section must exist");
        config.start_sound = start.map(str::to_ascii_uppercase);
        config.stop_sound = stop.map(str::to_ascii_uppercase);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bind_anim_frame_count_for_test(&mut self, name: &str, raw_count: i32) {
        let key = name.to_ascii_uppercase();
        let config = self
            .anim_runtime_configs
            .get_mut(&key)
            .expect("test animation section must exist");
        let (loaded_end, loaded_loop_end) = resolve_loaded_bounds(
            raw_count,
            config.shadow,
            config.explicit_end,
            config.explicit_loop_end,
        );
        config.raw_shp_frame_count = Some(raw_count);
        config.middle_frame = Some(raw_count / 2);
        config.end = loaded_end;
        config.loop_end = loaded_loop_end;
        config.resolve_phobos_translucency_bounds();
        self.scheduler_anim_types.insert(key);
    }

    /// The SHP header height `+4` asset binding would read for `name`.
    #[cfg(any(test, feature = "test-support"))]
    pub fn bind_anim_shp_height_for_test(&mut self, name: &str, raw_height: i32) {
        self.anim_runtime_configs
            .get_mut(&name.to_ascii_uppercase())
            .expect("test animation section must exist")
            .raw_shp_height = Some(raw_height);
    }

    /// Bind registered combat-explosion roots to the common animation runtime.
    /// Canonical processing records whether each AnimType reached fixed-ART
    /// ReadINI. For an unread type, RA2's named constructor resolves the
    /// own-name SHP and sets the frame bounds. YR keeps End0/LoopEnd0/Rate1:
    /// 427D22 exits before 427DDD's image loader. Both types enter Logic.
    ///
    /// Missing registered ART is therefore handled by the canonical receipt,
    /// not this loader. A name with no AnimType stays unbound and is counted
    /// for the caller; this pass does not create a second AnimType registry.
    ///
    /// Follows each bound type's `Next=`/`TrailerAnim=` like the strict binder,
    /// so a chained type has loader-derived bounds when the store switches to
    /// it. A name with no AnimType ends its chain here.
    pub fn bind_anim_class_assets(
        &mut self,
        roots: &[String],
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> usize {
        let mut skipped = 0;
        let mut pending: VecDeque<String> = roots
            .iter()
            .map(|root| root.to_ascii_uppercase())
            .filter(|name| !name.is_empty())
            .collect();
        let mut visited = BTreeSet::new();
        while let Some(name) = pending.pop_front() {
            if !visited.insert(name.clone()) || self.scheduler_anim_types.contains(&name) {
                continue;
            }
            let Some(config) = self.anim_runtime_configs.get(&name).cloned() else {
                skipped += 1;
                log::warn!("AnimClass animation [{name}] has no AnimType and will draw nothing");
                continue;
            };
            self.bind_one_anim_asset(&name, &config, asset_manager, theater_ext, theater_name);
            pending.extend(config.next.iter().cloned());
            pending.extend(config.trailer_anim.iter().cloned());
            pending.extend(config.bounce_anim.iter().cloned());
            pending.extend(config.expire_anim.iter().cloned());
            pending.extend(config.spawns.iter().cloned());
            self.scheduler_anim_types.insert(name);
        }
        skipped
    }

    /// Resolve one animation's SHP and write the loader-derived bounds back into
    /// its runtime config, `config`, which the map holds under `name`. Shared
    /// by the strict and tolerant binders.
    fn bind_one_anim_asset(
        &mut self,
        name: &str,
        config: &AnimTypeRuntimeConfig,
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) {
        let image_id = self.resolve_anim_image_id(name);
        let candidates = effect_shp_candidates(
            crate::rules::art_data::EffectImageKind::Animation,
            Some(self),
            name,
            &image_id,
            theater_ext,
            theater_name,
        );
        let bounds_loads = self
            .anim_type_images
            .get(name)
            .and_then(|image| image.anim_bounds_loads());
        // RA2 retains the constructor's bounds when the fixed ART reader is
        // skipped or its blank Image skips the bounds resolver at 425710.
        let constructor_bounds =
            bounds_loads.is_some() && (!config.art_body_read || config.image.is_empty());
        // A declared picture supplies the same frame and height inputs as the SHP.
        if let Some(decl) = self
            .declared_entry(name)
            .and_then(|(_, entry)| entry.picture.clone())
        {
            self.bind_one_anim_picture(
                name,
                config,
                &decl,
                &candidates,
                asset_manager,
                theater_name,
                constructor_bounds,
            );
            return;
        }
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let word = |bytes: &[u8], offset: usize| {
            bytes
                .get(offset..offset + 2)
                .map(|bytes| i16::from_le_bytes([bytes[0], bytes[1]]))
        };
        let mut folder_files = AnimFolderFiles::default();
        let data = candidates.iter().find_map(|candidate| {
            let (bytes, file) = folder.read(candidate)?;
            if let Some(file) = file {
                let shipped = folder.shipped(candidate);
                if shipped.map(|shipped| word(shipped, 6)) != Some(word(bytes, 6)) {
                    folder_files.frames.insert(file.clone());
                }
                if shipped.map(|shipped| word(shipped, 4)) != Some(word(bytes, 4)) {
                    folder_files.height.insert(file);
                }
            }
            Some(bytes)
        });
        if !config.art_body_read && data.is_none() {
            // Fresh unread types and saved own-name misses are valid null
            // images (AnimRead427D22 / AnimTypeLoad428955).
            self.anim_folder_files.remove(name);
            return;
        }
        let header_word = |data: Option<&[u8]>, offset: usize| {
            data.and_then(|data| data.get(offset..offset + 2))
                .map(|bytes| i32::from(i16::from_le_bytes([bytes[0], bytes[1]])))
                .unwrap_or(0)
        };
        let raw_count = header_word(data, 6);
        if !config.art_body_read && !constructor_bounds {
            // YR AnimTypeLoad428855 binds physical bytes without427B50: keep
            // constructor End/LoopEnd/Middle0, including after resave/load.
            let bound = self.anim_runtime_configs.get_mut(name).unwrap();
            bound.raw_shp_frame_count = Some(raw_count);
            bound.raw_shp_height = Some(header_word(data, 4));
            bound.middle_frame = Some(0);
            self.note_anim_folder_files(name, folder_files);
            return;
        }
        // Read_Map4AD092 / MouseLoad5BE689 -> InitTheater427940 can replace
        // Shape after427B50 wrote End/LoopEnd/Middle. Bind that earlier image
        // for those numbers; drawing and image dimensions use the final one.
        let middle_frame = |bytes: &[u8]| {
            if constructor_bounds {
                ShpFile::largest_frame_from_bytes(bytes)
            } else {
                i32::from(word(bytes, 6).unwrap_or(0)) / 2
            }
        };
        let bounds_data = match bounds_loads {
            Some(loads) => loads
                .iter()
                .flat_map(|load| load.shp_names(theater_ext, theater_name))
                .find_map(|candidate| {
                    folder.read_noting(
                        &candidate,
                        |bytes| (word(bytes, 6), middle_frame(bytes)),
                        &mut folder_files.frames,
                    )
                }),
            None => data,
        };
        let bounds_count = header_word(bounds_data, 6);
        let (mut loaded_end, mut loaded_loop_end) = if bounds_data.is_some() {
            resolve_loaded_bounds(
                bounds_count,
                config.shadow,
                config.explicit_end,
                config.explicit_loop_end,
            )
        } else {
            //427C1A skips numeric writes on a null resolver image. Explicit
            // ART reads still occur, and Start/Middle can spawn particles.
            (
                config.explicit_end.unwrap_or(0),
                config.explicit_loop_end.unwrap_or(0),
            )
        };
        let mut middle = bounds_data.map_or(0, middle_frame);
        if let Some(loads) = self
            .anim_type_images
            .get(name)
            .and_then(|image| image.anim_theater_bounds_loads())
            && let Some(post_data) = loads
                .iter()
                .flat_map(|load| load.shp_names(theater_ext, theater_name))
                .find_map(|candidate| {
                    folder.read_noting(&candidate, |bytes| word(bytes, 6), &mut folder_files.frames)
                })
        {
            // The NewTheater arm427A1E calls427B50 again after the explicit
            // ART bounds reads: fill only zero End/LoopEnd, always write
            // Middle. Earlier successful generic bounds survive this call.
            let post_count = header_word(Some(post_data), 6);
            let (post_end, _) = resolve_loaded_bounds(post_count, config.shadow, None, None);
            if loaded_end == 0 {
                loaded_end = post_end;
            }
            if loaded_loop_end == 0 {
                loaded_loop_end = loaded_end;
            }
            middle = post_count / 2;
        }
        let bound = self.anim_runtime_configs.get_mut(name).unwrap();
        bound.raw_shp_frame_count = Some(raw_count);
        bound.raw_shp_height = Some(header_word(data, 4));
        bound.middle_frame = Some(middle);
        bound.end = loaded_end;
        bound.loop_end = loaded_loop_end;
        bound.resolve_phobos_translucency_bounds();
        self.note_anim_folder_files(name, folder_files);
    }

    /// Replace what [`Self::anim_folder_files`] holds for `name`.
    fn note_anim_folder_files(&mut self, name: &str, folder_files: AnimFolderFiles) {
        if folder_files.frames.is_empty() && folder_files.height.is_empty() {
            self.anim_folder_files.remove(name);
        } else {
            self.anim_folder_files.insert(name.to_owned(), folder_files);
        }
    }

    /// VERA-only, experimental (`docs/en/picture-model-art.md`):
    /// [`Self::bind_one_anim_asset`] for an AnimType whose art declares
    /// `Picture=`. The picture's frame count stands in for the SHP header's
    /// (`427B50`, header `+6`) and its canvas height, `PictureSize=` else the
    /// picture's own, for the header's `+4`; the SHP is never opened. A picture
    /// that is missing or unreadable binds as a missing SHP does. A type whose
    /// ART body was never read (its section holds only VERA's drawing keys)
    /// binds the count and height. In RA2 its constructor also sets End and
    /// LoopEnd to the frame count. The picture is noted when its frame count,
    /// middle frame or height differs from the first shipped SHP candidate.
    fn bind_one_anim_picture(
        &mut self,
        name: &str,
        config: &AnimTypeRuntimeConfig,
        decl: &PictureDecl,
        candidates: &[String],
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_name: &str,
        constructor_bounds: bool,
    ) {
        let section = self
            .declared_entry(name)
            .map_or_else(|| name.to_owned(), |(section, _)| section.clone());
        let header = self.picture_header(&section, decl, asset_manager, theater_name);
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let file = header.as_ref().map_or(&decl.file, |header| &header.file);
        let picture_middle = header
            .as_ref()
            .filter(|header| constructor_bounds && header.frames > 1)
            .and_then(|header| {
                crate::assets::picture_file::largest_drawn_frame(
                    &asset_manager.get_shared(&header.file)?,
                    header.size,
                )
            })
            .unwrap_or(0);

        // The SHP header's signed frame and height words (`+6`, `+4`).
        fn word(bytes: &[u8], offset: usize) -> Option<i32> {
            bytes
                .get(offset..offset + 2)
                .map(|word| i32::from(i16::from_le_bytes([word[0], word[1]])))
        }
        let mut folder_files = AnimFolderFiles::default();
        folder.note_stand_in(
            file,
            header
                .as_ref()
                .map(|header| (header.frames, picture_middle)),
            candidates,
            |bytes| {
                word(bytes, 6).map(|frames| {
                    (
                        frames,
                        if constructor_bounds {
                            ShpFile::largest_frame_from_bytes(bytes)
                        } else {
                            0
                        },
                    )
                })
            },
            &mut folder_files.frames,
        );
        folder.note_stand_in(
            file,
            header.as_ref().map(|header| header.size[1]),
            candidates,
            |bytes| word(bytes, 4),
            &mut folder_files.height,
        );
        self.note_anim_folder_files(name, folder_files);
        let raw_count = header.as_ref().map_or(0, |header| header.frames);
        if !config.art_body_read {
            if header.is_none() {
                return;
            }
            let bound = self.anim_runtime_configs.get_mut(name).unwrap();
            bound.raw_shp_frame_count = Some(raw_count);
            bound.raw_shp_height = Some(header.as_ref().map_or(0, |header| header.size[1]));
            bound.middle_frame = Some(picture_middle);
            if constructor_bounds {
                bound.end = raw_count;
                bound.loop_end = raw_count;
                bound.resolve_phobos_translucency_bounds();
            }
            return;
        }
        let (loaded_end, loaded_loop_end) = if header.is_some() {
            resolve_loaded_bounds(
                raw_count,
                config.shadow,
                config.explicit_end,
                config.explicit_loop_end,
            )
        } else {
            (
                config.explicit_end.unwrap_or(0),
                config.explicit_loop_end.unwrap_or(0),
            )
        };
        let bound = self.anim_runtime_configs.get_mut(name).unwrap();
        bound.raw_shp_frame_count = Some(raw_count);
        bound.raw_shp_height = Some(header.as_ref().map_or(0, |header| header.size[1]));
        bound.middle_frame = Some(if constructor_bounds {
            picture_middle
        } else {
            raw_count / 2
        });
        bound.end = loaded_end;
        bound.loop_end = loaded_loop_end;
        bound.resolve_phobos_translucency_bounds();
    }

    /// Whether any art section declares `Picture=`. Without one, no object
    /// takes the picture path, so callers skip resolving per object.
    pub fn declares_any_picture(&self) -> bool {
        self.entries
            .values()
            .chain(self.vera_entries.values())
            .any(|entry| entry.picture.is_some())
    }

    /// VERA-only, experimental: section `image_id` as the picture, model and
    /// cameo declarations read it: an art section, else one with only VERA's
    /// drawing keys (`vera_entries`), which nothing else finds.
    fn declared_entry(&self, image_id: &str) -> Option<(&String, &ArtEntry)> {
        folded_entry_name(&self.entry_names, image_id)
            .and_then(|name| self.entries.get_key_value(name))
            .or_else(|| {
                folded_entry_name(&self.vera_entry_names, image_id)
                    .and_then(|name| self.vera_entries.get_key_value(name))
            })
    }

    /// Whether art section `section` declares `Picture=`, so its frames are
    /// the picture's and its SHP is never opened (docs/en/picture-model-art.md).
    pub fn declares_picture(&self, section: &str) -> bool {
        self.declared_entry(section)
            .is_some_and(|(_, entry)| entry.picture.is_some())
    }

    /// The art section an object's art metadata is read through
    /// ([`Self::resolve_metadata_entry`]) and its `Picture=`, when that
    /// section declares one (docs/en/picture-model-art.md).
    pub fn resolve_declared_picture(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> Option<(&str, &PictureDecl)> {
        let image = rules_image.trim();
        let base = if image.is_empty() { type_id } else { image };
        let (section, entry) = [base, type_id]
            .into_iter()
            .find_map(|id| self.declared_entry(id))?;
        Some((section.as_str(), entry.picture.as_ref()?))
    }

    /// VERA (docs/en/picture-model-art.md, "Pictures a game folder declares"):
    /// give every art section that declares no `Picture=` the one
    /// `game_folder_art` declares for the same section, when `found`, which
    /// says whether the game's archives hold a file, finds that picture and
    /// none of the SHP names the section would load
    /// ([`Self::shp_load_names`]): a mod's own art written for the original
    /// SHPs then draws a picture pack's pictures for the ones the pack left
    /// out, instead of nothing. A section the game's art does not have is
    /// added as one with only VERA's drawing keys, as such a section in the
    /// game's own art would be. Returns the sections that took a picture.
    pub fn adopt_game_folder_pictures(
        &mut self,
        game_folder_art: &IniFile,
        theater_ext: &str,
        theater_name: &str,
        mut found: impl FnMut(&str) -> bool,
    ) -> Vec<String> {
        let folder = Self::from_ini(game_folder_art);
        let mut adopted = Vec::new();
        for (section, folder_entry) in folder.entries.iter().chain(folder.vera_entries.iter()) {
            let Some(picture) = &folder_entry.picture else {
                continue;
            };
            let own = folded_entry_name(&self.entry_names, section)
                .map(|name| (name.clone(), false))
                .or_else(|| {
                    folded_entry_name(&self.vera_entry_names, section)
                        .map(|name| (name.clone(), true))
                });
            let names = match &own {
                Some((name, vera)) => {
                    let entry = if *vera {
                        &self.vera_entries[name]
                    } else {
                        &self.entries[name]
                    };
                    if entry.picture.is_some() {
                        continue;
                    }
                    Self::shp_load_names(name, entry, theater_ext, theater_name)
                }
                None => Self::shp_load_names(section, folder_entry, theater_ext, theater_name),
            };
            if names.iter().any(|name| found(name))
                || folder
                    .find_picture(section, picture, theater_name, |file| {
                        found(file).then_some(())
                    })
                    .is_none()
            {
                continue;
            }
            match own {
                Some((name, vera)) => {
                    let entries = if vera {
                        &mut self.vera_entries
                    } else {
                        &mut self.entries
                    };
                    let entry = entries.get_mut(&name).expect("entry named above");
                    entry.picture = Some(picture.clone());
                    entry.picture_size = entry.picture_size.or(picture.size);
                    adopted.push(name);
                }
                None => {
                    // Only the picture: the game's art has nothing else here.
                    let mut entry = folder_entry.clone();
                    entry.model = None;
                    entry.cameo_picture = None;
                    entry.alt_cameo_picture = None;
                    self.vera_entry_names
                        .insert(section.to_uppercase(), section.clone());
                    self.vera_entries.insert(section.clone(), entry);
                    adopted.push(section.clone());
                }
            }
        }
        adopted.sort_unstable();
        adopted
    }

    /// The SHP names art section `section`, read as `entry`, loads in
    /// `theater_name`, the generic `G` retry included
    /// ([`crate::rules::object_image::ObjectImageLoad::shp_names`]).
    fn shp_load_names(
        section: &str,
        entry: &ArtEntry,
        theater_ext: &str,
        theater_name: &str,
    ) -> Vec<String> {
        crate::rules::object_image::ObjectImageLoad {
            image: entry.image.clone().unwrap_or_else(|| section.to_owned()),
            theater: entry.theater,
            new_theater: entry.new_theater,
            generic_retry: true,
        }
        .shp_names(theater_ext, theater_name)
    }

    /// Whether art section `section` declares `Model=`, so its voxel parts
    /// are the model's and its VXL and HVA are never opened
    /// (docs/en/picture-model-art.md).
    pub fn declares_model(&self, section: &str) -> bool {
        self.declared_entry(section)
            .is_some_and(|(_, entry)| entry.model.is_some())
    }

    /// The art section a voxel object's image resolves to and its `Model=`,
    /// when that section declares one (docs/en/picture-model-art.md). `image`
    /// is the name the VXL would be read through
    /// ([`crate::rules::voxel_frame_catalog::voxel_image_id`]); the section is
    /// that image's, else the type's own, as [`Self::resolve_metadata_entry`]
    /// takes it.
    pub fn resolve_declared_model(&self, type_id: &str, image: &str) -> Option<(&str, &ModelDecl)> {
        let image = image.trim();
        let base = if image.is_empty() { type_id } else { image };
        let (section, entry) = [base, type_id]
            .into_iter()
            .find_map(|id| self.declared_entry(id))?;
        Some((section.as_str(), entry.model.as_ref()?))
    }

    /// The files `decl`, declared in art section `section`, may load in
    /// `theater_name`, the first found winning: with the section's
    /// `NewTheater=yes`, the name with the theater's and then the generic
    /// letter, as an SHP name takes them ([`theater_shp_names`]); with
    /// `Theater=yes`, where the SHP takes the theater's extension (`.tem`),
    /// the name with that extension before its own (`TREE01.tem.png`), then
    /// the name as written; else the name as written.
    pub fn picture_candidates(
        &self,
        section: &str,
        decl: &PictureDecl,
        theater_name: &str,
    ) -> Vec<String> {
        let entry = self.get(section);
        let (stem, extension) = decl
            .file
            .rsplit_once('.')
            .map_or((decl.file.as_str(), None), |(stem, ext)| (stem, Some(ext)));
        if entry.is_some_and(|entry| entry.theater && !entry.new_theater) {
            let theater = crate::rules::theater::theater_extension(theater_name);
            return theater
                .map(|theater| match extension {
                    Some(extension) => format!("{stem}.{theater}.{extension}"),
                    None => format!("{stem}.{theater}"),
                })
                .into_iter()
                .chain([decl.file.clone()])
                .collect();
        }
        if !entry.is_some_and(|entry| entry.new_theater) {
            return vec![decl.file.clone()];
        }
        theater_shp_names(&stem.to_ascii_uppercase(), theater_name)
            .into_iter()
            .map(|name| match extension {
                Some(extension) => format!("{name}.{extension}"),
                None => name,
            })
            .collect()
    }

    /// The first of [`Self::picture_candidates`] that `lookup` finds, each
    /// tried as [`crate::assets::picture_file::find_picture`] tries a name
    /// (its `.webp` twin on a miss), and the name it was found by: what
    /// every reader of a declared picture opens.
    pub fn find_picture<T>(
        &self,
        section: &str,
        decl: &PictureDecl,
        theater_name: &str,
        mut lookup: impl FnMut(&str) -> Option<T>,
    ) -> Option<(String, T)> {
        self.picture_candidates(section, decl, theater_name)
            .into_iter()
            .find_map(|file| {
                let (found, value) = crate::assets::picture_file::find_picture(&file, &mut lookup)?;
                // The candidate itself, not a copy, unless its twin was found.
                let twin = match found {
                    std::borrow::Cow::Borrowed(_) => None,
                    std::borrow::Cow::Owned(twin) => Some(twin),
                };
                Some((twin.unwrap_or(file), value))
            })
    }

    /// The simulation's facts of the picture `decl` declares in `section`:
    /// its frame count and its canvas in game pixels (`PictureSize=`, else
    /// the picture's own size), both clamped to an SHP header's signed words.
    /// None, logged, when no candidate file is found or it is not a PNG or
    /// WebP.
    pub fn picture_header(
        &self,
        section: &str,
        decl: &PictureDecl,
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_name: &str,
    ) -> Option<PictureFacts> {
        // The file is read for its header alone, through a share dropped
        // here: a borrowed lookup would have its store keep every picture
        // the binders ask about (each building's body for its rubble, every
        // animation's) for good, though the atlases read the pictures they
        // draw again through shares of their own. A share of a large loose
        // file is a map the store does not keep (`AssetStore::get_shared`).
        let Some((file, shared)) = self.find_picture(section, decl, theater_name, |file| {
            asset_manager.get_shared(file)
        }) else {
            log::warn!("[{section}] {} is not found; it has no frames", decl.file);
            crate::rules::art_problems::report(
                section,
                &format!("Picture={}", decl.file),
                "the file is not found",
                "it draws nothing",
            );
            return None;
        };
        let bytes: &[u8] = &shared;
        let header = match crate::assets::picture_file::PictureHeader::read(bytes) {
            Ok(header) => header,
            Err(error) => {
                log::warn!("[{section}] {file} cannot be read ({error}); it has no frames");
                crate::rules::art_problems::report(
                    section,
                    &format!("Picture={}", decl.file),
                    &format!("{file} cannot be read ({error})"),
                    "it draws nothing",
                );
                return None;
            }
        };
        let word = |value: u32| {
            i32::try_from(value)
                .unwrap_or(i32::MAX)
                .min(i32::from(i16::MAX))
        };
        if header.frames > i16::MAX as u32 {
            log::warn!(
                "[{section}] {file} has {} frames; the first {} are used",
                header.frames,
                i16::MAX
            );
            crate::rules::art_problems::report(
                section,
                &format!("Picture={}", decl.file),
                &format!("{file} has {} frames", header.frames),
                &format!("the first {} are used", i16::MAX),
            );
        }
        Some(PictureFacts {
            file,
            frames: word(header.frames),
            size: decl
                .size
                .unwrap_or([word(header.width), word(header.height)]),
        })
    }

    /// Bind native loader-derived End/LoopEnd values for the transitive
    /// Next/Trailer closure rooted at the supplied animation names.
    ///
    /// A root no AnimType holds is a theater `Tile%02dAnim=` name that nothing
    /// else names. `Read_Theater_TileSets_INI` passes it to
    /// `AnimTypeClass::FindOrAllocate` (`0x00546538`), which builds a new
    /// type (`0x00428BD6..0x00428BEA`). The map read that does this
    /// (`0x006879FF`) comes after `RulesClass::Process` read the ART
    /// (`0x0068774F`), so the type keeps its constructor values, like any
    /// unread type, and draws nothing. Residual: such a name with an ART
    /// section of its own binds with that section read. gamemd reads it only
    /// in game mode 5, whose `RulesClass::Process(TMCJ4F.INI)` runs after the
    /// map read (`0x00687B18..0x00687B76`), and keeps the constructor values
    /// otherwise. Only mod data does this: every retail `Tile%02dAnim=` name
    /// is in `[Animations]`.
    pub fn bind_scheduler_anim_assets(
        &mut self,
        roots: &[String],
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) {
        let mut pending: VecDeque<String> = roots
            .iter()
            .map(|name| name.to_ascii_uppercase())
            .filter(|name| !name.is_empty())
            .collect();
        let mut resolved = BTreeSet::new();
        let mut gained_config = false;

        while let Some(name) = pending.pop_front() {
            if !resolved.insert(name.clone()) {
                continue;
            }
            let config = self
                .anim_runtime_configs
                .get_or_insert_with(name.clone(), || {
                    gained_config = true;
                    unread_anim_type_config(&name)
                })
                .clone();
            self.bind_one_anim_asset(&name, &config, asset_manager, theater_ext, theater_name);

            if let Some(next) = config.next {
                pending.push_back(next);
            }
            if let Some(trailer) = config.trailer_anim {
                pending.push_back(trailer);
            }
            // A bouncing chunk's `BounceAnim=` and `ExpireAnim=`
            // (`AnimClass::ProcessBounceResult 0x004239CE`, `AnimClass::AI
            // 0x00423E70`).
            if let Some(bounce) = config.bounce_anim {
                pending.push_back(bounce);
            }
            if let Some(expire) = config.expire_anim {
                pending.push_back(expire);
            }
            //AnimAI423F37..423FC4 constructs landing children as AnimClass.
            if let Some(child) = config.spawns {
                pending.push_back(child);
            }
        }

        self.scheduler_anim_types = resolved;
        // Only a new config can change the set, and map load binds one
        // authored anim at a time.
        if gained_config {
            self.refresh_anim_types_affecting_play();
        }
    }

    /// Hidden-occupancy gate from the art.ini object-type-ID section.
    /// The building type constructor defaults this to true.
    pub fn can_hide_things(&self, type_id: &str) -> bool {
        self.can_hide_things
            .get(&type_id.to_uppercase())
            .copied()
            .unwrap_or(true)
    }

    /// A TechnoType's `UseBuffer=`, from the ART section named by its exact
    /// type ID ([`ArtEntry::use_buffer`]); false without that section.
    pub fn use_buffer(&self, type_id: &str) -> bool {
        self.exact_entry(type_id)
            .is_some_and(|entry| entry.use_buffer)
    }

    /// A TechnoType's `DisableVoxelCache=`, from the ART section named by its
    /// exact type ID; false without that section.
    pub fn disable_voxel_cache(&self, type_id: &str) -> bool {
        self.exact_entry(type_id)
            .is_some_and(|entry| entry.disable_voxel_cache)
    }

    /// A TechnoType's `DisableShadowCache=`, read the same way.
    pub fn disable_shadow_cache(&self, type_id: &str) -> bool {
        self.exact_entry(type_id)
            .is_some_and(|entry| entry.disable_shadow_cache)
    }

    /// The ART section named by `type_id` exactly, with no case folding or
    /// Image redirect: the section the flags above read.
    pub fn exact_entry(&self, type_id: &str) -> Option<&ArtEntry> {
        self.entries.get(type_id)
    }

    /// A TechnoType's `CanBeHidden=`, from the ART section named by its exact
    /// type ID ([`ArtEntry::can_be_hidden`]); the constructor's true without
    /// that section.
    pub fn can_be_hidden(&self, type_id: &str) -> bool {
        self.entries
            .get(type_id)
            .is_none_or(|entry| entry.can_be_hidden)
    }

    /// A TechnoType's custom palette name (`Palette=`, `+0xDD0`) from the ART
    /// section its ImageFile names (`+0x1F8`: the rules `Image=`, else the type
    /// ID). `TechnoTypeClass::ReadINI` reads it with ReadString, capacity
    /// 0x20, on `0x00887180` under `ESI = this+0x1F8` (`0x007157B5`,
    /// `0x0071582B..0x0071584B`); the constructor clears it (`0x007116A7`).
    pub fn techno_palette(&self, image: &str) -> Option<&str> {
        // Phobos `TerrainTypeExt` reads this same ART key from the TerrainType's
        // image section (`Ext/TerrainType/Body.cpp`,
        // `PaletteFile.Read(..., "Palette")`). ART sections resolve
        // case-insensitively (`CCINIClass::GetString` folds the section), and a
        // rules `Image=` need not repeat the ART section's spelling.
        self.get(image).and_then(|entry| entry.palette.as_deref())
    }

    /// Hidden-occupancy height from art.ini `OccupyHeight=`.
    /// art.ini comments define the absent-key fallback as the section `Height=`;
    /// missing sections fall back to 2, the documented building-art default.
    pub fn occupy_height(&self, image_id: &str) -> i32 {
        self.occupy_heights
            .get(&image_id.to_uppercase())
            .copied()
            .unwrap_or(2)
    }

    /// Resolve the hidden-counter profile from its two distinct ART sections:
    /// `CanHideThings` belongs to the object type ID, while height and numbered
    /// offsets belong to the effective rules `Image=` section.
    pub fn building_hidden_occupancy_profile(
        &self,
        type_id: &str,
        image_id: &str,
    ) -> BuildingHiddenOccupancyProfile {
        let image_entry = self.get(image_id);
        BuildingHiddenOccupancyProfile {
            can_hide_things: self.can_hide_things(type_id),
            occupy_height: self.occupy_height(image_id),
            add_occupy: image_entry
                .map(|entry| entry.add_occupy)
                .unwrap_or([None; HIDDEN_OCCUPY_SLOT_COUNT]),
            remove_occupy: image_entry
                .map(|entry| entry.remove_occupy)
                .unwrap_or([None; HIDDEN_OCCUPY_SLOT_COUNT]),
        }
    }

    /// Number of entries in the registry.
    pub fn len(&self) -> usize {
        self.entry_names.len()
    }

    /// Whether the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Get (x_draw_offset, y_draw_offset) for an object type. Returns (0, 0) if unknown.
    pub fn draw_offsets(&self, type_id: &str) -> (i32, i32) {
        self.get(type_id)
            .map(|e| (e.x_draw_offset, e.y_draw_offset))
            .unwrap_or((0, 0))
    }

    /// Resolve exact object-art identities from rules/art data only.
    pub fn resolve_object_art<'a>(
        &'a self,
        type_id: &str,
        rules_image: &str,
    ) -> ResolvedObjectArt<'a> {
        let type_upper: String = type_id.to_uppercase();
        let base_art_id: String = normalize_id(rules_image).unwrap_or_else(|| type_upper.clone());
        let image_id: String = self
            .get(&base_art_id)
            .and_then(|entry| normalize_id(entry.image.as_deref().unwrap_or_default()))
            .unwrap_or_else(|| base_art_id.clone());

        let metadata_section_id: String = if self.get(&base_art_id).is_some() {
            base_art_id.clone()
        } else if self.get(&type_upper).is_some() {
            type_upper.clone()
        } else {
            image_id.clone()
        };
        let entry: Option<&ArtEntry> = self.get(&metadata_section_id);

        ResolvedObjectArt {
            base_art_id,
            image_id,
            #[cfg(test)]
            metadata_section_id,
            entry,
        }
    }

    /// Resolve the art metadata section for an object.
    pub fn resolve_metadata_entry<'a>(
        &'a self,
        type_id: &str,
        rules_image: &str,
    ) -> Option<&'a ArtEntry> {
        // `resolve_object_art`'s entry without building its owned ids: the
        // rules Image's section, else the type's own. Draws ask this for
        // every object each frame. Uppercasing an ASCII id twice changes
        // nothing; other ids take the full path.
        let image = rules_image.trim();
        if !(type_id.is_ascii() && image.is_ascii()) {
            return self.resolve_object_art(type_id, rules_image).entry;
        }
        let base = if image.is_empty() { type_id } else { image };
        self.get(base).or_else(|| self.get(type_id))
    }

    /// Resolve the effective image id for an object.
    pub fn resolve_effective_image_id(&self, type_id: &str, rules_image: &str) -> String {
        self.resolve_object_art(type_id, rules_image).image_id
    }

    /// Animation image identity from its own exact ART body, never an Image
    /// redirect's metadata or a whitespace-normalized type section. The native
    /// loader @ 0x00427BA5 falls back to the literal type ID when Image is empty.
    /// An unread type keeps its constructor image name, including after a
    /// saved load supplies that own-name SHP without reading an ART alias.
    pub fn resolve_anim_image_id(&self, anim_type: &str) -> String {
        self.anim_runtime_config(anim_type)
            .map(|config| config.image.as_str())
            .filter(|image| !image.is_empty())
            .unwrap_or(anim_type)
            .to_ascii_uppercase()
    }

    /// Resolve the declared cameo id for an object.
    ///
    /// gamemd-derived: `TechnoTypeClass::ReadINI @ 0x00712170` reads art
    /// `Cameo=` from the section named by `ImageFile` (`+0x1F8`), which
    /// `ObjectTypeClass::ReadINI` reads from the rules `Image=` key with the
    /// retained Image as default, initially the type ID (`0x005F9335`).
    /// The read at `0x0071599F` takes the
    /// section from `LEA ESI,[EBP+0x1F8]` (`0x007157B5`); the art section's
    /// own `Image=` redirect is never the cameo section. Building's later
    /// `InitTheater @ 0x0045F230` reads that redirect at `0x0045F945` into a
    /// separate filename without changing ImageFile. Stock: `[MTNK]`
    /// (`Image=GTNK`) shows `GTNKICON`, not `[MTNK]`'s `MTNKICON`, and
    /// `[YENGINEER]` (`Image=ENGINEER`) shows `ENGNICON`.
    ///
    /// The savegame reload (`0x007162F0`, `Cameo` reads `0x00716C9C` and
    /// `0x00716CD4`) retries the type-ID section when the image section
    /// has no `Cameo=`; that fallback is kept as the second lookup. Neither
    /// path substitutes `AltCameo=` (a separate field, `+0x710`). A type that
    /// declares no `Cameo=` has none (`None`): the first read's default is
    /// empty (`0x0071599A`) and an empty name skips the file load
    /// (`0x007159CD`) for the stock `XXICON.SHP` (`0x00715A4F`); the reload's
    /// default is `XXICON` itself (`0x00716C86`).
    pub fn resolve_declared_cameo_id(&self, type_id: &str, rules_image: &str) -> Option<String> {
        let resolved: ResolvedObjectArt<'_> = self.resolve_object_art(type_id, rules_image);
        let type_upper: String = type_id.to_uppercase();

        for key in [resolved.base_art_id.as_str(), type_upper.as_str()] {
            if let Some(cameo) = self
                .get(key)
                .and_then(|entry| normalize_id(entry.cameo.as_deref().unwrap_or_default()))
            {
                return Some(cameo);
            }
        }

        None
    }

    /// A type's `AltCameo=` image (`+0x710`), if declared. Both of gamemd's
    /// reads take it from the image section (`+0x1F8`):
    /// `TechnoTypeClass::ReadINI` (`0x00715A73`) and the savegame reload
    /// (`0x00716D3F`), which, unlike its `Cameo=` read, retries no type-ID
    /// section.
    pub fn resolve_declared_alt_cameo_id(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> Option<String> {
        let resolved: ResolvedObjectArt<'_> = self.resolve_object_art(type_id, rules_image);
        self.get(&resolved.base_art_id)
            .and_then(|entry| normalize_id(entry.alt_cameo.as_deref().unwrap_or_default()))
    }

    /// VERA-only, experimental (`docs/en/picture-model-art.md`): the normal and
    /// promoted cameo pictures (`CameoPicture=`, `AltCameoPicture=`), read
    /// from the section the Ares PCX cameos are read from
    /// ([`Self::resolve_declared_pcx_cameos`]).
    pub fn resolve_declared_cameo_pictures(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> [Option<&str>; 2] {
        let resolved = self.resolve_object_art(type_id, rules_image);
        let entry = self
            .declared_entry(&resolved.base_art_id)
            .map(|(_, entry)| entry);
        [
            entry.and_then(|entry| entry.cameo_picture.as_deref()),
            entry.and_then(|entry| entry.alt_cameo_picture.as_deref()),
        ]
    }

    /// Normal and promoted Ares PCX filenames, including their extensions.
    /// Ares3.0 reads the rules ImageFile section1003E81F..1003E856, without
    /// following the art section's own Image redirect or retrying the type ID.
    pub fn resolve_declared_pcx_cameos(
        &self,
        type_id: &str,
        rules_image: &str,
    ) -> [Option<&str>; 2] {
        let resolved = self.resolve_object_art(type_id, rules_image);
        let entry = self.get(&resolved.base_art_id);
        [
            entry.and_then(|entry| entry.cameo_pcx.as_deref()),
            entry.and_then(|entry| entry.alt_cameo_pcx.as_deref()),
        ]
    }

    /// The type's Ares `CameoPalette`, from the same ImageFile section as its
    /// PCX cameos.
    pub fn resolve_declared_cameo_palette(&self, type_id: &str, rules_image: &str) -> Option<&str> {
        let resolved = self.resolve_object_art(type_id, rules_image);
        self.get(&resolved.base_art_id)
            .and_then(|entry| entry.cameo_palette.as_deref())
    }

    /// Resolve the declared palette id for an asset, if any.
    pub fn resolve_declared_palette_id(&self, type_id: &str, rules_image: &str) -> Option<String> {
        let resolved: ResolvedObjectArt<'_> = self.resolve_object_art(type_id, rules_image);
        let type_upper: String = type_id.to_uppercase();

        for key in [type_upper.as_str(), resolved.image_id.as_str()] {
            if let Some(entry) = self.get(key)
                && let Some(ref pal) = entry.palette
            {
                return Some(pal.clone());
            }
        }

        None
    }

    /// Check whether `NewTheater` substitution should be applied.
    fn should_use_new_theater(&self, upper_image: &str) -> bool {
        if has_hardcoded_new_theater_prefix(upper_image) {
            return true;
        }
        self.get(upper_image)
            .map(|e| e.new_theater)
            .unwrap_or(false)
    }

    /// Iterate all entries with their canonical (uppercase) name keys.
    pub fn iter_entries(&self) -> impl Iterator<Item = (&str, &ArtEntry)> {
        self.entry_names
            .iter()
            .map(|(key, name)| (key.as_str(), &self.entries[name]))
    }

    /// Every normal/damaged/garrisoned name reachable from an instantiated
    /// Building+55C slot. Bind these through the ordinary AnimClass asset owner.
    pub fn building_anim_roots(&self) -> Vec<String> {
        let mut roots = BTreeSet::new();
        for (_, entry) in self.iter_entries() {
            for config in &entry.building_anims {
                for name in [
                    Some(config.anim_type.as_str()),
                    config
                        .damaged_variant
                        .as_ref()
                        .map(|v| v.anim_type.as_str()),
                    config
                        .garrisoned_variant
                        .as_ref()
                        .map(|v| v.anim_type.as_str()),
                ]
                .into_iter()
                .flatten()
                .filter(|name| !name.is_empty())
                {
                    roots.insert(name.to_ascii_uppercase());
                }
            }
        }
        roots.into_iter().collect()
    }

    /// Project the retained BuildingType record, even when its current Image
    /// has no ART section. Names/offsets never come from a second flat read.
    /// Legacy frame fields use their existing defaults: actual AnimClass
    /// timing comes from its registered AnimType runtime owner on allocation.
    pub fn building_power_up_config(
        &self,
        slot: u8,
        record: &crate::rules::building_upgrade::BuildingPowerUpArt,
    ) -> BuildingAnimConfig {
        let empty = IniFile::empty();
        power_up_config(slot, record, |name| {
            parse_building_anim_variant(name.to_owned(), &empty)
        })
    }

    /// Mutable lookup; case-insensitive on the key.
    pub fn get_mut(&mut self, image_id: &str) -> Option<&mut ArtEntry> {
        let name = folded_entry_name(&self.entry_names, image_id)?;
        self.entries.get_mut(name)
    }

    /// Eagerly populate `frame_width`/`frame_height` on entries whose anim has
    /// a smudge-spawn flag (Crater/Burn/ForceBigCraters). Reads the middle
    /// frame (the raw frame count halved) of each anim's SHP via the shared
    /// `effect_shp_candidates` filename pipeline. Anims without a loadable SHP
    /// keep the (30, 30) defaults from their initial parse.
    ///
    /// Returns `(populated, fallback)` for diagnostic logging:
    ///   `populated` = anims whose SHP was found and dims were stored
    ///   `fallback`  = smudge-flagged anims whose SHP failed to load
    pub fn populate_anim_frame_dims(
        &mut self,
        asset_manager: &crate::assets::asset_manager::AssetManager,
        theater_ext: &str,
        theater_name: &str,
    ) -> (u32, u32) {
        // Two-pass: collect (name, image_id) under &self, then mutate via
        // get_mut. Direct iter_mut would conflict with the &self call to
        // resolve_anim_image_id.
        let pending: Vec<(String, String, bool)> = self
            .iter_entries()
            .filter(|(_name, entry)| entry.crater || entry.scorch || entry.force_big_craters)
            .map(|(name, entry)| {
                let image_id: String = self.resolve_anim_image_id(name);
                // The smudge pick reads this frame's size
                // ([`Self::fold_smudge_frame_classes`]).
                let sized = (entry.scorch || entry.crater) && !entry.force_big_craters;
                (name.to_string(), image_id, sized)
            })
            .collect();

        let mut populated: u32 = 0;
        let mut fallback: u32 = 0;
        let mut folder_files = BTreeSet::new();
        let folder = crate::rules::retail_sources::FolderFiles::new(asset_manager);
        let middle_frame_is_large = |bytes: &[u8]| {
            let shp = crate::assets::shp_file::ShpFile::from_bytes(bytes).ok()?;
            let frame = shp.frames.get(shp.frames.len() / 2)?;
            Some(smudge_frame_is_large(
                i32::from(frame.frame_width),
                i32::from(frame.frame_height),
            ))
        };
        for (name, image_id, sized) in pending {
            let candidates: Vec<String> = effect_shp_candidates(
                crate::rules::art_data::EffectImageKind::Animation,
                Some(self),
                &name,
                &image_id,
                theater_ext,
                theater_name,
            );
            // VERA-only, experimental (docs/en/picture-model-art.md): the
            // picture's middle frame, sized as an SHP frame is, by the
            // rectangle it draws on its canvas (`picture_file::drawn_size`).
            if let Some(decl) = self.get(&name).and_then(|entry| entry.picture.clone()) {
                let facts = self.picture_header(&name, &decl, asset_manager, theater_name);
                #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
                let size = facts.as_ref().and_then(|facts| {
                    crate::assets::picture_file::drawn_size(
                        asset_manager.get_ref(&facts.file)?,
                        usize::try_from(facts.frames / 2).ok()?,
                        facts.size,
                    )
                });
                // The browser build's: the picture read for this frame alone,
                // not kept by its archive (`picture_header`).
                #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
                let size = facts.as_ref().and_then(|facts| {
                    crate::assets::picture_file::drawn_size(
                        &asset_manager.get_shared(&facts.file)?,
                        usize::try_from(facts.frames / 2).ok()?,
                        facts.size,
                    )
                });
                if sized {
                    folder.note_stand_in(
                        facts.as_ref().map_or(&decl.file, |facts| &facts.file),
                        size.map(|[width, height]| smudge_frame_is_large(width, height)),
                        &candidates,
                        middle_frame_is_large,
                        &mut folder_files,
                    );
                }
                match size {
                    Some([width, height]) => {
                        let entry = self.get_mut(&name).unwrap();
                        let side = |value: i32| u16::try_from(value).unwrap_or(u16::MAX);
                        entry.frame_width = side(width);
                        entry.frame_height = side(height);
                        populated += 1;
                    }
                    None => fallback += 1,
                }
                continue;
            }
            let shp_bytes: Option<&[u8]> = candidates.iter().find_map(|c| {
                if sized {
                    folder.read_noting(c, middle_frame_is_large, &mut folder_files)
                } else {
                    asset_manager.get_ref(c)
                }
            });
            let Some(data) = shp_bytes else {
                fallback += 1;
                continue;
            };
            let Ok(shp) = crate::assets::shp_file::ShpFile::from_bytes(data) else {
                fallback += 1;
                continue;
            };
            let Some(frame) = shp.frames.get(shp.frames.len() / 2) else {
                fallback += 1;
                continue;
            };
            let fw = frame.frame_width;
            let fh = frame.frame_height;
            if let Some(entry) = self.get_mut(&name) {
                entry.frame_width = fw;
                entry.frame_height = fh;
                populated += 1;
            } else {
                fallback += 1;
            }
        }
        self.smudge_folder_files = folder_files;
        (populated, fallback)
    }
}

/// Generate filename candidates for standard SHP objects.
///
/// `repo-derived`: candidate ordering mirrors the original-style behavior already
/// used by the repo. Inputs must already be exact resolved ids.
pub fn object_shp_candidates(
    art: Option<&ArtRegistry>,
    image_id: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Vec<String> {
    let upper: String = image_id.to_uppercase();
    let mut candidates: Vec<String> = Vec::with_capacity(6);
    let use_new_theater: bool = art
        .map(|registry| registry.should_use_new_theater(&upper))
        .unwrap_or_else(|| has_hardcoded_new_theater_prefix(&upper));

    if use_new_theater {
        let subbed: String = apply_theater_letter(&upper, theater_name);
        push_shp_pair(&mut candidates, &subbed, theater_ext);

        let generic: String = apply_generic_letter(&upper);
        if generic != subbed && generic != upper {
            push_shp_pair(&mut candidates, &generic, theater_ext);
        }
    }

    push_shp_pair(&mut candidates, &upper, theater_ext);
    candidates
}

/// Generate filename candidates for animation SHPs.
///
/// gamemd-derived. `AnimTypeClass::LoadImageAndResolveFrameBounds @
/// 0x00427B50` builds `<Image or ID>.SHP` for a `Theater=no` type, passes it to
/// `FUN_005F96B0` (which replaces the second letter with the theater's, only
/// for names matching `[GNCY][AT]`, and does nothing for theater `-1`, the
/// value `ReadINI` passes), loads it, and on a miss lets `FUN_005F9710` force
/// the second letter to `G` unconditionally and retries. The theater pass at
/// `0x00427940` (map load, `MouseClass::Load`, the random map generator)
/// reloads a `NewTheater` image through the type's vt+0xA0 and a `Theater=yes`
/// one as `<ID>.<theater extension>`, else `.SHP`. `0x00427A80` has no caller.
/// Fresh types inherit `Theater`/`NewTheater` from the one-hop Image section
/// in ObjectType::ReadINI5F92D0, then AnimType::ReadINI427D00 applies recognized
/// own-section values. Missing, empty or invalid bools preserve the inherited
/// value. Thus CAMOV02_AD inherits CAMOV02_A's NewTheater flag while retaining
/// its own animation bounds. Original controls: rules_oracle/anim_theater_flags.
/// This registry models fresh reads, not rereads with an already resident image.
///
/// Particle images are a separate native family (ParticleType WhatAmI645920).
/// Registering a same-named Anim cannot replace their resource requests.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum EffectImageKind {
    Animation,
    Particle,
}

/// Registered AnimTypes use only their retained native read/load/postpass
/// requests. Unregistered ART/resource callers retain the compatibility
/// filename policy below, including its existing loose-asset leniency.
pub fn effect_shp_candidates(
    kind: EffectImageKind,
    art: Option<&ArtRegistry>,
    anim_type: &str,
    image_id: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Vec<String> {
    if kind == EffectImageKind::Animation
        && let Some(registry) = art
    {
        if let Some(loads) = registry.anim_image_loads(anim_type) {
            return loads
                .iter()
                .flat_map(|load| load.shp_names(theater_ext, theater_name))
                .collect();
        }
        if registry
            .anim_runtime_config(anim_type)
            .is_some_and(|config| !config.art_body_read)
        {
            return Vec::new();
        }
    }
    // Unregistered ART/resource consumers retain their compatibility naming.
    // Actual AnimTypes above use only the sole native owner's reached plan.
    let upper_anim: String = anim_type.to_uppercase();
    let upper_image: String = image_id.to_uppercase();
    let (uses_theater, uses_new_theater) = art
        .and_then(|registry| registry.anim_theater_flags.get(&upper_anim))
        .copied()
        .unwrap_or_default();
    let mut candidates: Vec<String> = Vec::with_capacity(6);

    if !uses_theater {
        let [substituted, generic] = theater_shp_names(&upper_image, theater_name);
        let first: String = if uses_new_theater {
            substituted
        } else {
            upper_image.clone()
        };
        push_candidate(&mut candidates, format!("{}.SHP", first));
        push_candidate(&mut candidates, format!("{}.SHP", generic));
        if uses_new_theater {
            push_candidate(
                &mut candidates,
                format!("{}.{}", first, theater_ext.to_ascii_uppercase()),
            );
        }
    }

    if uses_theater {
        push_candidate(
            &mut candidates,
            format!("{}.{}", upper_image, theater_ext.to_ascii_uppercase()),
        );
    }
    push_candidate(&mut candidates, format!("{}.SHP", upper_image));
    if !uses_theater {
        push_candidate(
            &mut candidates,
            format!("{}.{}", upper_image, theater_ext.to_ascii_uppercase()),
        );
    }

    candidates
}

/// Generate VXL/HVA filenames for a voxel model.
pub fn voxel_asset_names(image_id: &str) -> (String, String) {
    let upper: String = image_id.to_uppercase();
    (format!("{}.VXL", upper), format!("{}.HVA", upper))
}

/// Building animation key names and their suffixes.
const BUILDING_ANIM_KEYS: &[(&str, &[&str], u8)] = &[
    ("PowerUp1Anim", &[""], 0),
    ("PowerUp2Anim", &[""], 1),
    ("PowerUp3Anim", &[""], 2),
    ("ActiveAnim", &["", "Two", "Three", "Four"], 3),
    ("PreProductionAnim", &[""], 7),
    ("ProductionAnim", &[""], 8),
    ("SpecialAnim", &["", "Two", "Three", "Four"], 10),
    ("SuperAnim", &["", "Two", "Three", "Four"], 14),
    ("IdleAnim", &[""], 18),
    ("LowPower", &[""], 19),
    ("SuperLowPower", &[""], 20),
];

/// `BuildingTypeClass::ReadINI @ 0x0045FE50` stores each slot's normal,
/// `<Key>Damaged` and `<Key>Garrisoned` names in `char[16]` fields at
/// `Type+0xF4C + 0x44*slot` (`+0x00`, `+0x10`, `+0x20`), copying a ReadString
/// result only when it is non-empty. After the damaged read, and again after the
/// garrisoned read, a field that is still empty takes a copy of the normal name
/// (`strlen(field) == 0` → `strcpy(field, normal)`), so every consumer of the
/// damaged or garrisoned name sees the normal animation when the art declares no
/// variant. The copies, damaged then garrisoned, per slot:
///
/// - 3–6 `ActiveAnim`, `…Two`, `…Three`, `…Four`: `0x0046186E`/`0x00461908`,
///   `0x00461B1C`/`0x00461BB6`, `0x00461DCA`/`0x00461E64`, `0x00462078`/`0x00462112`
/// - 7 `PreProductionAnim`: `0x004642D6`/`0x00464370`
/// - 8 `ProductionAnim`: `0x00463DF2`/`0x00463E8C`
/// - 9 `TurretAnim`: `0x004644FD`/`0x00464594`
/// - 10–13 `SpecialAnim`, `…Two`, `…Three`, `…Four`: `0x00462DDE`/`0x00462E78`,
///   `0x0046308C`/`0x00463126`, `0x0046333A`/`0x004633D4`, `0x004635E8`/`0x00463682`
/// - 14–17 `SuperAnim`, `…Two`, `…Three`, `…Four`: `0x00462326`/`0x004623C0`,
///   `0x004625D4`/`0x0046266E`, `0x00462882`/`0x0046291C`, `0x00462B30`/`0x00462BCA`
/// - 18 `IdleAnim`: `0x00464028`/`0x004640C2`
/// - 19 `LowPower`: `0x00463896`/`0x00463930`
/// - 20 `SuperLowPower`: `0x00463B44`/`0x00463BDE`
///
/// The PowerUp1..3 loop (`0x00464758..0x00464928`) has no such copy.
///
/// Slot 9 has no ART key and no row here: ReadINI fills its record from the
/// rules INI (`0x00464450..0x00464632`), which [`building_turret_anim_config`]
/// ports, and it has no power-flag reads.
/// Retail ART declares no `TurretAnim`, and the eight `Turret=yes` types in
/// RULESMD and the MP mode INIs all set `TurretAnimIsVoxel=true`, so stock
/// play builds no slot-9 animation by name.
fn parse_building_anims(section: &IniSection, ini: &IniFile) -> Vec<BuildingAnimConfig> {
    let mut anims: Vec<BuildingAnimConfig> = Vec::new();

    for &(base, suffixes, first_slot) in BUILDING_ANIM_KEYS {
        if first_slot < 3 {
            // Immutable declarations serve asset-root discovery only. Reuse
            // the native reader; runtime consumers use the retained Type row.
            let mut record = crate::rules::building_upgrade::BuildingPowerUpArt::default();
            record.read_pass(section, usize::from(first_slot));
            anims.push(power_up_config(first_slot, &record, |name| {
                parse_building_anim_variant(name.to_owned(), ini)
            }));
            continue;
        }
        let kind: BuildingAnimKind = match base {
            "ActiveAnim" => BuildingAnimKind::Active,
            "IdleAnim" => BuildingAnimKind::Idle,
            "SuperAnim" => BuildingAnimKind::Super,
            "SpecialAnim" => BuildingAnimKind::Special,
            "ProductionAnim" => BuildingAnimKind::Production,
            _ => BuildingAnimKind::Special,
        };
        for (ordinal, &suffix) in suffixes.iter().enumerate() {
            let key: String = format!("{}{}", base, suffix);
            // Each anim name reads into `char[16]` (`0x004617CF` and its 56
            // siblings); an empty variant takes the normal name.
            let anim_type = section.read_string(&key, "", 0x10);
            let damaged = section
                .read_name(&format!("{key}Damaged"), 0x10)
                .unwrap_or(anim_type.as_str());
            let garrisoned = section
                .read_name(&format!("{key}Garrisoned"), 0x10)
                .unwrap_or(anim_type.as_str());
            if anim_type.is_empty() && damaged.is_empty() && garrisoned.is_empty() {
                continue;
            }

            let x_key = format!("{key}X");
            let y_key = format!("{key}Y");
            let z_key = format!("{key}ZAdjust");
            let sort_key = format!("{key}YSort");
            let damaged_z_key = format!("{key}DamagedZAdjust");
            let z_damaged_key = format!("{key}ZDamagedAdjust");
            let x: i32 = section.read_int(&x_key, 0);
            let y: i32 = section.read_int(&y_key, 0);
            let y_sort: i32 = section.read_int(&sort_key, 0);
            let z_adjust: i32 = section.read_int(&z_key, 0);
            let damaged_z_adjust = section
                .is_present(&damaged_z_key)
                .then(|| section.read_int(&damaged_z_key, 0));
            let z_damaged_adjust = section
                .is_present(&z_damaged_key)
                .then(|| section.read_int(&z_damaged_key, 0));

            let base_variant = parse_building_anim_variant(anim_type.clone(), ini);
            let variant = |name: &str| {
                (!name.is_empty()).then(|| parse_building_anim_variant(name.to_owned(), ini))
            };

            anims.push(BuildingAnimConfig {
                native_slot: first_slot + ordinal as u8,
                anim_type: base_variant.anim_type,
                damaged_variant: variant(damaged),
                garrisoned_variant: variant(garrisoned),
                kind,
                is_primary: suffix.is_empty(),
                x,
                y,
                y_sort,
                z_adjust,
                damaged_z_adjust,
                z_damaged_adjust,
                loop_start: base_variant.loop_start,
                loop_end: base_variant.loop_end,
                loop_count: base_variant.loop_count,
                rate: base_variant.rate,
                start_frame: base_variant.start_frame,
                ping_pong: base_variant.ping_pong,
            });
        }
    }

    anims
}

fn parse_building_anim_variant(anim_type: String, ini: &IniFile) -> BuildingAnimVariantConfig {
    let anim_section = ini.section_or_empty(&anim_type);
    BuildingAnimVariantConfig {
        loop_start: anim_section.read_int("LoopStart", 0) as u16,
        loop_end: anim_section.read_int("LoopEnd", 0) as u16,
        loop_count: anim_section.read_int("LoopCount", 0),
        rate: read_anim_rate(anim_section).map_or(DEFAULT_ART_RATE_MS, |rate| {
            art_rate_to_delay_ms(rate) as u16
        }),
        start_frame: anim_section.read_int("Start", 0) as u16,
        ping_pong: anim_section.read_bool("PingPong", false),
        anim_type,
    }
}

fn power_up_config(
    slot: u8,
    record: &crate::rules::building_upgrade::BuildingPowerUpArt,
    variant: impl Fn(&str) -> BuildingAnimVariantConfig,
) -> BuildingAnimConfig {
    let normal = variant(record.normal_name());
    let [x, y, z_adjust] = record.location();
    BuildingAnimConfig {
        native_slot: slot,
        anim_type: normal.anim_type,
        damaged_variant: record.damaged_name().map(variant),
        garrisoned_variant: None,
        kind: BuildingAnimKind::Special,
        is_primary: true,
        x,
        y,
        y_sort: record.y_sort(),
        z_adjust,
        damaged_z_adjust: None,
        z_damaged_adjust: None,
        loop_start: normal.loop_start,
        loop_end: normal.loop_end,
        loop_count: normal.loop_count,
        rate: normal.rate,
        start_frame: normal.start_frame,
        ping_pong: normal.ping_pong,
    }
}

/// Slot 9's record, which `BuildingTypeClass::ReadINI` fills from the type's
/// own rules section, not from ART (`0x00464450..0x00464632`): `TurretAnim`
/// and `TurretAnimDamaged` into `char[16]` (`+0x11B0`, `+0x11C0`), an empty
/// damaged name taking the normal one (`0x004644FD`), then `TurretAnimX`, `Y`,
/// `ZAdjust` and `YSort` (`+0x11E0..+0x11EC`). The loop and rate fields keep
/// their defaults, as for a PowerUp slot: `AnimClass` reads its own type.
///
/// RESIDUAL: `TurretAnimGarrisoned` (`0x00464553`, read from the rules section
/// the type's image names) is not read, so the garrisoned name is the normal
/// one, as natively without the key (`0x00464594`). Trigger: a garrisonable
/// building with an SHP turret and that key; effect: an occupied one keeps its
/// normal turret. No retail type sets it and nothing asks slot 9 for it yet.
pub fn building_turret_anim_config(
    object: &crate::rules::object_type::ObjectType,
) -> BuildingAnimConfig {
    let empty = IniFile::empty();
    let variant = |name: &str| parse_building_anim_variant(name.to_owned(), &empty);
    let named = |name: &str| (!name.is_empty()).then(|| variant(name));
    let name = object.turret_anim.as_deref().unwrap_or("");
    let normal = variant(name);
    BuildingAnimConfig {
        native_slot: 9,
        anim_type: normal.anim_type,
        damaged_variant: object.turret_anim_damaged.as_deref().and_then(named),
        garrisoned_variant: named(name),
        kind: BuildingAnimKind::Special,
        is_primary: true,
        x: object.turret_anim_x,
        y: object.turret_anim_y,
        y_sort: object.turret_anim_y_sort,
        z_adjust: object.turret_anim_z_adjust,
        damaged_z_adjust: None,
        z_damaged_adjust: None,
        loop_start: normal.loop_start,
        loop_end: normal.loop_end,
        loop_count: normal.loop_count,
        rate: normal.rate,
        start_frame: normal.start_frame,
        ping_pong: normal.ping_pong,
    }
}

/// Extremes Kratos reads from a building's 21 `BuildingAnim[0..0x15]` rows:
/// `max(YSort)` (starting at 0) and `min(ZAdjust)` (starting at 0, including
/// slot 9's `TurretAnimZAdjust`). The art entry and slot-9 rules record share
/// one read so the Stand YSort and ZAdjustment hooks use the same rows.
pub fn building_anim_sort_and_z_extremes(
    art: &ArtRegistry,
    type_id: &str,
    object: &crate::rules::object_type::ObjectType,
) -> (i32, i32) {
    let image_id = art.resolve_effective_image_id(type_id, &object.image);
    let mut max_y_sort = 0;
    let mut min_z_adjust = 0;
    if let Some(entry) = art.get(&image_id.to_ascii_uppercase()) {
        for anim in &entry.building_anims {
            max_y_sort = max_y_sort.max(anim.y_sort);
            min_z_adjust = min_z_adjust.min(anim.z_adjust);
        }
    }
    let turret = building_turret_anim_config(object);
    max_y_sort = max_y_sort.max(turret.y_sort);
    min_z_adjust = min_z_adjust.min(turret.z_adjust);
    (max_y_sort, min_z_adjust)
}

/// The slot-9 row of a building whose turret Grand_Opening can build by name
/// (`0x00446599..0x0044667B`): a `TurretAnim` without `TurretAnimIsVoxel`.
/// Asset discovery reads it. `Turret=` is not asked, because HasTurret
/// (`0x004527D0`) also counts an installed upgrade's turret; a name bound for
/// a building that never builds it costs one lookup.
pub fn shp_turret_anim_config(
    object: &crate::rules::object_type::ObjectType,
) -> Option<BuildingAnimConfig> {
    (object.category == crate::rules::object_type::ObjectCategory::Building
        && !object.turret_anim_is_voxel
        && object.turret_anim.is_some())
    .then(|| building_turret_anim_config(object))
}

/// `AddOccupy%d=`/`RemoveOccupy%d=` (`0x0046143C..0x004614C9`): ReadMinMax
/// per slot over the `(0xFFFF, 0xFFFF)` default pushed at `0x00461448`. An
/// absent or unscannable value leaves that default, which VERA keeps as no
/// cell (`None`).
fn parse_numbered_cell_offsets(
    section: &IniSection,
    prefix: &str,
) -> [Option<(i16, i16)>; HIDDEN_OCCUPY_SLOT_COUNT] {
    const NO_CELL: [i32; 2] = [0xFFFF, 0xFFFF];
    std::array::from_fn(|slot| {
        let [x, y] = section.read_minmax(&format!("{prefix}{}", slot + 1), NO_CELL);
        ([x, y] != NO_CELL).then_some((x as i16, y as i16))
    })
}

/// BuildingType art reader4615CA..4617B8; original executable comparison in
/// tools/spatial_oracle/building_body_rules.{py,json,meta.json}.
fn read_building_body_range(section: &IniSection, key: &str) -> [i32; 3] {
    section.read_int_fields(key, 64, [0, 1, 0])
}

/// Replace the 2nd character of a filename with the theater's letter
/// ([`ImageTheater::letter`](crate::rules::object_image::ImageTheater::letter)).
fn apply_theater_letter(name: &str, theater_name: &str) -> String {
    if name.len() < 2 {
        return name.to_string();
    }

    let Some(letter) = crate::rules::object_image::ImageTheater::from_name(theater_name).letter()
    else {
        return name.to_string();
    };
    let mut chars: Vec<char> = name.chars().collect();
    chars[1] = letter;
    chars.into_iter().collect()
}

/// The two names gamemd's theater lookup tries for an SHP (uppercase, without
/// extension): `FUN_005F96B0` puts the theater's letter second in a
/// `[GNCY][AT]` name, then `FUN_005F9710` puts `G` second on the same buffer.
pub fn theater_shp_names(upper_name: &str, theater_name: &str) -> [String; 2] {
    let first = if takes_theater_letter(upper_name) {
        apply_theater_letter(upper_name, theater_name)
    } else {
        upper_name.to_string()
    };
    [first, apply_generic_letter(upper_name)]
}

/// The two files `BuildingTypeClass::LoadVisualAssets @ 0x0045F230` tries for
/// a building SHP, both for its `Buildup=` (`0x0045F24A..`) and for a
/// Theater=no body (`0x0045F934..0x0045FA70`): the name plus `.SHP` through
/// the theater lookup ([`theater_shp_names`]).
pub fn building_shp_names(name: &str, theater_name: &str) -> [String; 2] {
    theater_shp_names(&name.to_ascii_uppercase(), theater_name).map(|name| format!("{name}.SHP"))
}

/// The files a building type's body image (`vt+0x9C`) loads from, shared by
/// every consumer of that image (the sprite atlas and the rubble catalog).
/// ObjectType reads `Theater=` from the rules `Image=`'s ART section
/// (`0x005F95E9`), before BuildingType's ART `Image=` redirect selects
/// `image_id`. A Theater=no body takes `0x0045F230`'s final pass
/// ([`building_shp_names`]); NewTheater does not gate it. A Theater=yes body is
/// reloaded later by `InitTheater @ 0x0045E970`, which is not ported: it keeps
/// the object naming path ([`object_shp_candidates`]).
pub fn building_body_shp_candidates(
    art: Option<&ArtRegistry>,
    rules_image: &str,
    image_id: &str,
    theater_ext: &str,
    theater_name: &str,
) -> Vec<String> {
    if art
        .and_then(|art| art.get(rules_image))
        .is_some_and(|entry| entry.theater)
    {
        return object_shp_candidates(art, image_id, theater_ext, theater_name);
    }
    let mut candidates = building_shp_names(image_id, theater_name).to_vec();
    candidates.dedup();
    candidates
}

/// Replace the 2nd character of a filename with the generic letter `G`.
fn apply_generic_letter(name: &str) -> String {
    if name.len() < 2 {
        return name.to_string();
    }

    let mut chars: Vec<char> = name.chars().collect();
    chars[1] = NEW_THEATER_GENERIC_LETTER;
    chars.into_iter().collect()
}

/// The exact section `image_id` folds to (`str::to_uppercase`). An ASCII id,
/// whose Unicode uppercase is its ASCII one, is folded on the stack.
fn folded_entry_name<'a>(
    names: &'a LookupMap<String, String>,
    image_id: &str,
) -> Option<&'a String> {
    if image_id.is_ascii() {
        with_ascii_uppercase(image_id, |key| names.get(key))
    } else {
        names.get(&image_id.to_uppercase())
    }
}

fn normalize_id(value: &str) -> Option<String> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_uppercase())
    }
}

/// Compares the first two bytes, so a name whose second character is not
/// ASCII never matches and never splits a character.
fn has_hardcoded_new_theater_prefix(upper_image: &str) -> bool {
    upper_image.as_bytes().get(..2).is_some_and(|head| {
        NEW_THEATER_PREFIXES
            .iter()
            .any(|prefix| prefix.as_bytes() == head)
    })
}

fn push_shp_pair(candidates: &mut Vec<String>, base_name: &str, theater_ext: &str) {
    push_candidate(candidates, format!("{}.SHP", base_name));
    push_candidate(
        candidates,
        format!("{}.{}", base_name, theater_ext.to_ascii_uppercase()),
    );
}

/// `FUN_005F96B0`: the theater letter replaces the second character only when
/// the first is `G`, `N`, `C` or `Y` and the second is `A` or `T`.
fn takes_theater_letter(upper_name: &str) -> bool {
    let mut chars = upper_name.chars();
    matches!(chars.next(), Some('G' | 'N' | 'C' | 'Y')) && matches!(chars.next(), Some('A' | 'T'))
}

fn push_candidate(candidates: &mut Vec<String>, candidate: String) {
    if !candidates.contains(&candidate) {
        candidates.push(candidate);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod anim_runtime_metadata_tests {
    use super::*;
    use crate::assets::asset_manager::{AssetManager, MediaArchiveMode};

    /// `art` installed the production way: the ordered Rules processor reads
    /// the fixed-ART Type references of every section `art` holds, each listed
    /// as an AnimType, and `RuleSet` hands them to the registry.
    fn installed(art: &str) -> crate::rules::ruleset::RuleSet {
        let art = IniFile::from_str(art);
        let animations: String = art
            .section_names()
            .iter()
            .enumerate()
            .map(|(index, name)| format!("{index}={name}\n"))
            .collect();
        let mut rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(&format!("[Animations]\n{animations}")),
            &art,
        )
        .unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art));
        rules
    }

    /// Retail RULESMD over ARTMD from the archives, installed as the loader
    /// installs it: the AnimTypes' references come from the ordered Rules
    /// processor.
    fn installed_retail(assets: &AssetManager) -> crate::rules::ruleset::RuleSet {
        let read = |name: &str| {
            IniFile::from_bytes(assets.get_ref(name).expect("retail INI"))
                .expect("parse retail INI")
        };
        let artmd = read("ARTMD.INI");
        let mut rules = crate::rules::ruleset::RuleSet::from_ini_with_fixed_art_for_test(
            &read("RULESMD.INI"),
            &artmd,
        )
        .expect("retail rules");
        rules.install_art_data(ArtRegistry::from_ini(&artmd));
        rules
    }

    #[test]
    fn building_body_fields_match_original_native_readers() {
        #[derive(serde::Deserialize)]
        struct Triple {
            raw: Option<String>,
            initial: [i32; 3],
            output: [i32; 3],
        }
        #[derive(serde::Deserialize)]
        struct Scalar {
            raw: Option<String>,
            output: i32,
        }
        #[derive(serde::Deserialize)]
        struct Fixture {
            triples: Vec<Triple>,
            gate_stages: Vec<Scalar>,
        }
        let fixture: Fixture = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/building_body_rules.json",
        ))
        .unwrap();
        let keys = ["AnimIdle", "AnimActive", "AnimAux1", "AnimAux2"];
        for row in fixture.triples {
            let mut ini = IniFile::from_str("[TEST]\nFixtureOnly=1\n");
            let section = ini.projection_section_mut("TEST");
            let mut previous = IniSection::new("TEST".to_string());
            for key in keys {
                previous.set(
                    key,
                    &format!("{},{},{}", row.initial[0], row.initial[1], row.initial[2]),
                );
            }
            section.overlay_rules_pass(&previous);
            if let Some(raw) = &row.raw {
                let mut patch = IniSection::new("TEST".to_string());
                for key in keys {
                    patch.set(key, raw);
                }
                section.overlay_rules_pass(&patch);
            }
            let registry = ArtRegistry::from_ini(&ini);
            assert_eq!(
                registry.get("TEST").unwrap().building_body_ranges,
                [row.output; 4],
                "raw={:?} previous={:?}",
                row.raw,
                row.initial
            );
        }
        for row in fixture.gate_stages {
            let mut ini = IniFile::from_str("[TEST]\nFixtureOnly=1\n");
            if let Some(raw) = &row.raw {
                ini.projection_section_mut("TEST").set("GateStages", raw);
            }
            let registry = ArtRegistry::from_ini(&ini);
            assert_eq!(
                registry.get("TEST").unwrap().building_gate_stages,
                row.output,
                "{:?}",
                row.raw
            );
        }
        let ini = IniFile::from_str("[TEST]\nFixtureOnly=1\n");
        let registry = ArtRegistry::from_ini(&ini);
        assert_eq!(
            registry.get("TEST").unwrap().building_body_ranges,
            [[0, 1, 0]; 4]
        );
    }

    #[test]
    fn normalizes_anim_spawn_metadata_refs_to_uppercase() {
        let rules = installed(
            "[DBRIS1LG]\n\
             TrailerAnim=smokey2\n\
             BounceAnim=twlt026\n\
             ExpireAnim=twlt036\n",
        );

        let config = rules
            .art()
            .anim_runtime_config("DBRIS1LG")
            .expect("DBRIS1LG runtime metadata");
        assert_eq!(config.trailer_anim.as_deref(), Some("SMOKEY2"));
        assert_eq!(config.bounce_anim.as_deref(), Some("TWLT026"));
        assert_eq!(config.expire_anim.as_deref(), Some("TWLT036"));
    }

    #[test]
    fn reversed_random_rate_conversion_collapses_to_the_second_endpoint() {
        let ini = IniFile::from_str("[DBRIS1LG]\nRandomRate=220,600\n");
        let reg = ArtRegistry::from_ini(&ini);

        assert_eq!(
            reg.anim_runtime_config("DBRIS1LG")
                .unwrap()
                .random_rate_logic_frames,
            Some((1, 1))
        );
    }

    #[test]
    fn translucency_draw_bits_invert_the_ini_percentage_into_source_weight() {
        // Translucency=N is N percent TRANSPARENT: 25 is the most opaque stage.
        assert_eq!(
            anim_translucency_source_alpha(ANIM_DRAW_BITS_TRANSLUCENT_25),
            0.75
        );
        assert_eq!(
            anim_translucency_source_alpha(ANIM_DRAW_BITS_TRANSLUCENT_50),
            0.5
        );
        assert_eq!(
            anim_translucency_source_alpha(ANIM_DRAW_BITS_TRANSLUCENT_75),
            0.25
        );
        assert_eq!(anim_translucency_source_alpha(ANIM_DRAW_BITS_OPAQUE), 1.0);
        // Bits outside the family mask are not a translucency stage.
        assert_eq!(anim_translucency_source_alpha(0x800), 1.0);

        // `AnimClass::DrawIt` ORs the family into the producer's own flag word
        // (`0x0042304B` loads `Anim+0x190`, `0x00423075`/`0x0042307A` OR into
        // it), so the carried producer bits must not hide the stage. `0x600` is
        // the trailer/damage-fire word and `0x2600` the combat-explosion word.
        for carried in [0x0, 0x600, 0x2600] {
            assert_eq!(
                anim_translucency_source_alpha(carried | ANIM_DRAW_BITS_TRANSLUCENT_25),
                0.75
            );
            assert_eq!(
                anim_translucency_source_alpha(carried | ANIM_DRAW_BITS_TRANSLUCENT_50),
                0.5
            );
            assert_eq!(
                anim_translucency_source_alpha(carried | ANIM_DRAW_BITS_TRANSLUCENT_75),
                0.25
            );
            assert_eq!(anim_translucency_source_alpha(carried), 1.0);
        }
    }

    /// The retail values behind the four `ReadDouble` keys and the
    /// `AltPalette=`/`UseNormalLight=` counts this module documents.
    #[test]
    #[ignore = "requires RA2_DIR with installed retail RA2/YR assets"]
    fn retail_artmd_anim_damage_cluster_matches_active_yr() {
        let ra2_dir = std::path::PathBuf::from(
            std::env::var_os("RA2_DIR")
                .expect("set RA2_DIR to the installed retail RA2/YR directory"),
        );
        let assets = AssetManager::new(&ra2_dir, MediaArchiveMode::STOCK_DIGITAL)
            .expect("load retail RA2/YR archive stack");
        let rules = installed_retail(&assets);
        let registry = rules.art();

        let debris = registry
            .anim_runtime_config("DBRIS1LG")
            .expect("stock DBRIS1LG declaration");
        assert_eq!(f64::from_bits(debris.damage.bits()), 20.0);
        assert_eq!(debris.warhead.as_deref(), Some("HE"));
        assert_eq!(debris.damage_radius, 80);
        assert_eq!(f64::from_bits(debris.elasticity.bits()), 0.0);
        assert_eq!(f64::from_bits(debris.min_z_vel.bits()), 25.0);
        assert_eq!(f64::from_bits(debris.max_xy_vel.bits()), 25.0);
        assert!(debris.bouncer);

        // Positive fixed-ART input. Registration and an ordinary live
        // producer are separate gates, exercised by authored CellAnim tests.
        let fire3 = registry
            .anim_runtime_config("FIRE3")
            .expect("stock FIRE3 declaration");
        let fire3_damage = f64::from_bits(fire3.damage.bits());
        assert!(
            fire3_damage > 0.0 && fire3_damage < 0.01,
            "[FIRE3] Damage= is `.003`, read back as {fire3_damage}"
        );

        // A section with neither key keeps the constructor's non-zero doubles.
        let twlt036 = registry
            .anim_runtime_config("TWLT036")
            .expect("stock TWLT036 declaration");
        assert_eq!(f64::from_bits(twlt036.damage.bits()), 0.0);
        assert_eq!(twlt036.elasticity.bits(), 0x3fe9_9999_a000_0000);
        assert_eq!(f64::from_bits(twlt036.min_z_vel.bits()), 3.5);
        assert_eq!(f64::from_bits(twlt036.max_xy_vel.bits()), 15.0);

        // The counts this module's `alt_palette` / `use_normal_light` docs
        // claim, derived rather than asserted from memory. gamemd's INI key
        // lookup is case-sensitive, so only the exact spellings count. They
        // count artmd.ini sections, so they read the raw ART parse.
        let artmd_bytes = assets.get_ref("ARTMD.INI").expect("load retail ARTMD.INI");
        let artmd = IniFile::from_bytes(artmd_bytes).expect("parse retail ARTMD.INI");
        let raw = ArtRegistry::from_ini(&artmd);
        let alt_palette = raw
            .anim_runtime_configs
            .values()
            .filter(|config| config.alt_palette)
            .count();
        let use_normal_light = raw
            .anim_runtime_configs
            .values()
            .filter(|config| config.use_normal_light)
            .count();
        assert_eq!(alt_palette, 31, "stock artmd.ini AltPalette= sections");
        assert_eq!(
            use_normal_light, 43,
            "stock artmd.ini UseNormalLight= sections"
        );
    }

    #[test]
    fn anim_constructor_defaults_are_not_all_zero() {
        let ini = IniFile::from_str("[BARE]\nFixtureOnly=1\n");
        let reg = ArtRegistry::from_ini(&ini);
        let bare = reg.anim_runtime_config("BARE").unwrap();

        assert_eq!(f64::from_bits(bare.damage.bits()), 0.0);
        // The literal dword pair the constructor stores is the SINGLE-precision
        // 0.8f widened, not the nearest double to 0.8.
        assert_eq!(bare.elasticity.bits(), 0x3fe9_9999_a000_0000);
        assert_eq!(f64::from_bits(bare.elasticity.bits()), f64::from(0.8_f32));
        assert_ne!(f64::from_bits(bare.elasticity.bits()), 0.8_f64);
        assert_eq!(f64::from_bits(bare.min_z_vel.bits()), 3.5);
        assert_eq!(f64::from_bits(bare.max_xy_vel.bits()), 15.0);
        assert!(bare.should_use_cell_drawer);
        assert!(bare.should_fog_remove);

        assert_eq!(bare.warhead, None);
        assert_eq!(bare.damage_radius, 0);
        assert_eq!(bare.spawns_particle, None);
        assert_eq!(bare.num_particles, 0);
        assert!(!bare.is_meteor);
        assert!(!bare.is_veins);
        assert!(!bare.is_flaming_guy);
        assert!(!bare.scorch);
        assert!(!bare.crater);
        assert!(!bare.force_big_craters);
        assert!(!bare.sticky);
        assert!(!bare.psi_warning);
        assert!(!bare.double_thick);
        assert!(!bare.flamer);
    }

    #[test]
    fn loaded_bounds_apply_shadow_before_explicit_native_overrides() {
        assert_eq!(resolve_loaded_bounds(64, true, None, None), (32, 32),);
        assert_eq!(resolve_loaded_bounds(64, true, Some(7), None), (7, 32),);
        assert_eq!(resolve_loaded_bounds(64, true, Some(0), Some(-1)), (0, -1),);
    }

    #[test]
    fn phobos_translucency_absolute_without_end_resolves_when_shp_binds() {
        let ini = IniFile::from_str(
            "[ABS]\n\
             Translucency.Keyframe0.Absolute=5\nTranslucency.Keyframe0.Value=50\n\
             Translucency.Keyframe1.Absolute=10\nTranslucency.Keyframe1.Value=75\n\
             [CLOAK]\n\
             Translucency.Cloaked.Keyframe0.Absolute=4\n\
             Translucency.Cloaked.Keyframe0.Value=25\n",
        );
        let mut reg = ArtRegistry::from_ini(&ini);
        // End is not authored and the ART parse cannot know the SHP header:
        // Absolute frames wait for binding, as Phobos reads after End is set.
        assert!(
            reg.anim_runtime_config("ABS")
                .unwrap()
                .phobos_translucency
                .keyframes()
                .is_empty()
        );
        reg.bind_anim_frame_count_for_test("ABS", 20);
        reg.bind_anim_frame_count_for_test("CLOAK", 8);

        let abs = reg.anim_runtime_config("ABS").expect("ABS");
        assert_eq!(abs.end, 20);
        let percentages: Vec<f64> = abs
            .phobos_translucency
            .keyframes()
            .iter()
            .map(|entry| entry.percentage())
            .collect();
        assert_eq!(percentages, vec![0.25, 0.5]);
        assert_eq!(
            phobos_translucency_value(&abs.phobos_translucency, 0.6, 0),
            75
        );
        let cloak = reg.anim_runtime_config("CLOAK").expect("CLOAK");
        assert_eq!(cloak.end, 8);
        assert!(cloak.phobos_translucency_cloaked.has_values());
        assert_eq!(
            cloak.phobos_translucency_cloaked.keyframes()[0].percentage(),
            0.5
        );
    }

    #[test]
    fn phobos_anim_appearance_keys_parse_and_keep_stock_defaults() {
        let ini = IniFile::from_str(
            "[BARE]\nAltPalette=yes\n\
             [ENH]\nAltPalette=yes\nAltPalette.ApplyLighting=yes\n\
             AltPalette.UseInvokerFallback=yes\nTheaterPalette=no\n\
             Tiled=yes\nTiled.Interval=40\nTiled.AlignToCenter=yes\n\
             CustomPalette=axes~~~.pal\n\
             Translucency.Cloaked=50\n\
             Translucency.Keyframe0.Percentage=0\nTranslucency.Keyframe0.Value=25\n\
             Translucency.Keyframe1.Percentage=0.5\nTranslucency.Keyframe1.Value=75\n\
             Translucency.Interpolation=linear\n",
        );
        let reg = ArtRegistry::from_ini(&ini);
        let bare = reg.anim_runtime_config("BARE").expect("BARE");
        assert!(!bare.phobos_alt_palette_apply_lighting);
        assert_eq!(bare.phobos_alt_palette_use_invoker_fallback, None);
        assert_eq!(bare.phobos_theater_palette, None);
        assert_eq!(bare.phobos_tiled_interval, 0);
        assert!(!bare.phobos_tiled_align_to_center);
        assert_eq!(bare.phobos_custom_palette(), None);
        assert!(!bare.phobos_translucency.has_values());
        assert!(!bare.phobos_translucency_cloaked.has_values());

        let enh = reg.anim_runtime_config("ENH").expect("ENH");
        assert!(enh.phobos_alt_palette_apply_lighting);
        assert_eq!(enh.phobos_alt_palette_use_invoker_fallback, Some(true));
        assert_eq!(enh.phobos_theater_palette, Some(false));
        assert_eq!(enh.phobos_tiled_interval, 40);
        assert!(enh.phobos_tiled_align_to_center);
        assert_eq!(enh.phobos_custom_palette(), Some("axes~~~.pal"));
        assert_eq!(
            enh.custom_palette(),
            None,
            "the raw Phobos CustomPalette read does not populate the Ares field"
        );
        assert_eq!(enh.phobos_translucency_cloaked.base(), Some(50));
        assert!(enh.phobos_translucency.has_values());
        assert_eq!(enh.phobos_translucency.keyframes().len(), 2);
        assert!(enh.phobos_translucency.interpolation_linear());
    }

    #[test]
    fn phobos_translucency_absolute_and_invalid_values_map_like_phobos() {
        let ini = IniFile::from_str(
            "[ABS]\nEnd=100\n\
             Translucency.Keyframe0.Absolute=25\nTranslucency.Keyframe0.Value=75\n\
             [BAD]\nEnd=100\n\
             Translucency.Keyframe0.Percentage=-1\nTranslucency.Keyframe0.Value=25\n\
             Translucency.Cloaked=10\n\
             [NONNUM]\nTranslucency.Cloaked=abc\n",
        );
        let reg = ArtRegistry::from_ini(&ini);
        let abs = reg.anim_runtime_config("ABS").expect("ABS");
        assert_eq!(abs.phobos_translucency.keyframes().len(), 1);
        assert_eq!(abs.phobos_translucency.keyframes()[0].percentage(), 0.25);
        assert_eq!(
            phobos_translucency_value(&abs.phobos_translucency, 0.26, 0),
            75,
            "a single non-zero keyframe resolves once past its percentage"
        );
        assert_eq!(
            phobos_translucency_value(&abs.phobos_translucency, 0.25, 0),
            0,
            "Phobos lower_bound then --it returns the empty default at the first keyframe"
        );
        let bad = reg.anim_runtime_config("BAD").expect("BAD");
        assert!(bad.phobos_translucency.keyframes().is_empty());
        // An integer outside 0/25/50/75 maps to None(0) but still counts as
        // parsed, so `Translucency.Cloaked` HasValues() stays true.
        assert_eq!(bad.phobos_translucency_cloaked.base(), Some(0));
        assert!(bad.phobos_translucency_cloaked.has_values());
        let nonnum = reg.anim_runtime_config("NONNUM").expect("NONNUM");
        assert!(!nonnum.phobos_translucency_cloaked.has_values());
    }

    #[test]
    fn phobos_translucency_interpolation_truncates_then_clamps() {
        let ini = IniFile::from_str(
            "[LOW]\nEnd=1000\n\
             Translucency.Keyframe0.Percentage=0\nTranslucency.Keyframe0.Value=0\n\
             Translucency.Keyframe1.Percentage=1\nTranslucency.Keyframe1.Value=75\n\
             Translucency.Interpolation=linear\n\
             [HIGH]\nEnd=1000\n\
             Translucency.Keyframe0.Percentage=0\nTranslucency.Keyframe0.Value=50\n\
             Translucency.Keyframe1.Percentage=1\nTranslucency.Keyframe1.Value=75\n\
             Translucency.Interpolation=linear\n",
        );
        let reg = ArtRegistry::from_ini(&ini);
        let low = reg.anim_runtime_config("LOW").expect("LOW");
        // 0.02 * 75 = 1.5; (int) truncates to 1, which clamps to 0.
        assert_eq!(phobos_anim_translucency_level(low, 20, false), 0);
        let high = reg.anim_runtime_config("HIGH").expect("HIGH");
        // 0.261 * 25 + 50 = 56.525; (int) truncates to 56, which clamps to 50.
        assert_eq!(phobos_anim_translucency_level(high, 261, false), 50);
        assert_eq!(phobos_anim_translucency_level(high, 1000, false), 75);
    }

    #[test]
    fn phobos_cloaked_translucency_overrides_only_when_attached_cloaked() {
        let ini = IniFile::from_str(
            "[C]\nEnd=100\nTranslucency=25\nTranslucency.Cloaked=75\n\
             [C0]\nEnd=100\nTranslucency=25\nTranslucency.Cloaked=0\n\
             [N]\nEnd=100\nTranslucency=25\n",
        );
        let reg = ArtRegistry::from_ini(&ini);
        let c = reg.anim_runtime_config("C").expect("C");
        assert_eq!(phobos_anim_translucency_level(c, 50, false), 25);
        assert_eq!(phobos_anim_translucency_level(c, 50, true), 75);
        // Explicit zero is a valid level None: Phobos falls through to the
        // instance ramp mapping (0 -> no flag), not the plain Translucency.
        let c0 = reg.anim_runtime_config("C0").expect("C0");
        assert_eq!(phobos_anim_translucency_level(c0, 50, true), 0);
        let n = reg.anim_runtime_config("N").expect("N");
        assert_eq!(phobos_anim_translucency_level(n, 50, true), 25);
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn muzzle_flash_positions_read_past_the_stock_ten_slots() {
        let ini = IniFile::from_str(
            "[TEST]\nMuzzleFlash9=9,9\nMuzzleFlash10=11,12\nMuzzleFlash63=63,64\n",
        );
        let art = ArtRegistry::from_ini(&ini);
        let positions = &art.get("TEST").expect("TEST art").muzzle_flash_positions;
        assert_eq!(positions[9], (9, 9));
        assert_eq!(positions[10], (11, 12));
        assert_eq!(positions[63], (63, 64));
    }

    /// The TechnoType ART keys the VXL shadow and light feature adds: absent
    /// keys keep their defaults, present ones replace them.
    #[test]
    fn phobos_shadow_and_turret_keys_read_with_their_defaults() {
        let plain = ArtRegistry::from_ini(&IniFile::from_str("[TEST]\nImage=TEST\n"));
        let entry = plain.get("TEST").expect("TEST art");
        assert_eq!(entry.phobos_turret_shadow, None);
        assert!(entry.phobos_shadow_indices.is_empty());
        assert_eq!(entry.phobos_shadow_index_frame, 0);
        assert!(entry.phobos_shadow_indices_frames.is_empty());
        assert_eq!(entry.phobos_shadow_size_characteristic_height, None);

        let tuned = ArtRegistry::from_ini(&IniFile::from_str(
            "[TEST]\nTurretShadow=yes\nShadowIndices=1,2\nShadowIndex.Frame=4\n\
             ShadowIndices.Frame=7,-1\nShadowSizeCharacteristicHeight=1200\n",
        ));
        let entry = tuned.get("TEST").expect("TEST art");
        assert_eq!(entry.phobos_turret_shadow, Some(true));
        assert_eq!(entry.phobos_shadow_indices, vec![1, 2]);
        assert_eq!(entry.phobos_shadow_index_frame, 4);
        assert_eq!(entry.phobos_shadow_indices_frames, vec![7, -1]);
        assert_eq!(entry.phobos_shadow_size_characteristic_height, Some(1200));
    }

    #[test]
    fn phobos_fire_and_water_anim_keys_read_with_their_defaults() {
        let art = ArtRegistry::from_ini(&IniFile::from_str("[FIRE]\nScorch=yes\n"));
        let scorch = art.anim_runtime_config("FIRE").expect("FIRE art");
        assert!(scorch.phobos_constrain_fire_anims_to_cell_spots);
        assert_eq!(scorch.phobos_fire_anim_disallowed_land_types, None);
        assert_eq!(
            scorch.phobos_fire_disallowed_land_types(),
            (1 << 2) | (1 << 3) | (1 << 6) | (1 << 8)
        );
        assert!(scorch.phobos_attach_fire_anims_to_parent());
        assert_eq!(scorch.phobos_small_fire_count(), 1);
        assert_eq!(scorch.phobos_large_fire_count(), 1);
        assert!(!scorch.phobos_explode_on_water);
        assert!(!scorch.phobos_warhead_detonate);
        assert!(scorch.phobos_wake_anim.is_empty());
        assert_eq!(scorch.phobos_splash_anims, None);
        assert!(!scorch.phobos_splash_anims_pick_random);
        assert!(scorch.phobos_extra_shadow);
        assert!(!scorch.phobos_fire_behavior_custom());
        let shadow_only = ArtRegistry::from_ini(&IniFile::from_str("[FILE]\nExtraShadow=no\n"));
        let shadow = shadow_only.anim_runtime_config("FILE").expect("FILE art");
        assert!(!shadow.phobos_extra_shadow);
        assert!(
            !shadow.phobos_fire_behavior_custom(),
            "ExtraShadow is presentation-only and does not enter the simulation hash fold"
        );

        let art = ArtRegistry::from_ini(&IniFile::from_str("[FLAME]\nFlamer=yes\n"));
        let flamer = art.anim_runtime_config("FLAME").expect("FLAME art");
        assert_eq!(flamer.phobos_fire_disallowed_land_types(), 0);
        assert!(!flamer.phobos_attach_fire_anims_to_parent());
        assert_eq!(flamer.phobos_small_fire_count(), 2);

        let art = ArtRegistry::from_ini(&IniFile::from_str(
            "[FIRE]\nScorch=yes\nConstrainFireAnimsToCellSpots=no\n\
             FireAnimDisallowedLandTypes=none\nAttachFireAnimsToParent=no\n\
             SmallFireCount=3\nSmallFireAnims=A,B\n\
             SmallFireChances=25%,0.5,bad,0.75\nSmallFireDistances=0.25,0.625\n\
             LargeFireCount=2\nLargeFireAnims=L\nLargeFireChances=0.5,1.0\n\
             LargeFireDistances=1.5\nExplodeOnWater=yes\nWarhead.Detonate=yes\n\
             WakeAnim=W1,W2\nSplashAnims=S1,S2\nSplashAnims.PickRandom=yes\n\
             ExtraShadow=no\n",
        ));
        let fire = art.anim_runtime_config("FIRE").expect("tuned FIRE art");
        assert!(!fire.phobos_constrain_fire_anims_to_cell_spots);
        assert_eq!(fire.phobos_fire_anim_disallowed_land_types, Some(0));
        assert_eq!(fire.phobos_attach_fire_anims_to_parent, Some(false));
        assert_eq!(fire.phobos_small_fire_count(), 3);
        assert_eq!(fire.phobos_small_fire_anims, ["A", "B"]);
        let chances: Vec<f64> = fire
            .phobos_small_fire_chances
            .iter()
            .map(|bits| f64::from_bits(bits.bits()))
            .collect();
        assert_eq!(chances, [0.25, 0.5, 0.75]);
        let distances: Vec<f64> = fire
            .phobos_small_fire_distances
            .iter()
            .map(|bits| f64::from_bits(bits.bits()))
            .collect();
        assert_eq!(distances, [0.25, 0.625]);
        assert_eq!(fire.phobos_large_fire_count, 2);
        assert_eq!(fire.phobos_large_fire_anims, ["L"]);
        assert!(fire.phobos_explode_on_water);
        assert!(fire.phobos_warhead_detonate);
        assert_eq!(fire.phobos_wake_anim, ["W1", "W2"]);
        assert_eq!(
            fire.phobos_splash_anims,
            Some(vec!["S1".into(), "S2".into()])
        );
        assert!(fire.phobos_splash_anims_pick_random);
        assert!(!fire.phobos_extra_shadow);
        assert!(fire.phobos_fire_behavior_custom());

        // `Nullable<LandTypeFlags>::Read<false, true>`: only `<default>` clears;
        // `none` is an explicit empty disallow set.
        let art = ArtRegistry::from_ini(&IniFile::from_str(
            "[FIRE]\nScorch=yes\nFireAnimDisallowedLandTypes=<default>\nSplashAnims=<default>\n",
        ));
        let fire = art.anim_runtime_config("FIRE").expect("default FIRE art");
        assert_eq!(fire.phobos_fire_anim_disallowed_land_types, None);
        assert_eq!(fire.phobos_splash_anims, None);
        let art = ArtRegistry::from_ini(&IniFile::from_str(
            "[FIRE]\nSplashAnims=<none>\nSmallFireCount=none\n",
        ));
        let fire = art.anim_runtime_config("FIRE").expect("none FIRE art");
        assert_eq!(fire.phobos_splash_anims, Some(Vec::new()));
        assert_eq!(fire.phobos_small_fire_count, None);
    }

    #[test]
    fn phobos_anim_keys_only_affect_play_when_phobos_plays() {
        let ini = IniFile::from_str(
            "[SHARED]\nDamage=0\nWeapon=WZAP\nDamage.Delay=2\n\
             [ONLY]\nDamage=0\nLayer.UseObjectLayer=yes\nAttachedAnimPosition=ground\n\
             Damage.DealtByInvoker=yes\nDamage.ApplyOncePerLoop=yes\n\
             Damage.ApplyFirepowerMult=yes\n",
        );
        let mut art = ArtRegistry::from_ini(&ini);
        assert!(art.anim_presentation_only("SHARED"));
        assert!(art.anim_presentation_only("ONLY"));
        art.set_play_switches(true, false);
        assert!(!art.anim_presentation_only("SHARED"));
        assert!(!art.anim_presentation_only("ONLY"));
        art.set_play_switches(false, true);
        assert!(
            !art.anim_presentation_only("SHARED"),
            "Kratos's existing read of Weapon= stays play-affecting while Kratos plays"
        );
        art.set_play_switches(false, false);
        assert!(art.anim_presentation_only("SHARED"));
        assert!(art.anim_presentation_only("ONLY"));

        // The same shared keys retain Ares's existing play classification once
        // the processed AnimType publishes its Ares `Weapon=`.
        let mut ares_art =
            ArtRegistry::from_ini(&IniFile::from_str("[ARES_ANIM]\nDamage=0\nWeapon=WZAP\n"));
        ares_art
            .anim_runtime_configs
            .get_mut("ARES_ANIM")
            .unwrap()
            .ares_weapon = Some("WZAP".to_owned());
        ares_art.refresh_anim_types_affecting_play();
        assert!(
            !ares_art.anim_presentation_only("ARES_ANIM"),
            "Ares reads Weapon= on its own path even with Phobos and Kratos off"
        );
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod deezire_compat_art_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn deezire_compat_building_anim_and_presentation_keys_parse() {
        let ini = IniFile::from_str(
            "[ARTBUILD]\n\
             ActiveAnim=ACT1\nActiveAnimTwo=ACT2\nActiveAnimTwoX=-16\nActiveAnimTwoY=-12\n\
             ActiveAnimTwoYSort=543\nActiveAnimTwoZAdjust=5\n\
             SuperAnimFour=SUP4\nSuperAnimFourX=0\nSuperAnimFourY=-100\n\
             SuperAnimFourYSort=724\n\
             PreProductionAnim=NAREFNOR\nPreProductionAnimZAdjust=-50\n\
             PreProductionAnimYSort=724\nPreProductionAnimDamaged=NAREFNOR\n\
             PreProductionAnimDamagedZAdjust=-50\n\
             ProductionAnim=PRODA\nProductionAnimZDamagedAdjust=-5\n\
             UseTurretShadow=yes\nWeapon1TurretLocked=yes\n\
             [STOCKART]\nActiveAnim=ACT1\n\
             [ANIMLIGHT]\nUseNormalLight=yes\n\
             [ANIMTYPO]\nUseNormaLight=yes\n\
             [ANIMDEFAULT]\nStart=0\n",
        );
        let registry = ArtRegistry::from_ini(&ini);
        let art = registry.get("ARTBUILD").expect("ARTBUILD reads");
        assert!(art.use_turret_shadow);
        assert!(art.weapon1_turret_locked);

        let slot = |slot: u8| {
            art.building_anims
                .iter()
                .find(|anim| anim.native_slot == slot)
                .unwrap_or_else(|| panic!("slot {slot} reads"))
        };
        assert_eq!(
            (slot(4).x, slot(4).y, slot(4).y_sort, slot(4).z_adjust),
            (-16, -12, 543, 5)
        );
        assert_eq!((slot(17).x, slot(17).y, slot(17).y_sort), (0, -100, 724));
        assert_eq!(slot(7).z_adjust, -50);
        assert_eq!(slot(7).y_sort, 724);
        assert_eq!(slot(7).damaged_z_adjust, Some(-50));
        assert_eq!(slot(8).z_damaged_adjust, Some(-5));

        let stock = registry.get("STOCKART").expect("STOCKART reads");
        assert!(!stock.use_turret_shadow);
        assert!(!stock.weapon1_turret_locked);
        assert_eq!(stock.building_anims[0].damaged_z_adjust, None);
        assert_eq!(stock.building_anims[0].z_damaged_adjust, None);

        let use_normal = |name: &str| {
            registry
                .anim_runtime_config(name)
                .expect("anim runtime config reads")
                .use_normal_light
        };
        assert!(use_normal("ANIMLIGHT"));
        assert!(use_normal("ANIMTYPO"), "DeeZire UseNormaLight spelling");
        assert!(!use_normal("ANIMDEFAULT"));
    }

    #[test]
    fn deezire_compat_damaged_offsets_keep_the_simulation_rules_digest() {
        use crate::rules::ruleset::RuleSet;

        let digest = |art_keys: &str| {
            let ini = IniFile::from_str("[BuildingTypes]\n0=DEPOT\n[DEPOT]\nStrength=400\n");
            let art = IniFile::from_str(&format!(
                "[DEPOT]\nActiveAnim=WORK\n{art_keys}\n[WORK]\nRate=10\n"
            ));
            let mut rules = RuleSet::from_ini(&ini).unwrap();
            rules.install_art_fixture(ArtRegistry::from_ini(&art));
            rules.simulation_config_hash()
        };
        let plain = digest("");
        assert_eq!(plain, digest("ActiveAnimDamagedZAdjust=-12"));
        assert_eq!(plain, digest("ActiveAnimZDamagedAdjust=-5"));
        // Positive control: this occupied slot still contributes its normal offset.
        assert_ne!(plain, digest("ActiveAnimZAdjust=-12"));
    }

    #[test]
    fn deezire_compat_sequence_sounds_and_occupancy_limits_parse() {
        use crate::rules::infantry_sequence::InfantrySequenceBank;
        use crate::rules::sound_ini::SoundRegistry;

        let sounds = SoundRegistry::from_ini(&IniFile::from_str(
            "[SoundList]\n0=OreTruckHarvest\n1=RocketeerCrash\n",
        ));
        let art = IniFile::from_str(
            "[UNIT]\nSequence=SlaveSequence\n\
             [SlaveSequence]\nShovel=116,6,6\nShovelSounds= 2 OreTruckHarvest\n\
             AirDeathFinish=87,15,0\nAirDeathFinishSounds= 1 RocketeerCrash\n\
             [OCC]\nAddOccupy1=1,1\nAddOccupy8=8,8\nAddOccupy9=9,9\n\
             RemoveOccupy8=2,2\nRemoveOccupy9=3,3\n",
        );
        let mut bank = InfantrySequenceBank::default();
        bank.read_pass(&art, "UNIT", &sounds);
        let bound = bank.bound_sounds(&sounds);
        assert!(
            bound.iter().any(|sound| sound.action == 38
                && sound.frame == 2
                && sound.sound_id == "OreTruckHarvest"),
            "ShovelSounds binds to the Shovel action: {bound:?}"
        );
        assert!(
            bound.iter().any(|sound| sound.action == 36
                && sound.frame == 1
                && sound.sound_id == "RocketeerCrash"),
            "AirDeathFinishSounds binds to the AirDeathFinish action: {bound:?}"
        );

        let registry = ArtRegistry::from_ini(&art);
        let occ = registry.get("OCC").expect("OCC reads");
        assert_eq!(occ.add_occupy[0], Some((1, 1)));
        assert_eq!(occ.add_occupy[7], Some((8, 8)));
        assert_eq!(occ.remove_occupy[7], Some((2, 2)));
        assert_eq!(
            occ.add_occupy.len(),
            crate::rules::object_type::HIDDEN_OCCUPY_SLOT_COUNT,
            "AddOccupy9+ stays beyond the native 8-slot width"
        );
    }
}
