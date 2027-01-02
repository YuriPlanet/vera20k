//! Overlay sprite atlas — loads overlay/terrain SHP sprites into a packed GPU texture.
//!
//! At map load time, all overlay entries (from [OverlayPack]) and terrain objects
//! (from [Terrain]) are collected. Each unique (name, frame) combination has its
//! SHP frame rendered to RGBA and shelf-packed into a single GPU texture atlas.
//!
//! Follows the same pattern as sprite_atlas.rs and unit_atlas.rs.
//!
//! ## Dependency rules
//! - Part of render/ — depends on assets/ (SHP/Palette), render/batch (GPU upload).
//! - Reads overlay data from map/ (OverlayEntry, TerrainObject).

use crate::util::lookup_hash::LookupMap;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::OnceLock;

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::map::overlay::{OverlayEntry, TerrainObject};
use crate::render::atlas_growth;
#[cfg(all(test, tests_render_a_r))]
use crate::render::atlas_mips::MAX_MIP_LEVELS;
use crate::render::atlas_mips::{self, SlotMipScratch, SlotMipSource, SlotMipTarget, SrgbTables};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::gpu::GpuContext;
use crate::render::hd_terrain::SpriteSource;
use crate::render::overlay_assets::resolve_overlay_name_for_render;
use crate::rules::art_data::{self, ArtRegistry};
use crate::rules::crate_rules::CrateRules;
use crate::rules::effect_asset_catalog::load_overlay_shape;
use crate::rules::house_colors::{HouseColorIndex, NO_REMAP};
use crate::rules::overlay_types::{
    NO_OVERLAY_ID, OverlayId, OverlayTypeFlags, OverlayTypeRegistry, is_bridge_overlay_index,
    is_high_bridge_index, native_mark_overlay_data,
};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_object_type::TerrainObjectType;
use crate::rules::tiberium_type::TiberiumTypeRegistry;

#[path = "overlay_zshape.rs"]
mod zshape;
pub use zshape::OverlayShapeRequest;
use zshape::OverlayZShapes;

/// Connectivity frames per wall damage stage.
///
/// A wall cell's render frame is the raw overlay-data byte
/// `damage_level << 4 | connectivity_bitmask`, so every damage stage owns its
/// own block of 16 neighbour-connection frames.
const WALL_CONNECTIVITY_FRAMES: u32 = 16;

/// Upper bound on any preloaded overlay frame range.
///
/// The cell's overlay-data byte is a `u8`, so no frame above 255 is
/// addressable no matter how many damage stages art.ini declares.
const MAX_OVERLAY_FRAME_COUNT: u32 = 256;

/// Body frame drawn for `Crate=yes` overlays.
///
/// The native overlay-body draw takes a dedicated crate branch that forces the
/// frame to 0 instead of reading the cell's overlay-data byte.
pub const CRATE_BODY_FRAME: u8 = 0;

/// Count of body frames a wall overlay type can request at runtime.
///
/// Retained `DamageLevels=` spans16 connectivity frames per stage. Keep the
/// initial connectivity block even for a nonpositive declaration: an accepted
/// hit removes that wall, but its initial cells still draw before the hit.
fn wall_body_frame_count(damage_levels: i32) -> u32 {
    (damage_levels.max(1) as u32)
        .saturating_mul(WALL_CONNECTIVITY_FRAMES)
        .min(MAX_OVERLAY_FRAME_COUNT)
}

/// SHP frame an overlay cell draws, or `None` when the cell draws nothing.
///
/// The cell's overlay-data byte IS the shape frame. Overlay draw:
/// `CellClass__DrawOverlay_Body @ 0x0047F6A0` reads `Cell+0x11E` and hands it to
/// the shape blitter unchanged on every non-Tiberium branch — no clamp, no
/// search for a populated frame. Nothing upstream normalises that byte either:
/// map load `ReadMapOverlayPacks @ 0x005FD2E0` pass 2 writes the decoded
/// `[OverlayDataPack]` value straight into `Cell+0x11E` for every in-bounds
/// cell, after pass 1's overlay construction. A zero-size frame therefore blits
/// nothing, and that silence is load-bearing:
/// low-bridge SHPs carry art only in frame 1, and a low bridge's flanking cells
/// (overlay data 0 and 2) are authored to draw nothing while the middle cell's
/// single wide sprite covers the row. Substituting the nearest populated frame
/// here painted a full deck onto all three columns.
///
/// Original CellClass::DrawOverlay_Body47F96A..47F9AA forwards the same byte
/// even beyond the first half. SHPStruct::GetFrameBounds69E7E9..69E820 checks
/// the whole frame count; a missing or zero-size frame never substitutes0.
fn resolve_body_frame(requested: u8, frame_sizes: &[(u16, u16)]) -> Option<usize> {
    let requested_idx: usize = requested as usize;
    let (width, height) = frame_sizes.get(requested_idx).copied()?;
    (width > 0 && height > 0).then_some(requested_idx)
}

/// Namespace prefix for smudge atlas keys.
///
/// Smudges share the OverlayAtlas (single texture, single bind group) but are
/// keyed under this prefix so a SmudgeType named `CRATER01` cannot collide
/// with an overlay named `CRATER01` (modded content is the realistic
/// concern). All smudge insertions and lookups MUST go through `smudge_key()`
/// so the prefix can never drift between sides.
pub const SMUDGE_KEY_PREFIX: &str = "__smudge::";

const TIBERIUM_IMAGE_PREFIX: &str = "__tiberium::";

const WALL_REMAP_PREFIX: &str = "__wall_remap::";

const TERRAIN_SHADOW_PREFIX: &str = "__terrain_shadow::";

/// Palette index range reserved for house-colour remapping (`16..32`).
const WALL_HOUSE_REMAP_START: u8 = 16;
const WALL_HOUSE_REMAP_END: u8 = 32;

/// Atlas key for a wall overlay frame baked with a specific house-colour ramp.
///
/// Wall types whose frames contain house-colour pixels (`16..32`) bake one
/// remapped variant per match house colour alongside the unremapped base frame.
pub fn wall_remapped_key(name: &str, frame: i32, color: HouseColorIndex) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("{WALL_REMAP_PREFIX}{}::{name}", color.0),
        frame,
    }
}

/// Whether a decoded SHP frame contains any pixel in the house-colour remap
/// range (`16..32`). Wall types without remap pixels need only one unremapped
/// atlas entry.
fn frame_uses_house_remap(pixels: &[u8]) -> bool {
    pixels
        .iter()
        .any(|&idx| (WALL_HOUSE_REMAP_START..WALL_HOUSE_REMAP_END).contains(&idx))
}

/// DrawOverlay47F860..47F963 selects the SHP by Tiberium Image, but keeps
/// the resource Convert (87F6B8) and the live resource draw offset. A selected
/// sprite such as TRACKS01 may also be drawn ordinarily with another palette.
pub fn tiberium_image_key(name: &str, frame: i32) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("{TIBERIUM_IMAGE_PREFIX}{name}"),
        frame,
    }
}

fn overlay_body_key(name: String, frame: i32, tiberium: bool) -> OverlaySpriteKey {
    if tiberium {
        tiberium_image_key(&name, frame)
    } else {
        OverlaySpriteKey { name, frame }
    }
}

/// Source identity for Terrain DrawIt's body frame, apart from overlay keys:
/// a TerrainType draws its own image even when an OverlayType shares its name.
pub fn terrain_body_key(name: &str, frame: i32) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("__terrain::{}", name.to_uppercase()),
        frame,
    }
}

/// Separate source identity for Terrain DrawIt's paired second-half stencil.
pub fn terrain_shadow_key(name: &str, frame: i32) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("{TERRAIN_SHADOW_PREFIX}{}", name.to_uppercase()),
        frame,
    }
}

/// Separate source identity for a destroyed building's rubble frame, keyed by
/// the SHP file its type's image resolved to
/// ([`crate::rules::building_rubble::RubbleArt`]).
pub fn rubble_key(shp: &str, frame: u16) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: rubble_image_name(shp),
        frame: i32::from(frame as u8),
    }
}

/// Shared image namespace for rubble body and Cell shadow atlases.
pub fn rubble_image_name(shp: &str) -> String {
    format!("__rubble::{}", shp.to_uppercase())
}

/// Build the canonical OverlayAtlas key for a smudge SHP.
///
/// Frame is always 0 — the per-cell draw of every multi-cell smudge footprint
/// uses frame 0; the cell offset within W×H is a screen-position shift, not a
/// frame index.
pub fn smudge_key(name: &str) -> OverlaySpriteKey {
    OverlaySpriteKey {
        name: format!("{}{}", SMUDGE_KEY_PREFIX, name.to_uppercase()),
        frame: 0,
    }
}

/// Cache key: unique combination of overlay name and frame index.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OverlaySpriteKey {
    /// Overlay or terrain object name (e.g., "GEM01", "INTREE01").
    pub name: String,
    /// Terrain DrawIt71C208 retains the signed Stage dword. Ordinary overlay
    /// callers still supply their unchanged raw data byte (47F6A0).
    pub frame: i32,
}

/// Atlas keys reachable when a map-pack low bridge mutates its live overlay
/// identity. The data byte is preserved by every damage/repair writer, so only
/// data values actually seeded by low-bridge cells (plus frame zero)
/// are reachable; every registered low-bridge identity can be selected later.
fn runtime_low_bridge_sprite_keys(
    overlays: &[OverlayEntry],
    overlay_registry: &OverlayTypeRegistry,
) -> HashSet<OverlaySpriteKey> {
    let mut frames: HashSet<u8> = overlays
        .iter()
        .filter(|entry| {
            is_bridge_overlay_index(entry.overlay_id) && !is_high_bridge_index(entry.overlay_id)
        })
        .map(|entry| entry.frame)
        .collect();
    if frames.is_empty() {
        return HashSet::new();
    }
    frames.insert(0);

    let mut keys = HashSet::new();
    // Every hardcoded bridge index lies in the retail byte range.
    for overlay_id in 0..=OverlayId::from(u8::MAX) {
        if !is_bridge_overlay_index(overlay_id) || is_high_bridge_index(overlay_id) {
            continue;
        }
        let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id) else {
            continue;
        };
        for &frame in &frames {
            keys.insert(overlay_body_key(
                name.clone(),
                i32::from(frame),
                overlay_registry
                    .flags(overlay_id)
                    .is_some_and(|flags| flags.tiberium),
            ));
        }
    }
    keys
}

/// Atlas keys reachable through the native flat/sloped resource selector.
///
/// Active YR `CellClass__DrawOverlay_Body @ 0x0047F6A0` may draw any of the
/// TiberiumClass's retained primary and extra images while
/// retaining the Cell data byte. Preload the same range owner the display
/// selector uses, including images absent from the current map pack.
/// PlaceTiberium487266..48728C can also create any of its twelve flat slots
/// as a live unflagged overlay, whose later draw takes the ordinary palette.
fn runtime_tiberium_sprite_keys(
    overlay_registry: &OverlayTypeRegistry,
    tiberium_types: &TiberiumTypeRegistry,
) -> HashSet<OverlaySpriteKey> {
    let mut keys = HashSet::new();
    for ty in tiberium_types.types() {
        let variant_ids = overlay_registry.tiberium_display_variant_ids(ty);
        for (variant, overlay_id) in variant_ids.enumerate() {
            let Ok(overlay_id) = OverlayId::try_from(overlay_id) else {
                continue;
            };
            let Some(name) = overlay_registry.name(overlay_id).map(str::to_owned) else {
                continue;
            };
            let ordinary_placement = variant < 12
                && overlay_registry
                    .flags(overlay_id)
                    .is_some_and(|flags| !flags.tiberium);
            for frame in 0..ty.image().density_levels() {
                keys.insert(tiberium_image_key(&name, frame));
                if ordinary_placement {
                    keys.insert(OverlaySpriteKey {
                        name: name.clone(),
                        frame,
                    });
                }
            }
        }
    }
    keys
}

/// Sprite keys reachable when scenario-start placement selects one of the
/// three resolved `[CrateRules]` identities. The selected type need not itself
/// declare `Crate=yes`: native allocates the name first, then Mark uses that
/// type's ordinary data rule and the draw path follows its actual flags.
fn runtime_crate_sprite_keys(
    overlay_registry: &OverlayTypeRegistry,
    crate_rules: &CrateRules,
) -> HashSet<OverlaySpriteKey> {
    let selected_ids: HashSet<OverlayId> = [
        crate_rules.wood_crate_img.as_deref(),
        crate_rules.crate_img.as_deref(),
        crate_rules.water_crate_img.as_deref(),
    ]
    .into_iter()
    .flatten()
    .filter_map(|name| overlay_registry.id_for_name(name))
    .collect();
    let mut keys = HashSet::new();
    for overlay_id in 0..overlay_registry.len().min(usize::from(NO_OVERLAY_ID)) {
        let overlay_id = overlay_id as OverlayId;
        let Some(flags) = overlay_registry.flags(overlay_id) else {
            continue;
        };
        if flags.crate_type
            && crate::map::bridge_facts::high_bridge_stamp_for_overlay(overlay_id).is_none()
            && let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id)
        {
            keys.insert(overlay_body_key(
                name,
                i32::from(CRATE_BODY_FRAME),
                flags.tiberium,
            ));
        }
    }

    for selected_id in selected_ids {
        let Some(flags) = overlay_registry.flags(selected_id) else {
            continue;
        };
        // High-bridge bodies and their shadow halves are drawn exclusively by
        // BridgeAtlas. Rooting 256 ordinary OverlayAtlas frames here cannot
        // make that production draw path reachable.
        if crate::map::bridge_facts::high_bridge_stamp_for_overlay(selected_id).is_some() {
            continue;
        }
        let mut reachable: Vec<(OverlayId, std::ops::RangeInclusive<u8>)> = Vec::new();
        match selected_id {
            // Active-YR low endpoint Mark replaces the trigger with one fixed
            // identity and may fill four body variants, all with states 0/1/2.
            0x7A => {
                reachable.push((0x5C, 0..=2));
                for id in 0x4A..=0x4D {
                    reachable.push((id, 0..=2));
                }
            }
            0x7B => {
                reachable.push((0x5E, 0..=2));
                for id in 0x4A..=0x4D {
                    reachable.push((id, 0..=2));
                }
            }
            0x7C => {
                reachable.push((0x60, 0..=2));
                for id in 0x53..=0x56 {
                    reachable.push((id, 0..=2));
                }
            }
            0x7D => {
                reachable.push((0x62, 0..=2));
                for id in 0x53..=0x56 {
                    reachable.push((id, 0..=2));
                }
            }
            0xE9 => {
                reachable.push((0xDF, 0..=2));
                for id in 0xCD..=0xD0 {
                    reachable.push((id, 0..=2));
                }
            }
            0xEA => {
                reachable.push((0xE1, 0..=2));
                for id in 0xCD..=0xD0 {
                    reachable.push((id, 0..=2));
                }
            }
            0xEB => {
                reachable.push((0xE3, 0..=2));
                for id in 0xD6..=0xD9 {
                    reachable.push((id, 0..=2));
                }
            }
            0xEC => {
                reachable.push((0xE5, 0..=2));
                for id in 0xD6..=0xD9 {
                    reachable.push((id, 0..=2));
                }
            }
            _ if flags.wall => {
                // The general wall preload below owns the complete frame set.
            }
            _ if flags.crate_type => {
                // Crate=yes stores 0xFF but the draw path selects the crate
                // body frame; the general crate preload above owns that key.
            }
            _ if flags.land == crate::rules::terrain_rules::LandType::Railroad => {
                reachable.push((selected_id, 0..=0));
            }
            // Mark's Land-5 arm (`0x005FD0D9`) germinates a resource type's
            // density from its neighbours (`0x004818E0`).
            _ if flags.land == crate::rules::terrain_rules::LandType::Tiberium
                && flags.tiberium =>
            {
                reachable.push((selected_id, 0..=11));
            }
            _ => {
                reachable.push((
                    selected_id,
                    native_mark_overlay_data(flags)..=native_mark_overlay_data(flags),
                ));
            }
        }
        for (overlay_id, frames) in reachable {
            let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id) else {
                continue;
            };
            for frame in frames {
                keys.insert(overlay_body_key(
                    name.clone(),
                    i32::from(frame),
                    overlay_registry
                        .flags(overlay_id)
                        .is_some_and(|flags| flags.tiberium),
                ));
            }
        }
    }
    keys
}

/// UV and offset data for one overlay sprite within the atlas.
#[derive(Debug, Clone, Copy)]
pub struct OverlaySpriteEntry {
    /// Top-left UV coordinate in the atlas (0.0..1.0).
    pub uv_origin: [f32; 2],
    /// UV width and height (0.0..1.0).
    pub uv_size: [f32; 2],
    /// Sprite dimensions in pixels.
    pub pixel_size: [f32; 2],
    /// X offset from the cell center to the sprite's top-left corner.
    pub offset_x: f32,
    /// Y offset from the cell center to the sprite's top-left corner.
    pub offset_y: f32,
    /// Ordinary overlay crop/centering to CC_Draw_Shape's point. Bridge and
    /// terrain proxies do not consume optional overlay shape metadata.
    pub draw_point_offset: [i32; 2],
    /// Only the extended ordinary SHP walker consumes optional depth bytes.
    pub extended: bool,
    /// Atlas texture page (`0` = primary 1x/2x atlas, `1` = compact 4x HD page).
    pub page: u8,
}

