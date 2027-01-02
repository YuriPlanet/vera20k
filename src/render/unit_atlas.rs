//! Unit sprite atlas — voxel pictures drawn on first use into packed GPU
//! texture pages.
//!
//! The original renders a voxel image the first time a draw asks for it and
//! keeps it: `TechnoClass::Draw @ 0x00706640` renders a cache miss
//! (`0x00706ED0`), stores the image in its type's cache (`0x006C89E0`), and
//! later hits blit the stored copy (`0x00707480`). Nothing is drawn ahead.
//! This atlas does the same with its pictures: map load and each new voxel
//! model mid-match only admit the model ([`admit_world_and_image_models`]), with its
//! parsed files, HVA frame counts and the keys it can draw. The first
//! [`UnitAtlas::get`] of a key rasterizes it on the software rasterizer and
//! shelf-places it on a page; [`UnitAtlas::upload`] writes it before the
//! frame draws. A picture never moves once placed. Unit SpriteInstances
//! reference UV regions within one page while the app layer preserves the
//! original flat draw order across page changes.
//!
//! ## Dependency rules
//! - Part of render/ — depends on assets/ (VXL/HVA/Palette), render/batch (GPU upload),
//!   render/vxl_raster (software rendering).
//! - Reads from sim/ via EntityStore iteration (GameEntity fields).

use crate::util::lookup_hash::LookupMap;
use crate::util::time::Instant;
use std::cell::{Ref, RefCell};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::Arc;

#[path = "unit_shadow_cache.rs"]
mod shadow_cache;
pub(super) use shadow_cache::masked_shadow_sprite;
pub use shadow_cache::{ShadowBody, UnitShadowPart, composite_mask_part};

#[path = "unit_hd.rs"]
mod hd;
use hd::Coverage;
pub(super) use hd::grow_hd_page;

use crate::assets::asset_manager::AssetManager;
use crate::assets::hva_file::HvaFile;
use crate::assets::vpl_file::VplFile;
use crate::assets::vxl_file::VxlFile;
use crate::map::voxel_pose::VxlSlopeBlend;
use crate::render::atlas_growth::{self, GrowthShelf, ShelfCursor};
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::vxl_raster::{self, VxlRenderParams, VxlSprite};
use crate::rules::ruleset::RuleSet;
use crate::rules::voxel_asset_catalog::{LoadedVoxelModel, VoxelModels};

/// Edge of a page. One byte per texel makes it 16 MB, room for the pictures
/// a usual match draws; a page opens when the last one is full.
const PAGE_SIZE: u32 = 4096;
// Private atlas companion, never a native HVA frame. It preserves the existing
// geometry when a prepared native shadow's runtime caller is unsupported.
pub const LEGACY_SHADOW_FRAME: u32 = u32::MAX;
/// Unit73C468 separates the grounded composed mask from unmasked flight.
/// This atlas discriminator never changes the HVA frame used by a shadow.
pub const GROUNDED_SHADOW_FRAME_FLAG: u32 = 0x8000_0000;
// VxlLayer lives in rules::voxel_frame_catalog — re-exported here for convenience.
pub use crate::rules::voxel_frame_catalog::VxlLayer;

/// The locomotor Draw_Matrix arm a posed body is drawn through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PoseTilt {
    /// `FlyLocomotionClass`'s crashing arm (`0x004CF610`): roll and pitch in
    /// radians (`TechnoClass+0x328`, `+0x32C`). `aircraft_pitch` is the Kratos
    /// `AircraftAttitude` rotation applied afterwards at hook `0x004CF80D`.
    Fly {
        angles: [f32; 2],
        aircraft_pitch: f32,
    },
    /// `FlyLocomotionClass::Draw_Matrix @ 0x004CF610` normal-flight arm:
    /// optional type PitchAngle about Y and signed RollAngle about X, after
    /// SecondaryFacing yaw. This is distinct from the crashing arm's X-then-Y
    /// `TechnoClass+0x328/+0x32C` pose.
    FlyNormal {
        pitch: f32,
        roll: f32,
        aircraft_pitch: f32,
    },
    /// An Extended flight keeps its interpolated yaw through voxel rasterization.
    Flight { facing: u16, angles: [f32; 3] },
    /// `JumpjetLocomotionClass`'s `TiltCrashJumpjet=` arm (`0x0054DCC0`), with
    /// the same roll and pitch.
    Jumpjet([f32; 2]),
    /// Phobos `JumpjetTilt=`: native Jumpjet tilt plus the extra roll/pitch
    /// from speed, acceleration and turn difference.
    JumpjetPhobos { angles: [f32; 2], extra: [f32; 2] },
    /// `RocketLocomotionClass::Draw_Matrix` (`0x00663470`): CurrentPitch in
    /// radians above the horizon, never zero here.
    Rocket(f32),
    /// Shared Drive4AFF60/Ship69F670 dynamic matrix, retained per Unit part.
    /// Hover513F40's rocking arm draws it at slope 0.
    Ground(vxl_raster::GroundPose),
}

/// Cache key: unique combination of object type, facing, layer, frame, and slope.
///
/// Note: house color is NOT in the key. Atlas tiles store house-neutral palette
/// indices (post-VPL, pre-house-remap); house remap happens at fragment-shader
/// time. Dropping the house dimension is the central memory win of the GPU
/// remap architecture — N players no longer multiply atlas size.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct UnitSpriteKey {
    /// Object type ID from rules.ini (e.g., "HTNK"). Every drawn object builds
    /// and clones keys each frame, and a name this short stays inline.
    pub type_id: smol_str::SmolStr,
    /// Selected gun model for Turret/Barrel (and a transient crash composite).
    /// Body and Shadow keys always use zero, so gun changes share the hull.
    pub turret_index: i32,
    /// Facing direction (0–255).
    pub facing: u8,
    /// Which VXL layer this entry represents.
    pub layer: VxlLayer,
    /// HVA animation frame index. 0 for most units; >0 for multi-frame animations.
    pub frame: u32,
    /// Slope table row (`voxel_slope::ramp_row`): the terrain slope type
    /// (0–16), or 21–24 for an edge ramp with Phobos on. 0 = flat,
    /// 1-4 = edge ramps, 5-8 = corner ramps, 9-12 = corner tilt at
    /// NW/NE/SE/SW (alias of 5-8 in gamemd.exe), 13-16 = edge tilt
    /// at NW/NE/SE/SW. The consumer in app/presentation/instances/units.rs
    /// clamps any slope type ≥ 17 to 0 before constructing this key. Different
    /// slopes produce distinct sprites with tilted models.
    pub slope_type: u8,
    /// A barrel's pitch step, `d32 - 8` of the unit's barrel elevation
    /// (`TechnoClass+0x370`); 0 for every other layer.
    pub barrel_pitch: i8,
}

impl UnitSpriteKey {
    fn raster_params(
        &self,
        slope_blend: Option<VxlSlopeBlend>,
        use_buffer: bool,
    ) -> VxlRenderParams {
        VxlRenderParams {
            frame: if self.layer == VxlLayer::Shadow {
                0
            } else {
                self.frame
            },
            facing: self.facing,
            slope_type: self.slope_type,
            slope_blend,
            use_buffer,
            ..VxlRenderParams::default()
        }
    }
}

/// UV and offset data for one sprite within the unit atlas.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitSpriteEntry {
    /// Top-left UV coordinate in the atlas (0.0..1.0).
    pub uv_origin: [f32; 2],
    /// UV width and height (0.0..1.0).
    pub uv_size: [f32; 2],
    /// Sprite dimensions in pixels.
    pub pixel_size: [f32; 2],
    /// X offset from the model's center to the sprite's top-left corner.
    /// Used to position the sprite so the unit appears centered on its cell.
    pub offset_x: f32,
    /// Y offset from the model's center to the sprite's top-left corner.
    pub offset_y: f32,
    /// Native per-part destination x/y/width/height relative to its draw
    /// anchor, independent of padded atlas storage. None means the asset
    /// could not provide trustworthy native bounds; do not split from padding.
    pub native_draw_bounds: Option<[i32; 4]>,
    /// Texture page containing this sprite.
    pub page: usize,
}

impl UnitSpriteEntry {
    /// The width and height of the native render it stands for: its native
    /// draw bounds', else its pixel size.
    pub fn native_size(&self) -> [i32; 2] {
        self.native_draw_bounds.map_or(
            self.pixel_size.map(|size| size as i32),
            |[_, _, width, height]| [width, height],
        )
    }
}

