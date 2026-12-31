//! Live SHP-atlas growth: the SHP sprites a match draws after map load,
//! rasterized on a worker thread so the frame that first shows a new object
//! type does not wait for its raster. Voxel pictures need no growth: the
//! unit atlas draws each one the first time a frame asks for it
//! ([`crate::render::unit_atlas::UnitAtlas::get`]).
//!
//! [`EntityAtlasGrowth::start`] checks coverage per object type, prepares the
//! missing keys on the calling thread, where Rules, ART and the asset manager
//! stay, and hands the raster to a worker. [`EntityAtlasGrowth::publish`]
//! completes a finished raster into the atlas it was prepared against. One
//! growth runs at a time; the atlas is checked again once it publishes.
//! Between those full checks, [`EntityAtlasCheck`] checks only the objects
//! whose look changed, and asks for a full check when one is not covered.
//!
//! Until a growth lands, the sprites it carries are missing from the picture,
//! so a new object type appears a few frames late. This is a
//! presentation-only difference, since gamemd has no atlas and draws from its
//! files on first use; the simulation never reads these atlases.

use std::sync::mpsc;

use crate::assets::asset_manager::AssetManager;
use crate::map::houses::HouseColorMap;
use crate::render::batch::BatchRenderer;
use crate::render::sprite_atlas::{
    self, PreparedSpriteAtlas, ShpAtlasUpload, ShpRasterOutput, ShpRasterWork, SpriteAtlas,
};
use crate::render::unit_atlas::{self, UnitAtlas};
use crate::rules::ruleset::RuleSet;
#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
use crate::sim::render_view::AnimLook;
use crate::sim::render_view::AtlasWorld;
use crate::sim::touch_log::Touched;
use crate::sim::world::world_state::ChangedLooks;
use crate::util::time::Instant;

/// What a growth is prepared from: the world, its rules and files, and the
/// match's colours and theater.
pub struct GrowthSource<'a, W: AtlasWorld> {
    pub sim: &'a W,
    pub rules: Option<&'a RuleSet>,
    pub asset_manager: &'a AssetManager,
    pub house_colors: &'a HouseColorMap,
    pub theater_name: &'a str,
    pub theater_ext: &'a str,
    /// The device's 2D texture limit, which bounds the SHP palette rows.
    pub max_texture_dimension_2d: u32,
}

/// The growth running for a match's SHP atlas.
#[derive(Default)]
pub struct EntityAtlasGrowth {
    sprite: Option<Growth<ShpRasterOutput, ShpAtlasUpload>>,
    /// Growths published so far. Each one draws sprites the previous picture
    /// lacked, so the redraw gate keys on it.
    published: u64,
}

/// One atlas's raster running on a worker, and the state it publishes with.
struct Growth<Output, Upload> {
    raster: mpsc::Receiver<Output>,
    upload: Upload,
    began: Instant,
    prepare_ms: f64,
}

fn elapsed_ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

/// What the entity atlases are still to be checked against: the objects whose
/// look changed since the last check (the Simulation's `take_looks`), the
/// FoggedObject records stored since, and the house colours it used. A tick
/// that changes no look checks nothing; a death or a move changes none.
/// [`Self::finds_miss`] asks for [`EntityAtlasGrowth::start`]'s full check
/// only when a changed look is not covered, the colours changed, or a log
/// lost track (a fresh or restored world).
pub struct EntityAtlasCheck {
    entities: Touched,
    anims: Touched,
    /// The last FoggedObject record checked. Records never change once stored
    /// and their ids only grow, so the new ones lie above it.
    fogged_through: u64,
    /// The colours of the last check; `None` before the first.
    house_colors: Option<HouseColorMap>,
    /// Local player when we last checked `IsVeins` keys. The outer option
    /// is empty until the first check.
    local_player: Option<Option<crate::sim::intern::InternedId>>,
}

impl Default for EntityAtlasCheck {
    /// A new check knows nothing, so its first asks for the full one.
    fn default() -> Self {
        Self {
            entities: Touched::All,
            anims: Touched::All,
            fogged_through: 0,
            house_colors: None,
            local_player: None,
        }
    }
}

impl EntityAtlasCheck {
    /// Add a tick's changed looks to those still to check.
    pub fn note(&mut self, looks: ChangedLooks) {
        self.entities.absorb(looks.entities);
        self.anims.absorb(looks.anims);
    }