/// A GPU texture atlas containing pre-rendered overlay sprites.
pub struct OverlayAtlas {
    /// The packed GPU texture.
    pub texture: BatchTexture,
    /// Number of mip levels built in the overlay atlas (`1..=MAX_MIP_LEVELS`).
    mip_levels: u32,
    /// Lookup: (name, frame) → UV rectangle + offset data. Every drawn
    /// overlay, terrain object and smudge looks its sprite up here.
    entries: LookupMap<OverlaySpriteKey, OverlaySpriteEntry>,
    /// Union of every entry's rectangle, fixed with `entries` at construction.
    art_extent: crate::render::cell_window::ArtExtent,
    zshapes: Option<OverlayZShapes>,
    /// VERA's HD art ground (`render::hd_terrain::RgbaTwin`), when this
    /// start has a pack with tiles.
    hd: Option<crate::render::hd_terrain::RgbaTwin>,
    /// VERA's compact 4x HD page (`OverlayHd4x`) for objects whose pack file
    /// in `objects/` is 4x native size. Lazily scanned & allocated only when
    /// HD Art is turned ON.
    hd4x: Option<crate::render::hd_terrain::OverlayHd4x<OverlaySpriteKey, OverlaySpriteEntry>>,
}

impl OverlayAtlas {
    /// VERA-only, experimental (`docs/en/zoom-one-pass.md`): whether the
    /// overlay, smudge and terrain object draws read the atlas's HD twin this
    /// frame (`on`: the camera is at 100% or zoomed in with HD art on,
    /// `render::hd_art::bind_hd_twins`). The page's `texture.bind_group` then
    /// is the twin's RGBA HD binding (`BatchRenderer::create_picture_hd_binding`
    /// with this page's index plane), which `sprite_source.wgsl` samples as
    /// it samples a picture page.
    pub fn bind_hd_twin(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        on: bool,
        far: bool,
    ) {
        let mut draws_4x = false;
        if let Some(twin) = self.hd.as_mut() {
            let (draws, own_cover) = (twin.draws(on, far), twin.own_cover());
            draws_4x = draws;
            let indices = &self.texture.source_indices;
            let bound = twin.bind(device, queue, &mut self.texture.bind_group, draws, |hd| {
                batch.create_twin_binding(device, hd, indices, own_cover)
            });
            self.texture.own_cover = bound && own_cover;
        }
        if let Some(hd4x) = self.hd4x.as_mut() {
            hd4x.bind(
                device,
                queue,
                batch,
                draws_4x,
                |base, origin, size, page_size| {
                    let aw = page_size[0] as f32;
                    let ah = page_size[1] as f32;
                    OverlaySpriteEntry {
                        uv_origin: [origin[0] as f32 / aw, origin[1] as f32 / ah],
                        uv_size: [size[0] as f32 / aw, size[1] as f32 / ah],
                        page: 1,
                        ..*base
                    }
                },
            );
        }
    }

    /// Texture page `page` (`0` = primary 1x/2x atlas, `1` = compact 4x HD page).
    pub fn page(&self, page: u8) -> Option<&BatchTexture> {
        match page {
            0 => Some(&self.texture),
            1 => self.hd4x.as_ref().and_then(|hd| hd.texture()),
            _ => None,
        }
    }

    /// VERA-only, experimental: a number that changes whenever the HD
    /// twin's art changes under the page's `texture.bind_group`
    /// (`RgbaTwin::generation`) or the 4x overlay page activates/toggles.
    pub fn hd_generation(&self) -> u64 {
        let g2 = self
            .hd
            .as_ref()
            .map_or(0, crate::render::hd_terrain::RgbaTwin::generation);
        let g4 = self.hd4x.as_ref().map_or(0, |hd| hd.generation());
        g2.wrapping_add(g4.wrapping_mul(0x9e37_79b9_7f4a_7c15))
    }

    pub fn apply_zshape(
        &self,
        request: OverlayShapeRequest,
        sprite: &OverlaySpriteEntry,
        camera: [f32; 2],
        viewport: [f32; 2],
        instance: &mut crate::render::batch::SpriteInstance,
    ) -> bool {
        self.zshapes.as_ref().is_none_or(|shapes| {
            shapes.apply(
                request,
                sprite.draw_point_offset,
                sprite.extended,
                camera,
                viewport,
                instance,
            )
        })
    }

    pub fn zshape_bind_group(&self) -> Option<&wgpu::BindGroup> {
        self.zshapes.as_ref().map(|shapes| &shapes.bind_group)
    }
    /// Look up the atlas entry for a given (name, frame) pair.
    pub fn get(&self, key: &OverlaySpriteKey) -> Option<&OverlaySpriteEntry> {
        if let Some(entry) = self.hd4x.as_ref().and_then(|hd4x| hd4x.entry(key)) {
            return Some(entry);
        }
        self.entries.get(key)
    }

    /// Number of mip levels resident in the overlay atlas (`1..=MAX_MIP_LEVELS`).
    pub fn mip_level_count(&self) -> u32 {
        self.mip_levels
    }

    /// The union of every sprite's rectangle; bounds the cells whose art can
    /// reach a view (`render::cell_window`).
    pub fn art_extent(&self) -> crate::render::cell_window::ArtExtent {
        self.art_extent
    }

    /// Terrain body frame `frame` and its second-half stencil from one SHP.
    /// Either is `None` when its frame is missing or empty and draws nothing.
    pub fn terrain_pieces(
        &self,
        name: &str,
        frame: i32,
    ) -> (Option<&OverlaySpriteEntry>, Option<&OverlaySpriteEntry>) {
        (
            self.get(&terrain_body_key(name, frame)),
            self.get(&terrain_shadow_key(name, frame)),
        )
    }

    /// Number of unique sprites in the atlas.
    pub fn sprite_count(&self) -> usize {
        self.entries.len()
    }
}

/// Intermediate rendered sprite before atlas packing.
struct RenderedOverlay {
    key: OverlaySpriteKey,
    rgba: Vec<u8>,
    source_indices: Vec<u8>,
    width: u32,
    height: u32,
    offset_x: f32,
    offset_y: f32,
    draw_point_offset: [i32; 2],
    extended: bool,
    /// Where it was decoded from; None for a declared picture. Only the HD
    /// art dump's manifest reads it.
    source: Option<SpriteSource>,
}

/// A palette and its file's name, which a sprite drawn in it records for the
/// HD art dump's manifest ([`SpriteSource`]).
#[derive(Clone, Copy)]
struct NamedPalette<'a> {
    colors: &'a Palette,
    name: &'a str,
}

/// Phobos TerrainType ART `Palette=`: a base name without `.pal` or the
/// three-letter theater suffix, which `ColorScheme::GeneratePalette` appends
/// (`Ext/TerrainType/Body.cpp`, `PaletteFile.Read(..., "Palette")`). A terrain
/// section that declares the key is its own switch, as with the other Phobos
/// ART keys; stock ART has none, so retail data keeps the theater palette. A
/// missing or unreadable file keeps the stock palette too.
fn terrain_custom_palette(
    terrain_type: &TerrainObjectType,
    art: &ArtRegistry,
    asset_manager: &AssetManager,
    theater_ext: &str,
) -> Option<(String, Palette)> {
    let name = art.techno_palette(terrain_type.image_file())?;
    let filename = format!("{name}{theater_ext}.pal");
    let bytes = asset_manager.get_ref(&filename)?;
    let palette = Palette::from_bytes(bytes).ok()?;
    Some((filename, palette))
}

/// Build an overlay sprite atlas from map overlay/terrain data.
///
/// Loads SHP sprites for each unique overlay type and packs into a GPU texture.
/// Returns None if no overlays can be rendered.
// The browser build hands the overlay atlas's rubble shadows over in a crate type.
#[cfg_attr(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    allow(private_interfaces)
)]
pub fn build_overlay_atlas(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    overlays: &[OverlayEntry],
    terrain_objects: &[TerrainObject],
    extra_terrain_types: &[String],
    asset_manager: &AssetManager,
    theater_palette: &Palette,
    unit_palette: &Palette,
    tiberium_palette: &Palette,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    rules: &RuleSet,
    smudge_types: Option<&crate::rules::smudge_type::SmudgeTypeRegistry>,
    rubble_arts: &[crate::rules::building_rubble::RubbleArt],
    wall_house_colors: &[HouseColorIndex],
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    rubble_shadows: &mut Vec<Option<crate::render::picture_atlas::StoredPictureFrame>>,
) -> Option<OverlayAtlas> {
    build_overlay_atlas_on_device(
        gpu.device(),
        gpu.queue(),
        batch,
        overlays,
        terrain_objects,
        extra_terrain_types,
        asset_manager,
        theater_palette,
        unit_palette,
        tiberium_palette,
        theater_ext,
        theater_name,
        overlay_registry,
        rules,
        smudge_types,
        rubble_arts,
        wall_house_colors,
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        rubble_shadows,
    )
}