/// Observation of resident palette-index textures, including unused page space.
/// This excludes CPU caches, pose/slope caches, other atlases and driver overhead.
/// The default is the receipt of an atlas never built: no sprites and no pages.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
pub struct UnitAtlasStatistics {
    pub resident_sprite_count: usize,
    /// Sprites rasterized on first use since the atlas was made, including
    /// shadow sprites; this is not the number successfully admitted to pages.
    pub last_build_rasterized_sprite_count: u32,
    pub pages: Vec<UnitAtlasPageStatistics>,
    pub total_texel_payload_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct UnitAtlasPageStatistics {
    pub extent: [u32; 3],
    pub format: &'static str,
    pub dimension: &'static str,
    pub mip_level_count: u32,
    pub sample_count: u32,
    pub texel_payload_bytes: u64,
}

/// A paged GPU texture atlas of unit voxel pictures, each drawn the first
/// time a draw asks for it.
///
/// Made at map load, or with the world's first voxel model, and queried
/// per-frame to build unit SpriteInstances. Draws hold it shared, so the
/// pictures they draw live behind a `RefCell` until [`Self::upload`].
pub struct UnitAtlas {
    /// Owned identity token for cross-frame shadow caches that key on immutable
    /// atlas placements. Dropping this atlas drops the strong count immediately.
    epoch: Arc<()>,
    /// Texture pages, created by [`Self::upload`] as first-use draws open them.
    pages: Vec<BatchTexture>,
    /// The pictures drawn so far, where they sit, and the keys still to draw.
    /// Draw visitors share the atlas until upload.
    resident: RefCell<Resident>,
    /// Voxel models admitted so far. Every key derives from a model, so
    /// coverage is checked per model, never per key.
    covered: UnitAtlasDemand,
    /// `VOXELS.VPL`, read when the first model is admitted; None draws with
    /// the rasterizer's fallback N·L shading.
    vpl: Option<Arc<VplFile>>,
    /// The device's 2D texture limit, which bounds pages and pictures.
    max_texture_dim: u32,
    /// Double-resolution pages grow by rows. The native UVs never move.
    hd_pages: Vec<Option<wgpu::TextureView>>,
    hd_voxels: bool,
}

/// [`UnitAtlas::resident`]: the CPU side of every picture.
#[derive(Default)]
struct Resident {
    /// One dense row per placed picture. Draws resolve by key and shadow
    /// composition resolves by the page rectangle of an already drawn part.
    entries: LookupMap<UnitSpriteKey, usize>,
    by_place: HashMap<SpritePlace, usize>,
    pictures: Vec<Picture>,
    /// Admitted pictures that failed rasterization. A missing key outside
    /// the frame ranges needs no entry.
    failed: HashSet<UnitSpriteKey>,
    /// Models own the frame ranges and last pose used to draw their parts.
    models: HashMap<smol_str::SmolStr, AtlasModel>,
    /// Both bindings share a shelf: moving even one sprite changes
    /// floating-point interpolation when zoomed out.
    shelf: Option<GrowthShelf>,
    /// The HD binding of the current shelf, created on its first HD picture.
    hd_slot: Option<usize>,
    page_slots: Vec<PageSlot>,
    /// Texels placed since the last upload, in the order they were placed.
    uploads: Vec<PendingTexels>,
    /// One index per HD picture waiting for the first close view or a replacement.
    hd_uploads: Vec<usize>,
    /// Sprites rasterized so far.
    rendered: u32,
}

/// A native texture or a second binding that shares it. The latter samples
/// a one-byte HD texture above 100% zoom. Both use identical native UVs.
struct PageSlot {
    size: [u32; 2],
    shared_with: Option<usize>,
}

/// One write in draw order. A first placement reads from the picture,
/// a shadow replacement brings its own masked pixels.
struct PendingTexels {
    index: usize,
    write: AtlasWrite,
}

enum AtlasWrite {
    Place,
    Shadow(Vec<u8>),
}

/// The voxel models a world can draw: vehicle types seeded as ground units
/// (every slope) or as aircraft (flat only), and building voxel turrets. A
/// model's sprite keys depend on nothing else, so this is what coverage and
/// refreshes are decided on.
#[derive(Debug, Default)]
pub struct UnitAtlasDemand {
    ground: BTreeSet<String>,
    air: BTreeSet<String>,
    turrets: BTreeSet<String>,
}

/// One voxel model an object draws with.
#[derive(Clone, Copy)]
enum VoxelModel<'a> {
    Ground(&'a str),
    Air(&'a str),
    Turret(&'a str),
    /// A voxel type drawn from its declared model
    /// (`docs/en/picture-model-art.md`): it has no picture here, but the unit
    /// draw visits objects only while an atlas exists, so it asks for one.
    Declared,
}

/// The voxel models `objects` draw with, keyed by rules type, each once
/// however many objects share it: an object's model follows from its type,
/// whether it is voxel, and its class.
/// Buildings keep that identity too: their native loader resolves separate
/// TurretAnim turret/barrel slots, and the draw consumes their own metadata.
fn voxel_models<'a>(
    objects: impl Iterator<Item = &'a crate::sim::game_entity_state::GameEntity> + 'a,
    rules: Option<&'a RuleSet>,
    interner: Option<&'a crate::sim::intern::StringInterner>,
) -> impl Iterator<Item = VoxelModel<'a>> + 'a {
    let mut asked = crate::util::lookup_hash::LookupSet::default();
    objects.filter_map(move |entity| {
        let voxel = entity.is_voxel();
        let category = entity.category();
        if !voxel && !category.is_structure() {
            return None;
        }
        let aircraft = category.is_aircraft();
        if !asked.insert((entity.type_ref(), voxel, aircraft)) {
            return None;
        }
        let type_str = interner.map_or("", |i| i.resolve(entity.type_ref()));
        // A type drawn from a declared model (`docs/en/picture-model-art.md`)
        // never draws its VXL; retail art declares none. A building's
        // declared guns draw without the atlas.
        if rules.is_some_and(|rules| rules.draws_declared_model(type_str)) {
            return voxel.then_some(VoxelModel::Declared);
        }
        if voxel {
            return Some(if aircraft {
                VoxelModel::Air(type_str)
            } else {
                VoxelModel::Ground(type_str)
            });
        }
        let obj = rules?.object(type_str)?;
        (obj.turret_anim_is_voxel && obj.turret_anim.is_some())
            .then_some(VoxelModel::Turret(type_str))
    })
}

/// Whether `atlas` — None while no unit atlas exists — has admitted every
/// voxel model the world draws, so no admission is needed. It asks once for
/// each model and stops at the first miss. A world of voxel objects that all
/// draw declared models still needs an atlas to exist ([`VoxelModel::Declared`]).
pub fn atlas_covers_world(
    atlas: Option<&UnitAtlas>,
    entities: &crate::sim::entity_store::EntityStore,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
) -> bool {
    atlas_covers_objects(atlas, entities.values(), rules, interner)
}

/// Whether `atlas` has admitted every voxel model `objects` draw: the
/// atlas check asks this of the objects whose look changed.
pub fn atlas_covers_objects<'a>(
    atlas: Option<&UnitAtlas>,
    objects: impl Iterator<Item = &'a crate::sim::game_entity_state::GameEntity> + 'a,
    rules: Option<&'a RuleSet>,
    interner: Option<&'a crate::sim::intern::StringInterner>,
) -> bool {
    let mut models = voxel_models(objects, rules, interner);
    match atlas {
        Some(atlas) => models.all(|model| atlas.covered.contains(model)),
        None => models.next().is_none(),
    }
}

impl UnitAtlasDemand {
    /// Every voxel model the world's objects draw with.
    pub fn of_world(
        entities: &crate::sim::entity_store::EntityStore,
        rules: Option<&RuleSet>,
        interner: Option<&crate::sim::intern::StringInterner>,
    ) -> Self {
        let mut demand = Self::default();
        for model in voxel_models(entities.values(), rules, interner) {
            if !demand.contains(model) {
                let (set, type_id) = match model {
                    VoxelModel::Ground(type_id) => (&mut demand.ground, type_id),
                    VoxelModel::Air(type_id) => (&mut demand.air, type_id),
                    VoxelModel::Turret(type_id) => (&mut demand.turrets, type_id),
                    VoxelModel::Declared => continue,
                };
                set.insert(type_id.to_string());
            }
        }
        demand
    }

    fn contains(&self, model: VoxelModel<'_>) -> bool {
        match model {
            VoxelModel::Ground(type_id) => self.ground.contains(type_id),
            VoxelModel::Air(type_id) => self.air.contains(type_id),
            VoxelModel::Turret(type_id) => self.turrets.contains(type_id),
            VoxelModel::Declared => true,
        }
    }

    pub fn is_empty(&self) -> bool {
        self.ground.is_empty() && self.air.is_empty() && self.turrets.is_empty()
    }

    fn len(&self) -> usize {
        self.ground.len() + self.air.len() + self.turrets.len()
    }

    /// The models in `self` that `covered` does not hold.
    fn without(&self, covered: &Self) -> Self {
        let missing = |mine: &BTreeSet<String>, theirs: &BTreeSet<String>| {
            mine.difference(theirs).cloned().collect()
        };
        Self {
            ground: missing(&self.ground, &covered.ground),
            air: missing(&self.air, &covered.air),
            turrets: missing(&self.turrets, &covered.turrets),
        }
    }

    fn extend(&mut self, other: Self) {
        self.ground.extend(other.ground);
        self.air.extend(other.air);
        self.turrets.extend(other.turrets);
    }
}

impl UnitAtlas {
    /// The style baked into this model's stable pictures. TechnoClass's
    /// uncached draw (706ED0) reads the actual Type at706F02 and its
    /// UseBuffer at+DAC. UnitClass can select this model through another
    /// type's UnloadingClass (73B4D8). A differing draw needs a style variant.
    pub fn raster_style(&self, key: &UnitSpriteKey) -> Option<bool> {
        let resident = self.resident.borrow();
        let row = resident.models.get(&key.type_id)?;
        if row.frames.is_empty() {
            return None;
        }
        Some(row.model.as_ref()?.use_buffer)
    }

    /// The pool bytes `key`'s image takes when the original caches it,
    /// drawing it first if no draw has asked for it yet.
    pub fn pool_bytes(&self, key: &UnitSpriteKey) -> Option<u32> {
        let picture = self.picture(key)?;
        picture.source.map(|_| picture.pool_bytes)
    }

    /// The atlas entry for `key`, its picture drawn the first time any draw
    /// asks for it: `TechnoClass::Draw @ 0x00706640` renders a cache miss
    /// (`0x00706ED0`) and stores it (`0x006C89E0`) for later hits to blit
    /// (`0x00707480`). None for a key no admitted model draws, or whose
    /// picture fails to draw. A picture drawn here reaches its page at the
    /// next [`Self::upload`].
    pub fn get(&self, key: &UnitSpriteKey) -> Option<UnitSpriteEntry> {
        Some(self.picture(key)?.entry)
    }

    fn picture(&self, key: &UnitSpriteKey) -> Option<Ref<'_, Picture>> {
        let placed = self.resident.borrow().entries.get(key).copied();
        let index = placed.or_else(|| self.draw_first_use(key))?;
        Some(Ref::map(self.resident.borrow(), |r| &r.pictures[index]))
    }

    /// Rasterize `key` on its first request and place it, with the legacy
    /// shadow companion that is drawn beside a shadow template; a request for
    /// the companion draws its template.
    fn draw_first_use(&self, key: &UnitSpriteKey) -> Option<usize> {
        let drawn = if key.layer == VxlLayer::Shadow && key.frame == LEGACY_SHADOW_FRAME {
            UnitSpriteKey {
                frame: 0,
                ..key.clone()
            }
        } else {
            key.clone()
        };
        let mut resident = self.resident.borrow_mut();
        if resident.entries.contains_key(&drawn) || resident.failed.contains(&drawn) {
            return None;
        }
        let model = resident.models.get_mut(&drawn.type_id)?;
        if !model.frames.admits(&drawn) {
            return None;
        }
        let Some(RenderedKey {
            sprite,
            legacy_shadow,
        }) = render_unit_key(
            model.model.as_ref()?,
            &drawn,
            self.vpl.as_deref(),
            &mut model.pose,
            self.max_texture_dim >= PAGE_SIZE * 2,
        )
        else {
            log::debug!("VXL {} produced no sprite for {drawn:?}", drawn.type_id);
            resident.failed.insert(drawn);
            return None;
        };
        for sprite in legacy_shadow.into_iter().chain([sprite]) {
            resident.place(sprite, self.max_texture_dim);
        }
        if !resident.entries.contains_key(&drawn) {
            resident.failed.insert(drawn);
        }
        resident.entries.get(key).copied()
    }

    /// Enable the queued HD uploads on first zoom. Earlier pictures
    /// already have the same coverage as ones drawn after the zoom.
    pub fn set_hd_voxels(&mut self, on: bool) {
        self.hd_voxels = on;
    }