    /// Whether the atlases may lack something `sim` now draws: a changed look
    /// or a new FoggedObject record they do not cover, or anything at all once
    /// a log lost track or the colours changed.
    pub fn finds_miss(
        &self,
        sim: &impl AtlasWorld,
        rules: Option<&RuleSet>,
        sprite_atlas: Option<&SpriteAtlas>,
        unit_atlas: Option<&UnitAtlas>,
        house_colors: &HouseColorMap,
    ) -> bool {
        let (Touched::Ids(entities), Touched::Ids(anims)) = (&self.entities, &self.anims) else {
            return true;
        };
        let local_player = sim.current_house();
        if self.house_colors.as_ref() != Some(house_colors)
            || self.local_player != Some(local_player)
        {
            return true;
        }
        let objects: Vec<_> = entities
            .iter()
            .filter_map(|&id| sim.entities().get(id))
            .collect();
        // A module's `ImageOverride` draws another type, which only the
        // full check's coverage holds.
        if objects
            .iter()
            .any(|object| sim.ext_module_image(object.stable_id()).is_some())
        {
            return true;
        }
        let anims: Vec<_> = anims.iter().filter_map(|&id| sim.anim(id)).collect();
        // Browser build: an AnimClass object of a type the atlas has not
        // registered asks for a growth (`sprite_atlas_demand`).
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if !sprite_atlas::atlas_covers_anim_types(
            sprite_atlas,
            anims
                .iter()
                .map(|anim| sim.interner().resolve(anim.type_id())),
        ) {
            return true;
        }
        let records = sim
            .fog()
            .fogged_objects()
            .range(self.fogged_through.saturating_add(1)..)
            .map(|(_, record)| record);
        !(sprite_atlas::atlas_covers_changes(
            sprite_atlas,
            Some(sim.entities()),
            &objects,
            sim.has_any_miner(),
            &anims,
            records,
            sim.interner(),
            local_player,
            rules,
            house_colors,
        ) && unit_atlas::atlas_covers_objects(
            unit_atlas,
            objects.iter().copied(),
            rules,
            Some(sim.interner()),
        ))
    }

    /// The atlases were checked against all of `sim` in `house_colors`:
    /// nothing is left to check.
    pub fn checked(&mut self, sim: &impl AtlasWorld, house_colors: &HouseColorMap) {
        for log in [&mut self.entities, &mut self.anims] {
            match log {
                Touched::Ids(ids) => ids.clear(),
                all => *all = Touched::Ids(Vec::new()),
            }
        }
        self.fogged_through = sim
            .fog()
            .fogged_objects()
            .last_key_value()
            .map_or(0, |(&id, _)| id);
        if self.house_colors.as_ref() != Some(house_colors) {
            self.house_colors = Some(house_colors.clone());
        }
        self.local_player = Some(sim.current_house());
    }
}

impl EntityAtlasGrowth {
    /// Start a growth, unless one is running, when the atlas lacks an object
    /// (type, house colour), an AnimClass colour remap, the harvest overlay
    /// or a FoggedObject frame the world now draws. The checks are per object
    /// type, never per sprite key, but walk the whole world: the tick asks
    /// for this only when [`EntityAtlasCheck`] finds a miss.
    pub fn start<W: AtlasWorld>(
        &mut self,
        source: &GrowthSource<W>,
        sprite_atlas: Option<&SpriteAtlas>,
    ) {
        let sim = source.sim;
        if self.sprite.is_some() {
            return;
        }
        // Map load collects the same coverage (`prepare_presentation_manifest`).
        let coverage =
            sprite_atlas::EntityAtlasCoverage::collect(sim, source.rules, source.house_colors);
        if sprite_atlas::atlas_covers_world(
            sprite_atlas,
            sim.entities(),
            sim.has_any_miner(),
            source.house_colors,
            &coverage.extra_types,
            &coverage.anim_remap_keys,
            Some(sim.interner()),
            source.rules,
        ) && sprite_atlas::atlas_covers_sprite_keys(
            sprite_atlas,
            &coverage.frozen_keys,
            source.rules,
        ) {
            // Browser build: the live AnimTypes too (`sprite_atlas_demand`).
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            if sprite_atlas::atlas_covers_anim_types(
                sprite_atlas,
                coverage.anim_demand.live.iter().map(String::as_str),
            ) {
                return;
            }
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            return;
        }
        // Growth pages must key on the palettes the load-time pages used.
        let Some((palette, cell_palette)) = crate::map::theater::load_theater_unit_and_iso_palettes(
            source.asset_manager,
            source.theater_name,
        ) else {
            static PALETTE_WARN: crate::util::logging::RateLimited =
                crate::util::logging::RateLimited::new(60_000);
            if let Some(suppressed) =
                PALETTE_WARN.check(crate::util::observability::monotonic_millis())
            {
                log::warn!(
                    "Sprite atlas refresh skipped: theater palettes not found ({suppressed} similar report(s) suppressed)"
                );
            }
            return;
        };
        log::debug!("Refreshing the sprite atlas: new SHP object types or colour remaps");
        let began = Instant::now();
        let prepared = sprite_atlas::prepare_sprite_atlas(
            source.max_texture_dimension_2d,
            sim.entities(),
            sim.has_any_miner(),
            source.asset_manager,
            &palette,
            source.theater_ext,
            source.theater_name,
            source.rules,
            source.rules.map(|rules| rules.art()),
            source.house_colors,
            &coverage.extra_types,
            &coverage.anim_remap_keys,
            &coverage.cell_drawer_type_ids,
            &coverage.frozen_keys,
            Some(&cell_palette),
            sprite_atlas,
            Some(sim.interner()),
            None,
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            &coverage.anim_demand,
        );
        match prepared {
            PreparedSpriteAtlas::Unchanged => {}
            PreparedSpriteAtlas::Abandoned(failure) => {
                log::warn!("{failure}; keeping the previous valid sprite atlas");
            }
            PreparedSpriteAtlas::Raster(work, upload) => self.grow_sprites(work, upload, began),
        }
    }