/// Device-only entry to the same retail atlas owner; no surface is needed to
/// resolve and upload overlay art for a bounded offscreen production witness.
pub fn build_overlay_atlas_on_device(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    overlays: &[OverlayEntry],
    terrain_objects: &[TerrainObject],
    extra_terrain_types: &[String],
    asset_manager: &AssetManager,
    theater_palette: &Palette,
    unit_palette: &Palette,
    tiberium_palette: &Palette,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    rules: &RuleSet,
    smudge_types: Option<&crate::rules::smudge_type::SmudgeTypeRegistry>,
    rubble_arts: &[crate::rules::building_rubble::RubbleArt],
    wall_house_colors: &[HouseColorIndex],
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    rubble_shadows: &mut Vec<Option<crate::render::picture_atlas::StoredPictureFrame>>,
) -> Option<OverlayAtlas> {
    let [iso_name, unit_name, ore_name] =
        crate::map::theater::theater_palette_names(theater_name).unwrap_or(["?"; 3]);
    let theater_palette = NamedPalette {
        colors: theater_palette,
        name: iso_name,
    };
    let unit_palette = NamedPalette {
        colors: unit_palette,
        name: unit_name,
    };
    let tiberium_palette = NamedPalette {
        colors: tiberium_palette,
        name: ore_name,
    };
    let tiberium_types = &rules.tiberium_types;
    let crate_rules = &rules.crate_rules;
    // Collect unique (name, frame) pairs from overlays.
    let mut needed: HashSet<OverlaySpriteKey> = HashSet::new();

    for entry in overlays {
        if let Some(mapped_name) =
            resolve_overlay_name_for_render(overlay_registry, entry.overlay_id)
        {
            let tiberium = overlay_registry
                .flags(entry.overlay_id)
                .is_some_and(|flags| flags.tiberium);
            needed.insert(overlay_body_key(
                mapped_name.clone(),
                i32::from(entry.frame),
                tiberium,
            ));
            // Retain frame0 alongside the authored byte; lookups stay exact.
            needed.insert(overlay_body_key(mapped_name, 0, tiberium));
        }
    }

    let low_bridge_keys = runtime_low_bridge_sprite_keys(overlays, overlay_registry);
    if !low_bridge_keys.is_empty() {
        log::info!(
            "Pre-loading {} live low-bridge overlay variant(s)",
            low_bridge_keys.len()
        );
        needed.extend(low_bridge_keys);
    }

    let tiberium_keys = runtime_tiberium_sprite_keys(overlay_registry, tiberium_types);
    if !tiberium_keys.is_empty() {
        log::info!(
            "Pre-loading {} tiberium display frame(s)",
            tiberium_keys.len()
        );
        needed.extend(tiberium_keys);
    }

    // Overlay types the sim can create or mutate after this atlas is built are
    // not discoverable from the map's [OverlayPack], so preload every frame
    // they can reach:
    //
    // - Walls: player-built segments use any connectivity bitmask, and combat
    //   damage steps the high nibble, so the reachable range is
    //   `DamageLevels * 16`, not just the first connectivity block.
    // - Crates: scenario-start and goodie crates are placed into the live
    //   overlay grid well after map load, so no crate ever appears in the map
    //   pack. The native crate branch always draws frame 0.
    let mut wall_names_loaded: HashSet<String> = HashSet::new();
    let mut wall_frames_loaded: u32 = 0;
    for overlay_id in 0..overlay_registry.len().min(usize::from(NO_OVERLAY_ID)) {
        let overlay_id = overlay_id as OverlayId;
        let Some(flags) = overlay_registry.flags(overlay_id) else {
            continue;
        };
        if !flags.wall {
            continue;
        }
        let Some(mapped_name) = resolve_overlay_name_for_render(overlay_registry, overlay_id)
        else {
            continue;
        };
        if wall_names_loaded.insert(mapped_name.clone()) {
            let frame_count: u32 = wall_body_frame_count(flags.damage_levels);
            wall_frames_loaded += frame_count;
            for frame in 0..frame_count {
                needed.insert(overlay_body_key(
                    mapped_name.clone(),
                    frame as i32,
                    flags.tiberium,
                ));
            }
        }
    }
    let crate_keys = runtime_crate_sprite_keys(overlay_registry, crate_rules);
    let crate_names_loaded: HashSet<String> =
        crate_keys.iter().map(|key| key.name.clone()).collect();
    needed.extend(crate_keys);
    if !wall_names_loaded.is_empty() {
        log::info!(
            "Pre-loaded {} damage/connectivity frames for {} wall type(s): {:?}",
            wall_frames_loaded,
            wall_names_loaded.len(),
            wall_names_loaded,
        );
    }
    if !crate_names_loaded.is_empty() {
        log::info!(
            "Pre-loaded crate overlay body frame for {:?}",
            crate_names_loaded,
        );
    }

    // Mirage defaults are registered TerrainTypes even when no map Terrain
    // object uses them. Type/image loading must precede the first disguise.
    let mut terrain_names: Vec<&str> = Vec::new();
    for name in terrain_objects
        .iter()
        .map(|object| object.name.as_str())
        .chain(extra_terrain_types.iter().map(String::as_str))
    {
        if !terrain_names.contains(&name) {
            terrain_names.push(name);
        }
    }
    let veinhole_needed = overlays.iter().any(|entry| {
        overlay_registry
            .flags(entry.overlay_id)
            .is_some_and(|flags| flags.is_veinhole_monster)
    }) || terrain_names
        .iter()
        .any(|name| name.eq_ignore_ascii_case("VEINTREE"));

    if needed.is_empty() && terrain_names.is_empty() && !veinhole_needed {
        log::info!("No overlay/terrain sprites needed — skipping overlay atlas");
        return None;
    }

    log::info!(
        "Building overlay atlas for {} unique (name, frame) pairs",
        needed.len()
    );

    // Deduplicated house-colour palettes for wall overlay frames that use
    // remap indices (`16..32`). Wall types without remap pixels keep only their
    // unremapped base frame.
    let mut unique_wall_colors: Vec<HouseColorIndex> = wall_house_colors
        .iter()
        .copied()
        .filter(|&color| color != NO_REMAP)
        .collect();
    unique_wall_colors.sort_unstable_by_key(|color| color.0);
    unique_wall_colors.dedup();
    let remapped_wall_palettes: Vec<(HouseColorIndex, Palette)> = unique_wall_colors
        .iter()
        .map(|&color| {
            (
                color,
                unit_palette
                    .colors
                    .with_house_colors(rules.house_color_ramps.ramp(color)),
            )
        })
        .collect();

    // Render each unique sprite.
    let mut rendered: Vec<RenderedOverlay> = Vec::with_capacity(needed.len());
    let mut load_fail_count: u32 = 0;
    let art = rules.art();
    let any_picture = art.declares_any_picture();
    let mut pictures = crate::render::picture_atlas::PictureSources::default();

    for key in &needed {
        let resource_image = key.name.strip_prefix(TIBERIUM_IMAGE_PREFIX);
        let mut flags: OverlayTypeFlags = overlay_registry
            .flags_by_name(resource_image.unwrap_or(&key.name))
            .cloned()
            .unwrap_or_default();
        if resource_image.is_some() {
            // The stored cell, not the selected type's flags, chose this
            // drawing branch. This also keeps its -12 pixel body offset.
            flags.tiberium = true;
        }
        // VERA-only (docs/en/picture-model-art.md): a type whose art declares
        // `Picture=` (walls, resources, fences, rails, low bridges, ...) draws
        // the same frame of its picture; its SHP is never opened.
        if let Some((section, decl)) = any_picture
            .then(|| overlay_registry.declared_picture(resource_image.unwrap_or(&key.name), art))
            .flatten()
        {
            let y_offset = flags.y_draw_offset();
            let source = crate::render::picture_atlas::PictureSource {
                section: section.to_owned(),
                decl: decl.clone(),
            };
            let wall_remap_colors = if flags.wall && !flags.tiberium {
                unique_wall_colors.as_slice()
            } else {
                &[]
            };
            let sprites = usize::try_from(key.frame)
                .ok()
                .and_then(|frame| {
                    let frames = pictures.frames(&source, art, asset_manager, theater_name)?;
                    Some(render_picture_overlay_variants(
                        frames,
                        key,
                        frame,
                        y_offset,
                        wall_remap_colors,
                        &rules.house_color_ramps,
                    ))
                })
                .unwrap_or_default();
            if sprites.is_empty() {
                load_fail_count += 1;
            } else {
                rendered.extend(sprites);
            }
            continue;
        }
        // Palette selection:
        // - Tiberium overlays → tiberium palette (e.g., temperat.pal), NO remap
        // - Walls/veins/veinhole → unit palette
        // - Everything else → theater palette
        let palette = if flags.tiberium {
            tiberium_palette
        } else if flags.wall || flags.is_veins || flags.is_veinhole_monster {
            unit_palette
        } else {
            theater_palette
        };
        let sprites = if flags.wall && !flags.tiberium && !remapped_wall_palettes.is_empty() {
            render_wall_overlay_sprites(
                asset_manager,
                palette,
                &remapped_wall_palettes,
                key,
                theater_ext,
                theater_name,
                overlay_registry,
                &flags,
            )
        } else {
            render_overlay_sprite(
                asset_manager,
                palette,
                key,
                theater_ext,
                theater_name,
                overlay_registry,
                &flags,
            )
            .into_iter()
            .collect()
        };
        if sprites.is_empty() {
            load_fail_count += 1;
            // Only log at debug level — some overlay types (e.g., CYCL)
            // are unused RA1 remnants with no backing SHP file.
            let candidates =
                overlay_registry.shp_candidates(&key.name, theater_ext, theater_name);
            log::debug!(
                "Overlay sprite not found: name={} frame={} (tried: {:?})",
                key.name,
                key.frame,
                candidates,
            );
        } else {
            rendered.extend(sprites);
        }
    }

    log::info!(
        "Overlay sprites: {} rendered, {} failed to load (of {} needed)",
        rendered.len(),
        load_fail_count,
        needed.len()
    );

    // --- Terrain objects ---
    // SpawnsTiberium trees use the unit palette; their draw point carries
    // Terrain DrawIt's 16-pixel lift.
    let overlay_sprite_count = rendered.len();
    for &name in &terrain_names {
        let Some(terrain_type) = rules.terrain_object_type_case_insensitive(name) else {
            continue;
        };
        if let Some((section, decl)) = any_picture
            .then(|| terrain_type.declared_picture(art))
            .flatten()
        {
            let source = crate::render::picture_atlas::PictureSource {
                section: section.to_owned(),
                decl: decl.clone(),
            };
            if let Some(frames) = pictures.frames(&source, art, asset_manager, theater_name) {
                rendered.extend(render_terrain_picture(frames, terrain_type));
            }
            continue;
        }
        let Some(shape_filename) = rules.terrain_shape_filename(name) else {
            continue;
        };
        let custom_palette = rules
            .phobos()
            .then(|| terrain_custom_palette(terrain_type, art, asset_manager, theater_ext))
            .flatten();
        let palette = if let Some((name, colors)) = &custom_palette {
            NamedPalette { colors, name }
        } else if terrain_type.spawns_tiberium {
            unit_palette
        } else {
            theater_palette
        };
        rendered.extend(render_terrain_sprites(
            asset_manager,
            palette,
            terrain_type,
            shape_filename,
        ));
    }
    log::info!(
        "Terrain sprites: {} for {} type(s)",
        rendered.len() - overlay_sprite_count,
        terrain_names.len()
    );

    // `DisplayClass_ReadIni_LoadVeinholeArt @ 0x4AD097` loads
    // `VEINHOLE.<theater>` independently of any TerrainType image. Preload
    // it whenever the map carries an `IsVeinholeMonster=` overlay.
    if veinhole_needed && let Some((file, shp)) = load_veinhole_shape(asset_manager, theater_ext) {
        for (index, source) in shp.frames.iter().enumerate() {
            if source.frame_width == 0 || source.frame_height == 0 {
                continue;
            }
            if let Some(sprite) = render_decoded_overlay_frame(
                &shp,
                &file,
                unit_palette,
                terrain_body_key("VEINHOLE", index as i32),
                index,
                0.0,
            ) {
                rendered.push(sprite);
            }
        }
    }

    // --- Smudge SHPs ---
    // Smudges share this atlas (single texture / single bind group) but are
    // keyed under SMUDGE_KEY_PREFIX to keep the namespace collision-free with
    // overlays. Rendered with the iso theater palette to match the world pass
    // shading (smudges draw between terrain and overlays in the same pass).
    let mut smudge_rendered_count: u32 = 0;
    let mut smudge_failed_count: u32 = 0;
    if let Some(smudge_reg) = smudge_types {
        for (_id, def) in smudge_reg.iter_with_id() {
            let file_basename: &str = def.image_name.as_deref().unwrap_or(&def.name);
            if let Some((section, decl)) = any_picture
                .then(|| {
                    art.resolve_declared_picture(&def.name, def.image_name.as_deref().unwrap_or(""))
                })
                .flatten()
            {
                let source = crate::render::picture_atlas::PictureSource {
                    section: section.to_owned(),
                    decl: decl.clone(),
                };
                match pictures
                    .frames(&source, art, asset_manager, theater_name)
                    .and_then(|frames| render_smudge_picture(frames, &def.name))
                {
                    Some(sprite) => {
                        rendered.push(sprite);
                        smudge_rendered_count += 1;
                    }
                    None => smudge_failed_count += 1,
                }
                continue;
            }
            match render_smudge_sprite(
                asset_manager,
                theater_palette,
                &def.name,
                file_basename,
                theater_ext,
            ) {
                Some(sprite) => {
                    rendered.push(sprite);
                    smudge_rendered_count += 1;
                }
                None => {
                    smudge_failed_count += 1;
                    let candidates: Vec<String> = smudge_shp_candidates(file_basename, theater_ext);
                    log::debug!(
                        "Smudge sprite not found: name={} (tried: {:?})",
                        def.name,
                        candidates,
                    );
                }
            }
        }
        log::info!(
            "Smudge sprites: {} rendered, {} failed (of {} types)",
            smudge_rendered_count,
            smudge_failed_count,
            smudge_reg.len(),
        );
    }

    // The browser build lets the overlay, terrain and smudge pictures go
    // before the rubble pictures are decoded: wasm memory never shrinks, and
    // this cache otherwise lives on through the pack.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    drop(pictures);

    // --- Building rubble ---
    // `CellClass::DrawOverlay_Body @ 0x0047F6A0`'s IsRubble arm blits the
    // destroyed type's own image frame through the cell's ordinary Convert, so
    // it shares the ordinary overlay palette and has no type Y bias.
    let mut rubble_loaded: HashSet<OverlaySpriteKey> = HashSet::new();
    // VERA-only (docs/en/picture-model-art.md): the declared body pictures,
    // decoded side by side.
    let mut rubble_pictures =
        crate::render::picture_atlas::rubble_pictures(rubble_arts, asset_manager).into_iter();
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let mut shadow_keys = HashSet::new();
    for art in rubble_arts {
        let picture = rubble_pictures.next().flatten();
        // The browser build takes each art's rubble shadow stencil for the
        // bridge atlas from the same decode (`bridge_atlas::build_bridge_atlas`),
        // which otherwise decodes every rubble picture again: its index plane
        // only, the stencil's RGBA being drawn from it, and only for the first
        // art of a file and frame, the only one the bridge atlas draws.
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        rubble_shadows.push(
            picture
                .as_ref()
                .filter(|_| shadow_keys.insert((art.shp.as_str(), art.shadow_frame)))
                .and_then(|frames| frames.stored_frame(usize::from(art.shadow_frame)))
                .map(|mut frame| {
                    frame.sprite.rgba = Vec::new();
                    frame
                }),
        );
        let key = rubble_key(&art.shp, art.body_frame);
        if rubble_loaded.contains(&key) {
            continue;
        }
        // VERA-only (docs/en/picture-model-art.md): a body art that declares
        // Picture= draws its rubble frame from the picture; its SHP is never
        // opened.
        if art.picture.is_some() {
            if let Some(sprite) = picture.and_then(|frames| render_rubble_picture(&frames, art)) {
                rendered.push(sprite);
                rubble_loaded.insert(key);
            }
            continue;
        }
        let Some(shp) = asset_manager
            .get_ref(&art.shp)
            .and_then(|data| ShpFile::from_bytes(data).ok())
        else {
            continue;
        };
        let Some(sprite) = render_decoded_overlay_frame(
            &shp,
            &art.shp,
            theater_palette,
            key.clone(),
            usize::from(art.body_frame),
            0.0,
        )
        .filter(|sprite| sprite.width > 0 && sprite.height > 0) else {
            continue;
        };
        rendered.push(sprite);
        rubble_loaded.insert(key);
    }
    if !rubble_loaded.is_empty() {
        log::info!("Rubble sprites: {} rendered", rubble_loaded.len());
    }

    if rendered.is_empty() {
        return None;
    }

    // VERA's HD art collection: every overlay frame and terrain object of
    // the theater, not only the map's, for the offline upscaler.
    if std::env::var_os("VERA20K_HD_DUMP_TERRAIN").is_some() {
        let mut every: Vec<RenderedOverlay> = Vec::new();
        for overlay_id in 0..overlay_registry.len().min(usize::from(NO_OVERLAY_ID)) {
            let overlay_id = overlay_id as OverlayId;
            let Some(flags) = overlay_registry.flags(overlay_id).cloned() else {
                continue;
            };
            let Some(name) = resolve_overlay_name_for_render(overlay_registry, overlay_id) else {
                continue;
            };
            let palette = if flags.tiberium {
                tiberium_palette
            } else if flags.wall || flags.is_veins || flags.is_veinhole_monster {
                unit_palette
            } else {
                theater_palette
            };
            for frame in 0..64 {
                let key = overlay_body_key(name.clone(), frame, flags.tiberium);
                every.extend(render_overlay_sprite(
                    asset_manager,
                    palette,
                    &key,
                    theater_ext,
                    theater_name,
                    overlay_registry,
                    &flags,
                ));
            }
        }
        let mut names: Vec<&String> = rules.terrain_object_types.keys().collect();
        names.sort();
        for name in names {
            let (Some(terrain_type), Some(shape)) = (
                rules.terrain_object_type_case_insensitive(name),
                rules.terrain_shape_filename(name),
            ) else {
                continue;
            };
            let custom_palette = rules
                .phobos()
                .then(|| terrain_custom_palette(terrain_type, art, asset_manager, theater_ext))
                .flatten();
            let palette = if let Some((name, colors)) = &custom_palette {
                NamedPalette { colors, name }
            } else if terrain_type.spawns_tiberium {
                unit_palette
            } else {
                theater_palette
            };
            every.extend(render_terrain_sprites(
                asset_manager,
                palette,
                terrain_type,
                shape,
            ));
        }
        let bodies = every
            .iter()
            .chain(&rendered)
            .filter(|sprite| include_in_hd_dump(&sprite.key));
        crate::render::hd_terrain::dump_rgba(
            bodies
                .clone()
                .map(|sprite| (sprite.width, sprite.height, sprite.rgba.as_slice())),
            "srgba",
        );
        crate::render::hd_terrain::dump_manifest(
            theater_name,
            bodies.filter_map(|sprite| {
                let source = sprite.source.as_ref()?;
                Some(crate::render::hd_terrain::ManifestRow {
                    width: sprite.width,
                    height: sprite.height,
                    rgba: &sprite.rgba,
                    source,
                    category: sprite_category(&sprite.key.name),
                })
            }),
        );
    }

    let mut atlas = pack_overlay_sprites(device, queue, batch, &rendered);
    atlas.zshapes = OverlayZShapes::load(device, queue, batch, asset_manager, theater_ext);
    Some(atlas)
}

/// Whether an overlay atlas sprite belongs in the offline HD terrain dump
/// (`VERA20K_HD_DUMP_TERRAIN`). Excludes terrain shadow stencils and per-house
/// remapped wall variants so only unremapped base theater art is dumped.
fn include_in_hd_dump(key: &OverlaySpriteKey) -> bool {
    !key.name.starts_with(TERRAIN_SHADOW_PREFIX) && !key.name.starts_with(WALL_REMAP_PREFIX)
}

/// The HD art manifest's category of an atlas key: `terrain` for a
/// TerrainType's frame, `rubble` for a destroyed building's, `smudge`,
/// else `overlay`.
fn sprite_category(name: &str) -> &'static str {
    if name.starts_with("__terrain::") {
        "terrain"
    } else if name.starts_with("__rubble::") {
        "rubble"
    } else if name.starts_with(SMUDGE_KEY_PREFIX) {
        "smudge"
    } else {
        "overlay"
    }
}

/// Load and render a single overlay SHP sprite to RGBA pixels.
///
/// The first candidate file that loads is the image, even when every frame is
/// empty: `CellClass::DrawOverlay_Body` (0x47F6A0) draws the shape
/// `OverlayTypeClass::GetImage` (0x5FEDE0) reads from the type's own image
/// name. No other file stands in, so retail's empty LOBRDG27/LOBRDB27 rows
/// draw nothing.
fn render_overlay_sprite(
    asset_manager: &AssetManager,
    palette: NamedPalette<'_>,
    key: &OverlaySpriteKey,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    flags: &OverlayTypeFlags,
) -> Option<RenderedOverlay> {
    // Debug override: force all tiberium overlays to render using one chosen image
    // (e.g. TIB01/TIB02/TIB03) to quickly validate sprite selection issues.
    let forced_shape = flags
        .tiberium
        .then(forced_tiberium_image_name)
        .flatten()
        .and_then(|forced_name| {
            [
                format!("{}.{}", forced_name.to_ascii_lowercase(), theater_ext),
                format!("{}.shp", forced_name.to_ascii_lowercase()),
                format!("{}.{}", forced_name, theater_ext),
                format!("{}.shp", forced_name),
            ]
            .into_iter()
            .find_map(|name| {
                ShpFile::from_bytes(asset_manager.get_ref(&name)?)
                    .ok()
                    .map(|shp| (name, shp))
            })
        });

    // Tiberium overlays now use the dedicated tiberium palette (e.g., temperat.pal)
    // which already has correct ore colors at all indices — no remap needed.
    // Walls use the unit palette with default remap range colors.

    // ReadINI5FE770, InitTheater5FE620 and saved Load5FEAF0 share the
    // processed type's reached load requests with authored admission/radar.
    let (found_name, shp) = forced_shape.or_else(|| {
        load_overlay_shape(
            asset_manager,
            overlay_registry,
            key.name
                .strip_prefix(TIBERIUM_IMAGE_PREFIX)
                .unwrap_or(&key.name),
            theater_ext,
            theater_name,
        )
    })?;
    log::trace!("Overlay sprite {} uses {}", key.name, found_name);

    // Select frame:
    // High bridge overlays (BRIDGE1/2, BRIDGEB1/2) share one SHP file
    // (bridge.tem / bridgb.tem). The OverlayDataPack frame value already
    // encodes the direction: frames 0-8 = EW, frames 9-17 = NS.
    // No additional offset is needed — the map data handles it.
    let frame_sizes: Vec<(u16, u16)> = shp
        .frames
        .iter()
        .map(|fr| (fr.frame_width, fr.frame_height))
        .collect();
    let frame_idx: usize = resolve_body_frame(u8::try_from(key.frame).ok()?, &frame_sizes)?;
    render_decoded_overlay_frame(
        &shp,
        &found_name,
        palette,
        key.clone(),
        frame_idx,
        flags.y_draw_offset(),
    )
}

/// Load a wall SHP frame once and emit its unremapped base sprite plus one
/// house-remapped variant per requested palette when the frame uses palette
/// indices `16..32`.
#[allow(clippy::too_many_arguments)]
fn render_wall_overlay_sprites(
    asset_manager: &AssetManager,
    base_palette: NamedPalette<'_>,
    remapped_palettes: &[(HouseColorIndex, Palette)],
    key: &OverlaySpriteKey,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    flags: &OverlayTypeFlags,
) -> Vec<RenderedOverlay> {
    let Some((found_name, shp)) = load_overlay_shape(
        asset_manager,
        overlay_registry,
        &key.name,
        theater_ext,
        theater_name,
    ) else {
        return Vec::new();
    };
    log::trace!("Overlay sprite {} uses {}", key.name, found_name);
    let frame_sizes: Vec<(u16, u16)> = shp
        .frames
        .iter()
        .map(|fr| (fr.frame_width, fr.frame_height))
        .collect();
    let Some(frame_idx) = u8::try_from(key.frame)
        .ok()
        .and_then(|frame| resolve_body_frame(frame, &frame_sizes))
    else {
        return Vec::new();
    };
    render_decoded_wall_frame_variants(
        &shp,
        &found_name,
        base_palette,
        remapped_palettes,
        key,
        frame_idx,
        flags.y_draw_offset(),
    )
}

/// Emit the base sprite and any house-remapped variants for one decoded wall
/// SHP frame. Remapped variants keep the same source palette indices and omit
/// HD manifest source metadata so only the base frame is recorded there.
fn render_decoded_wall_frame_variants(
    shp: &ShpFile,
    file: &str,
    base_palette: NamedPalette<'_>,
    remapped_palettes: &[(HouseColorIndex, Palette)],
    key: &OverlaySpriteKey,
    frame_idx: usize,
    y_offset: f32,
) -> Vec<RenderedOverlay> {
    let Some(base) =
        render_decoded_overlay_frame(shp, file, base_palette, key.clone(), frame_idx, y_offset)
    else {
        return Vec::new();
    };
    if remapped_palettes.is_empty() || !frame_uses_house_remap(&base.source_indices) {
        return vec![base];
    }
    let mut sprites = Vec::with_capacity(1 + remapped_palettes.len());
    let width = base.width;
    let height = base.height;
    let offset_x = base.offset_x;
    let offset_y = base.offset_y;
    let draw_point_offset = base.draw_point_offset;
    let extended = base.extended;
    sprites.push(base);
    for &(color, ref palette) in remapped_palettes {
        let Ok(rgba) = shp.frame_to_rgba(frame_idx, palette) else {
            continue;
        };
        let source_indices = sprites[0].source_indices.clone();
        sprites.push(RenderedOverlay {
            key: wall_remapped_key(&key.name, key.frame, color),
            rgba,
            source_indices,
            width,
            height,
            offset_x,
            offset_y,
            draw_point_offset,
            extended,
            source: None,
        });
    }
    sprites
}

