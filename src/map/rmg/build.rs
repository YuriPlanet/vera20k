//! Assembles the pipeline's pre-resolved inputs from a real theater + rules and
//! runs the generator end-to-end into a populated `MapFile`.
//!
//! This is the layer between `run_pipeline` (which takes already-resolved
//! inputs) and the app: it resolves `TileIds` (with the theater's cliff
//! ranges), the wheel-impassable land table (from rules), and a per-tile
//! `Morphable=` table, then drives the pipeline and projects the grid through
//! `emit::populate`. Theater resolution is snapshotted into
//! `ResolvedTheaterInputs` so the run itself never borrows `TheaterData` — which
//! keeps `generate_map` unit-testable with a hand-built resolution and a
//! synthetic `TileBlocks`.

use crate::map::theater::TheaterData;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::terrain_rules::TerrainRules;

#[cfg(any(test, feature = "test-support"))]
use super::executed_stages;
use super::phases::shore::TileBlocks;
use super::phases::tech_buildings::TechType;
use super::phases::zones::OverlayZoneFacts;
use super::pipeline::{self, LAND_TYPES, PipelineInputs};
use super::rng::{RANGE_K_BITS, RmgRng};
use super::scratch::RmgScratch;
use super::tiles::TileIds;
use super::x87::{Gaussian, TruncF64};
use super::{GeneratedMap, MapGeometry, RmgOptions, RmgSettings, Stage, emit, grid};
use crate::rng_continuation::MapGenRngContinuation;
use crate::util::retail_trig::TrigTable;

/// Per-land-type "Wheel speed <= 1%" flags for the zone classifier, read from
/// the terrain rules' rows in `LandType` order (the classifier's
/// `LAND_WATER == 2` / `LAND_BEACH == 6`); indices past the twelve land types
/// stay false.
pub fn wheel_impassable_from_rules(rules: &TerrainRules) -> [bool; LAND_TYPES] {
    std::array::from_fn(|land| {
        u8::try_from(land)
            .ok()
            .and_then(|land| rules.semantics_for_land_type(land))
            .and_then(|row| row.cost_for_speed_type(SpeedType::Wheel))
            .is_some_and(|wheel| {
                crate::rules::terrain_rules::compare_speed_to_one_percent(wheel)
                    != crate::util::native_x87::MaskedX87Ordering::Greater
            })
    })
}

/// The facts the generator needs, snapshotted so the run does not borrow
/// `TheaterData`: theater and rules, plus the river's sine table.
#[derive(Debug, Clone)]
pub struct ResolvedTheaterInputs {
    /// Resolved tile ids, including the theater's cliff/waterfall ranges.
    pub ids: TileIds,
    pub wheel_impassable: [bool; LAND_TYPES],
    /// Low byte of `[General] CliffBackImpassability=`.
    pub cliff_back_impassability: u8,
    /// What the start-zone classifier reads from each overlay type, by id.
    pub overlay_zones: Vec<OverlayZoneFacts>,
    /// Per-tile `Morphable=` flag, indexed by flat tile id.
    pub morphable: Vec<bool>,
    /// The generator's sine table: always the retail table in production.
    /// Unit tests of other phases pass `None`, which skips river carving.
    pub trig: Option<&'static TrigTable>,
    /// VERA extension: the overlay ids of the farm and the town fence
    /// (`RMGMD.INI [Extras] FarmFence=`, `TownFence=`) for the Countryside
    /// and Fences Extras, where the Rules list them.
    pub fences: [Option<i32>; 2],
}

impl ResolvedTheaterInputs {
    /// Snapshot a theater + rules into the resolved input set, with the
    /// fences `extras` names.
    pub fn from_theater(
        theater: &TheaterData,
        rules: &TerrainRules,
        overlays: &OverlayTypeRegistry,
        cliff_back_impassability: u8,
        extras: &super::extras::ExtrasSettings,
    ) -> Self {
        let morphable = (0..theater.lookup.len())
            .map(|tile| theater.lookup.is_morphable(tile as u16))
            .collect();
        Self {
            ids: TileIds::resolve(theater),
            wheel_impassable: wheel_impassable_from_rules(rules),
            cliff_back_impassability,
            overlay_zones: OverlayZoneFacts::from_registry(overlays),
            morphable,
            trig: Some(TrigTable::embedded()),
            // 0xFF is the overlay pack's "none".
            fences: [&extras.farm_fence, &extras.town_fence]
                .map(|name| overlays.id_for_name(name).map(i32::from)),
        }
    }

    fn is_morphable(&self, tile: i32) -> bool {
        tile >= 0 && (tile as usize) < self.morphable.len() && self.morphable[tile as usize]
    }
}

/// Where a generation observer is being called from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GenerationPoint {
    /// Before any terrain work. The original draws the preview here too, so the
    /// box clears the moment Generate is pressed rather than showing the
    /// previous map until the new one is finished.
    Initial,
    /// The boundary after `Stage` in `STAGE_ORDER`.
    After(Stage),
}