    /// Hand a prepared SHP raster to a worker as the sprite atlas's growth.
    fn grow_sprites(&mut self, work: ShpRasterWork, upload: ShpAtlasUpload, began: Instant) {
        match work.spawn() {
            Ok(raster) => {
                self.sprite = Some(Growth {
                    raster,
                    upload,
                    began,
                    prepare_ms: elapsed_ms(began),
                });
            }
            Err(err) => log::error!("Sprite atlas growth not started: {err}"),
        }
    }

    /// Complete a finished growth into the atlas it was prepared against;
    /// `wait` blocks for a running one. Whether it published: the caller then
    /// starts the growth the world still needs. A growth that leaves its
    /// atlas as it was, such as an abandoned SHP refresh, is not published;
    /// the sim tick's next refresh retries it, so a waiting publish never
    /// restarts it for ever.
    /// Obtain the queue only at upload. Looking it up can block on the
    /// previous picture's submission, even when no growth was requested.
    pub fn publish<'q>(
        &mut self,
        device: &wgpu::Device,
        queue: impl FnOnce() -> &'q wgpu::Queue,
        batch: &BatchRenderer,
        sprite_atlas: &mut Option<SpriteAtlas>,
        wait: bool,
    ) -> bool {
        let published = self.published;
        if let Some((growth, output)) = finished(&mut self.sprite, wait)
            && growth.publish("Sprite", output, |upload, output| {
                upload.finish(device, queue(), batch, output, sprite_atlas)
            })
        {
            self.published += 1;
        }
        self.published != published
    }

    /// Drop the running growth unpublished. Called wherever the atlas it was
    /// prepared against is freed or replaced.
    pub fn cancel(&mut self) {
        self.sprite = None;
    }

    pub fn published(&self) -> u64 {
        self.published
    }

    #[cfg(test)]
    pub fn running(&self) -> bool {
        self.sprite.is_some()
    }
}

/// Take `growth` once its raster has finished; `wait` blocks for it.
fn finished<Output, Upload>(
    growth: &mut Option<Growth<Output, Upload>>,
    wait: bool,
) -> Option<(Growth<Output, Upload>, Output)> {
    let raster = &growth.as_ref()?.raster;
    let output = if wait {
        raster.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
    } else {
        raster.try_recv()
    };
    match output {
        Ok(output) => Some((growth.take()?, output)),
        Err(mpsc::TryRecvError::Empty) => None,
        // A raster that panics on its worker ends the match, as the
        // synchronous refresh did.
        Err(mpsc::TryRecvError::Disconnected) => {
            panic!("an entity atlas raster worker ended without its output")
        }
    }
}

impl<Output, Upload> Growth<Output, Upload> {
    /// Complete `output` through `finish`, which says whether it changed the
    /// atlas, and log the calling thread's share.
    fn publish(
        self,
        atlas: &str,
        output: Output,
        finish: impl FnOnce(Upload, Output) -> bool,
    ) -> bool {
        let publishing = Instant::now();
        let published = finish(self.upload, output);
        log::info!(
            "{atlas} atlas growth {} {:.1} ms after it began; main thread: \
             {:.1} ms preparing, {:.1} ms publishing",
            if published {
                "published"
            } else {
                "changed nothing"
            },
            elapsed_ms(self.began),
            self.prepare_ms,
            elapsed_ms(publishing),
        );
        published
    }
}