/// `DisplayClass_ReadIni_LoadVeinholeArt @ 0x4AD097` reads the fixed
/// `VEINHOLE` image name with the current theater extension, then `.shp`.
fn load_veinhole_shape(
    asset_manager: &AssetManager,
    theater_ext: &str,
) -> Option<(String, ShpFile)> {
    let lower = "veinhole".to_string();
    let upper = "VEINHOLE".to_string();
    [
        format!("{lower}.{theater_ext}"),
        format!("{lower}.shp"),
        format!("{upper}.{theater_ext}"),
        format!("{upper}.SHP"),
    ]
    .into_iter()
    .find_map(|name| {
        let loaded = asset_manager.load_file_from_mix(&name)?;
        ShpFile::from_bytes(&loaded.bytes)
            .ok()
            .map(|shp| (name, shp))
    })
}

/// Body and shadow sprites of one TerrainType for every frame Terrain DrawIt
/// (0x71C1B0) can pick: each stage of an IsAnimated type, else frame 0 and the
/// frame 1 it draws below 2 health. Frame F's shadow is frame F + count/2.
///
/// Both draw whatever their SHP format: CC_Draw_Shape (0x4AED70) sends an
/// uncompressed frame through Bit_Blit_ClipRects (0x4373B0) to the same Z
/// read/write and darken blitters as the RLE path. One unported difference:
/// that walker seeds the body's bottom-seeded gradient from the clipped
/// rectangle, so an uncompressed body cut by the screen's bottom edge gets a
/// slightly different Z. A missing or empty frame draws nothing, as
/// SHPStruct::GetFrameBounds (0x69E7E0) gives CC_Draw_Shape an empty rectangle.
/// The rules asset owner supplies the resident shape selected by original
/// TerrainTypeClass::ReadINI (0x71DEA0) and InitTheater (0x71DCA0).
fn render_terrain_sprites(
    asset_manager: &AssetManager,
    palette: NamedPalette<'_>,
    terrain_type: &TerrainObjectType,
    shape_filename: &str,
) -> Vec<RenderedOverlay> {
    let Some(shp) = asset_manager
        .get_ref(shape_filename)
        .and_then(|bytes| ShpFile::from_bytes(bytes).ok())
    else {
        log::debug!("Terrain image not found: {shape_filename}");
        return Vec::new();
    };
    let name = &terrain_type.name;
    let half = shp.frames.len() / 2;
    let frames = if terrain_type.is_animated || terrain_type.has_crumbling_frames {
        0..half.max(1)
    } else {
        0..2
    };
    let mut sprites = Vec::new();
    for frame in frames {
        // Terrain DrawIt71C208/71C344 passes the full Stage and Stage+half
        // to CC_Draw_Shape. The SHP count, not an OverlayData byte, bounds
        // this animated-spawner preload domain (AI71C87A).
        let stage = frame as i32;
        for (key, index) in [
            (terrain_body_key(name, stage), frame),
            (terrain_shadow_key(name, stage), frame + half),
        ] {
            if shp
                .frames
                .get(index)
                .is_some_and(|source| source.frame_width > 0 && source.frame_height > 0)
            {
                sprites.extend(render_decoded_overlay_frame(
                    &shp,
                    shape_filename,
                    palette,
                    key,
                    index,
                    0.0,
                ));
            }
        }
    }
    sprites
}

/// Retain the literal palette index/stencil next to decoded RGB. No palette
/// color, including black, substitutes for source-zero transparency.
fn render_decoded_overlay_frame(
    shp: &ShpFile,
    file: &str,
    palette: NamedPalette<'_>,
    key: OverlaySpriteKey,
    frame_idx: usize,
    y_offset: f32,
) -> Option<RenderedOverlay> {
    let frame = shp.frames.get(frame_idx)?;
    let (offset_x, offset_y) = stored_frame_offset(
        shp.width,
        shp.height,
        frame.frame_x,
        frame.frame_y,
        y_offset,
    );
    Some(RenderedOverlay {
        key,
        rgba: shp.frame_to_rgba(frame_idx, palette.colors).ok()?,
        source_indices: frame.pixels.clone(),
        width: u32::from(frame.frame_width),
        height: u32::from(frame.frame_height),
        offset_x,
        offset_y,
        draw_point_offset: [
            i32::from(shp.width / 2) - i32::from(frame.frame_x),
            i32::from(shp.height / 2) - i32::from(frame.frame_y),
        ],
        extended: frame.format & 2 != 0,
        source: Some(SpriteSource {
            file: file.to_owned(),
            frame: frame_idx,
            palette: palette.name.to_owned(),
        }),
    })
}

/// VERA-only (docs/en/picture-model-art.md): `art`'s rubble body frame from
/// its declared picture, at the frame index and stored-frame placement the
/// SHP arm gives `render_decoded_overlay_frame` (0x0045F160's frame 3,
/// `CellClass::DrawOverlay_Body @ 0x0047F6A0`, no Y bias). The index plane
/// holds the picture's lit and unlit indices, so the ordinary overlay draw
/// reads this page's RGBA as it reads every overlay sprite's.
fn render_rubble_picture(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    art: &crate::rules::building_rubble::RubbleArt,
) -> Option<RenderedOverlay> {
    render_picture_frame(
        frames,
        rubble_key(&art.shp, art.body_frame),
        usize::from(art.body_frame),
        0.0,
    )
}

/// VERA-only (docs/en/picture-model-art.md): frame `frame` of a declared
/// picture as `render_decoded_overlay_frame` gives an SHP frame: the stored
/// frame's crop and placement, `y_offset` below it, no frame format bit. None
/// for a frame past the end or with nothing drawn, as `resolve_body_frame`
/// refuses an SHP's.
fn render_picture_frame(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    key: OverlaySpriteKey,
    frame: usize,
    y_offset: f32,
) -> Option<RenderedOverlay> {
    render_picture_frame_with_house(
        frames,
        key,
        frame,
        y_offset,
        crate::render::picture_atlas::HouseColor::Own,
    )
}

fn render_picture_frame_with_house(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    key: OverlaySpriteKey,
    frame: usize,
    y_offset: f32,
    house: crate::render::picture_atlas::HouseColor<'_>,
) -> Option<RenderedOverlay> {
    let frame = frames.stored_frame_with_house(frame, house)?;
    Some(RenderedOverlay {
        key,
        width: frame.sprite.size[0],
        height: frame.sprite.size[1],
        rgba: frame.sprite.rgba,
        source_indices: frame.sprite.indices,
        offset_x: frame.offset[0],
        offset_y: frame.offset[1] + y_offset,
        draw_point_offset: frame.draw_point,
        extended: false,
        source: None,
    })
}

/// Emit the base sprite and, when a wall picture carries house-colour mask
/// pixels, one baked variant per requested house colour.
fn render_picture_overlay_variants(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    key: &OverlaySpriteKey,
    frame: usize,
    y_offset: f32,
    wall_colors: &[HouseColorIndex],
    ramps: &crate::rules::house_colors::HouseColorRamps,
) -> Vec<RenderedOverlay> {
    let Some(base) = render_picture_frame(frames, key.clone(), frame, y_offset) else {
        return Vec::new();
    };
    if wall_colors.is_empty() || !frames.frame_has_house_pixels(frame) {
        return vec![base];
    }
    let mut sprites = Vec::with_capacity(1 + wall_colors.len());
    sprites.push(base);
    for &color in wall_colors {
        if let Some(remapped) = render_picture_frame_with_house(
            frames,
            wall_remapped_key(&key.name, key.frame, color),
            frame,
            y_offset,
            crate::render::picture_atlas::HouseColor::Baked(ramps.ramp(color)),
        ) {
            sprites.push(remapped);
        }
    }
    sprites
}

/// VERA-only (docs/en/picture-model-art.md): [`render_terrain_sprites`] over a
/// declared picture: the same body frames and their second-half shadows.
fn render_terrain_picture(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    terrain_type: &TerrainObjectType,
) -> Vec<RenderedOverlay> {
    let half = frames.frame_count() / 2;
    let stages = if terrain_type.is_animated || terrain_type.has_crumbling_frames {
        0..half.max(1)
    } else {
        0..2
    };
    let name = &terrain_type.name;
    let mut sprites = Vec::new();
    for frame in stages {
        let stage = frame as i32;
        sprites.extend(render_picture_frame(
            frames,
            terrain_body_key(name, stage),
            frame,
            0.0,
        ));
        sprites.extend(render_picture_frame(
            frames,
            terrain_shadow_key(name, stage),
            frame + half,
            0.0,
        ));
    }
    sprites
}

/// VERA-only (docs/en/picture-model-art.md): [`render_smudge_sprite`] over a
/// declared picture: frame 0 on its whole canvas, centred on the footprint's
/// origin cell.
fn render_smudge_picture(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    name: &str,
) -> Option<RenderedOverlay> {
    let sprite = frames.sprite(0, crate::render::picture_atlas::HouseColor::Own)?;
    let [full_w, full_h] = frames.canvas;
    let mut rgba = vec![0u8; (full_w * full_h * 4) as usize];
    let mut indices = vec![0u8; (full_w * full_h) as usize];
    for y in 0..sprite.size[1] {
        let source = (y * sprite.size[0]) as usize;
        let destination = ((sprite.origin[1] + y) * full_w + sprite.origin[0]) as usize;
        let width = sprite.size[0] as usize;
        rgba[destination * 4..(destination + width) * 4]
            .copy_from_slice(&sprite.rgba[source * 4..(source + width) * 4]);
        indices[destination..destination + width]
            .copy_from_slice(&sprite.indices[source..source + width]);
    }
    Some(RenderedOverlay {
        key: smudge_key(name),
        rgba,
        source_indices: indices,
        width: full_w,
        height: full_h,
        offset_x: -(full_w as f32) / 2.0,
        offset_y: -(full_h as f32) / 2.0,
        draw_point_offset: [0; 2],
        extended: false,
        source: None,
    })
}

/// CC_Draw_Shape @ 0x004AED70 centers by the integer canvas half, then
/// adds the stored frame X/Y before passing its width/height to the walker.
/// Keep that cropped rectangle: padding a 43-row GAWALL frame to its 70-row
/// canvas changes the upright Z seed even though its color pixels stay put.
pub fn stored_frame_offset(
    canvas_width: u16,
    canvas_height: u16,
    frame_x: u16,
    frame_y: u16,
    y_offset: f32,
) -> (f32, f32) {
    (
        f32::from(frame_x) - f32::from(canvas_width / 2),
        f32::from(frame_y) - f32::from(canvas_height / 2) + y_offset,
    )
}

/// Build the candidate SHP filename list for a SmudgeType.
///
/// Theater-extension first, then `.shp` fallback. Lowercase variants too —
/// asset_manager treats names case-sensitively in some code paths, and SHP
/// files in retail mix archives are lowercase.
fn smudge_shp_candidates(name: &str, theater_ext: &str) -> Vec<String> {
    let upper = name.to_string();
    let lower = name.to_ascii_lowercase();
    vec![
        format!("{}.{}", lower, theater_ext),
        format!("{}.shp", lower),
        format!("{}.{}", upper, theater_ext),
        format!("{}.shp", upper),
    ]
}

fn forced_tiberium_image_name() -> Option<&'static str> {
    // A process-wide debug switch, read once from the environment (listed with
    // the render toggles in tools/telemetry-dashboard/README.md).
    static FORCED: OnceLock<Option<String>> = OnceLock::new();
    FORCED
        .get_or_init(|| {
            std::env::var("RA2_FORCE_TIB_IMAGE")
                .ok()
                .map(|v| v.trim().to_string())
                .filter(|v| !v.is_empty())
        })
        .as_deref()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum OverlayRadarColorSource {
    /// Cell47C060 bypasses the type image for Tiberium's CellAnim branch.
    Cell,
    /// Preview641140 calls OverlayTypeGetRadarColor5FED00 directly.
    OverlayType,
}

/// Resolved radar RGB table for overlay types.
///
/// Under stock rules (`OverlayTypeClass::GetRadarColor @ 0x005FED00`), each
/// `(overlay_id, frame)` stores its SHP frame-header colour (or a VERA-declared
/// picture's frame mean) with the stock G/B channel swap on IDs `0x7F..=0x8A`
/// and `0x93..=0x9E`. Under Ares 3.0 (`OverlayTypeClass_GetRadarColor`,
/// `0x1006ACC0`, hook `0x005FED00`), every frame of an overlay type returns
/// `OverlayTypeClass::RadarColor` (`+0x2B6`, default black) directly without
/// loading the SHP or swapping channels, stored once per type in `by_type`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OverlayRadarColors {
    by_frame: HashMap<(OverlayId, u8), [u8; 3]>,
    by_type: HashMap<OverlayId, [u8; 3]>,
}

impl OverlayRadarColors {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert_frame(&mut self, overlay_id: OverlayId, frame: u8, rgb: [u8; 3]) {
        self.by_frame.insert((overlay_id, frame), rgb);
    }

    pub fn insert_type(&mut self, overlay_id: OverlayId, rgb: [u8; 3]) {
        self.by_type.insert(overlay_id, rgb);
    }

    pub fn get(&self, overlay_id: OverlayId, frame: u8) -> Option<[u8; 3]> {
        self.by_type
            .get(&overlay_id)
            .copied()
            .or_else(|| self.by_frame.get(&(overlay_id, frame)).copied())
    }

    pub fn color_or_black(&self, overlay_id: OverlayId, frame: u8) -> [u8; 3] {
        self.get(overlay_id, frame).unwrap_or([0, 0, 0])
    }

    pub fn len(&self) -> usize {
        self.by_type.len() + self.by_frame.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_type.is_empty() && self.by_frame.is_empty()
    }
}

impl From<HashMap<(OverlayId, u8), [u8; 3]>> for OverlayRadarColors {
    fn from(by_frame: HashMap<(OverlayId, u8), [u8; 3]>) -> Self {
        Self {
            by_frame,
            by_type: HashMap::new(),
        }
    }
}