    /// Create the pages first-use draws opened and write the pictures drawn
    /// since the last upload. A frame calls this after building its objects
    /// and before drawing them; the queue writes land before its draws.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, batch: &BatchRenderer) {
        let resident = self.resident.get_mut();
        for slot in &resident.page_slots[self.pages.len()..] {
            let [width, height] = slot.size;
            let texture = match slot.shared_with {
                Some(native) => self.pages[native].clone(),
                None => batch.create_blank_unit_atlas_texture(device, width, height),
            };
            self.pages.push(texture);
        }
        for PendingTexels { index, write } in resident.uploads.drain(..) {
            let picture = &resident.pictures[index];
            let entry = picture.entry;
            let [width, height] = resident.page_slots[entry.page].size;
            let origin = [
                (entry.uv_origin[0] * width as f32).round() as u32,
                (entry.uv_origin[1] * height as f32).round() as u32,
            ];
            let size = entry.pixel_size.map(|side| side as u32);
            let page = &mut self.pages[entry.page];
            let native = match &write {
                AtlasWrite::Place => &picture.pixels,
                AtlasWrite::Shadow(mask) => mask,
            };
            atlas_growth::write_texels(queue, page.view.texture(), origin, size, 1, native);
        }
        if self.hd_voxels && !resident.hd_uploads.is_empty() {
            self.upload_hd_pages(device, queue, batch);
        }
    }

    /// Number of pictures drawn so far.
    pub fn sprite_count(&self) -> usize {
        self.resident.borrow().entries.len()
    }

    /// Derive capture evidence from the actual resources. No simulation state
    /// or per-frame counters are maintained for this observation.
    pub fn statistics(&self) -> anyhow::Result<UnitAtlasStatistics> {
        let mut pages = Vec::with_capacity(self.pages.len());
        let mut total_texel_payload_bytes = 0_u64;
        let resident = self.resident.borrow();
        for (index, page) in self.pages.iter().enumerate() {
            if resident.page_slots[index].shared_with.is_some() {
                continue;
            }
            // wgpu 27 exposes the original descriptor through TextureView's
            // texture handle. Do not estimate from sprite sizes or roster keys.
            let texture = page.view.texture();
            let extent = texture.size();
            anyhow::ensure!(
                texture.format() == wgpu::TextureFormat::R8Uint
                    && texture.dimension() == wgpu::TextureDimension::D2
                    && texture.mip_level_count() == 1
                    && texture.sample_count() == 1
                    && extent.depth_or_array_layers == 1
                    && extent.width > 0
                    && extent.height > 0,
                "UnitAtlas payload accounting requires a single-layer/mip/sample D2 R8Uint texture: {:?}, {:?}, {:?}, mips={}, samples={}",
                extent,
                texture.format(),
                texture.dimension(),
                texture.mip_level_count(),
                texture.sample_count(),
            );
            let texel_payload_bytes = u64::from(extent.width) * u64::from(extent.height);
            total_texel_payload_bytes = total_texel_payload_bytes
                .checked_add(texel_payload_bytes)
                .ok_or_else(|| anyhow::anyhow!("UnitAtlas texture payload total overflow"))?;
            pages.push(UnitAtlasPageStatistics {
                extent: [extent.width, extent.height, extent.depth_or_array_layers],
                format: "R8Uint",
                dimension: "D2",
                mip_level_count: texture.mip_level_count(),
                sample_count: texture.sample_count(),
                texel_payload_bytes,
            });
        }
        Ok(UnitAtlasStatistics {
            resident_sprite_count: resident.entries.len(),
            last_build_rasterized_sprite_count: resident.rendered,
            pages,
            total_texel_payload_bytes,
        })
    }

    /// Draw bindings in page index order. Two bindings can share one native texture.
    pub fn pages(&self) -> &[BatchTexture] {
        &self.pages
    }

    /// An atlas with no model admitted and no picture drawn, whose pages and
    /// pictures stay within the device's `max_texture_dim`.
    fn new(max_texture_dim: u32) -> Self {
        Self {
            epoch: Arc::new(()),
            pages: Vec::new(),
            resident: RefCell::default(),
            covered: UnitAtlasDemand::default(),
            vpl: None,
            max_texture_dim,
            hd_pages: Vec::new(),
            hd_voxels: false,
        }
    }

    /// Weak epoch token identifying this atlas's immutable placements.
    pub fn epoch(&self) -> std::sync::Weak<()> {
        Arc::downgrade(&self.epoch)
    }
}

/// Atlas placement and its original pixels stay fixed after insertion.
/// Shadow uploads change the page, leaving this template available for
/// recomposition after an image cache flush.
struct Picture {
    entry: UnitSpriteEntry,
    pixels: Vec<u8>,
    // Only coverage is retained after upload, for masked shadow cache fills.
    coverage: Option<Coverage>,
    pending_hd: Option<Vec<u8>>,
    shadow_center: Option<[f32; 2]>,
    /// First source for this key. Geometry-only fixtures have no raster.
    source: Option<usize>,
    pool_bytes: u32,
    mask: Option<MaskStamp>,
}

#[derive(Clone, Copy)]
struct MaskStamp {
    /// A frame-local pose had only native pixels before the first zoom.
    refresh_hd: bool,
    flushes: u32,
    pool_bytes: u32,
}

/// An atlas rectangle: page, UV origin and UV size, compared bit for bit.
type SpritePlace = (usize, [u32; 2], [u32; 2]);

fn sprite_place(entry: &UnitSpriteEntry) -> SpritePlace {
    (
        entry.page,
        entry.uv_origin.map(f32::to_bits),
        entry.uv_size.map(f32::to_bits),
    )
}

impl Resident {
    /// Place a rasterized sprite on the open page, opening another when it
    /// is full, and stage its texels for the next upload. A sprite larger
    /// than the texture limit, or whose pixels do not fill it, is counted
    /// and left out.
    fn place(&mut self, raster: UnitRaster, max_dim: u32) {
        let UnitRaster {
            key,
            mut sprite,
            shadow_center,
            native_draw_bounds,
        } = raster;
        self.rendered = self.rendered.saturating_add(1);
        let [width, height] = [sprite.width, sprite.height];
        if sprite.palette_indices.len() != width as usize * height as usize {
            log::warn!(
                "{} VXL sprite has {} pixels for {width}x{height}",
                key.type_id,
                sprite.palette_indices.len(),
            );
            return;
        }
        let hd = sprite
            .hd
            .take()
            .filter(|hd| hd.palette_indices.len() == 4 * sprite.palette_indices.len())
            .map(|hd| match std::sync::Arc::try_unwrap(hd) {
                Ok(data) => data.palette_indices,
                Err(shared) => shared.palette_indices.clone(),
            });
        let spot = self
            .shelf
            .as_mut()
            .and_then(|open| Some((open.page, open.shelf.place(width, height)?)));
        let (native, origin) = match spot {
            Some(spot) => spot,
            None => {
                let size = [width, height].map(|side| PAGE_SIZE.max(side).min(max_dim));
                let mut shelf = ShelfCursor::new(size[0], size[1]);
                let Some(origin) = shelf.place(width, height) else {
                    log::warn!(
                        "{} VXL sprite ({width}x{height}) exceeds the texture limit {max_dim}",
                        key.type_id,
                    );
                    return;
                };
                let page = self.page_slots.len();
                log::debug!("Unit atlas page {page} ({}x{})", size[0], size[1]);
                self.page_slots.push(PageSlot {
                    size,
                    shared_with: None,
                });
                self.shelf = Some(GrowthShelf { page, shelf });
                self.hd_slot = None;
                (page, origin)
            }
        };
        let size = self.page_slots[native].size;
        let page = if hd.is_some() {
            *self.hd_slot.get_or_insert_with(|| {
                let alias = self.page_slots.len();
                self.page_slots.push(PageSlot {
                    size,
                    shared_with: Some(native),
                });
                alias
            })
        } else {
            native
        };
        let entry = unit_entry(&sprite, native_draw_bounds, origin, page, size);
        let pool_bytes = crate::render::voxel_image_cache::sprite_pool_bytes(
            &sprite.palette_indices,
            [width, height],
            [sprite.offset_x, sprite.offset_y],
            native_draw_bounds,
        );
        let index = self.pictures.len();
        let coverage = hd.as_ref().map(|pixels| Coverage::new(pixels, width));
        if hd.is_some() {
            self.hd_uploads.push(index);
        }
        self.uploads.push(PendingTexels {
            index,
            write: AtlasWrite::Place,
        });
        let source = if let Some(old) = self.entries.insert(key, index) {
            let previous = &self.pictures[old];
            self.by_place.remove(&sprite_place(&previous.entry));
            previous.source.unwrap_or(index)
        } else {
            index
        };
        self.by_place.entry(sprite_place(&entry)).or_insert(source);
        self.pictures.push(Picture {
            entry,
            pixels: sprite.palette_indices,
            coverage,
            pending_hd: hd,
            shadow_center,
            source: Some(source),
            pool_bytes,
            mask: None,
        });
    }

    fn rendered_by_key(&self, key: &UnitSpriteKey) -> Option<&Picture> {
        let current = &self.pictures[*self.entries.get(key)?];
        Some(&self.pictures[current.source?])
    }

    fn rendered_by_place(&self, part: &UnitSpriteEntry) -> Option<&Picture> {
        Some(&self.pictures[*self.by_place.get(&sprite_place(part))?])
    }
}

/// UV rectangle and draw data of `sprite` placed at `origin` on a page.
fn unit_entry(
    sprite: &VxlSprite,
    native_draw_bounds: Option<[i32; 4]>,
    origin: [u32; 2],
    page: usize,
    page_size: [u32; 2],
) -> UnitSpriteEntry {
    let [page_width, page_height] = page_size.map(|v| v as f32);
    UnitSpriteEntry {
        uv_origin: [
            origin[0] as f32 / page_width,
            origin[1] as f32 / page_height,
        ],
        uv_size: [
            sprite.width as f32 / page_width,
            sprite.height as f32 / page_height,
        ],
        pixel_size: [sprite.width as f32, sprite.height as f32],
        offset_x: sprite.offset_x,
        offset_y: sprite.offset_y,
        native_draw_bounds,
        page,
    }
}

/// One key's rendered sprite and, for a prepared native shadow, its companion
/// with the legacy shadow geometry (keyed at `LEGACY_SHADOW_FRAME`).
struct RenderedKey {
    sprite: UnitRaster,
    legacy_shadow: Option<UnitRaster>,
}

/// `key`'s picture, `hd` as [`UnitModel::render`]'s.
fn render_unit_key(
    model: &UnitModel,
    key: &UnitSpriteKey,
    vpl: Option<&VplFile>,
    pose: &mut Option<PoseParts>,
    hd: bool,
) -> Option<RenderedKey> {
    let (sprite, native_draw_bounds) = model.render(key, vpl, None, pose, hd)?;
    // One companion per facing and slope, beside the flight template that
    // the ground draw's key falls back to.
    let legacy_shadow = (key.layer == VxlLayer::Shadow
        && key.frame == 0
        && native_draw_bounds.is_some()
        && model.shadow.is_some_and(|shadow| shadow.ground))
    .then(|| {
        let mut fallback_key = key.clone();
        fallback_key.frame = LEGACY_SHADOW_FRAME;
        let (fallback, _) = model.render(&fallback_key, vpl, None, pose, hd)?;
        Some(UnitRaster {
            key: fallback_key,
            sprite: fallback,
            native_draw_bounds: None,
            shadow_center: None,
        })
    })
    .flatten();
    let mut cached = UnitRaster {
        key: key.clone(),
        sprite,
        native_draw_bounds,
        shadow_center: None,
    };
    if key.layer == VxlLayer::Shadow
        && native_draw_bounds.is_some()
        && let Some(shadow) = model.shadow
        && let Some(body) = &model.body
    {
        cached.shadow_center = vxl_raster::shadow::center(
            body.vxl(),
            body.hva(),
            &VxlRenderParams {
                facing: key.facing,
                slope_type: key.slope_type,
                ..Default::default()
            },
            shadow.sections()[0].index,
            shadow.base_scale(),
        );
    }
    Some(RenderedKey {
        sprite: cached,
        legacy_shadow,
    })
}

