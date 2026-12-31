//! CellClass overlay shadow stencils and high-bridge bodies.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::render::atlas_growth;
#[cfg(all(test, tests_render_a_r))]
use crate::render::atlas_mips::MAX_MIP_LEVELS;
use crate::render::atlas_mips::{self, SlotMipScratch, SlotMipSource, SlotMipTarget, SrgbTables};
use crate::render::batch::BatchRenderer;
use crate::render::cell_window::ArtExtent;
use crate::render::overlay_atlas::{OverlaySpriteEntry, stored_frame_offset};
use crate::rules::effect_asset_catalog::load_overlay_shape;
use crate::rules::overlay_types::{
    OverlayId, OverlayTypeFlags, OverlayTypeRegistry, is_high_bridge_index,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BridgeFrameKind {
    Body,
    Shadow,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct BridgeAtlasKey {
    pub name: String,
    pub frame: u16,
    pub kind: BridgeFrameKind,
}

pub struct BridgeAtlas {
    pub texture: crate::render::batch::MapTexture,
    mip_levels: u32,
    entries: HashMap<String, HashMap<(BridgeFrameKind, u16), OverlaySpriteEntry>>,
    /// Union of every shadow entry's rectangle, fixed with `entries` at
    /// construction.
    shadow_extent: ArtExtent,
    /// VERA's HD art of the bridges (`render::hd_terrain::RgbaTwin`), when
    /// the pack has an `objects` folder; made once a map has shown a bridge,
    /// which most never do.
    hd: Option<crate::render::hd_terrain::RgbaTwin>,
    /// Compact 4x HD page (`OverlayHd4x`) for high-bridge body frames whose
    /// pack file in `objects/<hash>.png` is `4*w x 4*h`. Lazily scanned and
    /// allocated only when HD Art is turned ON and a bridge is shown.
    hd4x: Option<crate::render::hd_terrain::OverlayHd4x<u32, OverlaySpriteEntry>>,
    hd4x_ids: HashMap<String, HashMap<u16, u32>>,
    shown: std::sync::atomic::AtomicBool,
}

impl BridgeAtlas {
    /// VERA-only: `OverlayAtlas::bind_hd_twin` for the bridges.
    pub fn bind_hd_twin(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        on: bool,
        far: bool,
    ) {
        let shown = *self.shown.get_mut();
        if !shown {
            return;
        }
        if let Some(twin) = self.hd.as_mut() {
            let (draws, own_cover) = (twin.draws(on, far), twin.own_cover());
            let texture = self.texture.for_twin();
            let indices = &texture.source_indices;
            let bound = twin.bind(device, queue, &mut texture.bind_group, draws, |hd| {
                batch.create_twin_binding(device, hd, indices, own_cover)
            });
            texture.own_cover = bound && own_cover;
        }
        if let Some(hd4x) = self.hd4x.as_mut() {
            let draws_4x = on || far;
            hd4x.bind(
                device,
                queue,
                batch,
                draws_4x,
                |base, origin, size, page_size| {
                    let pw = page_size[0] as f32;
                    let ph = page_size[1] as f32;
                    OverlaySpriteEntry {
                        uv_origin: [origin[0] as f32 / pw, origin[1] as f32 / ph],
                        uv_size: [size[0] as f32 / pw, size[1] as f32 / ph],
                        page: 1,
                        ..*base
                    }
                },
            );
        }
    }

    /// Texture page for a bridge body entry (`0` = primary 1x/2x page,
    /// `1` = compact 4x HD page when active).
    pub fn page(&self, page: u8) -> Option<&crate::render::batch::BatchTexture> {
        match page {
            0 => Some(self.texture.for_draw()),
            1 => self.hd4x.as_ref().and_then(|hd4x| hd4x.texture()),
            _ => None,
        }
    }

    /// `OverlayAtlas::hd_generation` for the bridges.
    pub fn hd_generation(&self) -> u64 {
        let gen2 = self
            .hd
            .as_ref()
            .map_or(0, crate::render::hd_terrain::RgbaTwin::generation);
        let gen4 = self
            .hd4x
            .as_ref()
            .map_or(0, crate::render::hd_terrain::OverlayHd4x::generation);
        gen2.wrapping_add(gen4.rotate_left(17))
    }

    /// The union of every shadow sprite's rectangle; bounds the cells whose
    /// shadow can reach a view (`render::cell_window`).
    pub fn shadow_extent(&self) -> ArtExtent {
        self.shadow_extent
    }

    /// Number of mip levels resident in the bridge atlas (`1..=MAX_MIP_LEVELS`).
    pub fn mip_level_count(&self) -> u32 {
        self.mip_levels
    }

    pub fn body_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
        if let Some(hd4x) = self.hd4x.as_ref().filter(|h| h.is_active())
            && let Some(&id) = self.hd4x_ids.get(name).and_then(|frames| frames.get(&frame))
            && let Some(entry) = hd4x.entry(&id)
        {
            self.shown.store(true, std::sync::atomic::Ordering::Relaxed);
            return Some(entry);
        }
        let entry = self.entries.get(name)?.get(&(BridgeFrameKind::Body, frame));
        if entry.is_some() {
            self.shown.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        entry
    }

    pub fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
        let entry = self
            .entries
            .get(name)?
            .get(&(BridgeFrameKind::Shadow, frame));
        if entry.is_some() {
            self.shown.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        entry
    }
}

/// Atlas lookup interface — abstracts the GPU-backed `BridgeAtlas` so that
/// instance builders can be exercised in unit tests with a pure-data mock.
pub trait BridgeAtlasLookup {
    fn body_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry>;
    fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry>;
}

impl BridgeAtlasLookup for BridgeAtlas {
    fn body_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
        BridgeAtlas::body_entry(self, name, frame)
    }

    fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
        BridgeAtlas::shadow_entry(self, name, frame)
    }
}

struct RenderedBridge {
    key: BridgeAtlasKey,
    rgba: Vec<u8>,
    source_indices: Vec<u8>,
    width: u32,
    height: u32,
    offset_x: f32,
    offset_y: f32,
}

pub fn is_high_bridge_body_name(name: &str) -> bool {
    ["BRIDGE1", "BRIDGEB1", "BRIDGE2", "BRIDGEB2"]
        .iter()
        .any(|candidate| name.eq_ignore_ascii_case(candidate))
}

/// Route a live high-bridge body by the CellClass numeric identity first.
///
/// Native `OverlayClass::Mark @ 0x005FC570` dispatches the four high-anchor
/// setters by numeric OverlayType index, so a layered rules file may retain
/// high-bridge semantics under a noncanonical art name. Canonical names remain
/// accepted for the established destroy-band cells written by bridge runtime.
pub fn is_high_bridge_body_identity(overlay_id: OverlayId, name: &str) -> bool {
    is_high_bridge_index(overlay_id) || is_high_bridge_body_name(name)
}

/// Body frames for each type that routes as a high bridge. Shadow material
/// for every overlay type is bound separately below. Repair writes 0x18/0x19/
/// 0xED/0xEE from the ramp family and direction (`sim::bridge_state::
/// ramp_repair`), and a crate image may name one, so map-authored cells alone
/// do not bound the set; gamemd loads every OverlayType's image.
fn needed_bridge_body_names(overlay_names: &BTreeMap<OverlayId, String>) -> HashSet<&str> {
    overlay_names
        .iter()
        .filter(|&(&overlay_id, name)| is_high_bridge_body_identity(overlay_id, name))
        .map(|(_, name)| name.as_str())
        .collect()
}