/// Read exact radar colour metadata for every runtime-addressable overlay.
///
/// `CellClass::GetRadarColor @ 0x0047C060` selects frame 1 for the two low-
/// bridge ranges and the cell data byte otherwise. Under stock rules,
/// `OverlayTypeClass::GetRadarColor @ 0x005FED00` / `GetTiberiumRadarColor
/// @ 0x0069E860` read bytes `0x0C..0x0E` from that frame header; rendered-pixel
/// averages and palettes are not part of this path. Under Ares 3.0
/// (`OverlayTypeClass_GetRadarColor`, `0x1006ACC0`, hook `0x005FED00`),
/// `OverlayTypeClass::GetRadarColor` unconditionally returns
/// `OverlayTypeClass::RadarColor` (`+0x2B6`, default black) for every frame
/// without loading the SHP or applying the stock G/B swap. Tiberium is
/// deliberately different in `CellClass::GetRadarColor`:
/// `OverlayTypeClass::ReadINI @ 0x005FE770` proves `OverlayType+0x29C` is the
/// separately resolved `CellAnim=` AnimType, and `0x0047C1B3` calls
/// `SHPStruct::GetColor @ 0x0069E860` directly on that `CellAnim` SHP without
/// calling `0x005FED00`, so the `Cell` Tiberium branch keeps the SHP/picture
/// path even when Ares is active. Runtime writers can select a frame absent
/// from the initial map, so the client-local table retains every parsed source
/// frame.
#[allow(clippy::too_many_arguments, reason = "explicit overlay radar inputs")]
pub fn compute_overlay_radar_colors(
    asset_manager: &AssetManager,
    overlay_registry: &OverlayTypeRegistry,
    source: OverlayRadarColorSource,
    overlay_names: &BTreeMap<OverlayId, String>,
    theater_ext: &str,
    theater_name: &str,
    art_registry: &ArtRegistry,
    ares: bool,
) -> OverlayRadarColors {
    // Cache: overlay_id -> loaded ShpFile
    let mut shp_cache: HashMap<OverlayId, ShpFile> = HashMap::new();
    let mut result = OverlayRadarColors::new();
    // VERA-only (docs/en/picture-model-art.md): a declared picture, the type's
    // own or its CellAnim's where that is the source, gives each frame the
    // mean colour of its drawn pixels in place of the SHP header's.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let picture_colors = |section: &str, decl: &art_data::PictureDecl| {
        art_registry
            .find_picture(section, decl, theater_name, |file| {
                asset_manager.get_ref(file)
            })
            .and_then(|(_, bytes)| {
                // Frame by frame as the file is read, so no picture is too
                // large to colour the radar.
                let mut stream = crate::assets::picture_file::FrameStream::new(bytes).ok()?;
                let mut colors = Vec::new();
                for frame in 0..=u8::MAX {
                    let Some(Ok(rgba)) = stream.next_frame() else {
                        break;
                    };
                    if let Some(rgb) = crate::assets::picture_file::mean_color(rgba) {
                        colors.push((frame, rgb));
                    }
                }
                Some(colors)
            })
    };
    // The browser build's: each picture read for its colours alone, not kept
    // by its archive in wasm memory, which never shrinks.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let picture_colors = |section: &str, decl: &art_data::PictureDecl| {
        art_registry
            .find_picture(section, decl, theater_name, |file| {
                asset_manager.get_shared(file)
            })
            .and_then(|(_, bytes)| {
                // Frame by frame as the file is read, so no picture is too
                // large to colour the radar.
                let mut stream = crate::assets::picture_file::FrameStream::new(&bytes).ok()?;
                let mut colors = Vec::new();
                for frame in 0..=u8::MAX {
                    let Some(Ok(rgba)) = stream.next_frame() else {
                        break;
                    };
                    if let Some(rgb) = crate::assets::picture_file::mean_color(rgba) {
                        colors.push((frame, rgb));
                    }
                }
                Some(colors)
            })
    };
    for (&overlay_id, name) in overlay_names {
        let flags = overlay_registry.flags(overlay_id);
        let is_tiberium = flags.is_some_and(|flags| flags.tiberium);
        let cell_anim_source = source == OverlayRadarColorSource::Cell && is_tiberium;
        // Ares 3.0 OverlayTypeClass_GetRadarColor (0x1006ACC0, hook 0x005FED00):
        // returns OverlayTypeClass::RadarColor (+0x2B6, default black) for every
        // frame without loading the SHP or applying the stock G/B swap.
        // CellClass::GetRadarColor's Tiberium CellAnim branch (0x0047C1B3) calls
        // SHPStruct::GetColor (0x0069E860) directly and bypasses 0x005FED00.
        if ares && !cell_anim_source {
            let rgb = flags
                .and_then(|flags| flags.radar_color)
                .unwrap_or([0, 0, 0]);
            result.insert_type(overlay_id, rgb);
            continue;
        }
        let declared = if cell_anim_source {
            flags
                .and_then(|flags| flags.cell_anim.as_deref())
                // An AnimType's picture is its own section's, as it draws.
                .and_then(|anim| art_registry.resolve_declared_picture(anim, ""))
        } else {
            overlay_registry.declared_picture(name, art_registry)
        };
        if let Some((section, decl)) = declared {
            for (frame, rgb) in picture_colors(section, decl).unwrap_or_default() {
                result.insert_frame(overlay_id, frame, rgb);
            }
            continue;
        }
        let load = |candidates: Vec<String>| {
            candidates.iter().find_map(|candidate| {
                asset_manager
                    .get_ref(candidate)
                    .and_then(|data| ShpFile::from_bytes(data).ok())
            })
        };
        let cell_anim = || {
            flags
                .and_then(|flags| flags.cell_anim.as_deref())
                .and_then(|anim| {
                    let image_id = art_registry.resolve_anim_image_id(anim);
                    load(art_data::effect_shp_candidates(
                        crate::rules::art_data::EffectImageKind::Animation,
                        Some(art_registry),
                        anim,
                        &image_id,
                        theater_ext,
                        theater_name,
                    ))
                })
        };
        let shp = if cell_anim_source {
            cell_anim()
        } else {
            load_overlay_shape(
                asset_manager,
                overlay_registry,
                name,
                theater_ext,
                theater_name,
            )
            .map(|(_, shp)| shp)
            .or_else(cell_anim)
        };
        if let Some(shp) = shp {
            shp_cache.insert(overlay_id, shp);
        }
    }

    for (&overlay_id, shp) in &shp_cache {
        for (frame, header) in shp.frames.iter().take(usize::from(u8::MAX) + 1).enumerate() {
            if let Ok(frame) = u8::try_from(frame) {
                // Black is data, not an absence sentinel (e.g. retail bridge.tem).
                let rgb = if source == OverlayRadarColorSource::Cell
                    && overlay_registry
                        .flags(overlay_id)
                        .is_some_and(|flags| flags.tiberium)
                {
                    header.radar_color
                } else {
                    crate::rules::overlay_types::overlay_radar_channel_order(
                        overlay_id,
                        header.radar_color,
                    )
                };
                result.insert_frame(overlay_id, frame, rgb);
            }
        }
    }

    log::info!(
        "Loaded overlay radar colors: {} entries from {} overlay IDs (ares={})",
        result.len(),
        overlay_names.len(),
        ares,
    );

    result
}

/// Load and render a single SmudgeType SHP frame 0 to RGBA pixels.
///
/// Smudges always render with the iso theater palette and use a
/// `(-full_w/2, -full_h/2)` anchor centered on the footprint-origin cell.
/// Multi-cell SmudgeTypes have a single composite SHP frame whose internal
/// `frame_x`/`frame_y` already places the visual correctly relative to the
/// canvas center.
fn render_smudge_sprite(
    asset_manager: &AssetManager,
    palette: NamedPalette<'_>,
    key_name: &str,
    file_basename: &str,
    theater_ext: &str,
) -> Option<RenderedOverlay> {
    let candidates: Vec<String> = smudge_shp_candidates(file_basename, theater_ext);

    let mut found_name: String = String::new();
    let mut shp_opt: Option<ShpFile> = None;
    for candidate in &candidates {
        let Some(data) = asset_manager.get_ref(candidate) else {
            continue;
        };
        let Ok(shp) = ShpFile::from_bytes(data) else {
            continue;
        };
        let has_drawable = shp
            .frames
            .iter()
            .any(|fr| fr.frame_width > 0 && fr.frame_height > 0);
        if !has_drawable {
            continue;
        }
        found_name = candidate.clone();
        shp_opt = Some(shp);
        break;
    }
    let shp: ShpFile = shp_opt?;
    log::trace!("Smudge sprite {} uses {}", key_name, found_name);

    if shp.frames.is_empty() {
        return None;
    }
    let frame = &shp.frames[0];
    if frame.frame_width == 0 || frame.frame_height == 0 {
        return None;
    }

    let frame_rgba: Vec<u8> = match shp.frame_to_rgba(0, palette.colors) {
        Ok(rgba) => rgba,
        Err(_) => return None,
    };

    let full_w: u32 = shp.width as u32;
    let full_h: u32 = shp.height as u32;
    let mut full_rgba: Vec<u8> = vec![0u8; (full_w * full_h * 4) as usize];
    let mut full_indices = vec![0u8; (full_w * full_h) as usize];

    let fw: u32 = frame.frame_width as u32;
    let fh: u32 = frame.frame_height as u32;
    let fx: u32 = frame.frame_x as u32;
    let fy: u32 = frame.frame_y as u32;

    for y in 0..fh {
        let dst_y: u32 = fy + y;
        if dst_y >= full_h {
            break;
        }
        let src_off: usize = (y * fw * 4) as usize;
        let copy_w: u32 = fw.min(full_w.saturating_sub(fx));
        let dst_off: usize = ((dst_y * full_w + fx) * 4) as usize;
        let bytes: usize = (copy_w * 4) as usize;
        if src_off + bytes <= frame_rgba.len() && dst_off + bytes <= full_rgba.len() {
            full_rgba[dst_off..dst_off + bytes]
                .copy_from_slice(&frame_rgba[src_off..src_off + bytes]);
            let source = (y * fw) as usize;
            let destination = (dst_y * full_w + fx) as usize;
            full_indices[destination..destination + copy_w as usize]
                .copy_from_slice(&frame.pixels[source..source + copy_w as usize]);
        }
    }

    let offset_x: f32 = -(full_w as f32) / 2.0;
    let offset_y: f32 = -(full_h as f32) / 2.0;

    Some(RenderedOverlay {
        key: smudge_key(key_name),
        rgba: full_rgba,
        source_indices: full_indices,
        width: full_w,
        height: full_h,
        offset_x,
        offset_y,
        draw_point_offset: [0; 2],
        extended: false,
        source: Some(SpriteSource {
            file: found_name,
            frame: 0,
            palette: palette.name.to_owned(),
        }),
    })
}

#[cfg(all(test, tests_render_a_r))]
#[path = "overlay_atlas_tibtre_tests.rs"]
mod tibtre_tests;

#[cfg(all(test, tests_render_a_r))]
#[path = "overlay_atlas_mirage_tests.rs"]
mod mirage_tests;

/// Shelf-pack rendered overlay sprites into a GPU texture atlas with
/// block-aligned linear-light zoom-out mipmaps.
fn pack_overlay_sprites(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    sprites: &[RenderedOverlay],
) -> OverlayAtlas {
    let preserve_hd_headroom = crate::render::hd_terrain::twin_available(device);
    let PackedOverlaySprites {
        rgba,
        mip_chain_rgba,
        source_indices,
        entries,
        pictures,
        width: atlas_width,
        height: atlas_height,
        mip_levels,
    } = pack_overlay_pixels_with_options(
        sprites,
        device.limits().max_texture_dimension_2d,
        preserve_hd_headroom,
        batch.world_mip_levels(),
    );
    let total_bytes = rgba.len() + mip_chain_rgba.len() + source_indices.len();
    log::info!(
        "Overlay atlas: {}x{} px ({:.1} MB, {} mip levels), {} sprites",
        atlas_width,
        atlas_height,
        total_bytes as f64 / (1024.0 * 1024.0),
        mip_levels,
        entries.len()
    );

    let texture: BatchTexture = if mip_levels > 1 {
        batch.create_mip_texture_on_device(
            device,
            queue,
            &rgba,
            &mip_chain_rgba,
            [atlas_width, atlas_height],
            mip_levels,
            Some(&source_indices),
        )
    } else {
        batch.create_texture_on_device(
            device,
            queue,
            &rgba,
            atlas_width,
            atlas_height,
            Some(&source_indices),
        )
    };
    drop(mip_chain_rgba);
    // Sprites whose hash exists in `objects/`. Header inspection & GPU
    // allocation are deferred until HD Art is turned ON (`OverlayHd4x::bind`).
    let hd4x = preserve_hd_headroom
        .then(|| {
            let candidates = candidates_4x(
                &entries,
                &rgba,
                &source_indices,
                [atlas_width, atlas_height],
                &crate::render::hd_terrain::pack_object_names(),
            );
            crate::render::hd_terrain::OverlayHd4x::new(candidates, [255, 0, 255])
        })
        .flatten();
    drop(source_indices);
    // The HD twin is made from the unmodified level-0 page (`hd_terrain::RgbaTwin`).
    let hd = preserve_hd_headroom
        .then(|| {
            crate::render::hd_terrain::RgbaTwin::new(
                "overlay atlas",
                rgba,
                [atlas_width, atlas_height],
                pictures,
                [255, 0, 255],
                true,
                mip_levels,
            )
        })
        .flatten();
    OverlayAtlas {
        texture,
        mip_levels,
        art_extent: crate::render::cell_window::ArtExtent::of(entries.values()),
        entries,
        zshapes: None,
        hd,
        hd4x,
    }
}

/// The sprites of a packed page (`rgba` and `source_indices`, `size` pixels)
/// that have a picture in the pack's `objects/` (`object_names`): overlays,
/// terrain objects and smudges alike. `OverlayHd4x` keeps those at 4x.
fn candidates_4x(
    entries: &LookupMap<OverlaySpriteKey, OverlaySpriteEntry>,
    rgba: &[u8],
    source_indices: &[u8],
    size: [u32; 2],
    object_names: &std::collections::HashSet<u64>,
) -> Vec<crate::render::hd_terrain::Overlay4xCandidate<OverlaySpriteKey, OverlaySpriteEntry>> {
    let mut candidates = Vec::new();
    if object_names.is_empty() {
        return candidates;
    }
    let [atlas_width, atlas_height] = size;
    let aw_usize = atlas_width as usize;
    for (key, entry) in entries {
        let w = entry.pixel_size[0] as u32;
        let h = entry.pixel_size[1] as u32;
        if w == 0 || h == 0 {
            continue;
        }
        let px = (entry.uv_origin[0] * atlas_width as f32).round() as u32;
        let py = (entry.uv_origin[1] * atlas_height as f32).round() as u32;
        if px + w > atlas_width || py + h > atlas_height {
            continue;
        }
        let mut spr_rgba = Vec::with_capacity((w * h * 4) as usize);
        for row in py..py + h {
            let start = ((row as usize) * aw_usize + px as usize) * 4;
            spr_rgba.extend_from_slice(&rgba[start..start + (w as usize) * 4]);
        }
        let hash = crate::render::hd_terrain::tile_hash(w, h, &spr_rgba);
        if !object_names.contains(&hash) {
            continue;
        }
        let mut spr_indices = Vec::with_capacity((w * h) as usize);
        for row in py..py + h {
            let start = (row as usize) * aw_usize + px as usize;
            spr_indices.extend_from_slice(&source_indices[start..start + w as usize]);
        }
        candidates.push(crate::render::hd_terrain::Overlay4xCandidate {
            key: key.clone(),
            entry: entry.clone(),
            hash,
            size: [w, h],
            indices: spr_indices,
        });
    }
    candidates
}

struct PackedOverlaySprites {
    rgba: Vec<u8>,
    mip_chain_rgba: Vec<u8>,
    source_indices: Vec<u8>,
    entries: LookupMap<OverlaySpriteKey, OverlaySpriteEntry>,
    /// Each sprite's origin and size, for the HD twin.
    pictures: Vec<([u32; 2], [u32; 2])>,
    width: u32,
    height: u32,
    mip_levels: u32,
}

/// One placement/copy owner for all atlas planes (unconstrained helper for tests).
#[cfg(all(test, tests_render_a_r))]
fn pack_overlay_pixels(sprites: &[RenderedOverlay], max_texture_dim: u32) -> PackedOverlaySprites {
    pack_overlay_pixels_with_options(sprites, max_texture_dim, false, MAX_MIP_LEVELS)
}

/// One placement/copy owner for all atlas planes, used by the real GPU upload.
fn pack_overlay_pixels_with_options(
    sprites: &[RenderedOverlay],
    max_texture_dim: u32,
    preserve_hd_headroom: bool,
    max_mip_levels: u32,
) -> PackedOverlaySprites {
    // The shelf plan preserves input order for equal heights. Break those
    // ties consistently so fractional zoom samples the same texel even when
    // a sprite lands very close to a pixel boundary.
    let mut sprites: Vec<_> = sprites.iter().collect();
    sprites.sort_by(|a, b| {
        a.key
            .name
            .cmp(&b.key.name)
            .then(a.key.frame.cmp(&b.key.frame))
    });
    let sizes: Vec<[u32; 2]> = sprites
        .iter()
        .map(|sprite| [sprite.width, sprite.height])
        .collect();
    // Terrain shadow stencils are consumed only via level-0 `source_indices`
    // in the shadow pass, so pack them tightly below the mipped body band.
    let needs_mips: Vec<bool> = sprites
        .iter()
        .map(|sprite| !sprite.key.name.starts_with(TERRAIN_SHADOW_PREFIX))
        .collect();
    let layout = atlas_mips::plan_atlas_layout(
        &sizes,
        atlas_mips::AtlasLayoutOptions {
            padding: atlas_growth::SPRITE_PADDING,
            max_mip_levels,
            max_texture_dim,
            preserve_hd_headroom,
            needs_mips: Some(&needs_mips),
            log_label: "Overlay atlas",
        },
    );
    let atlas_width = layout.width;
    let atlas_height = layout.height;
    let mip_levels = layout.mip_levels;
    let mut left_out = 0usize;

    let atlas_pixels = (atlas_width as usize) * (atlas_height as usize);
    let mut rgba: Vec<u8> = vec![0u8; atlas_pixels * 4];
    let (mut mip_chain_rgba, mip_level_ranges) =
        atlas_mips::allocate_mip_chain(atlas_width, atlas_height, mip_levels);
    let mut source_indices = vec![0u8; atlas_pixels];
    let mut entries: LookupMap<OverlaySpriteKey, OverlaySpriteEntry> =
        LookupMap::with_capacity_and_hasher(layout.placements.len(), Default::default());
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
    let mut pictures = Vec::with_capacity(layout.placements.len());
    let srgb_tables = (mip_levels > 1).then(SrgbTables::new);
    let mut scratch = SlotMipScratch::default();

    for placed in &layout.placements {
        let [px, py] = placed.origin;
        let spr = sprites[placed.index];
        let slot_size = layout.slot_sizes[placed.index];
        let w: u32 = spr.width;
        let h: u32 = spr.height;
        if py.saturating_add(h) > atlas_height || px.saturating_add(w) > atlas_width {
            left_out += 1;
            continue;
        }
        let expected_rgba = (w as usize).saturating_mul(h as usize).saturating_mul(4);
        if spr.rgba.len() == expected_rgba {
            pictures.push(([px, py], [w, h]));
        }

        let w_usize = w as usize;
        let h_usize = h as usize;
        let aw_usize = atlas_width as usize;
        let px_usize = px as usize;
        let py_usize = py as usize;
        for y in 0..h_usize {
            let src_px = y * w_usize;
            let dst_px = (py_usize + y) * aw_usize + px_usize;
            let src_start = src_px * 4;
            let src_end = src_start + w_usize * 4;
            let dst_start = dst_px * 4;
            let dst_end = dst_start + w_usize * 4;
            if src_end <= spr.rgba.len()
                && dst_end <= rgba.len()
                && src_px + w_usize <= spr.source_indices.len()
            {
                rgba[dst_start..dst_end].copy_from_slice(&spr.rgba[src_start..src_end]);
                source_indices[dst_px..dst_px + w_usize]
                    .copy_from_slice(&spr.source_indices[src_px..src_px + w_usize]);
            }
        }

        if needs_mips[placed.index]
            && let Some(tables) = &srgb_tables
        {
            scratch.build_slot_mips(
                SlotMipSource {
                    width: w,
                    height: h,
                    rgba: &spr.rgba,
                    mip_mask: &[],
                },
                SlotMipTarget {
                    atlas_size: [atlas_width, atlas_height],
                    origin: [px, py],
                    slot_size,
                    mip_levels,
                },
                tables,
                &mut mip_chain_rgba,
                &mip_level_ranges,
            );
        }

        entries.insert(
            spr.key.clone(),
            OverlaySpriteEntry {
                uv_origin: [px as f32 / aw, py as f32 / ah],
                uv_size: [w as f32 / aw, h as f32 / ah],
                pixel_size: [w as f32, h as f32],
                offset_x: spr.offset_x,
                offset_y: spr.offset_y,
                draw_point_offset: spr.draw_point_offset,
                extended: spr.extended,
                page: 0,
            },
        );
    }

    if left_out > 0 {
        log::error!(
            "Overlay atlas: {left_out} sprites past the {atlas_width}x{atlas_height} px page this GPU allows are left out"
        );
    }
    PackedOverlaySprites {
        rgba,
        mip_chain_rgba,
        source_indices,
        entries,
        pictures,
        width: atlas_width,
        height: atlas_height,
        mip_levels,
    }
}