/// One raster awaiting placement. Placement releases the depth buffer and
/// hands the palette indices to the resident picture.
struct UnitRaster {
    key: UnitSpriteKey,
    sprite: VxlSprite,
    native_draw_bounds: Option<[i32; 4]>,
    shadow_center: Option<[f32; 2]>,
}

#[cfg(any(test, feature = "test-support"))]
impl UnitRaster {
    fn from_pixels(
        key: UnitSpriteKey,
        palette_indices: Vec<u8>,
        [width, height]: [u32; 2],
        [offset_x, offset_y]: [f32; 2],
    ) -> Self {
        Self {
            key,
            sprite: VxlSprite {
                palette_indices,
                depth: Vec::new(),
                width,
                height,
                offset_x,
                offset_y,
                hd: None,
            },
            native_draw_bounds: Some([
                offset_x as i32,
                offset_y as i32,
                width as i32,
                height as i32,
            ]),
            shadow_center: None,
        }
    }
}

// F09: the variant/layer/HVA-count derivation moved to the GPU-independent
// sim-side catalog so construction (app + headless) and atlas seeding share
// one source. Re-exported so this module's tests and callers keep their view.
#[cfg(test)]
use crate::rules::voxel_frame_catalog::voxel_image_id;
use crate::rules::voxel_frame_catalog::{building_voxel_names, voxel_gun_basename};
pub use crate::rules::voxel_frame_catalog::{
    detect_hva_frame_count, seed_layers_for, unit_atlas_variants,
};

#[path = "unit_atlas_frames.rs"]
mod frames;
pub use frames::unit_barrel_pitches;

/// One model lookup for both stable and posed images. A disguise can
/// request a pose before any actor of that type has entered the map.
#[derive(Clone, Copy)]
pub struct UnitImages<'a> {
    atlas: &'a UnitAtlas,
    assets: &'a AssetManager,
    rules: Option<&'a RuleSet>,
}

impl UnitImages<'_> {
    pub(super) fn model(self, key: &UnitSpriteKey) -> Option<Arc<UnitModel>> {
        self.atlas
            .resident
            .borrow_mut()
            .models
            .entry(key.type_id.clone())
            .or_insert_with(|| AtlasModel {
                model: UnitModel::load(self.assets, &key.type_id, self.rules).map(Arc::new),
                ..Default::default()
            })
            .model
            .clone()
    }

    pub(super) fn palette(self) -> Option<Arc<VplFile>> {
        self.atlas.vpl.clone().or_else(|| load_vpl(self.assets))
    }
}

#[derive(Default)]
struct AtlasModel {
    frames: frames::ModelFrames,
    ground: bool,
    model: Option<Arc<UnitModel>>,
    pose: Option<PoseParts>,
}

impl UnitAtlas {
    pub fn images<'a>(
        &'a self,
        assets: &'a AssetManager,
        rules: Option<&'a RuleSet>,
    ) -> UnitImages<'a> {
        UnitImages {
            atlas: self,
            assets,
            rules,
        }
    }

    /// Animation lengths in layer and gun order for client diagnostics.
    pub fn frame_counts(&self, name: &str) -> Vec<(VxlLayer, i32, u32)> {
        self.resident
            .borrow()
            .models
            .get(name)
            .into_iter()
            .flat_map(|m| m.frames.counts())
            .collect()
    }

    /// Hull and selected gun counts for one model in the current draw.
    pub fn animation_counts(&self, name: &str, gun: i32) -> (u32, Option<u32>) {
        let mut body = 1;
        let mut turret = None;
        let resident = self.resident.borrow();
        let Some(model) = resident.models.get(name) else {
            return (1, None);
        };
        for (layer, index, count) in model.frames.counts() {
            match layer {
                VxlLayer::Composite | VxlLayer::Body if index == 0 => body = count.max(1),
                VxlLayer::Turret if index == gun => turret = Some(count),
                _ => {}
            }
        }
        (body, turret)
    }

    pub fn frame_count(&self, name: &str, layer: VxlLayer, gun: i32) -> Option<u32> {
        self.resident
            .borrow()
            .models
            .get(name)?
            .frames
            .counts()
            .find_map(|(kind, index, count)| ((kind, index) == (layer, gun)).then_some(count))
    }
}

/// Admit the world's voxel models that `atlas` lacks, making the atlas with
/// the first one: each model's parsed files, HVA frame counts and the keys it
/// draws. Nothing is drawn here; the first [`UnitAtlas::get`] of a key draws
/// its picture, as gamemd draws an image on its first cache miss. Map load
/// and every tick whose world may hold a new model call this; a covered
/// world costs one check per model.
#[cfg(any(test, feature = "test-support"))]
pub fn admit_world_models(
    atlas: &mut Option<UnitAtlas>,
    entities: &crate::sim::entity_store::EntityStore,
    asset_manager: &AssetManager,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    max_texture_dim: u32,
) {
    admit_world_and_image_models(
        atlas,
        entities,
        std::iter::empty(),
        asset_manager,
        rules,
        interner,
        max_texture_dim,
    );
}

/// Admit the world's voxel models and the types a Wasm module's
/// `ImageOverride` draws objects as (`Simulation::ext_module_images`).
pub fn admit_world_and_image_models<'i>(
    atlas: &mut Option<UnitAtlas>,
    entities: &crate::sim::entity_store::EntityStore,
    images: impl Iterator<Item = &'i str>,
    asset_manager: &AssetManager,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    max_texture_dim: u32,
) {
    let mut images = images.peekable();
    if images.peek().is_none() && atlas_covers_world(atlas.as_ref(), entities, rules, interner) {
        return;
    }
    let mut demand = UnitAtlasDemand::of_world(entities, rules, interner);
    if let Some(rules) = rules {
        for image in images {
            let Some(object) = rules.object(image) else {
                continue;
            };
            if !crate::sim::game_entity_state::GameEntity::object_uses_voxel(
                &object.id, object, rules,
            ) {
                continue;
            }
            let set = if object.category == crate::rules::object_type::ObjectCategory::Aircraft {
                &mut demand.air
            } else {
                &mut demand.ground
            };
            set.insert(object.id.clone());
        }
    }
    // No atlas yet is made even with nothing to read: the unit draw visits
    // objects only while an atlas exists, and a world whose voxel units all
    // draw declared models (`docs/en/picture-model-art.md`) demands no VXL.
    if atlas
        .as_ref()
        .is_some_and(|atlas| demand.without(&atlas.covered).is_empty())
    {
        return;
    }
    let started = Instant::now();
    let atlas = atlas.get_or_insert_with(|| UnitAtlas {
        vpl: load_vpl(asset_manager),
        ..UnitAtlas::new(max_texture_dim)
    });
    let mut sources = VoxelModels::new(asset_manager, rules);
    let missing = demand.without(&atlas.covered);
    let resident = atlas.resident.get_mut();
    for (name, ground) in frames::variants(&missing, rules) {
        let parts = sources.resolve(&name);
        let row = resident.models.entry(name.clone()).or_default();
        row.ground |= ground;
        row.frames =
            frames::ModelFrames::load(&name, row.ground, parts.as_deref(), asset_manager, rules);
        if row.model.is_none() && !row.frames.is_empty() {
            row.model = parts
                .as_deref()
                .and_then(|model| UnitModel::from_parts(&name, rules, model))
                .map(Arc::new);
            if row.model.is_none() {
                log::warn!("No voxel model for {name}");
            }
        }
        // A newly admitted variant can make a previously failed picture drawable.
        resident.failed.retain(|key| key.type_id != name);
    }
    log::info!(
        "Unit atlas: {} new voxel models admitted in {:.1} ms",
        missing.len(),
        started.elapsed().as_secs_f64() * 1000.
    );
    atlas.covered.extend(missing);
}

/// `VOXELS.VPL`'s lighting sections; None, with a warning, draws with the
/// rasterizer's fallback N·L shading.
pub(super) fn load_vpl(asset_manager: &AssetManager) -> Option<Arc<VplFile>> {
    let data = asset_manager.get_ref("VOXELS.VPL")?;
    match VplFile::from_bytes(data) {
        Ok(vpl) => {
            log::info!("Loaded VOXELS.VPL ({} lighting sections)", vpl.num_sections);
            Some(Arc::new(vpl))
        }
        Err(err) => {
            log::warn!("Failed to parse VOXELS.VPL: {err} — using fallback N·L shading");
            None
        }
    }
}

// Physical admission has one GPU-independent owner shared with native
// IsVoxel6F9E10/RockingUpdate. This module only materializes that owner's
// parsed parts; it never infers loading from ART or maintains a second parser.
use crate::rules::voxel_asset_catalog::VoxelPart;

fn render_part(
    part: &VoxelPart,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    hd: bool,
) -> VxlSprite {
    vxl_raster::render_vxl(part.vxl(), part.hva(), params, vpl, hd)
}

/// [`render_part`] on the shared `depth` map when depth-tested.
fn render_part_on(
    part: &VoxelPart,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    depth: Option<&mut vxl_raster::DepthMap>,
    hd: bool,
) -> VxlSprite {
    vxl_raster::render_vxl_on(part.vxl(), part.hva(), params, vpl, depth, hd)
}

/// A part's files, as a composite layer.
fn part_layer(part: &VoxelPart) -> (&VxlFile, Option<&HvaFile>) {
    (part.vxl(), part.hva())
}

/// `Ok(None)` for an omitted part; `Err` when a present part has no
/// native draw bounds.
fn part_native_draw_bounds(
    part: Option<&VoxelPart>,
    params: &VxlRenderParams,
) -> Result<Option<[i32; 4]>, ()> {
    let Some(part) = part else {
        return Ok(None);
    };
    vxl_raster::native_vxl_draw_bounds(part.vxl(), part.hva(), params)
        .map(Some)
        .ok_or(())
}

/// A voxel model's files, parsed once and shared by every sprite drawn from
/// it. They are named by [`crate::rules::voxel_frame_catalog::voxel_image_id`].
pub struct UnitModel {
    type_id: String,
    /// Buildings have an SHP hull and only fill their native gun slots.
    body: Option<VoxelPart>,
    /// One pair per native turret index; the body is parsed and stored once.
    guns: Vec<GunParts>,
    shadow: Option<ShadowModel>,
    /// The type's `UseBuffer=`: 706ED0 sets 0xB43180 from
    /// `GetTechnoType()+0xDAC` for its body, turret and barrel draws alike,
    /// so its parts are always depth-tested. The shadow raster ignores it.
    use_buffer: bool,
    /// The light every part of this model shades with: native's, or the one
    /// `[AudioVisual] VoxelLightSource=`/`UseFixedVoxelLighting=` select.
    light: crate::render::vxl_normals::VxlLight,
}

/// VERA-only, experimental (`docs/en/picture-model-art.md`): whether
/// `type_id` draws a voxel shadow at all ([`ShadowModel::for_type`]), and if
/// so whether its viewer is halved (`ConsideredAircraft=`), for a declared
/// model's shadow.
pub fn voxel_shadow_viewer(rules: &RuleSet, type_id: &str) -> Option<bool> {
    ShadowModel::for_type(rules, type_id).map(|shadow| shadow.considered_aircraft)
}

