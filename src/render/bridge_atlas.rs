//! CellClass overlay shadow stencils and high-bridge bodies.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::render::atlas_growth;
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::cell_window::ArtExtent;
use crate::render::overlay_atlas::{OverlaySpriteEntry, stored_frame_offset};
use crate::rules::effect_asset_catalog::load_overlay_shape;
use crate::rules::overlay_types::{OverlayTypeFlags, OverlayTypeRegistry, is_high_bridge_index};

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
    pub texture: BatchTexture,
    entries: HashMap<String, HashMap<(BridgeFrameKind, u16), OverlaySpriteEntry>>,
    /// Union of every shadow entry's rectangle, fixed with `entries` at
    /// construction.
    shadow_extent: ArtExtent,
}

impl BridgeAtlas {
    /// The union of every shadow sprite's rectangle; bounds the cells whose
    /// shadow can reach a view (`render::cell_window`).
    pub fn shadow_extent(&self) -> ArtExtent {
        self.shadow_extent
    }

    pub fn body_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
        self.entries.get(name)?.get(&(BridgeFrameKind::Body, frame))
    }

    pub fn shadow_entry(&self, name: &str, frame: u16) -> Option<&OverlaySpriteEntry> {
        self.entries
            .get(name)?
            .get(&(BridgeFrameKind::Shadow, frame))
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
pub fn is_high_bridge_body_identity(overlay_id: u8, name: &str) -> bool {
    is_high_bridge_index(overlay_id) || is_high_bridge_body_name(name)
}

/// Body frames for each type that routes as a high bridge. Shadow material
/// for every overlay type is bound separately below. Repair writes 0x18/0x19/
/// 0xED/0xEE from the ramp family and direction (`sim::bridge_state::
/// ramp_repair`), and a crate image may name one, so map-authored cells alone
/// do not bound the set; gamemd loads every OverlayType's image.
fn needed_bridge_body_names(overlay_names: &BTreeMap<u8, String>) -> HashSet<&str> {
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
    overlay_names: &BTreeMap<u8, String>,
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
    let names: HashSet<_> = overlay_names.values().collect();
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
        // VERA-only (docs/picture-model-art.md): a type whose art declares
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
        let mut keys = HashSet::new();
        if body_names.contains(name.as_str()) {
            // DrawOverlay47F6A0 passes the body frame to CC_Draw_Shape;
            // GetFrameBounds69E7E9 bounds it by the whole SHP count.
            for frame in 0..shp.frames.len().min(256) {
                keys.insert(BridgeAtlasKey {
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
            keys.insert(BridgeAtlasKey {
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
    // VERA-only (docs/picture-model-art.md): the declared body pictures,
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
        // VERA-only (docs/picture-model-art.md): a declared body picture's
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

/// VERA-only (docs/picture-model-art.md): a picture shadow stencil's RGBA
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

/// VERA-only (docs/picture-model-art.md): [`render_bridge_sprite`]'s body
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
            // whole canvas around it, which is transparent and draws nothing
            // (see [`crop_body`]). A whole bridge picture's canvases would
            // otherwise wait for the pack together, and wasm memory never
            // shrinks.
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
fn pack_bridge_sprites(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batch: &BatchRenderer,
    sprites: &[RenderedBridge],
) -> BridgeAtlas {
    let max_texture_dim: u32 = device.limits().max_texture_dimension_2d;
    let sizes: Vec<[u32; 2]> = sprites
        .iter()
        .map(|sprite| [sprite.width, sprite.height])
        .collect();
    let plan = atlas_growth::plan_initial_shelves(
        &sizes,
        atlas_growth::InitialShelfPolicy {
            padding: atlas_growth::SPRITE_PADDING,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let atlas_width = plan.width;
    let atlas_height = plan.single_page_height().min(max_texture_dim);

    let mut rgba: Vec<u8> = vec![0u8; (atlas_width * atlas_height * 4) as usize];
    let mut source_indices = vec![0u8; (atlas_width * atlas_height) as usize];
    // Borrow the name during per-cell lookup; the ordinary sweep also visits
    // resource cells whose physical shadow frames are empty.
    let mut entries = HashMap::<_, HashMap<_, _>>::new();
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;

    for placed in &plan.placements {
        let [px, py] = placed.origin;
        let spr: &RenderedBridge = &sprites[placed.index];
        let w: u32 = spr.width;
        let h: u32 = spr.height;
        for y in 0..h {
            let src_start: usize = (y * w * 4) as usize;
            let src_end: usize = src_start + (w * 4) as usize;
            let dst_start: usize = (((py + y) * atlas_width + px) * 4) as usize;
            let dst_end: usize = dst_start + (w * 4) as usize;
            if src_end <= spr.rgba.len() && dst_end <= rgba.len() {
                rgba[dst_start..dst_end].copy_from_slice(&spr.rgba[src_start..src_end]);
                source_indices[dst_start / 4..dst_end / 4]
                    .copy_from_slice(&spr.source_indices[src_start / 4..src_end / 4]);
            }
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
            },
        );
    }

    let texture = batch.create_texture_on_device(
        device,
        queue,
        &rgba,
        atlas_width,
        atlas_height,
        Some(&source_indices),
    );
    let shadow_extent = ArtExtent::of(entries.values().flat_map(|frames| {
        frames
            .iter()
            .filter(|((kind, _), _)| *kind == BridgeFrameKind::Shadow)
            .map(|(_, entry)| entry)
    }));
    BridgeAtlas {
        texture,
        entries,
        shadow_extent,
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
/// body is cropped to its drawn texels ([`crop_body`]) and a picture sprite
/// whose texels another picture sprite already has is drawn from that one's
/// place, so neither the sprites nor the atlas hold those texels.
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
    /// The sprites the atlas holds, in the order they came. A cell, as the
    /// pack takes them from a shared borrow, which the native tail call of
    /// `build_bridge_atlas` passes.
    packed: std::cell::RefCell<Vec<RenderedBridge>>,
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
        self.packed.get_mut().push(sprite);
    }

    /// Picture sprites (docs/picture-model-art.md): bodies cropped to their
    /// drawn texels, and each drawn from a packed picture sprite of the same
    /// texels when there is one.
    fn extend(&mut self, sprites: impl IntoIterator<Item = RenderedBridge>) {
        for sprite in sprites {
            self.push_picture(sprite);
        }
    }

    fn push_picture(&mut self, sprite: RenderedBridge) {
        let sprite = match sprite.key.kind {
            BridgeFrameKind::Body => crop_body(sprite),
            // A shadow stencil is the stored frame's rectangle already, and
            // its rectangle seeds its Z walk; it is never cropped.
            BridgeFrameKind::Shadow => sprite,
        };
        let hash = {
            use std::hash::{Hash, Hasher};
            let mut hasher = std::hash::DefaultHasher::new();
            (sprite.width, sprite.height).hash(&mut hasher);
            sprite.rgba.hash(&mut hasher);
            sprite.source_indices.hash(&mut hasher);
            hasher.finish()
        };
        let packed = self.packed.get_mut();
        let same = self.by_texels.get(&hash).and_then(|candidates| {
            candidates.iter().copied().find(|&index| {
                let other = &packed[index];
                (other.width, other.height) == (sprite.width, sprite.height)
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
        self.packed.borrow().is_empty()
    }
}

/// The browser build's: picture body `sprite` cut down to the rectangle of
/// its drawn texels (index or alpha not zero), the cut carried into its offsets, so it
/// lands on the same screen pixels. Every texel cut away is index 0 and alpha
/// 0, which the body's blitters discard (`zsprite_shader.wgsl` `fs_write`,
/// `terrain_edit.wgsl` `own_pixel`), and a body walks its Z with the flat
/// gradient, one step a row from the screen row itself, so its first row
/// seeds nothing the cut changes (`native_z.wgsl` `native_row_z`, entry 0).
/// The original's CC_Draw_Shape draws an SHP frame's stored rectangle the
/// same way. One that draws nothing keeps one transparent texel, so its key
/// is still found.
#[cfg(any(
    all(test, feature = "wasm"),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[cfg_attr(not(target_arch = "wasm32"), allow(dead_code))]
fn crop_body(sprite: RenderedBridge) -> RenderedBridge {
    let (width, height) = (sprite.width as usize, sprite.height as usize);
    let drawn = |x: usize, y: usize| {
        let at = y * width + x;
        sprite
            .source_indices
            .get(at)
            .is_some_and(|&index| index != 0)
            || sprite.rgba.get(at * 4 + 3).is_some_and(|&alpha| alpha != 0)
    };
    let mut bounds: Option<[usize; 4]> = None;
    for y in 0..height {
        for x in 0..width {
            if drawn(x, y) {
                let [left, top, right, bottom] = bounds.get_or_insert([x, y, x, y]);
                *left = (*left).min(x);
                *top = (*top).min(y);
                *right = (*right).max(x);
                *bottom = (*bottom).max(y);
            }
        }
    }
    let [left, top, right, bottom] = bounds.unwrap_or([0, 0, 0, 0]);
    if bounds.is_some() && [left, top, right + 1, bottom + 1] == [0, 0, width, height] {
        return sprite;
    }
    let (cropped_width, cropped_height) = (right + 1 - left, bottom + 1 - top);
    let mut rgba = Vec::new();
    let mut indices = Vec::with_capacity(cropped_width * cropped_height);
    if bounds.is_some() {
        if !sprite.rgba.is_empty() {
            rgba.reserve_exact(cropped_width * cropped_height * 4);
        }
        for y in top..=bottom {
            let row = y * width;
            indices.extend_from_slice(&sprite.source_indices[row + left..=row + right]);
            if !sprite.rgba.is_empty() {
                rgba.extend_from_slice(&sprite.rgba[(row + left) * 4..(row + right + 1) * 4]);
            }
        }
    } else {
        indices.push(0);
        if !sprite.rgba.is_empty() {
            rgba.extend_from_slice(&[0; 4]);
        }
    }
    RenderedBridge {
        key: sprite.key,
        rgba,
        source_indices: indices,
        width: cropped_width as u32,
        height: cropped_height as u32,
        offset_x: sprite.offset_x + left as f32,
        offset_y: sprite.offset_y + top as f32,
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
    sprites: &BridgeSprites,
) -> BridgeAtlas {
    let mut packed: Vec<Option<RenderedBridge>> =
        sprites.packed.take().into_iter().map(Some).collect();
    let max_texture_dim: u32 = device.limits().max_texture_dimension_2d;
    let sizes: Vec<[u32; 2]> = packed
        .iter()
        .flatten()
        .map(|sprite| [sprite.width, sprite.height])
        .collect();
    let plan = atlas_growth::plan_initial_shelves(
        &sizes,
        atlas_growth::InitialShelfPolicy {
            padding: atlas_growth::SPRITE_PADDING,
            max_dim: max_texture_dim,
            split_pages: false,
        },
    );
    let atlas_width = plan.width;
    let atlas_height = plan.single_page_height().min(max_texture_dim);

    let mut rgba: Vec<u8> = vec![0u8; (atlas_width * atlas_height * 4) as usize];
    let mut source_indices = vec![0u8; (atlas_width * atlas_height) as usize];
    let mut entries = HashMap::<_, HashMap<_, _>>::new();
    let aw: f32 = atlas_width as f32;
    let ah: f32 = atlas_height as f32;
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
        }
    };
    let mut origins: Vec<Option<[u32; 2]>> = vec![None; packed.len()];

    for placed in &plan.placements {
        let [px, py] = placed.origin;
        let Some(spr) = packed[placed.index].take() else {
            continue;
        };
        let w: u32 = spr.width;
        let h: u32 = spr.height;
        for y in 0..h {
            let src_start: usize = (y * w * 4) as usize;
            let src_end: usize = src_start + (w * 4) as usize;
            let dst_start: usize = (((py + y) * atlas_width + px) * 4) as usize;
            let dst_end: usize = dst_start + (w * 4) as usize;
            if dst_end > rgba.len() || src_end / 4 > spr.source_indices.len() {
                continue;
            }
            let row = &spr.source_indices[src_start / 4..src_end / 4];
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
            source_indices[dst_start / 4..dst_end / 4].copy_from_slice(row);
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

    let texture = batch.create_texture_on_device(
        device,
        queue,
        &rgba,
        atlas_width,
        atlas_height,
        Some(&source_indices),
    );
    log::info!(
        "Bridge atlas: {atlas_width}x{atlas_height} px ({} MiB with its indices), {} sprites: {} packed, {} drawn from the same texels",
        (u64::from(atlas_width) * u64::from(atlas_height) * 5) >> 20,
        sizes.len() + sprites.shared.len(),
        sizes.len(),
        sprites.shared.len()
    );
    drop((rgba, source_indices));
    crate::util::memory_stage::log("the bridge atlas");
    let shadow_extent = ArtExtent::of(entries.values().flat_map(|frames| {
        frames
            .iter()
            .filter(|((kind, _), _)| *kind == BridgeFrameKind::Shadow)
            .map(|(_, entry)| entry)
    }));
    BridgeAtlas {
        texture,
        entries,
        shadow_extent,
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
    fn a_browser_body_is_cropped_to_its_drawn_texels_on_the_same_screen_pixels() {
        // A 4x3 canvas drawing two texels, at (1, 1) and (2, 2).
        #[rustfmt::skip]
        let canvas = [
            0, 0, 0, 0,
            0, 5, 0, 0,
            0, 0, 7, 0,
        ];
        let cropped = crop_body(body("BRIDGE1", &canvas, 4, [-2.0, -17.0]));
        assert_eq!((cropped.width, cropped.height), (2, 2));
        assert_eq!(cropped.source_indices, [5, 0, 0, 7]);
        assert_eq!(&cropped.rgba[..4], &[5, 5, 5, 255]);
        assert_eq!(&cropped.rgba[12..], &[7, 7, 7, 255]);
        // Its top-left texel lands where the canvas's (1, 1) did.
        assert_eq!((cropped.offset_x, cropped.offset_y), (-1.0, -16.0));

        // An alpha-only texel counts as drawn too (an RGBA source pixel).
        let mut alpha_only = body("BRIDGE1", &[0, 0, 0, 0], 2, [0.0, 0.0]);
        alpha_only.rgba[7] = 255;
        let cropped = crop_body(alpha_only);
        assert_eq!(
            (cropped.width, cropped.height, cropped.offset_x),
            (1, 1, 1.0)
        );

        // A frame drawing nothing keeps its key with one transparent texel.
        let empty = crop_body(body("BRIDGE1", &[0; 6], 3, [4.0, 4.0]));
        assert_eq!((empty.width, empty.height), (1, 1));
        assert_eq!((empty.source_indices, empty.rgba), (vec![0], vec![0; 4]));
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
        let packed = sprites.packed.borrow();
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
        // Cropped by the column it does not draw, as BRIDGE1 is.
        assert_eq!(*offsets, [1.0, -15.0]);
        assert_eq!((packed[0].offset_x, packed[0].offset_y), (1.0, 0.0));
    }

    #[cfg(feature = "wasm")]
    #[test]
    fn a_browser_picture_shadow_stencil_keeps_its_stored_rectangle() {
        // Its rectangle seeds the shadow's Z walk, so it is never cut.
        let mut shadow = body("TROCK05", &[0, 0, 0, 1], 2, [-1.0, -1.0]);
        shadow.key.kind = BridgeFrameKind::Shadow;
        shadow.rgba.clear();
        let mut sprites = BridgeSprites::default();
        sprites.extend([shadow]);
        let packed = sprites.packed.borrow();
        assert_eq!((packed[0].width, packed[0].height), (2, 2));
        assert_eq!((packed[0].offset_x, packed[0].offset_y), (-1.0, -1.0));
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
        let packed = sprites.packed.borrow();
        assert_eq!(packed.len(), 3);
        for body in &packed[..2] {
            assert_eq!((body.width, body.height), (2, 2), "not cropped");
            assert_eq!((body.offset_x, body.offset_y), (-1.0, -16.0));
            assert_eq!(body.source_indices, canvas);
        }
        assert_eq!(packed[2].rgba, [0, 0, 0, 0, 0, 0, 0, 255]);
    }
}