/// The map as it stands at a generation boundary, in the shape the finished map
/// takes so the preview path that colours the final map colours these too.
#[derive(Debug)]
pub struct GenerationSnapshot {
    pub map_file: crate::map::map_file::MapFile,
    pub start_waypoints: Vec<(u8, u16, u16)>,
}

/// A boundary an observer was called at.
///
/// Projecting the grid walks every cell, so it happens only when
/// [`Self::snapshot`] is called — a boundary the observer ignores costs it
/// nothing.
pub struct GenerationPointView<'a> {
    point: GenerationPoint,
    options: &'a RmgOptions,
    geometry: MapGeometry,
    grid: &'a grid::RmgGrid,
    waypoints: &'a [(u8, u16, u16)],
    terrain: &'a [(String, i16, i16)],
}

impl GenerationPointView<'_> {
    pub fn point(&self) -> GenerationPoint {
        self.point
    }

    /// Project the grid as it stands into a `MapFile`.
    ///
    /// Terrain placements borrow the pipeline's chronological accumulator,
    /// so an early snapshot contains only constructors already reached.
    /// Projection uses the same emitter as the final generated map.
    pub fn snapshot(&self) -> GenerationSnapshot {
        let mut map_file = emit::empty_map_from_geometry(self.options, self.geometry);
        emit::populate(&mut map_file, self.grid, self.terrain, &[], self.waypoints);
        GenerationSnapshot {
            map_file,
            start_waypoints: self.waypoints.to_vec(),
        }
    }
}

/// What the generator may construct.
pub struct GenerationObjects<'a> {
    /// The resolved neutral tech-building list (empty places no tech
    /// buildings).
    pub tech_types: &'a [TechType],
    /// The Ares urban catalog and Main draw, used when the options' urban
    /// switch is set.
    pub urban_areas: Option<super::phases::urban_areas::UrbanInputs<'a>>,
    /// Ares.dll is loaded for this generation: the game is read the Ares way.
    pub ares: bool,
}

impl<'a> GenerationObjects<'a> {
    /// Tech buildings only; `ares` as [`Self::ares`].
    pub fn tech(tech_types: &'a [TechType], ares: bool) -> Self {
        Self {
            tech_types,
            urban_areas: None,
            ares,
        }
    }
}

/// A completed generation and the exact `g_MapGenRng` cursor it left.
#[derive(Debug)]
pub struct GeneratedMapRun {
    map: GeneratedMap,
    continuation: MapGenRngContinuation,
}

impl GeneratedMapRun {
    pub fn map(&self) -> &GeneratedMap {
        &self.map
    }

    /// Transfer the selected map and its process cursor together without drawing.
    pub fn into_parts(self) -> (GeneratedMap, MapGenRngContinuation) {
        (self.map, self.continuation)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn from_parts_for_test(map: GeneratedMap, continuation: MapGenRngContinuation) -> Self {
        Self { map, continuation }
    }
}

/// Generate a map with its start waypoints and its final MapGen cursor.
///
/// `resolved` is a theater/rules snapshot; `blocks` provides tile-block layouts
/// (from `theater_blocks::TheaterTileBlocks`); `objects` lists what may be
/// constructed.
pub fn generate_map(
    options: &RmgOptions,
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
) -> GeneratedMapRun {
    generate_map_observed(options, settings, resolved, blocks, objects, &mut |_| {})
}

/// Chance that a map is allowed to attempt a river waterfall crossing.
const BRIDGE_ENABLE_CHANCE: f32 = 0.25;

/// The generation's first random draw, taken during map bring-up.
///
/// It decides one thing — whether a river may attempt waterfall terrain — and
/// only the river reads the answer. The **draw itself** is what matters to every
/// other map type: it happens before any terrain work, unconditionally, whatever
/// the map type or the water amount, so a generator that skips it starts every
/// map one value out of step and nothing downstream can ever line up again.
fn draw_bridge_enable(rng: &mut RmgRng) -> bool {
    let scale = TruncF64::from_f64(f64::from_bits(RANGE_K_BITS));
    let draw = TruncF64::from_f64(f64::from(rng.next_u32()));
    draw.mul(scale)
        .lt(TruncF64::from_f64(f64::from(BRIDGE_ENABLE_CHANCE)))
}

/// Mixed into the map seed for VERA's urban foot stream.
const VERA_URBAN_SALT: u16 = 0xB71D;

/// The urban pass's inputs, the presence it reads and VERA's fill: Ares'
/// switch keeps the seed's own presence and the native district count;
/// VERA's opt-in passes presence 1 (`0x005A5020` never takes its early exit
/// at 1 or more) and the Buildings slider (1..=100) as the fill, from one
/// district up to most of the open land. Ares' switch counts only when
/// Ares.dll is loaded (the game is read the Ares way).
fn urban_inputs<'a>(
    options: &RmgOptions,
    objects: &'a GenerationObjects<'a>,
    vera: &'a super::phases::urban_areas::UrbanInputs<'a>,
) -> (
    Option<&'a super::phases::urban_areas::UrbanInputs<'a>>,
    i32,
    Option<i32>,
) {
    if objects.ares && options.urban_areas {
        if objects.urban_areas.is_none() {
            log::warn!("random map: urban areas requested without an urban catalog");
        }
        return (objects.urban_areas.as_ref(), options.urban_presence, None);
    }
    if options.urban_enabled && options.urban_presence > 0 {
        return (Some(vera), 1, Some(options.urban_presence.min(100)));
    }
    (None, options.urban_presence, None)
}