// The browser build hands the overlay atlas's rubble shadows over in a crate type.
#[cfg_attr(
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"),
    allow(private_interfaces)
)]
pub fn build_bridge_atlas(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    overlay_names: &BTreeMap<OverlayId, String>,
    asset_manager: &AssetManager,
    theater_palette: &Palette,
    unit_palette: &Palette,
    theater_ext: &str,
    theater_name: &str,
    overlay_registry: &OverlayTypeRegistry,
    art: &crate::rules::art_data::ArtRegistry,
    rubble_arts: &[crate::rules::building_rubble::RubbleArt],
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    rubble_shadows: Vec<Option<crate::render::picture_atlas::StoredPictureFrame>>,
) -> Option<BridgeAtlas> {
    let any_picture = art.declares_any_picture();
    let mut pictures = crate::render::picture_atlas::PictureSources::default();
    let body_names = needed_bridge_body_names(overlay_names);
    // Tactical CellContent6D6D10 at6D70BC..6D719F admits every stored
    // overlay with a nonempty shadow rect, including ordinary rocks. Original
    // GetShadowRect47FDE0 / DrawOverlayShadow47F510 have no Wall filter.
    // Stable positions on the page keep fractional zoom from sampling
    // different bridge texels between launches.
    let names: BTreeSet<_> = overlay_names.values().collect();
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let mut rendered = Vec::new();
    // The browser build's: bodies cropped to their drawn texels and sprites
    // of the same texels packed once ([`BridgeSprites`]).
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let mut rendered = BridgeSprites::default();
    for name in names {
        let flags = overlay_registry
            .flags_by_name(name)
            .cloned()
            .unwrap_or_default();
        // VERA-only (docs/en/picture-model-art.md): a type whose art declares
        // `Picture=` takes its bridge body and shadow frames from the
        // picture, by the SHP's frame rules; its SHP is never opened.
        if let Some((section, decl)) = any_picture
            .then(|| overlay_registry.declared_picture(name, art))
            .flatten()
        {
            let source = crate::render::picture_atlas::PictureSource {
                section: section.to_owned(),
                decl: decl.clone(),
            };
            if let Some(frames) = pictures.frames(&source, art, asset_manager, theater_name) {
                rendered.extend(render_bridge_picture(
                    frames,
                    name,
                    &flags,
                    body_names.contains(name.as_str()),
                ));
            }
            continue;
        }
        let Some((_, shp)) = load_overlay_shape(
            asset_manager,
            overlay_registry,
            name,
            theater_ext,
            theater_name,
        ) else {
            continue;
        };
        let palette = if flags.wall {
            unit_palette
        } else {
            theater_palette
        };
        // Each (kind, frame) occurs once. Preserve that order for the pack.
        let mut keys = Vec::new();
        if body_names.contains(name.as_str()) {
            // DrawOverlay47F6A0 passes the body frame to CC_Draw_Shape;
            // GetFrameBounds69E7E9 bounds it by the whole SHP count.
            for frame in 0..shp.frames.len().min(256) {
                keys.push(BridgeAtlasKey {
                    name: name.clone(),
                    frame: frame as u16,
                    kind: BridgeFrameKind::Body,
                });
            }
        }
        // Cell47F5E2 and outer bounds47FE3F force Crate data0, even though
        // Mark5FD105 writes FF. Every other type retains raw state + count/2.
        // IsRubble needs this overlay-image rectangle for the outer47FDE0
        // gate, before the building image supplies its stencil.
        // DamageLevels does not bound that material domain.
        // Native body+shadow execution: concrete_wall_render.json.
        // Original callers/raster: bridge_shadow_render.py --crate.
        let frame_count = if flags.crate_type {
            1
        } else {
            (shp.frames.len() - shp.frames.len() / 2).min(256)
        };
        for frame in 0..frame_count {
            keys.push(BridgeAtlasKey {
                name: name.clone(),
                frame: frame as u16,
                kind: BridgeFrameKind::Shadow,
            });
        }
        for key in keys {
            if let Some(sprite) = render_bridge_sprite(&shp, palette, &key, &flags) {
                rendered.push(sprite);
            }
        }
    }
    // The browser build lets the bridge pictures go before the rubble
    // pictures are decoded: wasm memory never shrinks, and this cache
    // otherwise lives on through the pack.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    drop(pictures);
    // Cell47F64B uses its recorded BuildingType's image, independently of
    // the overlay image whose rectangle admits the outer Tactical sweep.
    let mut loaded_rubble = HashSet::new();
    // VERA-only (docs/en/picture-model-art.md): the declared body pictures,
    // decoded side by side.
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let mut rubble_pictures =
        crate::render::picture_atlas::rubble_pictures(rubble_arts, asset_manager).into_iter();
    // The browser build's: each art's shadow stencil as the overlay atlas
    // read it beside its rubble frame, or, when that atlas read none (a map
    // without overlays or terrain objects builds none), read here a file at
    // a time.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let mut rubble_shadows: Box<
        dyn Iterator<Item = Option<crate::render::picture_atlas::StoredPictureFrame>> + '_,
    > = if rubble_shadows.len() == rubble_arts.len() {
        Box::new(rubble_shadows.into_iter())
    } else {
        Box::new(
            crate::render::picture_atlas::rubble_pictures(rubble_arts, asset_manager)
                .zip(rubble_arts)
                .map(|(picture, art)| {
                    picture.and_then(|frames| frames.stored_frame(usize::from(art.shadow_frame)))
                }),
        )
    };
    for art in rubble_arts {
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let picture = rubble_pictures.next().flatten();
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let shadow = rubble_shadows.next().flatten();
        let key = BridgeAtlasKey {
            name: crate::render::overlay_atlas::rubble_image_name(&art.shp),
            frame: art.shadow_frame,
            kind: BridgeFrameKind::Shadow,
        };
        if !loaded_rubble.insert(key.clone()) {
            continue;
        }
        // VERA-only (docs/en/picture-model-art.md): a declared body picture's
        // physical shadow frame (0x0045F1D0's count/2 + 3) is the stencil;
        // its SHP is never opened.
        if art.picture.is_some() {
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            rendered.extend(
                picture
                    .and_then(|frames| frames.stored_frame(usize::from(art.shadow_frame)))
                    .map(|frame| RenderedBridge {
                        key,
                        rgba: shadow_stencil_to_rgba(&frame.sprite.indices),
                        source_indices: frame.sprite.indices,
                        width: frame.sprite.size[0],
                        height: frame.sprite.size[1],
                        offset_x: frame.offset[0],
                        offset_y: frame.offset[1],
                    }),
            );
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            rendered.extend(shadow.map(|frame| RenderedBridge {
                key,
                rgba: picture_stencil_to_rgba(&frame.sprite.indices),
                source_indices: frame.sprite.indices,
                width: frame.sprite.size[0],
                height: frame.sprite.size[1],
                offset_x: frame.offset[0],
                offset_y: frame.offset[1],
            }));
            continue;
        }
        let Some(shp) = asset_manager
            .get_ref(&art.shp)
            .and_then(|bytes| ShpFile::from_bytes(bytes).ok())
        else {
            continue;
        };
        if let Some(sprite) = render_shadow_sprite(&shp, key, usize::from(art.shadow_frame), 0.0) {
            rendered.push(sprite);
        }
    }
    if rendered.is_empty() {
        return None;
    }

    // The browser build's pack takes the sprites, to free each one's
    // buffers once its texels are on the atlas.
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        Some(pack_bridge_sprites(device, queue, batch, rendered))
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    Some(pack_bridge_sprites(device, queue, batch, &rendered))
}