/// Phobos `ShadowIndices=` carries one section per list entry; the retail
/// lists are one or two entries. Eight covers a mod's list without a heap
/// allocation inside this Copy record per atlas model.
const MAX_SHADOW_SECTIONS: usize = 8;

#[derive(Clone, Copy)]
struct ShadowModel {
    sections: [crate::render::vxl_raster::shadow::ShadowSection; MAX_SHADOW_SECTIONS],
    section_count: u8,
    considered_aircraft: bool,
    aircraft: bool,
    /// Draws through Unit73C1D2's Jumpjet suffix: on every slope, with its
    /// grounded mask in a separate entry.
    jumpjet: bool,
    /// Also draws its ground shadow outside that suffix, so its legacy
    /// stencil stays resident beside a native one.
    ground: bool,
    /// The scale baked into the stencil: native's half viewer, replaced by
    /// `AirShadowBaseScale=`, or 1 while `HeightShadowScaling=` scales the
    /// drawn sprite by height instead.
    scale: f32,
}

impl ShadowModel {
    fn sections(&self) -> &[crate::render::vxl_raster::shadow::ShadowSection] {
        &self.sections[..usize::from(self.section_count)]
    }

    fn base_scale(&self) -> f32 {
        self.scale
    }

    fn for_type(rules: &RuleSet, type_id: &str) -> Option<Self> {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::rules::object_type::ObjectCategory;
        let object = rules.object(type_id)?;
        let aircraft = object.category == ObjectCategory::Aircraft
            && matches!(object.locomotor, LocomotorKind::Fly | LocomotorKind::Rocket);
        let vehicle = object.category == ObjectCategory::Vehicle;
        let own_jumpjet = vehicle && object.locomotor == LocomotorKind::Jumpjet;
        // An `IsLocomotor=` hit (BulletClass::DetonateAtCoord 0x004694CB,
        // `sim::locomotor_lift`) installs its warhead's `Locomotor=` on a
        // vehicle whose Size its shot exceeds (stock MagneticBeam's 5000
        // exceeds every one's); a Jumpjet there (stock LocomotorBeam) draws
        // the victim through that suffix, whose Shadow_Matrix is the base
        // 0x0055A7D0 at its cell's slope.
        // Hover's own Shadow_Matrix (game.exe 0x004FBF50, gamemd 0x005142A0)
        // ends in the same base: its stencil needs no locomotor warhead.
        let lifted = vehicle
            && !own_jumpjet
            && (object.locomotor == LocomotorKind::Hover
                || rules.warheads_iter().any(|warhead| {
                    warhead.is_locomotor && warhead.locomotor == LocomotorKind::Jumpjet
                }));
        let ground_vehicle = vehicle
            && !own_jumpjet
            && matches!(
                object.locomotor,
                LocomotorKind::Drive | LocomotorKind::Ship | LocomotorKind::Tunnel
            );
        if !(aircraft || own_jumpjet || lifted || ground_vehicle) {
            return None;
        }
        let art_id = if object.image.is_empty() {
            type_id
        } else {
            object.image.as_str()
        };
        let art = rules.art().get(art_id);
        let visuals = rules.phobos_visuals;
        let phobos = rules.phobos();
        // `ShadowIndices=` replaces the single `ShadowIndex=` section list;
        // `ShadowIndex.Frame=` (default 0) and each `ShadowIndices.Frame=`
        // (default -1: the frame the shadow is drawn for) pick the HVA frame
        // per section.
        let index = object.voxel_shadow_index();
        let mut sections =
            [crate::render::vxl_raster::shadow::ShadowSection::single(index); MAX_SHADOW_SECTIONS];
        let mut section_count = 1usize;
        if phobos && let Some(art) = art {
            if art.phobos_shadow_indices.is_empty() {
                sections[0].frame = match art.phobos_shadow_index_frame {
                    frame if frame >= 0 => Some(frame as u32),
                    _ => None,
                };
            } else {
                section_count = art.phobos_shadow_indices.len().min(MAX_SHADOW_SECTIONS);
                for (slot_index, slot) in sections.iter_mut().take(section_count).enumerate() {
                    let index = art.phobos_shadow_indices[slot_index];
                    let frame = art
                        .phobos_shadow_indices_frames
                        .get(slot_index)
                        .copied()
                        .unwrap_or(-1);
                    *slot = crate::render::vxl_raster::shadow::ShadowSection {
                        index,
                        frame: (frame >= 0).then_some(frame as u32),
                    };
                }
            }
        }
        let scale = if visuals.height_scaling_active() {
            1.0
        } else if object.considered_aircraft {
            visuals.effective_air_shadow_base_scale()
        } else {
            1.0
        };
        Some(Self {
            sections,
            section_count: section_count as u8,
            considered_aircraft: object.considered_aircraft,
            aircraft,
            jumpjet: own_jumpjet || lifted,
            ground: vehicle && !own_jumpjet,
            scale,
        })
    }
}

#[derive(Default)]
struct GunParts {
    turret: Option<VoxelPart>,
    barrel: Option<VoxelPart>,
}

/// One hull raster per pose, shared by every indexed gun. Only requested gun
/// pairs are rasterized; their parts share the result across layer keys.
pub struct PoseParts {
    pose: (u32, u8, u8, Option<VxlSlopeBlend>),
    body: Option<VxlSprite>,
    guns: BTreeMap<i32, RenderedGunParts>,
}

struct RenderedGunParts {
    turret: Option<VxlSprite>,
    barrel: Option<VxlSprite>,
}

impl UnitModel {
    pub fn load(
        asset_manager: &AssetManager,
        type_id: &str,
        rules: Option<&RuleSet>,
    ) -> Option<Self> {
        let mut sources = VoxelModels::new(asset_manager, rules);
        Self::from_parts(type_id, rules, sources.resolve(type_id).as_deref()?)
    }