#[cfg(any(test, feature = "test-support"))]
impl OverlayAtlas {
    pub fn from_test_texture(texture: BatchTexture) -> Self {
        Self {
            texture,
            mip_levels: 1,
            entries: LookupMap::default(),
            art_extent: Default::default(),
            zshapes: None,
            hd: None,
            hd4x: None,
        }
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    #[test]
    fn equal_height_overlays_keep_their_texels_when_input_order_changes() {
        use super::*;
        let sprite = |name: &str, frame, pixel| RenderedOverlay {
            key: OverlaySpriteKey {
                name: name.into(),
                frame,
            },
            rgba: vec![pixel, 0, 0, 255],
            source_indices: vec![pixel],
            width: 1,
            height: 1,
            offset_x: 0.0,
            offset_y: 0.0,
            draw_point_offset: [0; 2],
            extended: false,
            source: None,
        };
        let mut sprites = [
            sprite("ORE", 2, 1),
            sprite("GEM", 0, 2),
            sprite("ORE", 0, 3),
        ];
        let a = pack_overlay_pixels(&sprites, 64);
        sprites.reverse();
        let b = pack_overlay_pixels(&sprites, 64);
        assert_eq!(a.rgba, b.rgba);
        assert_eq!(a.source_indices, b.source_indices);
        for sprite in sprites {
            assert_eq!(
                a.entries[&sprite.key].uv_origin,
                b.entries[&sprite.key].uv_origin
            );
        }
    }

    #[test]
    fn static_extended_pair_preserves_source_indices_through_decode_and_atlas_copy() {
        use super::*;
        // Original TREE01 stored canvas/frame offsets; synthetic one-row RLE
        // payloads isolate index ownership, including nonzero black colors.
        let mut bytes = vec![0u8; 56];
        for (offset, value) in [(2, 155u16), (4, 155), (6, 2)] {
            bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
        }
        for (frame, x, y, payload) in [
            (0usize, 61u16, 1u16, vec![1u8, 0, 1, 240, 255]),
            (1, 79, 43, vec![0, 1, 1, 0, 1, 254]),
        ] {
            let h = 8 + frame * 24;
            for (off, value) in [(0, x), (2, y), (4, 4), (6, 1)] {
                bytes[h + off..h + off + 2].copy_from_slice(&value.to_le_bytes());
            }
            bytes[h + 8] = 3;
            let offset = bytes.len() as u32;
            bytes[h + 20..h + 24].copy_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&((payload.len() + 2) as u16).to_le_bytes());
            bytes.extend_from_slice(&payload);
        }
        let shp = ShpFile::from_bytes(&bytes).unwrap();
        let colors = Palette::from_bytes(&[0u8; 768]).unwrap();
        let palette = NamedPalette {
            colors: &colors,
            name: "isotem.pal",
        };
        let key = terrain_body_key("TREE01", 0);
        let body =
            render_decoded_overlay_frame(&shp, "tree01.tem", palette, key.clone(), 0, 0.0).unwrap();
        let shadow_key = terrain_shadow_key("TREE01", 0);
        let shadow =
            render_decoded_overlay_frame(&shp, "tree01.tem", palette, shadow_key.clone(), 1, 0.0)
                .unwrap();
        assert_eq!((body.offset_x, body.offset_y), (-16.0, -76.0));
        assert_eq!((shadow.offset_x, shadow.offset_y), (2.0, -34.0));
        assert_eq!(body.source_indices, [1, 0, 240, 255]);
        assert_eq!(shadow.source_indices, [0, 1, 0, 254]);
        assert_eq!(body.rgba[..8], [0, 0, 0, 255, 0, 0, 0, 0]);
        let packed = pack_overlay_pixels(&[body, shadow], 64);
        for (key, expected) in [(key, [1u8, 0, 240, 255]), (shadow_key, [0, 1, 0, 254])] {
            let entry = &packed.entries[&key];
            let x = (entry.uv_origin[0] * packed.width as f32).round() as usize;
            let y = (entry.uv_origin[1] * packed.height as f32).round() as usize;
            let start = y * packed.width as usize + x;
            assert_eq!(packed.source_indices[start..start + 4], expected);
            for (j, index) in expected.into_iter().enumerate() {
                assert_eq!(
                    packed.rgba[(start + j) * 4 + 3],
                    if index == 0 { 0 } else { 255 }
                );
            }
            assert_eq!(
                packed.source_indices[start + 4],
                0,
                "atlas padding must not become a stencil pixel"
            );
        }
    }

    use super::{
        MAX_OVERLAY_FRAME_COUNT, resolve_body_frame, stored_frame_offset, wall_body_frame_count,
    };

    #[test]
    fn wall_stored_frame_origin_preserves_authored_pixels_without_canvas_padding() {
        // Retail GAWALL.SHP, ra2.mix -> snow.mix: canvas 78x70;
        // frame 0 rect (17,17,42,43), frame 5 rect (12,23,50,40).
        // Its draw helper contributes -12 separately from canvas centering.
        assert_eq!(stored_frame_offset(78, 70, 17, 17, -12.0), (-22.0, -30.0));
        assert_eq!(stored_frame_offset(78, 70, 12, 23, -12.0), (-27.0, -24.0));
        // CC_Draw_Shape uses integer halves, including odd authored canvases.
        assert_eq!(stored_frame_offset(79, 71, 17, 17, -12.0), (-22.0, -30.0));
    }

    /// Frame table of a stock low-bridge SHP: 6 frames, art only in frame 1.
    ///
    /// Machine-derived from `LOBRDB10.des`, `LOBRDB13.des`, `LOBRDB23.des`,
    /// `LOBRDB25.des`, `LOBRDG10.des`, `LOBRDG23.tem` and `LOBRDB10.tem` — every
    /// low-bridge piece sampled across the desert and temperate theaters has the
    /// same shape.
    const LOW_BRIDGE_FRAME_SIZES: [(u16, u16); 6] =
        [(0, 0), (120, 70), (0, 0), (0, 0), (0, 0), (0, 0)];

    #[test]
    fn low_bridge_flank_columns_draw_nothing() {
        // A low bridge is three cells wide and the map pack stores the column
        // index in the cell's overlay-data byte: 0 = left flank, 1 = middle,
        // 2 = right flank (verified on `xlostlake.map`, 155 low-bridge cells
        // splitting 53/50/52 with the value tracking `x` across each row). Only
        // the middle column carries art; its single 120px-wide sprite covers the
        // whole row. Resolving the flanks to the populated frame drew the deck
        // three times, offset by a cell each way.
        assert_eq!(
            resolve_body_frame(0, &LOW_BRIDGE_FRAME_SIZES),
            None,
            "left flank must draw nothing"
        );
        assert_eq!(
            resolve_body_frame(1, &LOW_BRIDGE_FRAME_SIZES),
            Some(1),
            "middle column carries the deck sprite"
        );
        assert_eq!(
            resolve_body_frame(2, &LOW_BRIDGE_FRAME_SIZES),
            None,
            "right flank must draw nothing"
        );
    }

    #[test]
    fn missing_frames_draw_nothing_without_a_shadow_half_cap() {
        // GetFrameBounds69E7E9 checks the full count, not its body half.
        let wall: Vec<(u16, u16)> = vec![(30, 30); 16];
        assert_eq!(resolve_body_frame(15, &wall), Some(15));
        assert_eq!(resolve_body_frame(0x2F, &wall), None);
    }

    #[test]
    fn wall_preload_spans_every_reachable_damage_stage() {
        // [GAWALL] DamageLevels=3 (artmd.ini): the sim writes damage 0..2 into
        // the high nibble, so a fully damaged, fully connected segment asks for
        // frame 0x2F. Preloading only the first connectivity block (0..16) is
        // what makes a scratched wall miss its actual damage art.
        assert_eq!(wall_body_frame_count(3), 48);
        assert!(
            wall_body_frame_count(3) > 0x2F,
            "GAWALL damage stage 2 + all four neighbours must be preloaded"
        );
        // [GASAND]/[CAFNCB]/[CAFNCW]/[CAKRMW]/[CAFNCP] DamageLevels=2.
        assert_eq!(wall_body_frame_count(2), 32);
        assert!(wall_body_frame_count(2) > 0x1F);
        // An absent DamageLevels= still needs the whole connectivity block.
        assert_eq!(wall_body_frame_count(1), 16);
        assert_eq!(wall_body_frame_count(0), 16);
        // The overlay-data byte is a u8 — nothing past 255 is addressable.
        assert_eq!(wall_body_frame_count(i32::MAX), MAX_OVERLAY_FRAME_COUNT);
        assert_eq!(wall_body_frame_count(i32::MIN), 16);
    }

    /// A building whose art declares `Picture=` draws its rubble from the
    /// picture frame the SHP arm draws (0x0045F160's frame 3), placed as that
    /// stored SHP frame (CC_Draw_Shape 0x004AED70), lit by its index plane.
    #[test]
    fn rubble_picture_draws_the_frame_the_shp_arm_selects() {
        use super::*;
        use crate::render::picture_atlas::{GamePictureFrames, LIT_INDEX};
        use crate::rules::building_rubble::{RUBBLE_BODY_FRAME, RubbleArt};
        // Eight 8x2 frames; frame i draws one pixel at column i of row 1.
        let frames = (0..8u8)
            .map(|i| {
                let mut frame = vec![0u8; 8 * 2 * 4];
                let at = (8 + usize::from(i)) * 4;
                frame[at..at + 4].copy_from_slice(&[10 * i, 0, 0, 255]);
                frame
            })
            .collect();
        let picture = GamePictureFrames::shrink(
            crate::assets::picture_file::PictureFrames {
                width: 8,
                height: 2,
                frames,
            },
            None,
            None,
        )
        .unwrap();
        let art = RubbleArt {
            shp: "ruin.png".into(),
            body_frame: RUBBLE_BODY_FRAME,
            shadow_frame: 7,
            picture: Some(crate::rules::art_data::PictureDecl {
                file: "ruin.png".into(),
                size: None,
            }),
        };

        let sprite = render_rubble_picture(&picture, &art).unwrap();
        assert_eq!(sprite.key, rubble_key("ruin.png", RUBBLE_BODY_FRAME));
        assert_eq!((sprite.width, sprite.height), (1, 1));
        assert_eq!(sprite.rgba, [30, 0, 0, 255], "frame 3, not frame 0");
        assert_eq!(sprite.source_indices, [LIT_INDEX]);
        // Column 3 and row 1 less the canvas half (4, 1).
        assert_eq!((sprite.offset_x, sprite.offset_y), (-1.0, 0.0));
        assert_eq!(sprite.draw_point_offset, [1, 0]);
        assert!(!sprite.extended);
    }

    /// A TerrainType whose art declares `Picture=` draws its body stages and
    /// their second-half shadows from the picture as Terrain DrawIt
    /// (0x71C1B0) picks SHP frames: stage F and F + count/2.
    #[test]
    fn terrain_picture_pairs_each_stage_with_its_second_half_shadow() {
        use super::*;
        use crate::render::picture_atlas::GamePictureFrames;
        // Four 4x1 frames; frame i draws one pixel at column i.
        let frames = (0..4u8)
            .map(|i| {
                let mut frame = vec![0u8; 4 * 4];
                let at = usize::from(i) * 4;
                frame[at..at + 4].copy_from_slice(&[10 * (i + 1), 0, 0, 255]);
                frame
            })
            .collect();
        let picture = GamePictureFrames::shrink(
            crate::assets::picture_file::PictureFrames {
                width: 4,
                height: 1,
                frames,
            },
            None,
            None,
        )
        .unwrap();
        let tree = TerrainObjectType::from_ini_section_with_tree_strength(
            "TREE",
            crate::rules::ini_parser::IniFile::from_str("[TREE]\nStrength=1\n")
                .section("TREE")
                .unwrap(),
            1,
        );

        let sprites = render_terrain_picture(&picture, &tree);
        let red = |key: OverlaySpriteKey| {
            sprites
                .iter()
                .find(|sprite| sprite.key == key)
                .map(|sprite| sprite.rgba[0])
        };
        assert_eq!(sprites.len(), 4);
        assert_eq!(red(terrain_body_key("TREE", 0)), Some(10));
        assert_eq!(red(terrain_shadow_key("TREE", 0)), Some(30));
        assert_eq!(red(terrain_body_key("TREE", 1)), Some(20));
        assert_eq!(red(terrain_shadow_key("TREE", 1)), Some(40));
    }

    #[test]
    fn wall_house_remap_variants_bake_only_when_frame_uses_remap_indices() {
        use super::*;
        use crate::assets::pal_file::Color;

        let make_single_frame_shp = |pixels: [u8; 4]| -> ShpFile {
            let mut bytes = vec![0u8; 32];
            for (offset, value) in [(2, 4u16), (4, 1), (6, 1)] {
                bytes[offset..offset + 2].copy_from_slice(&value.to_le_bytes());
            }
            for (off, value) in [(0, 0u16), (2, 0), (4, 4), (6, 1)] {
                bytes[8 + off..8 + off + 2].copy_from_slice(&value.to_le_bytes());
            }
            bytes[8 + 8] = 1; // uncompressed frame
            let offset = bytes.len() as u32;
            bytes[8 + 20..8 + 24].copy_from_slice(&offset.to_le_bytes());
            bytes.extend_from_slice(&pixels);
            ShpFile::from_bytes(&bytes).unwrap()
        };

        // Base palette: index 16 is grey, index 15 & 32 are fixed stone shades.
        let mut raw_pal = [0u8; 768];
        raw_pal[15 * 3..15 * 3 + 3].copy_from_slice(&[20, 20, 20]);
        raw_pal[16 * 3..16 * 3 + 3].copy_from_slice(&[30, 30, 30]);
        raw_pal[32 * 3..32 * 3 + 3].copy_from_slice(&[40, 40, 40]);
        let base_colors = Palette::from_bytes(&raw_pal).unwrap();
        let base_palette = NamedPalette {
            colors: &base_colors,
            name: "unittem.pal",
        };
        let red_ramp = [Color::rgb(240, 10, 20); 16];
        let blue_ramp = [Color::rgb(10, 40, 240); 16];
        let remapped = vec![
            (HouseColorIndex(1), base_colors.with_house_colors(&red_ramp)),
            (
                HouseColorIndex(2),
                base_colors.with_house_colors(&blue_ramp),
            ),
        ];

        assert!(!frame_uses_house_remap(&[0, 15, 32, 255]));
        assert!(frame_uses_house_remap(&[0, 16, 32, 0]));
        assert!(frame_uses_house_remap(&[0, 31, 0, 0]));

        // Plain stone wall (no indices in 16..32): emits only the base sprite.
        let stone_shp = make_single_frame_shp([0, 15, 32, 15]);
        let stone_key = OverlaySpriteKey {
            name: "GAWALL".into(),
            frame: 0,
        };
        let stone_sprites = render_decoded_wall_frame_variants(
            &stone_shp,
            "gawall.shp",
            base_palette,
            &remapped,
            &stone_key,
            0,
            -12.0,
        );
        assert_eq!(stone_sprites.len(), 1);
        assert_eq!(stone_sprites[0].key, stone_key);

        // Remapped wall (index 16 present): emits base + one sprite per house color.
        let yuri_shp = make_single_frame_shp([0, 15, 16, 32]);
        let yuri_key = OverlaySpriteKey {
            name: "GAFWLL".into(),
            frame: 5,
        };
        let yuri_sprites = render_decoded_wall_frame_variants(
            &yuri_shp,
            "gafwll.shp",
            base_palette,
            &remapped,
            &yuri_key,
            0,
            -12.0,
        );
        assert_eq!(yuri_sprites.len(), 3);
        assert_eq!(yuri_sprites[0].key, yuri_key);
        assert!(yuri_sprites[0].source.is_some());
        assert!(include_in_hd_dump(&yuri_sprites[0].key));
        let red_spr = yuri_sprites
            .iter()
            .find(|s| s.key == wall_remapped_key("GAFWLL", 5, HouseColorIndex(1)))
            .expect("red remapped wall sprite");
        let blue_spr = yuri_sprites
            .iter()
            .find(|s| s.key == wall_remapped_key("GAFWLL", 5, HouseColorIndex(2)))
            .expect("blue remapped wall sprite");
        assert!(red_spr.source.is_none());
        assert!(blue_spr.source.is_none());
        assert!(!include_in_hd_dump(&red_spr.key));
        assert!(!include_in_hd_dump(&blue_spr.key));
        assert!(!include_in_hd_dump(&terrain_shadow_key("TREE01", 0)));
        assert_eq!(red_spr.source_indices, [0, 15, 16, 32]);
        assert_eq!(blue_spr.source_indices, [0, 15, 16, 32]);
        // Pixel 2 (index 16) takes each house's ramp; pixel 1 (index 15) stays unchanged.
        assert_eq!(&red_spr.rgba[8..12], &[240, 10, 20, 255]);
        assert_eq!(&blue_spr.rgba[8..12], &[10, 40, 240, 255]);
        assert_eq!(&red_spr.rgba[4..8], &yuri_sprites[0].rgba[4..8]);
        assert_eq!(&blue_spr.rgba[4..8], &yuri_sprites[0].rgba[4..8]);
    }