/// RGBA preview of the stencil. The shared destination-edit renderer consumes
/// the separately retained source indices and owns native darkening and Z.
fn shadow_stencil_to_rgba(stencil: &[u8]) -> Vec<u8> {
    let mut rgba: Vec<u8> = Vec::with_capacity(stencil.len() * 4);
    for &index in stencil {
        let alpha: u8 = if index == 0 { 0 } else { 255 };
        rgba.extend_from_slice(&[0, 0, 0, alpha]);
    }
    rgba
}

/// VERA-only (docs/en/picture-model-art.md): a picture shadow stencil's RGBA
/// preview, [`shadow_stencil_to_rgba`]'s.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn picture_stencil_to_rgba(stencil: &[u8]) -> Vec<u8> {
    shadow_stencil_to_rgba(stencil)
}

/// The browser build's picture shadow stencils carry none:
/// [`pack_bridge_sprites`] writes the preview straight onto the atlas from
/// their indices, so the sprites waiting for the pack hold one byte a texel
/// instead of five (rubble shadows are whole building shadows), and wasm
/// memory never shrinks. An SHP stencil keeps its preview
/// ([`shadow_stencil_to_rgba`]), as on the desktop.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn picture_stencil_to_rgba(_stencil: &[u8]) -> Vec<u8> {
    Vec::new()
}

fn render_bridge_sprite(
    shp: &ShpFile,
    palette: &Palette,
    key: &BridgeAtlasKey,
    flags: &OverlayTypeFlags,
) -> Option<RenderedBridge> {
    // CellClass::DrawOverlay_Shadow @ 0047F510 indexes raw state + count/2.
    // Empty/out-of-range shadow frames draw nothing; no substitute artwork.
    // Keep the original cropped rectangle for CC_Draw_Shape's row walker.
    // Executable comparison: tools/spatial_oracle/bridge_shadow_render.py.
    if key.kind == BridgeFrameKind::Shadow {
        let frame_idx = shp.frames.len() / 2 + usize::from(key.frame);
        return render_shadow_sprite(shp, key.clone(), frame_idx, flags.y_draw_offset());
    }

    // Cell47F6A0 forwards the selected raw frame unchanged. Empty frames
    // draw nothing; never clamp or substitute another populated frame.
    let frame_idx = usize::from(key.frame);
    let frame = shp.frames.get(frame_idx)?;
    if frame.frame_width == 0 || frame.frame_height == 0 {
        return None;
    }
    let frame_rgba = shp.frame_to_rgba(frame_idx, palette).ok()?;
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
        let dst_off: usize = ((dst_y * full_w + fx) * 4) as usize;
        let copy_w: u32 = fw.min(full_w.saturating_sub(fx));
        let bytes: usize = (copy_w * 4) as usize;
        if src_off + bytes <= frame_rgba.len() && dst_off + bytes <= full_rgba.len() {
            full_rgba[dst_off..dst_off + bytes]
                .copy_from_slice(&frame_rgba[src_off..src_off + bytes]);
            full_indices[dst_off / 4..dst_off / 4 + copy_w as usize]
                .copy_from_slice(&frame.pixels[src_off / 4..src_off / 4 + copy_w as usize]);
        }
    }

    Some(RenderedBridge {
        key: key.clone(),
        rgba: full_rgba,
        source_indices: full_indices,
        width: full_w,
        height: full_h,
        offset_x: -((full_w / 2) as f32),
        offset_y: -((full_h / 2) as f32) + flags.y_draw_offset(),
    })
}

/// VERA-only (docs/en/picture-model-art.md): [`render_bridge_sprite`]'s body
/// and shadow frames of overlay `name` from a declared picture: every frame
/// as a whole-canvas body for a high bridge, and the shadow stencils of the
/// raw states, frame `count/2 + state` (crate data 0 only).
fn render_bridge_picture(
    frames: &crate::render::picture_atlas::GamePictureFrames,
    name: &str,
    flags: &OverlayTypeFlags,
    body: bool,
) -> Vec<RenderedBridge> {
    let count = frames.frame_count().min(256);
    let [full_w, full_h] = frames.canvas;
    let mut sprites = Vec::new();
    if body {
        for frame in 0..count {
            let Some(sprite) = frames.sprite(frame, crate::render::picture_atlas::HouseColor::Own)
            else {
                continue;
            };
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            {
                let mut rgba = vec![0u8; (full_w * full_h * 4) as usize];
                let mut indices = vec![0u8; (full_w * full_h) as usize];
                let width = sprite.size[0] as usize;
                for y in 0..sprite.size[1] {
                    let source = (y * sprite.size[0]) as usize;
                    let destination = ((sprite.origin[1] + y) * full_w + sprite.origin[0]) as usize;
                    rgba[destination * 4..(destination + width) * 4]
                        .copy_from_slice(&sprite.rgba[source * 4..(source + width) * 4]);
                    indices[destination..destination + width]
                        .copy_from_slice(&sprite.indices[source..source + width]);
                }
                sprites.push(RenderedBridge {
                    key: BridgeAtlasKey {
                        name: name.to_owned(),
                        frame: frame as u16,
                        kind: BridgeFrameKind::Body,
                    },
                    rgba,
                    source_indices: indices,
                    width: full_w,
                    height: full_h,
                    offset_x: -((full_w / 2) as f32),
                    offset_y: -((full_h / 2) as f32) + flags.y_draw_offset(),
                });
            }
            // The browser build's: the frame's drawn rectangle as the picture
            // crops it, placed where it lies on the canvas, instead of the
            // whole canvas around it. A whole bridge picture's canvases would
            // otherwise wait for the pack together, and wasm memory never
            // shrinks. Every texel left out is index 0 and alpha 0, which the
            // body's blitters discard (`zsprite_shader.wgsl` `fs_write`,
            // `terrain_edit.wgsl` `own_pixel`), and a body walks its Z with
            // the flat gradient, one step a row from the screen row itself,
            // so its first row seeds nothing the crop changes
            // (`native_z.wgsl` `native_row_z`, entry 0). The original's
            // CC_Draw_Shape draws an SHP frame's stored rectangle the same
            // way.
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            sprites.push(RenderedBridge {
                key: BridgeAtlasKey {
                    name: name.to_owned(),
                    frame: frame as u16,
                    kind: BridgeFrameKind::Body,
                },
                width: sprite.size[0],
                height: sprite.size[1],
                offset_x: -((full_w / 2) as f32) + sprite.origin[0] as f32,
                offset_y: -((full_h / 2) as f32) + flags.y_draw_offset() + sprite.origin[1] as f32,
                rgba: sprite.rgba,
                source_indices: sprite.indices,
            });
        }
    }
    let states = if flags.crate_type {
        1
    } else {
        count - count / 2
    };
    for state in 0..states {
        let Some(frame) = frames.stored_frame(count / 2 + state) else {
            continue;
        };
        sprites.push(RenderedBridge {
            key: BridgeAtlasKey {
                name: name.to_owned(),
                frame: state as u16,
                kind: BridgeFrameKind::Shadow,
            },
            rgba: picture_stencil_to_rgba(&frame.sprite.indices),
            source_indices: frame.sprite.indices,
            width: frame.sprite.size[0],
            height: frame.sprite.size[1],
            offset_x: frame.offset[0],
            offset_y: frame.offset[1] + flags.y_draw_offset(),
        });
    }
    sprites
}