    fn from_parts(
        type_id: &str,
        rules: Option<&RuleSet>,
        model: &LoadedVoxelModel,
    ) -> Option<Self> {
        // ReadINI reads it for TechnoTypes only; bullets and voxel anims
        // share this model but draw outside 706ED0.
        let use_buffer = rules.is_some_and(|rules| {
            rules.object(type_id).is_some() && rules.art().use_buffer(type_id)
        });
        let body = model.main().cloned();
        let building = rules
            .and_then(|rules| rules.object(type_id))
            .is_some_and(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
            });
        if !building && body.is_none()
            || building && model.auxiliary().is_none() && model.barrel().is_none()
        {
            return None;
        }
        let count = crate::rules::voxel_frame_catalog::indexed_turret_count(type_id, rules);
        let guns = if count > 0 {
            // Unit73B8D9/70DCF0 uses a positive count to select indexed mode,
            // then draws the retained current slot without a count comparison.
            // ObjectType5F865F keeps earlier native slots after a count shrink.
            // Allocation follows the loader's represented physical slots.
            (0..model.indexed_count())
                .map(|index| {
                    let (turret, barrel) = model.indexed_parts(index);
                    GunParts {
                        turret: turret.cloned(),
                        barrel: barrel.cloned(),
                    }
                })
                .collect()
        } else if building
            || crate::rules::voxel_frame_catalog::draws_turret_parts(type_id, rules, 0)
        {
            vec![GunParts {
                turret: model.auxiliary().cloned(),
                barrel: model.barrel().cloned(),
            }]
        } else {
            Vec::new()
        };
        Some(Self {
            type_id: type_id.into(),
            body,
            guns,
            shadow: rules.and_then(|rules| ShadowModel::for_type(rules, type_id)),
            use_buffer,
            light: rules.map_or_else(crate::render::vxl_normals::VxlLight::default, |rules| {
                let visuals = &rules.phobos_visuals;
                crate::render::vxl_normals::VxlLight::from_settings(
                    visuals.voxel_light_source,
                    visuals.use_fixed_voxel_lighting,
                )
            }),
        })
    }

    /// In the Nighthawk animation the first two sections are rotors.
    /// Only anchor this layout when its fuselage really is stationary.
    fn animation_anchor(&self, key: &UnitSpriteKey) -> Option<usize> {
        const FUSELAGE: usize = 2;
        if key.frame != 1 || key.layer != VxlLayer::Composite || self.type_id != "SHAD" {
            return None;
        }
        let body = self.body.as_ref()?;
        let hva = body.hva()?;
        if body.identity() != ("SHAD", Some("SHAD"))
            || body.vxl().limbs.len() != 3
            || hva.frame_count != 2
            || hva.section_count != 3
            || !matches!(self.gun_parts(key.turret_index), (None, None))
        {
            return None;
        }
        for section in 0..hva.section_count {
            let fixed = hva.get_transform(0, section)? == hva.get_transform(1, section)?;
            if fixed != (section as usize == FUSELAGE) {
                return None;
            }
        }
        Some(FUSELAGE)
    }

    /// Invalid mod indices have no gun parts. Native instead performs an
    /// unchecked array access (73B8D9..73B94F); no fallback to gun zero is
    /// claimed as parity. A valid model's hull remains drawable.
    fn gun_parts(&self, index: i32) -> (Option<&VoxelPart>, Option<&VoxelPart>) {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.guns.get(index))
            .map_or((None, None), |parts| {
                (parts.turret.as_ref(), parts.barrel.as_ref())
            })
    }

    /// Render one key's sprite with its native draw bounds. `pose` keeps the
    /// last body/turret/barrel render, so a model's Body, Turret and Barrel
    /// keys of one pose, rendered in a row, rasterize it once. `hd` also
    /// makes the parts' [`vxl_raster::VxlHd`] pictures
    /// ([`vxl_raster::render_vxl`]): the switch its unit atlas or pose cache
    /// keeps for the frame.
    pub fn render(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        slope_blend: Option<VxlSlopeBlend>,
        pose: &mut Option<PoseParts>,
        hd: bool,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        self.render_styled(key, vpl, slope_blend, pose, self.use_buffer, None, hd)
    }

    /// A stable key's sprite as a draw renders it while 0xB43180 is set
    /// ([`crate::render::voxel_image_cache`]): depth-tested whatever the
    /// type's `UseBuffer=`. Shadows ignore the flag.
    /// `depth` is the shared depth map the draw reads and writes; None draws
    /// on a clear one.
    pub fn render_depth_tested(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        depth: Option<&mut vxl_raster::DepthMap>,
        hd: bool,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        self.render_styled(key, vpl, None, &mut None, true, depth, hd)
    }

    /// A stable composite of one physical body has the native raster's exact
    /// crop. Composite parts with separate floating-point depths, and parts
    /// padded to the hull and gun union, use `render_styled`.
    pub(super) fn buffered_body(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
    ) -> Option<(vxl_raster::BufferedVoxelRaster, Option<[i32; 4]>)> {
        let body = self.body.as_ref()?;
        let (turret, barrel) = self.gun_parts(key.turret_index);
        if key.layer != VxlLayer::Composite || turret.is_some() || barrel.is_some() {
            return None;
        }
        let params = key.raster_params(None, true);
        let params = VxlRenderParams {
            anchor_section: self.animation_anchor(key),
            light: self.light,
            ..params
        };
        let raster =
            vxl_raster::BufferedVoxelRaster::prepare(body.vxl(), body.hva(), &params, vpl)?;
        let bounds = self.native_draw_bounds(&params, key.layer, key.turret_index);
        Some((raster, bounds))
    }

    /// The style supplied by the native drawer/cache (706F02, 706640),
    /// independently of the selected model's own UseBuffer default.
    /// `depth` rasterizes the requested part, or each part of a Composite,
    /// on the shared depth map; the parts that only size its padding draw clear.
    /// Phobos `JumpjetTilt=` shadow: the selected shadow sections rendered
    /// with the raw computed `[sideways, forwards]` rotation. Returns the
    /// sprite, native draw bounds and the rotated stencil center used by
    /// low-flight body masking.
    pub(in crate::render) fn render_shadow_pose(
        &self,
        key: &UnitSpriteKey,
        tilt: [f32; 2],
        hd: bool,
    ) -> Option<(VxlSprite, Option<[i32; 4]>, Option<[f32; 2]>)> {
        let shadow = self.shadow?;
        let body = self.body.as_ref()?;
        let params = VxlRenderParams {
            frame: 0,
            facing: key.facing,
            slope_type: key.slope_type,
            light: self.light,
            ..VxlRenderParams::default()
        };
        let sprite = vxl_raster::shadow::render_sections_with_hd_tilt(
            body.vxl(),
            body.hva(),
            &params,
            shadow.sections(),
            shadow.base_scale(),
            hd,
            Some(tilt),
        )?;
        let bounds = Some([
            sprite.offset_x as i32,
            sprite.offset_y as i32,
            sprite.width as i32,
            sprite.height as i32,
        ]);
        let center = shadow.sections().first().and_then(|section| {
            vxl_raster::shadow::center_with_tilt(
                body.vxl(),
                body.hva(),
                &params,
                section.index,
                shadow.base_scale(),
                Some(tilt),
            )
        });
        Some((sprite, bounds, center))
    }

    pub fn render_styled(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        slope_blend: Option<VxlSlopeBlend>,
        pose: &mut Option<PoseParts>,
        use_buffer: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
        hd: bool,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        let (turret, barrel) = self.gun_parts(key.turret_index);
        if (matches!(key.layer, VxlLayer::Turret | VxlLayer::TurretShadow) && turret.is_none())
            || (matches!(key.layer, VxlLayer::Barrel | VxlLayer::BarrelShadow) && barrel.is_none())
        {
            return None;
        }
        let params = key.raster_params(slope_blend, use_buffer);
        let params = VxlRenderParams {
            anchor_section: self.animation_anchor(key),
            light: self.light,
            ..params
        };
        // Aircraft templates are unmasked: the original4148A0->4DB0D0->
        //706BD0->707280 caller supplies NULL for its body-mask surface.
        // Unit Jumpjet has a distinct grounded first-fill mask and fresh
        // positive low-flight masks; its high-flight template stays unmasked.
        // Ground Drive retains its first-fill composed-body mask in the
        // grounded entry a Track/Wheel type keys at 73C468, so a lifted
        // vehicle's flight template stays unmasked.
        if key.layer == VxlLayer::Shadow
            && key.frame != LEGACY_SHADOW_FRAME
            && let Some(shadow) = self.shadow
            && (shadow.aircraft
                || shadow.jumpjet
                || shadow.ground
                || (params.slope_type == 0 && key.frame == GROUNDED_SHADOW_FRAME_FLAG))
            && let Some(body) = &self.body
        {
            let shadow_params = VxlRenderParams {
                // The frame a `ShadowIndices.Frame=-1` section uses: the
                // body frame this stencil is keyed at (an aircraft's), or
                // zero for a unit, whose shadow key carries no body frame
                // and whose native stencil always sampled frame zero.
                frame: if shadow.aircraft { key.frame } else { 0 },
                ..params.clone()
            };
            let sprite = vxl_raster::shadow::render_sections_with_hd(
                body.vxl(),
                body.hva(),
                &shadow_params,
                shadow.sections(),
                shadow.base_scale(),
                hd,
            );
            if (shadow.aircraft || (shadow.jumpjet && !shadow.ground)) && sprite.is_none() {
                return None;
            }
            if let Some(sprite) = sprite {
                let bounds = [
                    sprite.offset_x as i32,
                    sprite.offset_y as i32,
                    sprite.width as i32,
                    sprite.height as i32,
                ];
                return Some((sprite, Some(bounds)));
            }
        }
        // Phobos `TurretShadow=`: the turret and barrel layers also bake a stencil
        // of their own part at the key's facing and frame. Native draws the
        // turret shadow from the turret VXL's section 0 and the barrel's own
        // section, both unmasked and unscaled.
        if matches!(key.layer, VxlLayer::TurretShadow | VxlLayer::BarrelShadow) {
            let part = match key.layer {
                VxlLayer::TurretShadow => turret?,
                _ => barrel?,
            };
            let sprite = vxl_raster::shadow::render_sections_with_hd(
                part.vxl(),
                part.hva(),
                &params,
                &[vxl_raster::shadow::ShadowSection {
                    index: 0,
                    frame: Some(key.frame),
                }],
                1.0,
                hd,
            )?;
            let bounds = [
                sprite.offset_x as i32,
                sprite.offset_y as i32,
                sprite.width as i32,
                sprite.height as i32,
            ];
            return Some((sprite, Some(bounds)));
        }
        // A barrel key draws its part at its pitch; the pose's other parts,
        // and every other key, stay level.
        let part_params = VxlRenderParams {
            barrel_pitch: key.barrel_pitch,
            ..params.clone()
        };
        let native_draw_bounds = self.native_draw_bounds(&part_params, key.layer, key.turret_index);

        // House remap is no longer applied at bake time — the fragment shader
        // does it via per-instance DrawState::remap_row + house_ramp texture lookup.
        // The rasterizer outputs post-VPL palette indices directly.
        let sprite: VxlSprite = match key.layer {
            VxlLayer::TurretShadow | VxlLayer::BarrelShadow => {
                unreachable!("gun stencils return above")
            }
            VxlLayer::Composite => composite_parts(
                &[self.body.as_ref(), turret, barrel]
                    .into_iter()
                    .flatten()
                    .map(part_layer)
                    .collect::<Vec<_>>(),
                &params,
                vpl,
                depth,
                hd,
            ),
            VxlLayer::Shadow => {
                let body = self.body.as_ref()?;
                vxl_raster::render_legacy_vxl_shadow(body.vxl(), body.hva(), &params)
            }
            VxlLayer::Body | VxlLayer::Turret | VxlLayer::Barrel => {
                let key_pose = (params.frame, params.facing, params.slope_type, slope_blend);
                if pose.as_ref().is_none_or(|parts| parts.pose != key_pose) {
                    *pose = Some(PoseParts {
                        pose: key_pose,
                        body: self
                            .body
                            .as_ref()
                            .map(|body| render_part(body, &params, vpl, hd)),
                        guns: BTreeMap::new(),
                    });
                }
                let parts = pose.as_mut().expect("the pose was just rendered");
                let guns = parts
                    .guns
                    .entry(key.turret_index)
                    .or_insert_with(|| RenderedGunParts {
                        turret: turret.map(|part| render_part(part, &params, vpl, hd)),
                        barrel: barrel.map(|part| render_part(part, &params, vpl, hd)),
                    });
                let barrel_part = barrel;
                let pitched_barrel = barrel
                    .filter(|_| key.barrel_pitch != 0)
                    .map(|part| render_part(part, &part_params, vpl, hd));
                let barrel = pitched_barrel.as_ref().or(guns.barrel.as_ref());
                let all_layers: Vec<&VxlSprite> = [parts.body.as_ref()]
                    .into_iter()
                    .chain([guns.turret.as_ref(), barrel])
                    .flatten()
                    .collect();

                let requested: &VxlSprite = match key.layer {
                    VxlLayer::Body => parts.body.as_ref()?,
                    VxlLayer::Turret => guns.turret.as_ref()?,
                    VxlLayer::Barrel => barrel?,
                    _ => unreachable!(),
                };
                let live = match depth {
                    Some(depth) => Some(match key.layer {
                        VxlLayer::Body => {
                            render_part_on(self.body.as_ref()?, &params, vpl, Some(depth), hd)
                        }
                        VxlLayer::Turret => render_part_on(turret?, &params, vpl, Some(depth), hd),
                        _ => render_part_on(barrel_part?, &part_params, vpl, Some(depth), hd),
                    }),
                    None => None,
                };
                let requested = live.as_ref().unwrap_or(requested);
                if self.body.is_none() {
                    // Building43DA80 blits each gun directly; each part's
                    // own extent seeds its vertical Z gradient. A unit's
                    // off-screen composite instead shares the union below.
                    requested.clone()
                } else {
                    pad_layer_to_union_bounds(requested, &all_layers)
                }
            }
        };

        // Skip tiny/empty sprites (degenerate models).
        if sprite.width <= 1 && sprite.height <= 1 {
            log::trace!(
                "VXL {} produced empty sprite at facing {}",
                self.type_id,
                key.facing
            );
            return None;
        }

        Some((sprite, native_draw_bounds))
    }

    /// One posed body's composite, rendered afresh. The Fly crash and Jumpjet
    /// arms key their draw -1, so native never caches it. The Fly normal arm
    /// keys its pitch and roll bits (`0x004CF610`) and the Rocket arm keys a
    /// pitched draw -1 unless the pitch is the block's PitchInitial or stored
    /// PitchFinal product (`0x00663470`); either image depends only on the
    /// facing step and the angles, so a fresh render in the stored style is
    /// the cached one. The Jumpjet arm's half sizes come from this model's
    /// main voxel; one that never loaded leaves them at the constructor's
    /// zero (`0x00710C4E`). `depth_tested` is 0xB43180 at the draw; a
    /// drawer whose actual type has `UseBuffer=` always sets it.
    pub fn render_pose(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        tilt: PoseTilt,
        depth_tested: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
        hd: bool,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        let (layers, params, bounds) = self.pose_draw(key, tilt, depth_tested)?;
        Some((composite_parts(&layers, &params, vpl, depth, hd), bounds))
    }

    /// [`Self::render_pose`] on a clear depth map, as an image for the GPU
    /// raster where the pose draws one part; a composite of several stays
    /// on the CPU.
    pub fn pose_image(
        &self,
        key: &UnitSpriteKey,
        vpl: Option<&VplFile>,
        tilt: PoseTilt,
        depth_tested: bool,
        hd: bool,
    ) -> Option<(vxl_raster::VoxelImage<'_>, Option<[i32; 4]>)> {
        let (layers, params, bounds) = self.pose_draw(key, tilt, depth_tested)?;
        let image = match layers[..] {
            [(vxl, hva)] => vxl_raster::voxel_image(vxl, hva, &params, vpl, hd),
            _ => vxl_raster::VoxelImage::Cpu(composite_parts(&layers, &params, vpl, None, hd)),
        };
        Some((image, bounds))
    }

    /// What a posed draw rasterizes, its parameters and its native draw
    /// bounds: a ground part alone, or the body with its gun parts.
    #[expect(
        clippy::type_complexity,
        reason = "one private draw tuple, named by its doc"
    )]
    fn pose_draw(
        &self,
        key: &UnitSpriteKey,
        tilt: PoseTilt,
        depth_tested: bool,
    ) -> Option<(
        Vec<(&VxlFile, Option<&HvaFile>)>,
        VxlRenderParams,
        Option<[i32; 4]>,
    )> {
        //706F02 reads the actual Type, while73B4D8 can select another model.
        // The caller already resolved both the actual flag and a cached hit's
        // retained style. The selected model cannot override that answer.
        let use_buffer = depth_tested;
        let body = self.body.as_ref()?;
        if let PoseTilt::Ground(pose) = tilt {
            let matrices = vxl_raster::ground_unit_pose_matrices(
                key.slope_type,
                pose,
                crate::rules::voxel_asset_catalog::voxel_tilt_half_sizes(body.vxl())
                    .unwrap_or([0.; 2]),
                key.facing,
                key.barrel_pitch,
            );
            let (turret, barrel) = self.gun_parts(key.turret_index);
            let (part, matrix) = match key.layer {
                VxlLayer::Body => (body, matrices[0]),
                VxlLayer::Turret => (turret?, matrices[1]),
                VxlLayer::Barrel => (barrel?, matrices[2]),
                // Unit consumer retains independent native-ordered parts;
                // the existing un-tilted shadow has its own owner.
                VxlLayer::Composite
                | VxlLayer::Shadow
                | VxlLayer::TurretShadow
                | VxlLayer::BarrelShadow => return None,
            };
            let params = VxlRenderParams {
                frame: key.frame,
                body_tilt: Some(vxl_raster::BodyTilt::Matrix(matrix)),
                use_buffer,
                light: self.light,
                ..VxlRenderParams::default()
            };
            let bounds = part_native_draw_bounds(Some(part), &params).ok().flatten();
            return Some((vec![part_layer(part)], params, bounds));
        }
        let body_tilt = match tilt {
            PoseTilt::Fly {
                angles,
                aircraft_pitch,
            } => vxl_raster::BodyTilt::Fly {
                angles,
                aircraft_pitch,
            },
            PoseTilt::FlyNormal {
                pitch,
                roll,
                aircraft_pitch,
            } => vxl_raster::BodyTilt::FlyNormal {
                pitch,
                roll,
                aircraft_pitch,
            },
            PoseTilt::Flight { facing, angles } => vxl_raster::flight_body_tilt(facing, angles),
            PoseTilt::Jumpjet(angles) => vxl_raster::BodyTilt::Jumpjet {
                angles,
                half_sizes: crate::rules::voxel_asset_catalog::voxel_tilt_half_sizes(body.vxl())
                    .unwrap_or([0.0; 2]),
            },
            PoseTilt::JumpjetPhobos { angles, extra } => {
                vxl_raster::BodyTilt::JumpjetPhobos { angles, extra }
            }
            PoseTilt::Rocket(pitch) => vxl_raster::BodyTilt::Rocket(pitch),
            PoseTilt::Ground(_) => unreachable!("ground parts returned above"),
        };
        let params = VxlRenderParams {
            frame: key.frame,
            anchor_section: self.animation_anchor(key),
            facing: key.facing,
            slope_type: key.slope_type,
            body_tilt: Some(body_tilt),
            use_buffer,
            light: self.light,
            ..VxlRenderParams::default()
        };
        let (turret, barrel) = self.gun_parts(key.turret_index);
        let layers = [Some(body), turret, barrel]
            .into_iter()
            .flatten()
            .map(part_layer)
            .collect();
        let bounds = self.native_draw_bounds(&params, VxlLayer::Composite, key.turret_index);
        Some((layers, params, bounds))
    }

    /// A `VoxelAnimClass` piece at its bounce matrix: the body, drawn without
    /// an HVA and lit diffusely, and its ground shadow stencil
    /// (`VoxelAnimClass::DrawIt @ 0x00749B70`). DrawIt draws only the type's
    /// `VoxelIndex=` section for both passes (749CCF/749DCE), while diffuse
    /// lighting still reads physical section zero (749D9F/753CE8).
    /// Invalid indices omit the draw instead of native's unchecked access.
    /// `use_buffer` is 0xB43180 at the
    /// draw; the shadow ignores it.
    pub fn render_tumble(
        body: &VoxelPart,
        section: i32,
        matrix: glam::Mat4,
        vpl: Option<&VplFile>,
        use_buffer: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
        hd: bool,
    ) -> Option<(VxlSprite, Option<VxlSprite>)> {
        let index = usize::try_from(section).ok()?;
        let (vxl, hva, params, _) = Self::matrix_draw(
            body,
            matrix,
            0,
            false,
            vxl_raster::VxlLighting::Diffuse,
            crate::render::vxl_normals::VxlLight::default(),
            use_buffer,
            Some(index),
        )?;
        Some((
            vxl_raster::render_vxl_on(vxl, hva, &params, vpl, depth, hd),
            vxl_raster::shadow::render_matrix(vxl, matrix, section, 1.0),
        ))
    }

    /// [`Self::render_tumble`] on a clear depth map, as images for the GPU
    /// raster.
    pub fn tumble_images<'a>(
        body: &'a VoxelPart,
        section: i32,
        matrix: glam::Mat4,
        vpl: Option<&VplFile>,
        use_buffer: bool,
        hd: bool,
    ) -> Option<(
        vxl_raster::VoxelImage<'a>,
        Option<vxl_raster::VoxelImage<'a>>,
    )> {
        let index = usize::try_from(section).ok()?;
        let (vxl, hva, params, _) = Self::matrix_draw(
            body,
            matrix,
            0,
            false,
            vxl_raster::VxlLighting::Diffuse,
            crate::render::vxl_normals::VxlLight::default(),
            use_buffer,
            Some(index),
        )?;
        Some((
            vxl_raster::voxel_image(vxl, hva, &params, vpl, hd),
            vxl_raster::shadow::matrix_image(vxl, matrix, section, 1.0),
        ))
    }

    /// Shared direct-matrix body raster. Bullet46B0C0 submits every section
    /// with HVA frame modulo count and diffuse lighting; the VoxelAnim caller
    /// instead selects no HVA and separately renders its shadow. Neither
    /// stores the image: `use_buffer` is 0xB43180 at the draw, and `depth`
    /// the shared depth map it reads and writes (None: a clear one).
    pub fn render_matrix(
        &self,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: vxl_raster::VxlLighting,
        vpl: Option<&VplFile>,
        use_buffer: bool,
        depth: Option<&mut vxl_raster::DepthMap>,
        hd: bool,
    ) -> Option<(VxlSprite, Option<[i32; 4]>)> {
        let (vxl, hva, params, bounds) = Self::matrix_draw(
            self.body.as_ref()?,
            matrix,
            frame,
            use_hva,
            lighting,
            self.light,
            use_buffer,
            None,
        )?;
        Some((
            vxl_raster::render_vxl_on(vxl, hva, &params, vpl, depth, hd),
            Some(bounds),
        ))
    }

    /// [`Self::render_matrix`] on a clear depth map, as an image for the GPU
    /// raster.
    pub fn matrix_image(
        &self,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: vxl_raster::VxlLighting,
        vpl: Option<&VplFile>,
        use_buffer: bool,
        hd: bool,
    ) -> Option<(vxl_raster::VoxelImage<'_>, Option<[i32; 4]>)> {
        let (vxl, hva, params, bounds) = Self::matrix_draw(
            self.body.as_ref()?,
            matrix,
            frame,
            use_hva,
            lighting,
            self.light,
            use_buffer,
            None,
        )?;
        Some((
            vxl_raster::voxel_image(vxl, hva, &params, vpl, hd),
            Some(bounds),
        ))
    }

    /// A direct-matrix body draw's files, parameters and native draw bounds.
    fn matrix_draw(
        body: &VoxelPart,
        matrix: glam::Mat4,
        frame: u32,
        use_hva: bool,
        lighting: vxl_raster::VxlLighting,
        light: crate::render::vxl_normals::VxlLight,
        use_buffer: bool,
        section: Option<usize>,
    ) -> Option<(&VxlFile, Option<&HvaFile>, VxlRenderParams, [i32; 4])> {
        let hva = if use_hva { Some(body.hva()?) } else { None };
        let frame = if let Some(hva) = hva {
            frame.checked_rem(hva.frame_count)?
        } else {
            frame
        };
        let params = VxlRenderParams {
            body_tilt: Some(vxl_raster::BodyTilt::Matrix(matrix)),
            lighting,
            light,
            frame,
            section,
            use_buffer,
            ..VxlRenderParams::default()
        };
        let bounds = vxl_raster::native_vxl_draw_bounds(body.vxl(), hva, &params)?;
        Some((body.vxl(), hva, params, bounds))
    }

    /// Metadata follows the requested VXL, not the union-sized texture canvas
    /// used to store each separate layer. Composite keys retain their actual
    /// body/turret/barrel bake order; live independently facing parts are united
    /// later by presentation at their actual anchors and draw order.
    fn native_draw_bounds(
        &self,
        params: &VxlRenderParams,
        layer: VxlLayer,
        turret_index: i32,
    ) -> Option<[i32; 4]> {
        let (turret, barrel) = self.gun_parts(turret_index);
        let part = |part| part_native_draw_bounds(part, params);
        match layer {
            VxlLayer::Shadow | VxlLayer::TurretShadow | VxlLayer::BarrelShadow => None,
            VxlLayer::Body => part(self.body.as_ref()).ok().flatten(),
            VxlLayer::Turret => part(turret).ok().flatten(),
            VxlLayer::Barrel => part(barrel).ok().flatten(),
            VxlLayer::Composite => {
                let mut bounds = part(self.body.as_ref()).ok()?;
                let turret = part(turret).ok()?;
                let barrel = part(barrel).ok()?;
                for part in [turret, barrel].into_iter().flatten() {
                    crate::util::rect::union_native_draw_bounds(&mut bounds, part);
                }
                bounds
            }
        }
    }
}