    #[test]
    fn wall_picture_remap_variants_bake_only_when_mask_marks_house_pixels() {
        use super::*;
        use crate::render::picture_atlas::GamePictureFrames;
        use crate::rules::color_scheme::ColorSchemeEntry;
        use crate::rules::house_colors::HouseColorRamps;

        let pic_frames = crate::assets::picture_file::PictureFrames {
            width: 2,
            height: 1,
            frames: vec![vec![255, 255, 255, 255, 100, 100, 100, 255]],
        };
        let house_mask = crate::assets::picture_file::PictureFrames {
            width: 2,
            height: 1,
            // Red >= 128 marks pixel 0 as house-colour; pixel 1 is plain.
            frames: vec![vec![255, 0, 0, 255, 0, 0, 0, 255]],
        };
        let unmasked = GamePictureFrames::shrink(pic_frames.clone(), None, None).unwrap();
        let masked = GamePictureFrames::shrink(pic_frames, Some(&house_mask), None).unwrap();

        let ramps = HouseColorRamps::from_schemes(&[
            ColorSchemeEntry {
                name: "Red".into(),
                hsv: [0, 255, 255],
            },
            ColorSchemeEntry {
                name: "Blue".into(),
                hsv: [170, 255, 255],
            },
        ]);
        let colors = [HouseColorIndex(0), HouseColorIndex(1)];
        let key = OverlaySpriteKey {
            name: "GAFWLL".into(),
            frame: 0,
        };

        let plain_sprites =
            render_picture_overlay_variants(&unmasked, &key, 0, -12.0, &colors, &ramps);
        assert_eq!(plain_sprites.len(), 1);
        assert_eq!(plain_sprites[0].key, key);

        let remapped_sprites =
            render_picture_overlay_variants(&masked, &key, 0, -12.0, &colors, &ramps);
        assert_eq!(remapped_sprites.len(), 3);
        let red_spr = remapped_sprites
            .iter()
            .find(|s| s.key == wall_remapped_key("GAFWLL", 0, HouseColorIndex(0)))
            .expect("red wall picture variant");
        let blue_spr = remapped_sprites
            .iter()
            .find(|s| s.key == wall_remapped_key("GAFWLL", 0, HouseColorIndex(1)))
            .expect("blue wall picture variant");
        assert_ne!(&red_spr.rgba[..4], &blue_spr.rgba[..4]);
        assert_eq!(&red_spr.rgba[4..8], &blue_spr.rgba[4..8]);
    }