/// Seeds Fair Starts tries, by generated interior area: fewer on the large
/// sizes, where one generation takes seconds.
fn fair_start_attempts(options: &RmgOptions) -> u32 {
    let geometry = MapGeometry::from_options(options);
    match geometry.gen_w * geometry.gen_h {
        ..=14_400 => 6,
        14_401..=62_500 => 4,
        _ => 2,
    }
}

/// Step between the seeds Fair Starts tries (a prime, so the sixteen-bit
/// seeds it visits never repeat within a search).
const FAIR_SEED_STEP: u32 = 7919;

/// As [`generate_map`], calling `observe` at every generation boundary.
///
/// The observer sees the run; it cannot alter it. Everything that decides the
/// output — the RNG, the scratch, the grid — is either not handed over or handed
/// over shared, so an observed run generates exactly what an unobserved one does.
///
/// VERA extension: with [`RmgOptions::fair_starts`] this generates from a few
/// seeds, the options' own first, and returns the first fair map in that
/// order or else the fairest, the earlier one on a tie
/// (`fairness::FairnessReport`). The search reads only the options, so the
/// setup preview and the match load find the same map; the observer sees the
/// first seed's run, and the others' too where they run one after another.
pub fn generate_map_observed(
    options: &RmgOptions,
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
    observe: &mut dyn FnMut(GenerationPointView<'_>),
) -> GeneratedMapRun {
    let mut options = options.clone();
    options.normalize();
    // The Sea Access and Base Room Extras search the seeds as Fair Starts
    // does, by a score that weighs the water or the room.
    use super::extras::Extra;
    let searches = options.fair_starts
        || options.extras.get(Extra::SeaAccess) != 0
        || options.extras.get(Extra::BaseRoom) != 0;
    if !searches {
        return generate_once(&options, settings, resolved, blocks, objects, observe);
    }
    let candidates: Vec<RmgOptions> = (0..fair_start_attempts(&options))
        .map(|attempt| RmgOptions {
            seed: ((u32::from(options.seed_u16()) + attempt * FAIR_SEED_STEP) & 0xFFFF) as i32,
            ..options.clone()
        })
        .collect();
    let mut best = None;
    for run in fair_candidates(&candidates, settings, resolved, blocks, objects, observe) {
        let report = run.map().fairness.unwrap_or_default();
        if report.is_fair() {
            return run;
        }
        let score = report.score();
        if best.as_ref().is_none_or(|(prior, _)| score > *prior) {
            best = Some((score, run));
        }
    }
    best.expect("Fair Starts includes the original seed").1
}

/// Generate Fair Starts' candidate runs in seed order.
///
/// The seeds run side by side on their own threads, so the search takes
/// about one generation's time; the first runs here with the observer. With
/// Ares' urban inputs (their Main draw is not shareable) or on the browser
/// build they run one after another and stop at the first fair map, which
/// is the one the caller takes either way.
fn fair_candidates(
    candidates: &[RmgOptions],
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
    observe: &mut dyn FnMut(GenerationPointView<'_>),
) -> Vec<GeneratedMapRun> {
    let Some((first, others)) = candidates.split_first() else {
        return Vec::new();
    };
    #[cfg(not(target_arch = "wasm32"))]
    if objects.urban_areas.is_none() && !others.is_empty() {
        let (tech_types, ares) = (objects.tech_types, objects.ares);
        return std::thread::scope(|scope| {
            let runs: Vec<_> = others
                .iter()
                .map(|candidate| {
                    scope.spawn(move || {
                        let objects = GenerationObjects::tech(tech_types, ares);
                        generate_once(candidate, settings, resolved, blocks, &objects, &mut |_| {})
                    })
                })
                .collect();
            let mut maps = vec![generate_once(
                first, settings, resolved, blocks, objects, observe,
            )];
            for run in runs {
                match run.join() {
                    Ok(map) => maps.push(map),
                    Err(panic) => std::panic::resume_unwind(panic),
                }
            }
            maps
        });
    }
    let mut maps = Vec::new();
    for candidate in candidates {
        let run = generate_once(candidate, settings, resolved, blocks, objects, observe);
        let fair = run.map().fairness.unwrap_or_default().is_fair();
        maps.push(run);
        if fair {
            break;
        }
    }
    maps
}

/// Mixed into the map seed for the War Damage Extra's own draws.
const RUINS_SALT: u16 = 0xD4A6;
/// Urban buildings in a hundred that War Damage harms, by its value from 1,
/// and the health it leaves them (of 256): from a fifth to three fifths, so
/// each shows its damaged frames.
const RUINED_PERCENT: [i32; 2] = [35, 75];
const RUINED_HEALTH: (i32, i32) = (51, 153);

/// VERA extension (`Extra::Ruins`): the buildings of the towns and farms
/// start damaged, each by a draw of the Extra's own stream in placement
/// order. Tech buildings stay whole, and so do the foots.
fn war_damage(
    map_file: &mut crate::map::map_file::MapFile,
    first_urban: usize,
    urban: &[super::phases::urban_areas::UrbanObject],
    tech: &[super::phases::tech_buildings::TechType],
    value: u8,
    seed: u16,
) {
    let Some(&percent) = usize::from(value)
        .checked_sub(1)
        .and_then(|index| RUINED_PERCENT.get(index))
    else {
        return;
    };
    let mut rng = RmgRng::new(seed ^ RUINS_SALT);
    for (index, object) in urban.iter().enumerate() {
        if object.category != crate::map::entities::EntityCategory::Structure
            || tech
                .iter()
                .any(|kind| kind.name.eq_ignore_ascii_case(&object.name))
        {
            continue;
        }
        let harmed = rng.uniform(0, 99) < percent;
        let health = rng.uniform(RUINED_HEALTH.0, RUINED_HEALTH.1);
        if harmed && let Some(entity) = map_file.entities.get_mut(first_urban + index) {
            entity.health = health;
        }
    }
}

/// Mixed into the map seed for the Advanced damage slider's own draws.
const DAMAGE_SALT: u16 = 0x2C93;

/// VERA extension: the two Advanced building sliders' post-pass.
///
/// `derelict_amount` powers down and damages every building the Derelicts
/// slider placed (`UrbanObject::derelict`). `damage_amount` then randomly
/// damages every neutral building on the map — tech structures, towns, farms
/// and derelicts alike — with a share and depth that grow with the slider, so
/// the map reads as a city under war. 0 is a no-op, so a map generated with
/// both sliders at 0 is byte-identical to before the sliders existed. Both
/// use a stream of their own, separate from the War Damage Extra's, and take
/// the worse health when the two overlap.
fn apply_derelicts_and_damage(
    map_file: &mut crate::map::map_file::MapFile,
    structure_count: usize,
    urban: &[super::phases::urban_areas::UrbanObject],
    derelict_amount: i32,
    damage_amount: i32,
    seed: u16,
) {
    if derelict_amount <= 0 && damage_amount <= 0 {
        return;
    }
    let mut rng = RmgRng::new(seed ^ DAMAGE_SALT);
    const DAMAGED_MAX: i32 = 200;
    const RUINED_MIN: i32 = 34;

    // Derelicts: unpowered, in the damaged band. `entities` order is the
    // emitted structures first, then the urban objects in placement order.
    if derelict_amount > 0 {
        for (index, object) in urban.iter().enumerate() {
            if !object.derelict {
                continue;
            }
            if let Some(entity) = map_file.entities.get_mut(structure_count + index) {
                entity.structure_columns.derelict = true;
                entity.structure_online = false;
                entity.health = entity.health.min(rng.uniform(RUINED_MIN, DAMAGED_MAX));
            }
        }
    }

    // Global damage: the slider is the share of buildings harmed and the
    // ceiling of their remaining health, so a higher value hurts more of the
    // map and hurts each building worse.
    if damage_amount > 0 {
        let share = damage_amount.clamp(0, 100);
        let ceiling = DAMAGED_MAX - (DAMAGED_MAX - RUINED_MIN) * share / 100;
        for entity in map_file.entities.iter_mut() {
            if entity.category != crate::map::entities::EntityCategory::Structure {
                continue;
            }
            if rng.uniform(0, 99) < share {
                entity.health = entity
                    .health
                    .min(rng.uniform(RUINED_MIN, ceiling.max(RUINED_MIN)));
            }
        }
    }
}

/// One generation from the normalized options, paired with its final cursor.
fn generate_once(
    options: &RmgOptions,
    settings: &RmgSettings,
    resolved: &ResolvedTheaterInputs,
    blocks: &(dyn TileBlocks + Sync),
    objects: &GenerationObjects<'_>,
    observe: &mut dyn FnMut(GenerationPointView<'_>),
) -> GeneratedMapRun {
    let options = options.clone();
    // VERA extension: an opted-in Urban Presence runs the same urban pass with
    // VERA's catalogue, and its foot picks draw from a stream seeded by the
    // map seed, so the setup preview and the match load build the same map.
    let vera_draws = std::cell::RefCell::new(RmgRng::new(options.seed_u16() ^ VERA_URBAN_SALT));
    let vera_draw = || vera_draws.borrow_mut().next_u32();
    let vera_urban = super::phases::urban_areas::UrbanInputs {
        catalog: &settings.vera_urban,
        main_draw: &vera_draw,
    };
    let (urban, urban_presence, urban_fill) = urban_inputs(&options, objects, &vera_urban);

    let geometry = MapGeometry::from_options(&options);
    let mut rng = RmgRng::new(options.seed_u16());
    let bridge_enabled = draw_bridge_enable(&mut rng);
    let mut scratch = RmgScratch::from_geometry(geometry);
    let mut grid = grid::RmgGrid::from_geometry(geometry);
    let mut gauss = Gaussian::default();

    let morphable = |tile: i32| resolved.is_morphable(tile);
    let inputs = PipelineInputs {
        ids: &resolved.ids,
        blocks,
        morphable: &morphable,
        wheel_impassable: resolved.wheel_impassable,
        cliff_back_impassability: resolved.cliff_back_impassability,
        overlay_zones: &resolved.overlay_zones,
        tech_types: objects.tech_types,
        trig: resolved.trig,
        map_type: options.map_type,
        accessibility: options.accessibility,
        region_size: options.region_size,
        theater: options.theater,
        num_players: options.num_players,
        bridge_enabled,
        water_percent: options.water_amount,
        resources: options.resources,
        tib_option: options.tiberium,
        min_tib: settings.min_tiberium,
        max_tib: settings.max_tiberium,
        tiberium_layout: options.tiberium_layout,
        ruggedness: options.ruggedness,
        vegetation: options.vegetation,
        // MapSeed+0x64 tree-count width term — the dialog Width option
        // (0..3); a final binary confirmation is still open.
        width: options.width,
        max_trees: settings.max_trees,
        fair_starts: options.fair_starts,
        seed: options.seed_u16(),
        ore_variant: options.extras.get(super::extras::Extra::OreVariant),
        town_variant: options.extras.get(super::extras::Extra::TownVariant),
        town_style: options.extras.get(super::extras::Extra::TownStyle),
        embellish: {
            use super::extras::Extra;
            let value = |extra| options.extras.get(extra);
            super::embellish::EmbellishArgs {
                base_room: value(Extra::BaseRoom),
                roads: value(Extra::Roads),
                fair_tech: value(Extra::FairTech),
                landmark: value(Extra::Landmark),
                centre_gems: value(Extra::CentreGems),
                countryside: value(Extra::Countryside),
                fences: value(Extra::Fences),
                tech_building_amount: options.tech_building_amount,
                derelict_amount: options.derelict_amount,
                civilian_amount: options.civilian_amount,
                animal_amount: options.animal_amount,
                wild_amount: options.wild_amount,
                seed: options.seed_u16(),
                fair_tech_type: &settings.extras.fair_tech,
                farm_fence: resolved.fences[0],
                town_fence: resolved.fences[1],
            }
        },
        vera_catalog: &settings.vera_urban,
        sea_access: options.extras.get(super::extras::Extra::SeaAccess) != 0,
        urban_presence,
        urban_fill,
        urban_areas: urban,
        ares: objects.ares,
    };

    observe(GenerationPointView {
        point: GenerationPoint::Initial,
        options: &options,
        geometry,
        grid: &grid,
        waypoints: &[],
        terrain: &[],
    });

    let mut on_stage = |stage: Stage,
                        grid: &grid::RmgGrid,
                        waypoints: &[(u8, u16, u16)],
                        terrain: &[(String, i16, i16)]| {
        observe(GenerationPointView {
            point: GenerationPoint::After(stage),
            options: &options,
            geometry,
            grid,
            waypoints,
            terrain,
        });
    };
    let mut output = pipeline::run_pipeline(
        &mut grid,
        &mut scratch,
        &mut rng,
        &mut gauss,
        &geometry,
        &inputs,
        &mut on_stage,
    );

    output.construction_trace.lighting = settings.generated_lighting_override(&options);
    let mut map_file = emit::empty_map_from_geometry(&options, geometry);
    if let Some(lighting) = settings.generated_lighting_ini(&options) {
        map_file.ini = lighting;
    }
    emit::populate(
        &mut map_file,
        &grid,
        &output.terrain,
        &output.structures,
        &output.waypoints,
    );
    emit::populate_urban(&mut map_file, &output.urban_areas);
    war_damage(
        &mut map_file,
        output.structures.len(),
        &output.urban_areas,
        objects.tech_types,
        options.extras.get(super::extras::Extra::Ruins),
        options.seed_u16(),
    );
    apply_derelicts_and_damage(
        &mut map_file,
        output.structures.len(),
        &output.urban_areas,
        options.derelict_amount,
        options.damage_amount,
        options.seed_u16(),
    );

    let map = GeneratedMap {
        map_file,
        construction_trace: output.construction_trace,
        start_waypoints: output.waypoints,
        #[cfg(any(test, feature = "test-support"))]
        stages_run: executed_stages(&options, objects.ares),
        unfilled_start_slots: output.unfilled_start_slots,
        fairness: output.fairness,
    };
    GeneratedMapRun {
        map,
        continuation: rng.into_continuation(),
    }
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use crate::map::rmg::phases::shore::{SubTile, TileBlock};
    use crate::map::theater::TheaterCliffRanges;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::overlay_types::OverlayId;
    use crate::rules::terrain_rules::LandType;

    struct OneByOne(TileBlock);
    impl TileBlocks for OneByOne {
        fn block(&self, _tile: i32) -> Option<&TileBlock> {
            Some(&self.0)
        }
    }

    fn one_by_one() -> OneByOne {
        OneByOne(TileBlock {
            width: 1,
            height: 1,
            subtiles: vec![Some(SubTile::default())],
        })
    }

    fn ids() -> TileIds {
        TileIds {
            clear: 0,
            ramp_base: 600,
            ramp_smooth: 620,
            slope_set_pieces: -1,
            rough: 700,
            sand: 800,
            green: 100,
            rough_lat: 710,
            sand_lat: 810,
            green_lat: 110,
            pave_lat: -1,
            pave: -1,
            water_base: 500,
            shore: 400,
            water_bridge: -1,
            misc_pave: -1,
            paved_roads: -1,
            paved_road_ends: -1,
            medians: -1,
            cliffs: TheaterCliffRanges::default(),
        }
    }

    fn resolved() -> ResolvedTheaterInputs {
        ResolvedTheaterInputs {
            trig: None,
            ids: ids(),
            wheel_impassable: {
                let mut w = [false; LAND_TYPES];
                w[3] = true; // Rock, as in stock rules
                w
            },
            cliff_back_impassability: 2,
            overlay_zones: Vec::new(),
            morphable: Vec::new(),
            fences: [None; 2],
        }
    }

    #[test]
    fn gsi_04_04_wheel_table_uses_canonical_land_indices() {
        let rules = TerrainRules::from_ini(&IniFile::from_str(
            "[Clear]\nWheel=100%\n\
             [Road]\nWheel=100%\n\
             [Rough]\nWheel=60%\n\
             [Rock]\nWheel=0%\n\
             [Water]\nWheel=0%\n\
             [Ice]\nWheel=100%\n",
        ));
        let wheel = wheel_impassable_from_rules(&rules);
        assert!(wheel[LandType::Water.as_index() as usize]);
        assert!(wheel[LandType::Rock.as_index() as usize]);
        assert!(!wheel[LandType::Clear.as_index() as usize]);
        assert!(!wheel[LandType::Road.as_index() as usize]);
        assert!(!wheel[LandType::Rough.as_index() as usize]);
        assert!(!wheel[LandType::Ice.as_index() as usize]);
    }

    #[test]
    fn missing_wheel_key_is_passable_but_missing_section_is_not() {
        // An authored section reads an absent Wheel as 1.0; an unauthored one
        // keeps the zero row (`0x0089EA40`), which is wheel-impassable.
        let rules = TerrainRules::from_ini(&IniFile::from_str("[Clear]\nBuildable=yes\n"));
        let wheel = wheel_impassable_from_rules(&rules);
        for land in LandType::ALL {
            assert_eq!(
                wheel[land.as_index() as usize],
                land != LandType::Clear,
                "{}",
                land.section_name()
            );
        }
        assert!(wheel[LandType::ALL.len()..].iter().all(|&blocked| !blocked));
    }

    fn options(map_type: i32, theater: i32) -> RmgOptions {
        RmgOptions {
            num_players: 4,
            map_type,
            theater,
            water_amount: 30,
            tiberium: 50,
            vegetation: 50,
            ruggedness: 20,
            ..Default::default()
        }
    }

    #[test]
    fn derelict_barracks_keep_their_origin_when_a_generated_map_is_exported() {
        let mut opts = options(1, 0);
        opts.derelict_amount = 100;
        let mut settings = RmgSettings::default();
        settings
            .vera_urban
            .derelicts
            .push(super::super::phases::urban_areas::UrbanStructure {
                name: "NAHAND".into(),
                footprint: Some(vec![(0, 0), (0, 1), (1, 0), (1, 1)]),
            });
        let run = generate_map(
            &opts,
            &settings,
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&[], false),
        );
        let map = &run.map().map_file;
        let barracks = |map: &crate::map::map_file::MapFile| {
            map.entities
                .iter()
                .filter(|entity| entity.type_id == "NAHAND")
                .map(|entity| {
                    (
                        entity.cell_x,
                        entity.cell_y,
                        entity.health,
                        entity.structure_online,
                        entity.structure_columns.derelict,
                    )
                })
                .collect::<Vec<_>>()
        };
        let placed = barracks(map);
        assert!(!placed.is_empty());
        assert!(
            placed
                .iter()
                .all(|&(_, _, health, online, derelict)| health < 256 && !online && derelict)
        );
        let text = crate::map::map_export::multiplayer_map_text(map, "Derelicts", 2, 4, None, None);
        let reopened = crate::map::map_file::MapFile::from_bytes(text.as_bytes()).unwrap();
        assert_eq!(barracks(&reopened), placed);
    }

    #[test]
    fn generate_map_is_deterministic() {
        let resolved = resolved();
        let blocks = one_by_one();
        let settings = RmgSettings::default();
        let options = options(1, 0);
        let snapshot = || {
            let (g, cursor) = generate_map(
                &options,
                &settings,
                &resolved,
                &blocks,
                &GenerationObjects::tech(&[], false),
            )
            .into_parts();
            let tiles: Vec<i32> = g.map_file.cells.iter().map(|c| c.tile_index).collect();
            let overlays: Vec<(u16, u16, OverlayId)> = g
                .map_file
                .overlays
                .iter()
                .map(|o| (o.rx, o.ry, o.overlay_id))
                .collect();
            let mapgen = cursor.into_native_parts();
            (tiles, overlays, g.start_waypoints, mapgen)
        };
        let first = snapshot();
        let second = snapshot();
        assert_eq!(first, second);
        assert_ne!(
            first.3,
            RmgRng::new(options.seed_u16())
                .into_continuation()
                .into_native_parts(),
            "generation must carry an advanced MapGen cursor into the map receipt"
        );
    }

    type Projection = (
        Vec<i32>,
        Vec<(u16, u16, OverlayId, u8)>,
        Vec<(u8, u16, u16)>,
    );

    /// The comparable content of a generated map: what the emitter projected
    /// plus the start positions.
    fn projection(generated: &GeneratedMap) -> Projection {
        let tiles = generated
            .map_file
            .cells
            .iter()
            .map(|cell| cell.tile_index)
            .collect();
        let overlays = generated
            .map_file
            .overlays
            .iter()
            .map(|o| (o.rx, o.ry, o.overlay_id, o.frame))
            .collect();
        (tiles, overlays, generated.start_waypoints.clone())
    }

    type ObservedRun = (GeneratedMap, Vec<GenerationPoint>, Vec<GenerationSnapshot>);

    fn observe_run(options: &RmgOptions) -> ObservedRun {
        observe_run_with(options, &RmgSettings::default(), &resolved(), &one_by_one())
    }

    fn observe_run_with(
        options: &RmgOptions,
        settings: &RmgSettings,
        resolved: &ResolvedTheaterInputs,
        blocks: &(dyn TileBlocks + Sync),
    ) -> ObservedRun {
        let mut points = Vec::new();
        let mut snapshots = Vec::new();
        let (generated, _) = generate_map_observed(
            options,
            settings,
            resolved,
            blocks,
            &GenerationObjects::tech(&[], false),
            &mut |view| {
                points.push(view.point());
                snapshots.push(view.snapshot());
            },
        )
        .into_parts();
        (generated, points, snapshots)
    }

    /// Every retail theater the generator offers holds each piece of its
    /// cliff set, so the missing-piece refusal never stops a retail map.
    #[test]
    fn retail_theaters_hold_every_cliff_set_piece() {
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        for theater_name in (0..5).map(crate::map::rmg::emit::theater_name) {
            let theater = crate::map::theater::load_theater(&mut assets, theater_name)
                .unwrap_or_else(|| panic!("retail {theater_name} theater"));
            let blocks = crate::map::rmg::theater_blocks::TheaterTileBlocks::build(
                &theater.lookup,
                |name| assets.get_ref(name),
            );
            assert_eq!(
                blocks.missing_cliff_tile(&theater.lookup, theater.cliff_ranges.cliff_set),
                None,
                "{theater_name}"
            );
        }
    }

    /// [`observe_run`] of `options(map_type, theater)`, run once per test
    /// process: several tests read the same observed run.
    fn shared_observed_run(map_type: i32, theater: i32) -> std::sync::Arc<ObservedRun> {
        crate::test_fixture::once_per_process(("observed run", map_type, theater), || {
            Some(std::sync::Arc::new(observe_run(&options(
                map_type, theater,
            ))))
        })
        .expect("observed run")
    }

    #[test]
    fn snapshots_share_the_final_maps_dimensions() {
        // The preview's cell-admission test reads the header, so a snapshot
        // whose header differed would rasterise to a different pixel size and
        // the preview box would jump about while generating.
        let run = shared_observed_run(1, 0);
        let (generated, _, snapshots) = &*run;
        let final_header = &generated.map_file.header;
        for snapshot in snapshots {
            let header = &snapshot.map_file.header;
            assert_eq!(
                (
                    header.width,
                    header.height,
                    header.local_left,
                    header.local_top,
                    header.local_width,
                    header.local_height
                ),
                (
                    final_header.width,
                    final_header.height,
                    final_header.local_left,
                    final_header.local_top,
                    final_header.local_width,
                    final_header.local_height
                ),
            );
            assert_eq!(
                snapshot.map_file.cells.len(),
                generated.map_file.cells.len()
            );
        }
    }

    #[test]
    fn start_positions_appear_from_the_starts_boundary_onwards() {
        let run = shared_observed_run(1, 0);
        let (generated, points, snapshots) = &*run;
        assert!(
            !generated.start_waypoints.is_empty(),
            "the run placed starts"
        );
        let first_with_starts = points
            .iter()
            .zip(snapshots)
            .position(|(_, snapshot)| !snapshot.start_waypoints.is_empty())
            .expect("some snapshot carries the starts");
        assert_eq!(
            points[first_with_starts],
            GenerationPoint::After(Stage::Starts)
        );
        // And once placed they stay, so the markers do not blink out again.
        assert!(
            snapshots[first_with_starts..]
                .iter()
                .all(|snapshot| snapshot.start_waypoints == generated.start_waypoints)
        );
    }

    // ---- The generation matrix -------------------------------------------
    //
    // Everything below is a REGRESSION RATCHET, never parity evidence: the
    // inputs are synthetic (retail for the island-pass and accessibility
    // witnesses) and both sides of every comparison come from this build. It can expose a panic, a gate regression, or nondeterminism. It
    // cannot show the generator agrees with the original.
    //
    // The synthetic fixture leaves whole systems inert, so the matrix must not
    // be read as covering them: `morphable` is always false, so the hills
    // corner engine never morphs; `TheaterCliffRanges::default()` leaves every
    // range `None`, so cliff drops never fire; and six `TileIds` fields are
    // -1, so the pave and road rejections in the start gate never trigger.

    fn matrix_options(map_type: i32, theater: i32, seed: i32) -> RmgOptions {
        RmgOptions {
            seed,
            ..options(map_type, theater)
        }
    }

    fn run_cell(options: &RmgOptions) -> GeneratedMap {
        generate_map(
            options,
            &RmgSettings::default(),
            &resolved(),
            &one_by_one(),
            &GenerationObjects::tech(&[], false),
        )
        .into_parts()
        .0
    }

    /// Determinism across the matrix. A ratchet: both sides are produced by
    /// this build, so it detects nondeterminism and never drift.
    #[test]
    #[ignore = "slow; run when changing what it covers"]
    fn matrix_generation_is_deterministic() {
        for map_type in 0..=4 {
            for theater in [0, 1] {
                for seed in [0, 4242, 0xFFFF] {
                    let options = matrix_options(map_type, theater, seed);
                    assert_eq!(
                        projection(&run_cell(&options)),
                        projection(&run_cell(&options)),
                        "map_type={map_type} theater={theater} seed={seed}"
                    );
                }
            }
        }
    }
}

#[cfg(all(test, tests_map))]
mod bridge_enable_coin_tests {
    use super::*;

    /// The coin is the generation's first draw, and it is taken before any
    /// terrain work regardless of map type or water amount.
    ///
    /// Nothing in the port reads the result yet — only the river will — so the
    /// value is not what this pins. What it pins is the **cursor**: the draw
    /// happens, exactly once, so every stage after it reads the stream from the
    /// position the original reads it from. A generator that skips it is one
    /// value out of step on every map it will ever make, and no amount of
    /// correct terrain logic downstream can recover that.
    #[test]
    fn the_coin_consumes_exactly_one_draw() {
        for seed in [0u16, 1, 4242, 30011, 0xFFFF] {
            let mut coined = RmgRng::new(seed);
            let _ = draw_bridge_enable(&mut coined);

            let mut manual = RmgRng::new(seed);
            manual.next_u32();

            for index in 0..8 {
                assert_eq!(
                    coined.next_u32(),
                    manual.next_u32(),
                    "seed {seed}: the coin did not leave the cursor exactly one \
                     draw in, diverging at {index}"
                );
            }
        }
    }
}

#[cfg(all(test, tests_map))]
mod send_check {
    /// The worker that generation is about to move onto needs to own its
    /// inputs, so every one of them has to cross a thread boundary.
    #[test]
    fn generator_inputs_and_output_are_send() {
        const fn assert_send<T: Send>() {}
        assert_send::<crate::map::rmg::RmgOptions>();
        assert_send::<crate::map::rmg::RmgSettings>();
        assert_send::<super::ResolvedTheaterInputs>();
        assert_send::<crate::map::rmg::theater_blocks::TheaterTileBlocks>();
        assert_send::<crate::map::rmg::GeneratedMapRun>();
        // The worker publishes these as it goes.
        assert_send::<super::GenerationSnapshot>();
    }
}