/// Body plus optional turret and barrel, depth-composited on the CPU.
///
/// Split out of the atlas bake path so headless callers can produce the same
/// composited sprite the game does. The bake path composites through the same
/// `composite_parts`, so the two cannot drift apart.
///
/// Pure CPU: no `GpuContext`, no atlas state, no wgpu. This works on an image,
/// not a type: it previews the base `{image}TUR` and `{image}BARL` files
/// when present. Runtime type/index admission belongs to UnitModel and the
/// shared voxel catalog; this image-only preview has no simulation state.
/// `hd` also makes the [`vxl_raster::VxlHd`] picture
/// ([`vxl_raster::render_vxl`]).
pub fn composite_unit_vxl_cpu(
    asset_manager: &AssetManager,
    body: &VxlFile,
    body_hva: Option<&HvaFile>,
    image: &str,
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    hd: bool,
) -> VxlSprite {
    let part = |layer| VoxelPart::load(asset_manager, &voxel_gun_basename(image, layer, 0), false);
    let turret = part(VxlLayer::Turret);
    let barrel = part(VxlLayer::Barrel);
    let layers: Vec<_> = [Some((body, body_hva))]
        .into_iter()
        .chain([turret.as_ref(), barrel.as_ref()].map(|part| part.map(part_layer)))
        .flatten()
        .collect();
    composite_parts(&layers, params, vpl, None, hd)
}