    #[test]
    fn static_crumbling_terrain_preloads_all_crumble_frames() {
        use super::*;
        use crate::render::picture_atlas::GamePictureFrames;

        let pic_frames = crate::assets::picture_file::PictureFrames {
            width: 2,
            height: 2,
            // 8 frames -> half = 4 body frames + 4 shadow frames.
            frames: vec![vec![200u8; 16]; 8],
        };
        let frames = GamePictureFrames::shrink(pic_frames, None, None).unwrap();

        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [TerrainTypes]\n0=CRUMBLE01\n1=PLAIN01\n\
             [CRUMBLE01]\nHasCrumblingFrames=yes\n\
             [PLAIN01]\n",
        ))
        .expect("crumbling rules");
        assert!(rules.phobos());
        let crumbling = rules
            .terrain_object_type_case_insensitive("CRUMBLE01")
            .expect("CRUMBLE01");
        assert!(!crumbling.is_animated && crumbling.has_crumbling_frames);
        let sprites = render_terrain_picture(&frames, crumbling);
        assert_eq!(
            sprites.len(),
            8,
            "static HasCrumblingFrames=yes terrain must preload all 0..half body+shadow frames"
        );
        for stage in 0..4 {
            assert!(sprites.iter().any(|s| s.key == terrain_body_key("CRUMBLE01", stage)));
            assert!(sprites.iter().any(|s| s.key == terrain_shadow_key("CRUMBLE01", stage)));
        }

        let plain = rules
            .terrain_object_type_case_insensitive("PLAIN01")
            .expect("PLAIN01");
        assert!(!plain.is_animated && !plain.has_crumbling_frames);
        let plain_sprites = render_terrain_picture(&frames, plain);
        assert_eq!(plain_sprites.len(), 4, "plain static terrain stays on 0..2");
    }

    #[test]
    fn phobos_terrain_minimap_color_stays_none_when_phobos_is_off() {
        use crate::rules::ini_parser::IniFile;
        use crate::rules::ruleset::RuleSet;

        let rules_off = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=no\n[TerrainTypes]\n0=TREE01\n[TREE01]\nMinimapColor=12,34,56\n",
        ))
        .expect("stock rules");
        assert!(!rules_off.phobos());
        assert_eq!(
            rules_off
                .terrain_object_type_case_insensitive("TREE01")
                .expect("TREE01")
                .minimap_color,
            None,
            "MinimapColor must stay cleared when Phobos is OFF"
        );

        let rules_on = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nPhobos=yes\n[TerrainTypes]\n0=TREE01\n[TREE01]\nMinimapColor=12,34,56\n",
        ))
        .expect("phobos rules");
        assert!(rules_on.phobos());
        assert_eq!(
            rules_on
                .terrain_object_type_case_insensitive("TREE01")
                .expect("TREE01")
                .minimap_color,
            Some([12, 34, 56]),
            "MinimapColor must stay active when Phobos is ON"
        );
    }

    fn test_overlay_sprite(
        name: &str,
        frame: u16,
        width: u32,
        height: u32,
        color_at: impl Fn(u32, u32) -> Option<[u8; 3]>,
        outside_rgb: [u8; 3],
    ) -> super::RenderedOverlay {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        let mut source_indices = Vec::with_capacity((width * height) as usize);
        for y in 0..height {
            for x in 0..width {
                if let Some([r, g, b]) = color_at(x, y) {
                    rgba.extend_from_slice(&[r, g, b, 255]);
                    source_indices.push(1);
                } else {
                    rgba.extend_from_slice(&[outside_rgb[0], outside_rgb[1], outside_rgb[2], 0]);
                    source_indices.push(0);
                }
            }
        }
        super::RenderedOverlay {
            key: super::OverlaySpriteKey {
                name: name.into(),
                frame: i32::from(frame),
            },
            rgba,
            source_indices,
            width,
            height,
            offset_x: 0.0,
            offset_y: 0.0,
            draw_point_offset: [0; 2],
            extended: false,
            source: None,
        }
    }

    /// Overlay mipmaps align every sprite slot to `2^(mip_levels - 1)`, isolate
    /// adjacent contrasting sprites, keep transparent background colors out of
    /// every mip level, preserve unmodified level-0 RGBA/indices, and average in
    /// linear light.
    #[test]
    fn overlay_mip_chain_is_block_aligned_isolated_and_linear_light() {
        use super::*;
        use crate::render::atlas_mips::{linear_to_srgb_u8, mip_level_slice};

        let red = [230u8, 30, 25];
        let green = [35u8, 195, 55];
        let blue = [25u8, 60, 225];
        let in_diamond = |w: u32, h: u32, x: u32, y: u32| {
            let row_w = if y + 1 >= h {
                0
            } else {
                4 * (y + 1).min(h - 1 - y)
            };
            let x0 = w.saturating_sub(row_w) / 2;
            row_w > 0 && x >= x0 && x < x0 + row_w
        };
        let sprites = [
            test_overlay_sprite(
                "RED_ORE",
                0,
                60,
                30,
                |x, y| in_diamond(60, 30, x, y).then_some(red),
                [255, 0, 255],
            ),
            test_overlay_sprite(
                "GREEN_TREE",
                0,
                40,
                40,
                |x, y| ((8..32).contains(&x) && (8..32).contains(&y)).then_some(green),
                [255, 0, 255],
            ),
            test_overlay_sprite(
                "BLUE_GEM",
                0,
                60,
                30,
                |x, y| in_diamond(60, 30, x, y).then_some(blue),
                [0, 0, 0],
            ),
            test_overlay_sprite(
                "CHECKER_BRIDGE",
                0,
                48,
                32,
                |x, y| {
                    ((4..44).contains(&x) && (4..28).contains(&y)).then_some(if (x + y) % 2 == 0 {
                        [255, 255, 255]
                    } else {
                        [0, 0, 0]
                    })
                },
                [255, 0, 255],
            ),
        ];

        let packed = pack_overlay_pixels(&sprites, 4096);
        assert_eq!(packed.mip_levels, MAX_MIP_LEVELS);
        let align = 1u32 << (packed.mip_levels - 1);
        assert_eq!(packed.width % align, 0);
        assert_eq!(packed.height % align, 0);

        for (spr, expected_solid) in [
            (&sprites[0], Some(red)),
            (&sprites[1], Some(green)),
            (&sprites[2], Some(blue)),
            (&sprites[3], None),
        ] {
            let entry = &packed.entries[&spr.key];
            let px = (entry.uv_origin[0] * packed.width as f32).round() as u32;
            let py = (entry.uv_origin[1] * packed.height as f32).round() as u32;
            assert_eq!(px % align, 0);
            assert_eq!(py % align, 0);
            let sw = (spr.width + atlas_growth::SPRITE_PADDING).next_multiple_of(align);
            let sh = (spr.height + atlas_growth::SPRITE_PADDING).next_multiple_of(align);

            // Base RGBA and source_indices remain exact level-0 copies.
            for y in 0..spr.height as usize {
                for x in 0..spr.width as usize {
                    let src = y * spr.width as usize + x;
                    let dst = (py as usize + y) * packed.width as usize + (px as usize + x);
                    assert_eq!(&packed.rgba[dst * 4..dst * 4 + 4], &spr.rgba[src * 4..src * 4 + 4]);
                    assert_eq!(packed.source_indices[dst], spr.source_indices[src]);
                }
            }

            if let Some(rgb) = expected_solid {
                for level in 0..packed.mip_levels {
                    let aw = (packed.width >> level) as usize;
                    let ox = (px >> level) as usize;
                    let oy = (py >> level) as usize;
                    let lw = (sw >> level) as usize;
                    let lh = (sh >> level) as usize;
                    let buf = mip_level_slice(&packed.mip_chain_rgba, packed.width, packed.height, level);
                    for y in 0..lh {
                        for x in 0..lw {
                            let dst = ((oy + y) * aw + (ox + x)) * 4;
                            assert_eq!(
                                &buf[dst..dst + 4],
                                &[rgb[0], rgb[1], rgb[2], 255],
                                "sprite={} level={level} ({x},{y})",
                                spr.key.name
                            );
                        }
                    }
                }
            } else {
                // Linear mean of sRGB 0 and 255 is 0.5 -> sRGB 188 (not 128).
                let expected = linear_to_srgb_u8(0.5);
                for level in 1..packed.mip_levels {
                    let aw = (packed.width >> level) as usize;
                    let ox = (px >> level) as usize;
                    let oy = (py >> level) as usize;
                    let cx = ox + ((sw >> level) as usize) / 2;
                    let cy = oy + ((sh >> level) as usize) / 2;
                    let buf = mip_level_slice(&packed.mip_chain_rgba, packed.width, packed.height, level);
                    let got = buf[(cy * aw + cx) * 4];
                    assert!(
                        got.abs_diff(expected) <= 2,
                        "checker level {level}: expected linear mean ~{expected}, got {got}"
                    );
                }
            }
        }
    }

    /// A crater with a picture in `objects/` goes to the 4x page like any
    /// other overlay; a sprite the pack has nothing for does not.
    #[test]
    fn smudges_with_a_pack_picture_are_4x_candidates() {
        use super::*;

        let crater_shape = |x: u32, y: u32| (x >= y).then_some([90, 60, 30]);
        let mut crater = test_overlay_sprite("CRATER01", 0, 12, 6, crater_shape, [0; 3]);
        crater.key = smudge_key("CRATER01");
        let ore = test_overlay_sprite("TIB01", 0, 8, 4, |_, _| Some([200, 160, 40]), [0; 3]);
        let rock = test_overlay_sprite("ROCK", 0, 10, 10, |_, _| Some([80, 80, 80]), [0; 3]);
        let in_pack = [&crater, &ore]
            .map(|s| crate::render::hd_terrain::tile_hash(s.width, s.height, &s.rgba))
            .into();
        let sprites = [crater, ore, rock];
        let packed = pack_overlay_pixels(&sprites, 4096);
        let found = candidates_4x(
            &packed.entries,
            &packed.rgba,
            &packed.source_indices,
            [packed.width, packed.height],
            &in_pack,
        );
        assert_eq!(found.len(), 2);
        for sprite in &sprites[..2] {
            let candidate = found.iter().find(|c| c.key == sprite.key).unwrap();
            assert_eq!(candidate.size, [sprite.width, sprite.height]);
            assert_eq!(candidate.indices, sprite.source_indices);
        }
    }

    /// Tight GPU texture limits step overlay mip levels down and fall back to
    /// single-level cleanly without dropping sprites.
    #[test]
    fn overlay_mip_steps_down_cleanly_under_constrained_gpu_limit() {
        use super::*;

        let sprites: Vec<_> = (0..36u16)
            .map(|i| test_overlay_sprite("SMUDGE", i, 40, 30, |_, _| Some([120, 100, 80]), [0; 3]))
            .collect();
        let stepped = pack_overlay_pixels(&sprites, 256);
        assert_eq!(stepped.entries.len(), 36);
        assert_eq!(stepped.mip_levels, 5);
        assert!(stepped.width <= 256 && stepped.height <= 256);

        let single_sprite = [test_overlay_sprite(
            "BIG",
            0,
            64,
            32,
            |_, _| Some([90, 140, 200]),
            [0; 3],
        )];
        let fallback = pack_overlay_pixels(&single_sprite, 64);
        assert_eq!(fallback.entries.len(), 1);
        assert_eq!(fallback.mip_levels, 1);
        assert!(fallback.mip_chain_rgba.is_empty());

        // With preserve_hd_headroom=true at max_dim=512 (hd_limit=256), the
        // same 36 sprites step down to 5 mip levels so the 2x HD twin stays <= 512.
        let hd_stepped = pack_overlay_pixels_with_options(&sprites, 512, true, MAX_MIP_LEVELS);
        assert_eq!(hd_stepped.entries.len(), 36);
        assert_eq!(hd_stepped.mip_levels, 5);
        assert!(hd_stepped.width * 2 <= 512 && hd_stepped.height * 2 <= 512);

        // Terrain shadow stencils pack tightly below mipped body sprites while
        // preserving exact level-0 indices and shrinking total atlas area.
        let mut mixed = vec![test_overlay_sprite(
            "ORE01",
            0,
            60,
            30,
            |_, _| Some([210, 175, 45]),
            [0; 3],
        )];
        for i in 0..80i32 {
            mixed.push(RenderedOverlay {
                key: terrain_shadow_key("TREE", i),
                rgba: [0, 0, 0, 255].repeat(8 * 8),
                source_indices: vec![1; 8 * 8],
                width: 8,
                height: 8,
                offset_x: 0.0,
                offset_y: 0.0,
                draw_point_offset: [0; 2],
                extended: false,
                source: None,
            });
        }
        let packed_mixed = pack_overlay_pixels(&mixed, 4096);
        assert_eq!(packed_mixed.mip_levels, MAX_MIP_LEVELS);
        assert_eq!(packed_mixed.entries.len(), mixed.len());
        let mixed_area = u64::from(packed_mixed.width) * u64::from(packed_mixed.height);
        // Uniform 32x32 alignment for 80 shadows alone would exceed 80 * 1024 = 81_920 px^2.
        assert!(
            mixed_area < 25_000,
            "expected compact two-band overlay atlas, got {}x{} ({mixed_area})",
            packed_mixed.width,
            packed_mixed.height
        );
        let shadow_entry = &packed_mixed.entries[&terrain_shadow_key("TREE", 0)];
        let sx = (shadow_entry.uv_origin[0] * packed_mixed.width as f32).round() as usize;
        let sy = (shadow_entry.uv_origin[1] * packed_mixed.height as f32).round() as usize;
        assert_eq!(
            packed_mixed.source_indices[sy * packed_mixed.width as usize + sx],
            1
        );
    }

    fn overlay_test_gpu() -> (wgpu::Device, wgpu::Queue) {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = crate::render::gpu::block_on(instance.request_adapter(
            &wgpu::RequestAdapterOptions {
                compatible_surface: None,
                ..Default::default()
            },
        ))
        .expect("explicit GPU regression test requires a wgpu adapter");
        crate::render::gpu::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("Overlay atlas mipmap test device"),
            ..Default::default()
        }))
        .expect("request offscreen test device")
    }

    fn render_overlay_instances(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &mut super::BatchRenderer,
        texture: &super::BatchTexture,
        instances: &[crate::render::batch::SpriteInstance],
        size: [u32; 2],
        zoom: f32,
        use_zsprite: bool,
    ) -> Vec<[u8; 4]> {
        use std::time::Duration;
        use wgpu::util::DeviceExt;

        let format = batch.target_format();
        batch.write_camera(
            queue,
            crate::render::batch::CameraUniform {
                screen_size: [size[0] as f32, size[1] as f32],
                camera_pos: [0.0, 0.0],
                zoom,
                world_origin_y: 0.0,
                world_height: 512.0,
                _pad: 0.0,
                native_z_origin_y: 0.0,
                native_z_pan: 0.0,
                subpixel_offset: [0.0; 2],
            },
        );
        let extent = wgpu::Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        };
        let color = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Overlay mip test color"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let depth = device.create_texture(&wgpu::TextureDescriptor {
            texture_binding_view_dimension: None,
            label: Some("Overlay mip test depth"),
            size: extent,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let color_view = color.create_view(&Default::default());
        let depth_view = depth.create_view(&Default::default());
        let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("Overlay mip test instances"),
            contents: bytemuck::cast_slice(instances),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("Overlay mip test pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    depth_slice: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(crate::render::native_z::STORED_DEPTH_CLEAR),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if use_zsprite {
                batch.draw_zsprite_range(
                    &mut pass,
                    texture,
                    batch.default_zshape_bind_group(),
                    &buffer,
                    0,
                    instances.len() as u32,
                    true,
                );
            } else {
                batch.draw_with_buffer_no_depth(
                    &mut pass,
                    texture,
                    &buffer,
                    instances.len() as u32,
                );
            }
        }
        let readback = crate::render::frame_readback::PendingTextureReadback::encode(
            device, &mut encoder, &color, format, size[0], size[1],
        )
        .expect("encode readback");
        let submission = queue.submit([encoder.finish()]);
        readback
            .finish(device, submission, Duration::from_secs(10))
            .expect("finish readback")
            .as_chunks::<4>()
            .0
            .iter()
            .map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]])
            .collect()
    }

    /// OverlayAtlas sprites stay pixel-exact at >= 100% zoom (and inside zoom
    /// slack) across both batch (smudges) and zsprite (overlays/bridges/rubble)
    /// shaders, and filter smoothly in linear light with crisp cutouts and zero
    /// bleed from transparent corners or neighboring atlas sprites down to
    /// deep zoom-out.
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn gpu_overlay_mips_exact_at_100_smooth_steady_brightness_and_bleed_free_below_100() {
        use super::*;
        use crate::render::atlas_mips::{linear_to_srgb_u8, srgb_decode_channel};

        let (device, queue) = overlay_test_gpu();
        let mut batch = BatchRenderer::new_with_device(
            &device,
            &queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );
        let dark = [40u8, 40, 40];
        let bright = [220u8, 220, 220];
        let green = [45u8, 185, 65];
        let sprites = [
            test_overlay_sprite("A_RED", 0, 48, 48, |_, _| Some([255, 0, 0]), [255, 0, 255]),
            test_overlay_sprite(
                "B_CHECKER",
                0,
                48,
                48,
                |x, y| {
                    ((8..40).contains(&x) && (8..40).contains(&y)).then_some(if (x + y) % 2 == 0 {
                        bright
                    } else {
                        dark
                    })
                },
                [255, 0, 255],
            ),
            test_overlay_sprite(
                "C_GREEN",
                0,
                48,
                48,
                |x, y| ((8..40).contains(&x) && (8..40).contains(&y)).then_some(green),
                [255, 0, 255],
            ),
            test_overlay_sprite("D_BLUE", 0, 48, 48, |_, _| Some([0, 0, 255]), [255, 255, 0]),
            // Include non-mipped terrain shadows alongside mipped bodies to exercise
            // two-band packing and verify zero cross-band bleed on the GPU.
            RenderedOverlay {
                key: terrain_shadow_key("TREE01", 0),
                rgba: [255, 0, 255, 255].repeat(16 * 16),
                source_indices: vec![1; 16 * 16],
                width: 16,
                height: 16,
                offset_x: 0.0,
                offset_y: 0.0,
                draw_point_offset: [0; 2],
                extended: false,
                source: None,
            },
        ];
        let atlas = pack_overlay_sprites(&device, &queue, &batch, &sprites);
        assert_eq!(atlas.mip_level_count(), MAX_MIP_LEVELS);

        let checker_entry = atlas
            .get(&OverlaySpriteKey {
                name: "B_CHECKER".into(),
                frame: 0,
            })
            .expect("checker entry");
        let green_entry = atlas
            .get(&OverlaySpriteKey {
                name: "C_GREEN".into(),
                frame: 0,
            })
            .expect("green entry");

        let make_inst = |entry: &OverlaySpriteEntry, pl| crate::render::batch::SpriteInstance {
            position: [0.0, 0.0],
            size: entry.pixel_size,
            uv_origin: entry.uv_origin,
            uv_size: entry.uv_size,
            depth: 0.5,
            tint: [1.0; 3],
            alpha: 1.0,
            z_adjust: -30.0,
            palette_light: pl,
            ..Default::default()
        };

        let light = crate::render::palette_light::PaletteLight::default();
        let native_light =
            crate::render::palette_light::PaletteLight::new([1000; 3], 53, 1000, false);
        let expected_linear = 0.5
            * (srgb_decode_channel(bright[0] as f32 / 255.0)
                + srgb_decode_channel(dark[0] as f32 / 255.0));
        let expected_srgb = linear_to_srgb_u8(expected_linear);

        for use_zsprite in [false, true] {
            // 1. 100% zoom and slack (1.0 - 5e-5) stay pixel-exact with crisp black cutout.
            let inst_100 = make_inst(checker_entry, light);
            for zoom in [1.0f32, 1.0 - 5e-5] {
                let px = render_overlay_instances(
                    &device,
                    &queue,
                    &mut batch,
                    &atlas.texture,
                    &[inst_100],
                    [48, 48],
                    zoom,
                    use_zsprite,
                );
                assert_eq!(px[0], [0, 0, 0, 255], "zsprite={use_zsprite} zoom={zoom} cutout");
                assert_eq!(px[24 * 48 + 24][0], bright[0]);
                assert_eq!(px[24 * 48 + 25][0], dark[0]);
            }

            // 2. 200% zoom stays pixel-exact 2x2 blocks, while fractional 150%
            // zoom applies sharp bilinear cleanly with zero neighbor bleed.
            let px_200 = render_overlay_instances(
                &device,
                &queue,
                &mut batch,
                &atlas.texture,
                &[inst_100],
                [96, 96],
                2.0,
                use_zsprite,
            );
            assert_eq!(px_200[48 * 96 + 48][0], bright[0]);
            assert_eq!(px_200[48 * 96 + 49][0], bright[0]);
            assert_eq!(px_200[48 * 96 + 50][0], dark[0]);

            let px_150 = render_overlay_instances(
                &device,
                &queue,
                &mut batch,
                &atlas.texture,
                &[inst_100],
                [72, 72],
                1.5,
                use_zsprite,
            );
            assert_eq!(px_150[0], [0, 0, 0, 255], "zsprite={use_zsprite} 1.5x cutout");
            let mut saw_seam_blend = false;
            for p in &px_150 {
                assert!(
                    p[0].abs_diff(p[1]) <= 2 && p[1].abs_diff(p[2]) <= 2,
                    "zsprite={use_zsprite} 1.5x bleed into neutral checker: {p:?}"
                );
                if p[0] > dark[0] + 20 && p[0] < bright[0] - 20 {
                    saw_seam_blend = true;
                }
            }
            assert!(
                saw_seam_blend,
                "zsprite={use_zsprite} 1.5x sharp bilinear should blend 1px seams"
            );

            // 3. 50% and 25% zoom smoothly filter checkerboard with steady linear brightness.
            for (zoom, out_size, center) in [
                (0.5f32, [24u32, 24], [12u32, 12]),
                (0.25f32, [12u32, 12], [6u32, 6]),
            ] {
                for pl in [light, native_light] {
                    let inst = make_inst(checker_entry, pl);
                    let px = render_overlay_instances(
                        &device,
                        &queue,
                        &mut batch,
                        &atlas.texture,
                        &[inst],
                        out_size,
                        zoom,
                        use_zsprite,
                    );
                    assert_eq!(px[0], [0, 0, 0, 255], "zsprite={use_zsprite} zoom={zoom} cutout");
                    let c = px[(center[1] * out_size[0] + center[0]) as usize];
                    let tol = if pl == light { 3 } else { 8 };
                    assert!(
                        c[0].abs_diff(expected_srgb) <= tol && c[0].abs_diff(c[1]) <= 2,
                        "zsprite={use_zsprite} zoom={zoom} pl={pl:?} expected ~{expected_srgb}, got {c:?}"
                    );
                }
            }

            // 4. Solid green sprite surrounded by magenta corners & red/blue neighbors
            // has zero bleed across deep zoom levels down to 3.125%.
            let green_inst = make_inst(green_entry, light);
            for zoom in [0.5f32, 0.25, 0.125, 0.0625, 0.03125] {
                let out_w = ((48.0 * zoom).ceil() as u32).max(2);
                let out_h = ((48.0 * zoom).ceil() as u32).max(2);
                let px = render_overlay_instances(
                    &device,
                    &queue,
                    &mut batch,
                    &atlas.texture,
                    &[green_inst],
                    [out_w, out_h],
                    zoom,
                    use_zsprite,
                );
                let mut covered = 0usize;
                for p in &px {
                    if *p == [0, 0, 0, 255] {
                        continue;
                    }
                    covered += 1;
                    assert!(
                        p[0].abs_diff(green[0]) <= 1
                            && p[1].abs_diff(green[1]) <= 1
                            && p[2].abs_diff(green[2]) <= 1,
                        "zsprite={use_zsprite} zoom={zoom} bleed into green sprite: {p:?}"
                    );
                }
                assert!(covered > 0, "zsprite={use_zsprite} zoom={zoom} drew no green pixels");
            }
        }
    }

    fn make_radar_color_shp(frame_colors: &[[u8; 3]]) -> Vec<u8> {
        let count = frame_colors.len();
        let header_end = 8 + count * 24;
        let mut bytes = vec![0u8; header_end];
        bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
        bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
        bytes[6..8].copy_from_slice(&(count as u16).to_le_bytes());
        for (i, &[r, g, b]) in frame_colors.iter().enumerate() {
            let h = 8 + i * 24;
            bytes[h + 4..h + 6].copy_from_slice(&1u16.to_le_bytes());
            bytes[h + 6..h + 8].copy_from_slice(&1u16.to_le_bytes());
            bytes[h + 8] = 1; // uncompressed 1x1 frame
            bytes[h + 12] = r;
            bytes[h + 13] = g;
            bytes[h + 14] = b;
            let offset = bytes.len() as u32;
            bytes[h + 20..h + 24].copy_from_slice(&offset.to_le_bytes());
            bytes.push(1);
        }
        bytes
    }

    fn overlay_radar_test_fixture() -> (
        crate::map::source::test_support::TestDirectory,
        super::AssetManager,
        super::OverlayTypeRegistry,
        super::ArtRegistry,
        super::BTreeMap<super::OverlayId, String>,
    ) {
        use super::*;
        use crate::rules::ini_parser::IniFile;

        let mut ini = String::from("[Animations]\n0=OREANIM\n[OverlayTypes]\n");
        for id in 0u16..=127 {
            let name = match id {
                0 => "PALET01".to_string(),
                1 => "NOSHP01".to_string(),
                2 => "NOCOLOR".to_string(),
                3 => "TIB01".to_string(),
                24 => "BRIDGE1".to_string(),
                127 => "SWAPOV".to_string(),
                _ => format!("PAD{id:03}"),
            };
            ini.push_str(&format!("{id}={name}\n"));
        }
        ini.push_str(
            "[PALET01]\nRadarColor=16,44,0\n\
             [NOSHP01]\nImage=NULL\nRadarColor=255,255,255\n\
             [NOCOLOR]\nWall=yes\n\
             [TIB01]\nTiberium=yes\nCellAnim=OREANIM\nRadarColor=10,20,30\n\
             [BRIDGE1]\nRadarColor=115,115,115\n\
             [SWAPOV]\nRadarColor=10,20,30\n",
        );

        let registry = OverlayTypeRegistry::from_ini(&IniFile::from_str(&ini), None);
        let art = ArtRegistry::from_ini(&IniFile::empty());
        let dir = crate::map::source::test_support::TestDirectory::new("ares-overlay-radar");
        std::fs::write(
            dir.path().join("PALET01.SHP"),
            make_radar_color_shp(&[[252, 0, 252]]),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("NOCOLOR.SHP"),
            make_radar_color_shp(&[[0, 252, 0]]),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("TIB01.SHP"),
            make_radar_color_shp(&[[210, 190, 50]]),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("OREANIM.SHP"),
            make_radar_color_shp(&[[200, 180, 40]]),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("BRIDGE1.SHP"),
            make_radar_color_shp(&[[0, 0, 0]]),
        )
        .unwrap();
        std::fs::write(
            dir.path().join("SWAPOV.SHP"),
            make_radar_color_shp(&[[10, 20, 30]]),
        )
        .unwrap();
        let assets = AssetManager::from_loose_root_for_test(dir.path());
        let names = crate::render::overlay_assets::render_overlay_names(&registry);
        (dir, assets, registry, art, names)
    }

    /// Ares 3.0 `OverlayTypeClass_GetRadarColor` (`0x1006ACC0`, hook `0x005FED00`)
    /// returns `OverlayTypeClass::RadarColor` for every frame without reading the
    /// SHP header or applying the stock G/B channel swap, while `CellClass::GetRadarColor`'s
    /// Tiberium `CellAnim` branch (`0x0047C1B3` -> `0x0069E860`) bypasses `0x005FED00`.
    #[test]
    fn ares_overlay_radar_colors_return_type_radar_color_and_preserve_stock_and_tiberium_cell_anim()
    {
        use super::*;

        let (_dir, assets, registry, art, names) = overlay_radar_test_fixture();

        let stock = compute_overlay_radar_colors(
            &assets,
            &registry,
            OverlayRadarColorSource::Cell,
            &names,
            "tem",
            "TEMPERATE",
            &art,
            false,
        );
        let ares = compute_overlay_radar_colors(
            &assets,
            &registry,
            OverlayRadarColorSource::Cell,
            &names,
            "tem",
            "TEMPERATE",
            &art,
            true,
        );

        // Non-Tiberium overlay with SHP header [252, 0, 252] and RadarColor=16,44,0.
        assert_eq!(stock.get(0, 0), Some([252, 0, 252]));
        assert_eq!(stock.get(0, 5), None);
        assert_eq!(ares.get(0, 0), Some([16, 44, 0]));
        assert_eq!(ares.get(0, 5), Some([16, 44, 0]));
        assert_eq!(ares.get(0, u8::MAX), Some([16, 44, 0]));

        // Non-Tiberium overlay with no SHP (Image=NULL) and RadarColor=255,255,255.
        assert_eq!(stock.get(1, 0), None);
        assert_eq!(ares.get(1, 0), Some([255, 255, 255]));
        assert_eq!(ares.get(1, 7), Some([255, 255, 255]));

        // Non-Tiberium overlay with SHP header [0, 252, 0] and no INI RadarColor.
        assert_eq!(stock.get(2, 0), Some([0, 252, 0]));
        assert_eq!(ares.get(2, 0), Some([0, 0, 0]));

        // Structural bridge (id 24) with black SHP header and RadarColor=115,115,115.
        assert_eq!(stock.color_or_black(24, 0), [0, 0, 0]);
        assert_eq!(ares.color_or_black(24, 0), [115, 115, 115]);

        // Stock G/B swap range (0x7F = 127) swaps only without Ares.
        assert_eq!(stock.get(127, 0), Some([10, 30, 20]));
        assert_eq!(ares.get(127, 0), Some([10, 20, 30]));

        // CellClass::GetRadarColor's Tiberium CellAnim branch (0x0047C1B3) calls
        // SHPStruct::GetColor (0x0069E860) directly and bypasses 0x005FED00.
        assert_eq!(stock.get(3, 0), Some([200, 180, 40]));
        assert_eq!(ares.get(3, 0), Some([200, 180, 40]));
    }

    /// `Preview641140` (`0x006413E2`, `OverlayRadarColorSource::OverlayType`)
    /// calls `0x005FED00` for both non-Tiberium and Tiberium overlays, so under
    /// Ares every overlay returns `OverlayTypeClass::RadarColor`.
    #[test]
    fn ares_overlay_type_radar_source_returns_type_radar_color_for_all_overlays() {
        use super::*;

        let (_dir, assets, registry, art, names) = overlay_radar_test_fixture();

        let stock = compute_overlay_radar_colors(
            &assets,
            &registry,
            OverlayRadarColorSource::OverlayType,
            &names,
            "tem",
            "TEMPERATE",
            &art,
            false,
        );
        let ares = compute_overlay_radar_colors(
            &assets,
            &registry,
            OverlayRadarColorSource::OverlayType,
            &names,
            "tem",
            "TEMPERATE",
            &art,
            true,
        );

        assert_eq!(stock.get(0, 0), Some([252, 0, 252]));
        assert_eq!(ares.get(0, 0), Some([16, 44, 0]));
        assert_eq!(stock.get(3, 0), Some([210, 190, 50]));
        assert_eq!(ares.get(3, 0), Some([10, 20, 30]));
        assert_eq!(ares.get(3, 9), Some([10, 20, 30]));
    }
}