/// Shared SHP stencil extraction for the Cell shadow sweep. Pixel darkening,
/// signed depth admission and stores stay in TerrainDrawRenderer.
fn render_shadow_sprite(
    shp: &ShpFile,
    key: BridgeAtlasKey,
    frame_idx: usize,
    y_bias: f32,
) -> Option<RenderedBridge> {
    let frame = shp.frames.get(frame_idx)?;
    if frame.frame_width == 0 || frame.frame_height == 0 {
        return None;
    }
    let (offset_x, offset_y) =
        stored_frame_offset(shp.width, shp.height, frame.frame_x, frame.frame_y, y_bias);
    Some(RenderedBridge {
        key,
        rgba: shadow_stencil_to_rgba(&frame.pixels),
        source_indices: frame.pixels.clone(),
        width: u32::from(frame.frame_width),
        height: u32::from(frame.frame_height),
        offset_x,
        offset_y,
    })
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
struct PackedBridgeSprites {
    rgba: Vec<u8>,
    mip_chain_rgba: Vec<u8>,
    source_indices: Vec<u8>,
    entries: HashMap<String, HashMap<(BridgeFrameKind, u16), OverlaySpriteEntry>>,
    width: u32,
    height: u32,
    mip_levels: u32,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn pack_bridge_pixels(
    sprites: &[RenderedBridge],
    max_texture_dim: u32,
    max_mip_levels: u32,
) -> PackedBridgeSprites {
    let sizes: Vec<[u32; 2]> = sprites
        .iter()
        .map(|sprite| [sprite.width, sprite.height])
        .collect();
    // Only high-bridge bodies sample mipmaps; shadow stencils read level-0
    // `source_indices` only and pack tightly below the aligned body band.
    let needs_mips: Vec<bool> = sprites
        .iter()
        .map(|sprite| sprite.key.kind == BridgeFrameKind::Body && !sprite.rgba.is_empty())
        .collect();
    let layout = atlas_mips::plan_atlas_layout(
        &sizes,
        atlas_mips::AtlasLayoutOptions {
            padding: atlas_growth::SPRITE_PADDING,
            max_mip_levels,
            max_texture_dim,
            preserve_hd_headroom: false,
            needs_mips: Some(&needs_mips),
            log_label: "Bridge atlas",
        },
    );
    let atlas_width = layout.width;
    let atlas_height = layout.height;
    let mip_levels = layout.mip_levels;

    let atlas_pixels = (atlas_width as usize) * (atlas_height as usize);
    let mut rgba: Vec<u8> = vec![0u8; atlas_pixels * 4];
    let (mut mip_chain_rgba, mip_level_ranges) =
        atlas_mips::allocate_mip_chain(atlas_width, atlas_height, mip_levels);
    let mut source_indices = vec![0u8; atlas_pixels];
    // Borrow the name during per-cell lookup; the ordinary sweep also visits
    // resource cells whose physical shadow frames are empty.
    let mut entries = HashMap::<_, HashMap<_, _>>::new();
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
    let srgb_tables = (mip_levels > 1).then(SrgbTables::new);
    let mut scratch = SlotMipScratch::default();

    for placed in &layout.placements {
        let [px, py] = placed.origin;
        let spr: &RenderedBridge = &sprites[placed.index];
        let slot_size = layout.slot_sizes[placed.index];
        let w: u32 = spr.width;
        let h: u32 = spr.height;
        if py.saturating_add(h) > atlas_height || px.saturating_add(w) > atlas_width {
            continue;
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
        entries.entry(spr.key.name.clone()).or_default().insert(
            (spr.key.kind, spr.key.frame),
            OverlaySpriteEntry {
                uv_origin: [px as f32 / aw, py as f32 / ah],
                uv_size: [w as f32 / aw, h as f32 / ah],
                pixel_size: [w as f32, h as f32],
                offset_x: spr.offset_x,
                offset_y: spr.offset_y,
                // Bridge bodies/proxies use their independent draw path.
                draw_point_offset: [0; 2],
                extended: false,
                page: 0,
            },
        );
    }

    PackedBridgeSprites {
        rgba,
        mip_chain_rgba,
        source_indices,
        entries,
        width: atlas_width,
        height: atlas_height,
        mip_levels,
    }
}

/// VERA-only: with `VERA20K_HD_DUMP_TERRAIN` set, write each picture of a
/// bridge the HD pack lacks and where it came from
/// (`hd_terrain::dump_manifest`).
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn dump_sprites(sprites: &[RenderedBridge]) {
    use crate::render::hd_terrain::{ManifestRow, SpriteSource, dump_manifest, dump_rgba};
    if std::env::var_os("VERA20K_HD_DUMP_TERRAIN").is_none() {
        return;
    }
    let drawn = |spr: &&RenderedBridge| spr.width > 0 && spr.height > 0;
    dump_rgba(
        sprites
            .iter()
            .filter(drawn)
            .map(|spr| (spr.width, spr.height, spr.rgba.as_slice())),
        "srgba",
    );
    let sources: Vec<SpriteSource> = sprites
        .iter()
        .filter(drawn)
        .map(|spr| SpriteSource {
            file: spr.key.name.clone(),
            frame: usize::from(spr.key.frame),
            palette: String::new(),
        })
        .collect();
    let rows = sprites.iter().filter(drawn).zip(&sources);
    dump_manifest(
        "",
        rows.map(|(spr, source)| ManifestRow {
            width: spr.width,
            height: spr.height,
            rgba: &spr.rgba,
            source,
            category: match spr.key.kind {
                BridgeFrameKind::Body => "bridge",
                _ => "bridge_shadow",
            },
        }),
    );
}

/// VERA-only: the HD twin of the page `rgba` holding `entries`.
#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn hd_twin(
    entries: &HashMap<String, HashMap<(BridgeFrameKind, u16), OverlaySpriteEntry>>,
    rgba: Vec<u8>,
    page: [u32; 2],
    mip_levels: u32,
) -> Option<crate::render::hd_terrain::RgbaTwin> {
    let mut pictures: Vec<_> = entries
        .values()
        .flat_map(|frames| frames.values())
        .map(|entry| {
            let origin =
                [0, 1].map(|axis| (entry.uv_origin[axis] * page[axis] as f32).round() as u32);
            (origin, entry.pixel_size.map(|side| side as u32))
        })
        .collect();
    // The names' map has no order of its own; two on one picture are one.
    pictures.sort_unstable();
    pictures.dedup();
    crate::render::hd_terrain::RgbaTwin::new(
        "bridge atlas",
        rgba,
        page,
        pictures,
        [255, 0, 255],
        true,
        mip_levels,
    )
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn pack_bridge_sprites(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    sprites: &[RenderedBridge],
) -> BridgeAtlas {
    let PackedBridgeSprites {
        rgba,
        mip_chain_rgba,
        source_indices,
        entries,
        width: atlas_width,
        height: atlas_height,
        mip_levels,
    } = pack_bridge_pixels(
        sprites,
        device.limits().max_texture_dimension_2d,
        batch.world_mip_levels(),
    );
    let total_bytes = rgba.len() + mip_chain_rgba.len() + source_indices.len();
    log::info!(
        "Bridge atlas: {}x{} px ({:.1} MB, {} mip levels), {} sprites",
        atlas_width,
        atlas_height,
        total_bytes as f64 / (1024.0 * 1024.0),
        mip_levels,
        sprites.len(),
    );

    let texture = crate::render::batch::MapTexture::new(
        device,
        queue,
        batch,
        &rgba,
        &mip_chain_rgba,
        &source_indices,
        [atlas_width, atlas_height],
        mip_levels,
    );
    drop((mip_chain_rgba, source_indices));
    dump_sprites(sprites);
    let page = [atlas_width, atlas_height];
    let twin_ok = crate::render::hd_terrain::twin_available(device);
    let mut hd4x_ids: HashMap<String, HashMap<u16, u32>> = HashMap::new();
    let hd4x = if twin_ok {
        let names = crate::render::hd_terrain::pack_object_names();
        if names.is_empty() {
            None
        } else {
            let mut candidates = Vec::new();
            for spr in sprites {
                if spr.key.kind != BridgeFrameKind::Body || spr.width == 0 || spr.height == 0 {
                    continue;
                }
                let hash = crate::render::hd_terrain::tile_hash(spr.width, spr.height, &spr.rgba);
                if !names.contains(&hash) {
                    continue;
                }
                let Some(entry) = entries
                    .get(&spr.key.name)
                    .and_then(|frames| frames.get(&(BridgeFrameKind::Body, spr.key.frame)))
                    .copied()
                else {
                    continue;
                };
                let id = candidates.len() as u32;
                hd4x_ids
                    .entry(spr.key.name.clone())
                    .or_default()
                    .insert(spr.key.frame, id);
                candidates.push(crate::render::hd_terrain::Overlay4xCandidate {
                    key: id,
                    entry,
                    hash,
                    size: [spr.width, spr.height],
                    indices: spr.source_indices.clone(),
                });
            }
            crate::render::hd_terrain::OverlayHd4x::new(candidates, [255, 0, 255])
        }
    } else {
        None
    };
    if hd4x.is_none() {
        hd4x_ids.clear();
    }
    let hd = twin_ok
        .then(|| hd_twin(&entries, rgba, page, mip_levels))
        .flatten()
        // Only the `objects` folder has pictures of bridges.
        .filter(|twin| twin.own_cover());
    let shadow_extent = ArtExtent::of(entries.values().flat_map(|frames| {
        frames
            .iter()
            .filter(|((kind, _), _)| *kind == BridgeFrameKind::Shadow)
            .map(|(_, entry)| entry)
    }));
    BridgeAtlas {
        texture,
        mip_levels,
        entries,
        shadow_extent,
        hd,
        hd4x,
        hd4x_ids,
        shown: Default::default(),
    }
}

/// The browser build's sprites waiting for the pack (and its host tests').
///
/// Two things made its bridge atlas take some 170 MiB of wasm memory, which
/// never shrinks, while it was built with an HD art pack: every picture body
/// frame on its whole canvas (mostly transparent), and a body image that two
/// overlay types draw (a high bridge's two directions can name one file)
/// once for each. The atlas is as large as what it holds, and its RGBA, its
/// indices and their upload copies were all held at once. Here a picture
/// body is its frame's drawn rectangle (`render_bridge_picture`) and a
/// picture sprite whose texels another picture sprite already has is drawn
/// from that one's place, so neither the sprites nor the atlas hold those
/// texels.
///
/// SHP sprites ([`Self::push`]) are held and packed as the desktop build
/// holds them: whole-canvas bodies, each sprite its own texels. Picture
/// sprites come through [`Self::extend`], which every picture path of
/// `build_bridge_atlas` calls and no SHP path does.
#[cfg(any(
    all(test, feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
#[derive(Default)]
struct BridgeSprites {
    /// The sprites the atlas holds, in the order they came.
    packed: Vec<RenderedBridge>,
    /// The picture keys drawn from a packed picture sprite of the same
    /// texels: each key, its own offsets and the packed sprite's place in
    /// `packed`.
    shared: Vec<(BridgeAtlasKey, [f32; 2], usize)>,
    /// The packed picture sprites by a hash of each one's texels, to find
    /// the same ones. SHP sprites are not in it.
    by_texels: HashMap<u64, Vec<usize>>,
}

#[cfg(any(
    all(test, feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
impl BridgeSprites {
    /// An SHP sprite, held as the desktop build holds it.
    fn push(&mut self, sprite: RenderedBridge) {
        self.packed.push(sprite);
    }

    /// Picture sprites (docs/en/picture-model-art.md), each drawn from a packed
    /// picture sprite of the same texels when there is one.
    fn extend(&mut self, sprites: impl IntoIterator<Item = RenderedBridge>) {
        for sprite in sprites {
            self.push_picture(sprite);
        }
    }

    fn push_picture(&mut self, sprite: RenderedBridge) {
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::hash::DefaultHasher::new();
            (sprite.key.kind, sprite.width, sprite.height).hash(&mut hasher);
            sprite.rgba.hash(&mut hasher);
            sprite.source_indices.hash(&mut hasher);
            hasher.finish()
        };
        let packed = &mut self.packed;
        let same = self.by_texels.get(&hash).and_then(|candidates| {
            candidates.iter().copied().find(|&index| {
                let other = &packed[index];
                other.key.kind == sprite.key.kind
                    && (other.width, other.height) == (sprite.width, sprite.height)
                    && other.rgba == sprite.rgba
                    && other.source_indices == sprite.source_indices
            })
        });
        match same {
            Some(index) => {
                self.shared
                    .push((sprite.key, [sprite.offset_x, sprite.offset_y], index));
            }
            None => {
                self.by_texels.entry(hash).or_default().push(packed.len());
                packed.push(sprite);
            }
        }
    }

    fn is_empty(&self) -> bool {
        self.packed.is_empty()
    }
}

/// The browser build's [`pack_bridge_sprites`]: each packed sprite's texels
/// written onto the atlas and its buffers freed then, before the upload
/// copies the atlas, and each shared key given its packed sprite's place.
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn pack_bridge_sprites(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    sprites: BridgeSprites,
) -> BridgeAtlas {
    let mut packed: Vec<Option<RenderedBridge>> = sprites.packed.into_iter().map(Some).collect();
    let max_texture_dim: u32 = device.limits().max_texture_dimension_2d;
    let sizes: Vec<[u32; 2]> = packed
        .iter()
        .flatten()
        .map(|sprite| [sprite.width, sprite.height])
        .collect();
    // Only high-bridge bodies sample mipmaps; shadow stencils read level-0
    // `source_indices` only and pack tightly below the aligned body band.
    let needs_mips: Vec<bool> = packed
        .iter()
        .flatten()
        .map(|sprite| sprite.key.kind == BridgeFrameKind::Body && !sprite.rgba.is_empty())
        .collect();
    let layout = atlas_mips::plan_atlas_layout(
        &sizes,
        atlas_mips::AtlasLayoutOptions {
            padding: atlas_growth::SPRITE_PADDING,
            max_mip_levels: atlas_mips::MAX_MIP_LEVELS,
            max_texture_dim,
            preserve_hd_headroom: false,
            needs_mips: Some(&needs_mips),
            log_label: "Bridge atlas",
        },
    );
    let atlas_width = layout.width;
    let atlas_height = layout.height;
    let mip_levels = layout.mip_levels;

    let atlas_pixels = (atlas_width as usize) * (atlas_height as usize);
    let mut rgba: Vec<u8> = vec![0u8; atlas_pixels * 4];
    let (mut mip_chain_rgba, mip_level_ranges) =
        atlas_mips::allocate_mip_chain(atlas_width, atlas_height, mip_levels);
    let mut source_indices = vec![0u8; atlas_pixels];
    let mut entries = HashMap::<_, HashMap<_, _>>::new();
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
    let srgb_tables = (mip_levels > 1).then(SrgbTables::new);
    let mut scratch = SlotMipScratch::default();
    let entry = |[px, py]: [u32; 2], [w, h]: [u32; 2], [offset_x, offset_y]: [f32; 2]| {
        OverlaySpriteEntry {
            uv_origin: [px as f32 / aw, py as f32 / ah],
            uv_size: [w as f32 / aw, h as f32 / ah],
            pixel_size: [w as f32, h as f32],
            offset_x,
            offset_y,
            // Bridge bodies/proxies use their independent draw path.
            draw_point_offset: [0; 2],
            extended: false,
            page: 0,
        }
    };
    let mut origins: Vec<Option<[u32; 2]>> = vec![None; packed.len()];

    for placed in &layout.placements {
        let [px, py] = placed.origin;
        let Some(spr) = packed[placed.index].take() else {
            continue;
        };
        let slot_size = layout.slot_sizes[placed.index];
        let w: u32 = spr.width;
        let h: u32 = spr.height;
        if py.saturating_add(h) > atlas_height || px.saturating_add(w) > atlas_width {
            continue;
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
            if dst_end > rgba.len() || src_px + w_usize > spr.source_indices.len() {
                continue;
            }
            let row = &spr.source_indices[src_px..src_px + w_usize];
            if spr.rgba.is_empty() {
                // A picture stencil carries no RGBA (`picture_stencil_to_rgba`): its
                // preview, black with full alpha where the index is drawn,
                // is written from the indices.
                for (texel, &index) in rgba[dst_start..dst_end].chunks_exact_mut(4).zip(row) {
                    texel[3] = if index == 0 { 0 } else { 255 };
                }
            } else if src_end <= spr.rgba.len() {
                rgba[dst_start..dst_end].copy_from_slice(&spr.rgba[src_start..src_end]);
            } else {
                continue;
            }
            source_indices[dst_px..dst_px + w_usize].copy_from_slice(row);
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
        entries.entry(spr.key.name.clone()).or_default().insert(
            (spr.key.kind, spr.key.frame),
            entry(placed.origin, [w, h], [spr.offset_x, spr.offset_y]),
        );
        origins[placed.index] = Some(placed.origin);
        // `spr` goes here: its texels are on the atlas.
    }
    for (key, offsets, index) in &sprites.shared {
        let Some(origin) = origins[*index] else {
            continue;
        };
        entries.entry(key.name.clone()).or_default().insert(
            (key.kind, key.frame),
            entry(origin, sizes[*index], *offsets),
        );
    }
    drop(packed);

    let texture = if mip_levels > 1 {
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
    let total_mib = (rgba.len() + mip_chain_rgba.len() + source_indices.len()) >> 20;
    log::info!(
        "Bridge atlas: {atlas_width}x{atlas_height} px ({total_mib} MiB, {mip_levels} mip levels), {} sprites: {} packed, {} drawn from the same texels",
        sizes.len() + sprites.shared.len(),
        sizes.len(),
        sprites.shared.len()
    );
    drop((rgba, mip_chain_rgba, source_indices));
    let shadow_extent = ArtExtent::of(entries.values().flat_map(|frames| {
        frames
            .iter()
            .filter(|((kind, _), _)| *kind == BridgeFrameKind::Shadow)
            .map(|(_, entry)| entry)
    }));
    BridgeAtlas {
        texture: texture.into(),
        mip_levels,
        entries,
        shadow_extent,
        hd: None,
        hd4x: None,
        hd4x_ids: HashMap::new(),
        shown: Default::default(),
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use std::fmt::Write as _;

    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn every_high_bridge_identity_preloads_without_a_map_authored_cell() {
        // Repair and crate scatter can write any of the four high-bridge
        // indices; a renamed index still routes by number, and a canonical
        // name routes by name. Low bridges and plain types stay out.
        let mut rules_text = String::from("[OverlayTypes]\n");
        for id in 0..=0xEEu8 {
            let name = match id {
                0x18 => "HIGHANCHOR".to_string(),
                0x19 => "BRIDGE2".to_string(),
                0x30 => "BRIDGE1".to_string(),
                0x50 => "LOBRDG07".to_string(),
                0xED => "BRIDGEB1".to_string(),
                0xEE => "BRIDGEB2".to_string(),
                _ => format!("OV{id:03}"),
            };
            writeln!(&mut rules_text, "{id}={name}").unwrap();
        }
        let registry = OverlayTypeRegistry::from_ini(&IniFile::from_str(&rules_text), None);

        let names = crate::render::overlay_assets::render_overlay_names(&registry);
        assert_eq!(
            needed_bridge_body_names(&names),
            HashSet::from(["HIGHANCHOR", "BRIDGE2", "BRIDGE1", "BRIDGEB1", "BRIDGEB2"])
        );
    }

    #[test]
    fn shadow_frames_become_a_black_stencil_not_palette_colour() {
        // A shadow frame carries only 0 (nothing) and non-zero (shadow). The
        // native blitter TESTs the byte and halves the destination; it never
        // reads a colour, so any palette lookup here is wrong by construction.
        let rgba = shadow_stencil_to_rgba(&[0, 1, 0, 4, 255]);
        assert_eq!(rgba.len(), 5 * 4);
        // Index 0 → fully transparent, destination untouched.
        assert_eq!(&rgba[0..4], &[0, 0, 0, 0]);
        assert_eq!(&rgba[8..12], &[0, 0, 0, 0]);
        // Every non-zero index → the same black darken texel, whatever its value.
        for offset in [4usize, 12, 16] {
            assert_eq!(
                &rgba[offset..offset + 4],
                &[0, 0, 0, 255],
                "non-zero stencil byte at {offset} must darken, not tint"
            );
        }
    }

    #[cfg(feature = "wasm")]
    fn body(name: &str, indices: &[u8], width: u32, offset: [f32; 2]) -> RenderedBridge {
        RenderedBridge {
            key: BridgeAtlasKey {
                name: name.to_owned(),
                frame: 0,
                kind: BridgeFrameKind::Body,
            },
            rgba: indices
                .iter()
                .flat_map(|&index| [index, index, index, if index == 0 { 0 } else { 255 }])
                .collect(),
            source_indices: indices.to_vec(),
            width,
            height: indices.len() as u32 / width,
            offset_x: offset[0],
            offset_y: offset[1],
        }
    }

    #[cfg(feature = "wasm")]
    #[test]
    fn browser_picture_bodies_of_the_same_texels_are_packed_once_with_their_own_offsets() {
        let mut sprites = BridgeSprites::default();
        sprites.extend([
            body("BRIDGE1", &[0, 3, 0, 4], 2, [0.0, 0.0]),
            // The same image under another name and draw offset.
            body("BRIDGE2", &[0, 3, 0, 4], 2, [0.0, -15.0]),
            body("BRIDGEB1", &[0, 3, 0, 5], 2, [0.0, 0.0]),
        ]);
        assert!(!sprites.is_empty());
        let packed = &sprites.packed;
        assert_eq!(
            packed
                .iter()
                .map(|sprite| sprite.key.name.as_str())
                .collect::<Vec<_>>(),
            ["BRIDGE1", "BRIDGEB1"]
        );
        let [(key, offsets, index)] = &sprites.shared[..] else {
            panic!("one shared key: {:?}", sprites.shared.len());
        };
        assert_eq!((key.name.as_str(), *index), ("BRIDGE2", 0));
        assert_eq!(*offsets, [0.0, -15.0]);
        assert_eq!((packed[0].offset_x, packed[0].offset_y), (0.0, 0.0));

        // A Shadow and Body with identical bytes never alias one another across
        // the mipped body band and plain-padded shadow band.
        let mut shadow_same_bytes = body("BRIDGE1", &[0, 3, 0, 4], 2, [0.0, 0.0]);
        shadow_same_bytes.key.kind = BridgeFrameKind::Shadow;
        sprites.extend([shadow_same_bytes]);
        assert_eq!(sprites.packed.len(), 3);
        assert_eq!(sprites.shared.len(), 1);
    }

    #[cfg(feature = "wasm")]
    #[test]
    fn browser_shp_sprites_are_held_as_on_the_desktop() {
        // An SHP body on its whole canvas, drawing one texel, twice under
        // two names, and an SHP shadow stencil with its RGBA preview.
        let canvas = [0, 0, 0, 6];
        let mut shadow = body("TROCK05", &[0, 1], 2, [-1.0, -1.0]);
        shadow.key.kind = BridgeFrameKind::Shadow;
        shadow.rgba = shadow_stencil_to_rgba(&shadow.source_indices);
        let mut sprites = BridgeSprites::default();
        sprites.push(body("BRIDGE1", &canvas, 2, [-1.0, -16.0]));
        sprites.push(body("BRIDGE2", &canvas, 2, [-1.0, -16.0]));
        sprites.push(shadow);
        assert!(sprites.shared.is_empty(), "no SHP sprite borrows texels");
        let packed = &sprites.packed;
        assert_eq!(packed.len(), 3);
        for body in &packed[..2] {
            assert_eq!((body.width, body.height), (2, 2), "not cropped");
            assert_eq!((body.offset_x, body.offset_y), (-1.0, -16.0));
            assert_eq!(body.source_indices, canvas);
        }
        assert_eq!(packed[2].rgba, [0, 0, 0, 0, 0, 0, 0, 255]);
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    fn mixed_bridge_bodies_and_shadows_pack_compactly_with_isolated_body_mips() {
        let body_rgb = [180u8, 130, 75];
        let mut sprites = vec![
            RenderedBridge {
                key: BridgeAtlasKey {
                    name: "BRIDGE1".into(),
                    frame: 0,
                    kind: BridgeFrameKind::Body,
                },
                rgba: [body_rgb[0], body_rgb[1], body_rgb[2], 255].repeat(60 * 30),
                source_indices: vec![1; 60 * 30],
                width: 60,
                height: 30,
                offset_x: -30.0,
                offset_y: -15.0,
            },
            RenderedBridge {
                key: BridgeAtlasKey {
                    name: "BRIDGE2".into(),
                    frame: 0,
                    kind: BridgeFrameKind::Body,
                },
                rgba: [255, 0, 255, 255].repeat(60 * 30),
                source_indices: vec![2; 60 * 30],
                width: 60,
                height: 30,
                offset_x: -30.0,
                offset_y: -15.0,
            },
        ];
        for i in 0..100u16 {
            sprites.push(RenderedBridge {
                key: BridgeAtlasKey {
                    name: format!("ROCK{i:03}"),
                    frame: 0,
                    kind: BridgeFrameKind::Shadow,
                },
                rgba: shadow_stencil_to_rgba(&[1; 16]),
                source_indices: vec![1; 16],
                width: 4,
                height: 4,
                offset_x: 0.0,
                offset_y: 0.0,
            });
        }

        let packed = pack_bridge_pixels(&sprites, 4096, MAX_MIP_LEVELS);
        assert_eq!(packed.mip_levels, MAX_MIP_LEVELS);
        let align = 1u32 << (packed.mip_levels - 1);
        assert_eq!(packed.width % align, 0);
        assert_eq!(packed.height % align, 0);

        // Uniform 32x32 alignment for 100 shadows would cost > 100 * 1024 = 102_400 px^2.
        let area = u64::from(packed.width) * u64::from(packed.height);
        assert!(
            area < 20_000,
            "expected compact two-band bridge atlas, got {}x{} ({area})",
            packed.width,
            packed.height,
        );

        let body1 = &packed.entries["BRIDGE1"][&(BridgeFrameKind::Body, 0)];
        let bx = (body1.uv_origin[0] * packed.width as f32).round() as u32;
        let by = (body1.uv_origin[1] * packed.height as f32).round() as u32;
        assert_eq!(bx % align, 0);
        assert_eq!(by % align, 0);
        // Every mip level in BRIDGE1's 64x32 slot stays pure body_rgb (no magenta or shadow bleed).
        for level in 0..packed.mip_levels {
            let aw = (packed.width >> level) as usize;
            let ox = (bx >> level) as usize;
            let oy = (by >> level) as usize;
            let lw = (64 >> level) as usize;
            let lh = (32 >> level) as usize;
            let buf = atlas_mips::mip_level_slice(&packed.mip_chain_rgba, packed.width, packed.height, level);
            for y in 0..lh {
                for x in 0..lw {
                    let dst = ((oy + y) * aw + (ox + x)) * 4;
                    assert_eq!(
                        &buf[dst..dst + 4],
                        &[body_rgb[0], body_rgb[1], body_rgb[2], 255],
                        "level={level} ({x},{y})"
                    );
                }
            }
        }
        // Shadow entries keep their level-0 stencil indices intact.
        for i in 0..100u16 {
            let shadow = &packed.entries[&format!("ROCK{i:03}")][&(BridgeFrameKind::Shadow, 0)];
            let sx = (shadow.uv_origin[0] * packed.width as f32).round() as usize;
            let sy = (shadow.uv_origin[1] * packed.height as f32).round() as usize;
            assert_eq!(packed.source_indices[sy * packed.width as usize + sx], 1);
        }
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn gpu_bridge_atlas_builds_body_mips_and_keeps_100_exact() {
        use crate::render::atlas_mips::{linear_to_srgb_u8, srgb_decode_channel};
        use std::time::Duration;
        use wgpu::util::DeviceExt;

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
        .expect("explicit GPU test requires a wgpu adapter");
        let (device, queue) = crate::render::gpu::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("Bridge atlas mipmap test device"),
                ..Default::default()
            },
        ))
        .expect("request offscreen test device");
        let mut batch = BatchRenderer::new_with_device(
            &device,
            &queue,
            wgpu::TextureFormat::Bgra8UnormSrgb,
        );

        let bright = 220u8;
        let dark = 40u8;
        let mut rgba = Vec::with_capacity(64 * 32 * 4);
        let mut indices = Vec::with_capacity(64 * 32);
        for y in 0..32u32 {
            for x in 0..64u32 {
                if (4..60).contains(&x) && (4..28).contains(&y) {
                    let c = if (x + y) % 2 == 0 { bright } else { dark };
                    rgba.extend_from_slice(&[c, c, c, 255]);
                    indices.push(1);
                } else {
                    // Transparent cutout border with hidden magenta RGB to verify
                    // zero transparent-corner bleed into mip levels.
                    rgba.extend_from_slice(&[255, 0, 255, 0]);
                    indices.push(0);
                }
            }
        }
        let body_spr = RenderedBridge {
            key: BridgeAtlasKey {
                name: "BRIDGE1".into(),
                frame: 0,
                kind: BridgeFrameKind::Body,
            },
            rgba,
            source_indices: indices,
            width: 64,
            height: 32,
            offset_x: -32.0,
            offset_y: -16.0,
        };
        // Bright magenta neighboring body sprite to verify slot isolation.
        let neighbor_spr = RenderedBridge {
            key: BridgeAtlasKey {
                name: "BRIDGE2".into(),
                frame: 0,
                kind: BridgeFrameKind::Body,
            },
            rgba: [255u8, 0, 255, 255].repeat(32 * 32),
            source_indices: vec![1; 32 * 32],
            width: 32,
            height: 32,
            offset_x: 0.0,
            offset_y: 0.0,
        };
        let shadow_spr = RenderedBridge {
            key: BridgeAtlasKey {
                name: "BRIDGE1".into(),
                frame: 0,
                kind: BridgeFrameKind::Shadow,
            },
            rgba: shadow_stencil_to_rgba(&[1; 16]),
            source_indices: vec![1; 16],
            width: 4,
            height: 4,
            offset_x: 0.0,
            offset_y: 0.0,
        };
        let atlas = pack_bridge_sprites(
            &device,
            &queue,
            &batch,
            &[body_spr, neighbor_spr, shadow_spr],
        );
        let shadow_indices = atlas.texture.for_shadow().source_indices.clone();
        assert_eq!(atlas.texture.for_draw().source_indices, shadow_indices);
        assert_eq!(atlas.mip_level_count(), MAX_MIP_LEVELS);
        let body_entry = atlas.body_entry("BRIDGE1", 0).expect("bridge body entry");
        assert!(atlas.shadow_entry("BRIDGE1", 0).is_some());

        let render_bridge =
            |batch: &mut BatchRenderer, size: [u32; 2], zoom: f32| -> Vec<[u8; 4]> {
                let format = batch.target_format();
                batch.write_camera(
                    &queue,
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
                    label: Some("Bridge mip test color"),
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
                    label: Some("Bridge mip test depth"),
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
                let inst = crate::render::batch::SpriteInstance {
                    position: [0.0, 0.0],
                    size: body_entry.pixel_size,
                    uv_origin: body_entry.uv_origin,
                    uv_size: body_entry.uv_size,
                    depth: 0.5,
                    tint: [1.0; 3],
                    alpha: 1.0,
                    z_adjust: -30.0,
                    ..Default::default()
                };
                let buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("Bridge mip test instance"),
                    contents: bytemuck::bytes_of(&inst),
                    usage: wgpu::BufferUsages::VERTEX,
                });
                let mut encoder = device.create_command_encoder(&Default::default());
                {
                    let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Bridge mip test pass"),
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
                                load: wgpu::LoadOp::Clear(
                                    crate::render::native_z::STORED_DEPTH_CLEAR,
                                ),
                                store: wgpu::StoreOp::Store,
                            }),
                            stencil_ops: None,
                        }),
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                    batch.draw_zsprite_range(
                        &mut pass,
                        atlas.texture.for_draw(),
                        batch.default_zshape_bind_group(),
                        &buffer,
                        0,
                        1,
                        true,
                    );
                }
                let readback = crate::render::frame_readback::PendingTextureReadback::encode(
                    &device,
                    &mut encoder,
                    &color,
                    format,
                    size[0],
                    size[1],
                )
                .expect("encode bridge readback");
                let submission = queue.submit([encoder.finish()]);
                readback
                    .finish(&device, submission, Duration::from_secs(10))
                    .expect("finish bridge readback")
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|bgra| [bgra[2], bgra[1], bgra[0], bgra[3]])
                    .collect()
            };

        // 100% zoom: pixel-exact checkerboard and crisp cutout border.
        let px_100 = render_bridge(&mut batch, [64, 32], 1.0);
        assert_eq!(px_100[0], [0, 0, 0, 255], "100% cutout corner");
        assert_eq!(px_100[16 * 64 + 32][0], bright);
        assert_eq!(px_100[16 * 64 + 33][0], dark);

        // 50% and 25% zoom: smooth linear-light average, crisp cutout, zero magenta bleed.
        let expected_lin = 0.5
            * (srgb_decode_channel(bright as f32 / 255.0)
                + srgb_decode_channel(dark as f32 / 255.0));
        let expected_srgb = linear_to_srgb_u8(expected_lin);
        for (zoom, out_size, center) in [
            (0.5_f32, [32u32, 16], [16u32, 8]),
            (0.25_f32, [16u32, 8], [8u32, 4]),
        ] {
            let px = render_bridge(&mut batch, out_size, zoom);
            assert_eq!(px[0], [0, 0, 0, 255], "zoom {zoom} cutout corner");
            let c = px[(center[1] * out_size[0] + center[0]) as usize];
            assert!(
                c[0].abs_diff(expected_srgb) <= 3
                    && c[0].abs_diff(c[1]) <= 1
                    && c[1].abs_diff(c[2]) <= 1,
                "zoom {zoom} expected linear-light neutral ~{expected_srgb}, got {c:?}"
            );
        }

        // Shadow-only bridge atlas stays single-level (no color mips wasted).
        let shadow_only = pack_bridge_sprites(
            &device,
            &queue,
            &batch,
            &[RenderedBridge {
                key: BridgeAtlasKey {
                    name: "TREE01".into(),
                    frame: 0,
                    kind: BridgeFrameKind::Shadow,
                },
                rgba: shadow_stencil_to_rgba(&[1; 16]),
                source_indices: vec![1; 16],
                width: 4,
                height: 4,
                offset_x: 0.0,
                offset_y: 0.0,
            }],
        );
        assert_eq!(shadow_only.mip_level_count(), 1);
    }
}