/// The parts, body first, rasterized and depth-composited; one part is its
/// own image. `depth` rasterizes each part in turn on the shared depth map.
fn composite_parts(
    parts: &[(&VxlFile, Option<&HvaFile>)],
    params: &VxlRenderParams,
    vpl: Option<&VplFile>,
    mut depth: Option<&mut vxl_raster::DepthMap>,
    hd: bool,
) -> VxlSprite {
    let mut layers: Vec<VxlSprite> = parts
        .iter()
        .map(|&(vxl, hva)| {
            vxl_raster::render_vxl_on(vxl, hva, params, vpl, depth.as_deref_mut(), hd)
        })
        .collect();
    if layers.len() == 1 {
        return layers.pop().expect("one layer");
    }
    composite_vxl_layers(&layers)
}

/// Composite body/turret/barrel layers using depth-correct Z-buffer merging.
/// VERA-internal retained part composition; gamemd equivalence is UNCHECKED.
/// Native one-VXL visibility/crop proof does not establish relative part
/// matrices or final body/turret/barrel surface-blit ordering.
/// Each layer's per-pixel depth is compared against the shared depth buffer,
/// so turret voxels behind the body are correctly occluded (and vice versa).
/// Pixels are palette indices (1 byte each); byte 0 = transparent.
fn composite_vxl_layers(layers: &[VxlSprite]) -> VxlSprite {
    if layers.is_empty() {
        return VxlSprite {
            palette_indices: vec![0],
            depth: vec![f32::NEG_INFINITY],
            width: 1,
            height: 1,
            offset_x: 0.0,
            offset_y: 0.0,
            hd: None,
        };
    }
    if layers.len() == 1 {
        return layers[0].clone();
    }

    // Offsets are already integer-truncated from the fixed-point rasterizer,
    // so we can safely cast to i32 for pixel-exact compositing.
    let min_x_i: i32 = layers.iter().map(|s| s.offset_x as i32).min().unwrap_or(0);
    let min_y_i: i32 = layers.iter().map(|s| s.offset_y as i32).min().unwrap_or(0);
    let max_x_i: i32 = layers
        .iter()
        .map(|s| s.offset_x as i32 + s.width as i32)
        .max()
        .unwrap_or(1);
    let max_y_i: i32 = layers
        .iter()
        .map(|s| s.offset_y as i32 + s.height as i32)
        .max()
        .unwrap_or(1);

    let width: u32 = (max_x_i - min_x_i).max(1) as u32;
    let height: u32 = (max_y_i - min_y_i).max(1) as u32;
    let pixel_count: usize = (width * height) as usize;
    let mut palette_indices: Vec<u8> = vec![0u8; pixel_count];
    let mut depth_buf: Vec<f32> = vec![f32::NEG_INFINITY; pixel_count];

    // Merge layers using shared depth buffer for correct occlusion.
    for layer in layers {
        let dx: i32 = layer.offset_x as i32 - min_x_i;
        let dy: i32 = layer.offset_y as i32 - min_y_i;
        for y in 0..layer.height as i32 {
            for x in 0..layer.width as i32 {
                let src_pix: usize = (y as u32 * layer.width + x as u32) as usize;
                let src_byte: u8 = layer.palette_indices[src_pix];
                if src_byte == 0 {
                    continue; // transparent source pixel
                }
                let px = dx + x;
                let py = dy + y;
                if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                    continue;
                }
                let dst_pix: usize = (py as u32 * width + px as u32) as usize;
                let src_depth: f32 = layer.depth[src_pix];
                // Only write pixel if it's closer (or equal) to the camera.
                if src_depth >= depth_buf[dst_pix] {
                    depth_buf[dst_pix] = src_depth;
                    palette_indices[dst_pix] = src_byte;
                }
            }
        }
    }

    let hd = hd_union(layers.iter(), [min_x_i, min_y_i], [width, height]);
    VxlSprite {
        palette_indices,
        depth: depth_buf,
        width,
        height,
        offset_x: min_x_i as f32,
        offset_y: min_y_i as f32,
        hd,
    }
}

/// VERA's HD art voxels: `layers`' HD pictures merged by depth on a canvas
/// twice the native `size` at native `corner`, as [`composite_vxl_layers`]
/// merges the native ones. None unless every layer has one.
fn hd_union<'a>(
    layers: impl Iterator<Item = &'a VxlSprite> + Clone,
    corner: [i32; 2],
    size: [u32; 2],
) -> Option<std::sync::Arc<vxl_raster::VxlHd>> {
    if layers.clone().any(|layer| layer.hd.is_none()) {
        return None;
    }
    let [width, height] = size.map(|side| side as i32 * 2);
    let mut palette_indices = vec![0u8; (width * height) as usize];
    let mut depth = vec![f32::NEG_INFINITY; (width * height) as usize];
    for layer in layers {
        let hd = layer.hd.as_ref()?;
        let dx = (layer.offset_x as i32 - corner[0]) * 2;
        let dy = (layer.offset_y as i32 - corner[1]) * 2;
        let layer_width = layer.width as i32 * 2;
        for (index, &byte) in hd.palette_indices.iter().enumerate() {
            if byte == 0 {
                continue;
            }
            let px = dx + index as i32 % layer_width;
            let py = dy + index as i32 / layer_width;
            if px < 0 || py < 0 || px >= width || py >= height {
                continue;
            }
            let at = (py * width + px) as usize;
            if hd.depth[index] >= depth[at] {
                depth[at] = hd.depth[index];
                palette_indices[at] = byte;
            }
        }
    }
    Some(std::sync::Arc::new(vxl_raster::VxlHd {
        palette_indices,
        depth,
    }))
}

/// Pad a single VXL layer sprite into a canvas sized to the union bounding box
/// of all layers. This ensures body/turret/barrel share the same offset origin
/// so they align when drawn at the same screen position.
fn pad_layer_to_union_bounds(layer: &VxlSprite, all_layers: &[&VxlSprite]) -> VxlSprite {
    // Compute union bounding box across all layers (integer, same as composite_vxl_layers).
    let min_x_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_x as i32)
        .min()
        .unwrap_or(0);
    let min_y_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_y as i32)
        .min()
        .unwrap_or(0);
    let max_x_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_x as i32 + s.width as i32)
        .max()
        .unwrap_or(1);
    let max_y_i: i32 = all_layers
        .iter()
        .map(|s| s.offset_y as i32 + s.height as i32)
        .max()
        .unwrap_or(1);

    let width: u32 = (max_x_i - min_x_i).max(1) as u32;
    let height: u32 = (max_y_i - min_y_i).max(1) as u32;
    let pixel_count: usize = (width * height) as usize;
    let mut palette_indices: Vec<u8> = vec![0u8; pixel_count];
    let mut depth_buf: Vec<f32> = vec![f32::NEG_INFINITY; pixel_count];

    // Blit the requested layer into the union-sized canvas at its correct position.
    let dx: i32 = layer.offset_x as i32 - min_x_i;
    let dy: i32 = layer.offset_y as i32 - min_y_i;
    for y in 0..layer.height as i32 {
        for x in 0..layer.width as i32 {
            let src_pix: usize = (y as u32 * layer.width + x as u32) as usize;
            let src_byte: u8 = layer.palette_indices[src_pix];
            if src_byte == 0 {
                continue;
            }
            let px: i32 = dx + x;
            let py: i32 = dy + y;
            if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                continue;
            }
            let dst_pix: usize = (py as u32 * width + px as u32) as usize;
            palette_indices[dst_pix] = src_byte;
            depth_buf[dst_pix] = layer.depth[src_pix];
        }
    }

    let hd = hd_union(std::iter::once(layer), [min_x_i, min_y_i], [width, height]);
    VxlSprite {
        palette_indices,
        depth: depth_buf,
        width,
        height,
        offset_x: min_x_i as f32,
        offset_y: min_y_i as f32,
        hd,
    }
}

pub use vxl_raster::{canonical_turret_facing, canonical_unit_facing};

#[cfg(all(test, tests_render_s_z))]
#[path = "unit_atlas_tests.rs"]
mod tests;

#[cfg(any(test, feature = "test-support"))]
impl UnitAtlas {
    /// An atlas holding these pages, with no picture on them.
    pub fn from_test_pages(pages: Vec<BatchTexture>) -> Self {
        let atlas = Self {
            pages,
            ..Self::new(8192)
        };
        atlas.resident.borrow_mut().page_slots = atlas
            .pages
            .iter()
            .map(|page| PageSlot {
                size: [page.width, page.height],
                shared_with: None,
            })
            .collect();
        atlas
    }

    /// An atlas whose pictures sit at these entries, with no pages.
    pub fn from_test_entries(entries: HashMap<UnitSpriteKey, UnitSpriteEntry>) -> Self {
        let mut atlas = Self::new(8192);
        let resident = atlas.resident.get_mut();
        for (key, entry) in entries {
            resident.entries.insert(key, resident.pictures.len());
            resident.pictures.push(Picture {
                entry,
                pixels: Vec::new(),
                coverage: None,
                pending_hd: None,
                shadow_center: None,
                source: None,
                pool_bytes: 0,
                mask: None,
            });
        }
        atlas
    }

    /// An atlas with these sprites placed as first-use draws place them,
    /// staged for the next [`Self::upload`].
    fn from_test_sprites(sprites: Vec<UnitRaster>) -> Self {
        let atlas = Self::new(8192);
        for sprite in sprites {
            atlas.place_test_sprite(sprite);
        }
        atlas
    }

    /// An atlas populated with centered indexed pixel sprites for cross-crate
    /// shadow-masking unit tests.
    pub fn from_test_pixel_sprites(sprites: Vec<(UnitSpriteKey, Vec<u8>, u32, u32)>) -> Self {
        Self::from_test_sprites(
            sprites
                .into_iter()
                .map(|(key, pixels, width, height)| {
                    let offset_x = -(width as f32) / 2.0;
                    let offset_y = -(height as f32) / 2.0;
                    UnitRaster::from_pixels(key, pixels, [width, height], [offset_x, offset_y])
                })
                .collect(),
        )
    }

    /// Place `sprite` as a first-use draw does.
    fn place_test_sprite(&self, sprite: UnitRaster) {
        self.resident
            .borrow_mut()
            .place(sprite, self.max_texture_dim);
    }

    pub fn set_test_frame_count(&mut self, name: &str, layer: VxlLayer, gun: i32, count: u32) {
        self.resident
            .get_mut()
            .models
            .entry(name.into())
            .or_default()
            .frames
            .set_test_count(layer, gun, count);
    }

    #[cfg(all(test, tests_render_a_r))]
    pub(crate) fn same_model_frames(&self, other: &Self) -> bool {
        let left = self.resident.borrow();
        let other = other.resident.borrow();
        left.models.len() == other.models.len()
            && left.models.iter().all(|(name, model)| {
                other.models.get(name).is_some_and(|right| {
                    model.frames == right.frames && model.model.is_some() == right.model.is_some()
                })
            })
    }
}
