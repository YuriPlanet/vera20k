//! Map lighting — parses [Lighting] section and computes per-cell RGB tint.
//!
//! RA2 maps define global lighting parameters (Ambient, Red, Green, Blue, Ground,
//! Level) in their INI [Lighting] section. These determine a per-cell color
//! multiplier that tints terrain tiles and entity sprites. Ordinary map
//! lighting is app/render-derived state; simulation does not own this data.
//!
//! Point light sources (lamp posts, buildings with LightVisibility) add localized
//! brightness using linear falloff: `contribution = ((range - distance) / range) * intensity`.
//! This matches the original engine's point light calculation.
//!
//! ## Dependency rules
//! - Part of map/ — depends on rules/ini_parser for IniFile.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use std::collections::HashMap;

use crate::rules::art_data::AnimTypeRuntimeConfig;
use crate::rules::ini_parser::IniFile;
use crate::util::lookup_hash::LookupMap;

/// Internal light unit scale. `1000 == 1.0`.
pub const LIGHT_UNIT: i32 = 1000;

/// Minimum stored scalar light value.
pub const LIGHT_CLAMP_MIN: i32 = 0;

/// Maximum stored scalar/RGB light value.
pub const LIGHT_CLAMP_MAX: i32 = 2000;

/// Identity 16.16 scale used by the LightConvert normalization path.
pub const LIGHT_SCALE16_IDENTITY: i32 = 0x10000;

/// Scenario Ground/Level: original 0068A92E/0068A968 multiply by double
/// [007E4658] = 1000.0, then add 0.01 and truncate.
pub const GROUND_LEVEL_UNIT_SCALE: i32 = LIGHT_UNIT;

/// Leptons per cell in RA2's coordinate system.
pub const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

const HALF_CELL_LEPTONS: i32 = LEPTONS_PER_CELL / 2;
const BOTTOM_LEVEL_OFFSET: i32 = 4;
const DETAIL_LOW_RGB_MASK: i32 = !127;
const DETAIL_MEDIUM_RGB_MASK: i32 = !63;
const DETAIL_HIGH_RGB_MASK: i32 = !31;

/// Default white tint (no lighting effect).
pub const DEFAULT_TINT: [f32; 3] = [1.0, 1.0, 1.0];

/// Global lighting parameters from the map's [Lighting] INI section.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LightingConfig {
    /// Base brightness level (default 1.0).
    pub ambient: f32,
    /// Red channel multiplier (default 1.0).
    pub red: f32,
    /// Green channel multiplier (default 1.0).
    pub green: f32,
    /// Blue channel multiplier (default 1.0).
    pub blue: f32,
    /// Ground-level darkening subtracted from ambient. Default 0.05 (native reset 50).
    pub ground: f32,
    /// Height-based ambient boost per elevation level. Default 0.008 (native reset 8).
    pub level: f32,
    /// Lightning Storm ambient target (default 0.87).
    pub ion_ambient: f32,
    /// Lightning Storm global red profile (default 0.30).
    pub ion_red: f32,
    /// Lightning Storm global green profile (default 0.40).
    pub ion_green: f32,
    /// Lightning Storm global blue profile (default 0.75).
    pub ion_blue: f32,
    /// Lightning Storm ground subtraction (default 0.0).
    pub ion_ground: f32,
    /// Lightning Storm height contribution (default 0.0).
    pub ion_level: f32,
}

impl Default for LightingConfig {
    fn default() -> Self {
        Self {
            ambient: 1.0,
            red: 1.0,
            green: 1.0,
            blue: 1.0,
            ground: 0.05,
            level: 0.008,
            ion_ambient: 0.87,
            ion_red: 0.30,
            ion_green: 0.40,
            ion_blue: 0.75,
            ion_ground: 0.0,
            ion_level: 0.0,
        }
    }
}

/// Scenario-owned integer lighting profile as stored after map INI parsing.
/// Ambient/RGB use the native 100 scale; Ground/Level use the native 1000 scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LightingProfileUnits {
    pub ambient_percent: i32,
    pub red_percent: i32,
    pub green_percent: i32,
    pub blue_percent: i32,
    pub ground_units: i32,
    pub level_units: i32,
}

/// A full cell relight's scenario inputs (`CellClass::ProcessColourComponents
/// @ 0x00484180`): the profile, and the Level its top scalar multiplies by the
/// cell's height. That Level is the profile's own except in the Psychic
/// Dominator arm, whose top reads NukeLevel (`+0x3574`, `0x004844DB`) while
/// its bottom reads `DominatorLevel=` (`+0x3590`, `0x00484503`). The retained
/// refresh (`0x00484680`) reads the profile's Level for both. Executed:
/// `tools/superweapon_oracle.py` `relight`, replayed through the match's
/// lighting by `match_lighting_relight_profiles_match_native`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CellRelightProfile {
    pub units: LightingProfileUnits,
    pub top_level_units: i32,
}

impl From<LightingProfileUnits> for CellRelightProfile {
    fn from(units: LightingProfileUnits) -> Self {
        Self {
            units,
            top_level_units: units.level_units,
        }
    }
}

/// Ordinary, Lightning/Ion and Psychic Dominator profiles parsed from one map
/// `[Lighting]` section.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ParsedLightingProfiles {
    pub normal: LightingProfileUnits,
    pub ion: LightingProfileUnits,
    /// `Dominator*=` (`ScenarioClass+0x357C..+0x3590`).
    pub dominator: LightingProfileUnits,
    /// `DominatorAmbientChangeRate=` (`+0x3594`): the ambient fade's interval
    /// in frames while the Dominator is active, on the 1000 scale.
    pub dominator_change_rate: i32,
    /// `NukeAmbientChangeRate=` (`+0x3578`): the interval while the nuke
    /// flash runs, in whole frames.
    pub nuke_change_rate: i32,
}

/// Integer RGB identity used by the light profile cache.
pub type LightRgbKey = [i32; 3];

/// Stable id for a cached light profile.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct LightProfileId(pub usize);

/// Cached RGB profile shared by cells with the same channel multipliers.
#[derive(Debug, Clone, PartialEq)]
pub struct LightProfile {
    pub id: LightProfileId,
    /// Constructor RGB, retained to identify the Convert's row count.
    /// The lookup index follows mutable normal_rgb_key instead (544EF8).
    pub rgb_key: LightRgbKey,
    /// LightConvert+198..1A0. Native556179 changes this normal-cache RGB;
    /// returning from an alternate palette restores it. New profiles start
    /// from their own lookup input, not a prior global operation.
    normal_rgb_key: LightRgbKey,
    alternate_rgb_key: LightRgbKey,
    use_alternate: bool,
}

/// LightConvert-style profile identity cache for render-facing cell light.
#[derive(Debug, Clone)]
pub struct LightProfileCache {
    profiles: Vec<LightProfile>,
    by_key: HashMap<LightRgbKey, LightProfileId>,
    /// Current555DA0 constructor inputs, independent of the palette mode of
    /// an already cached Convert. A normal retint during a storm leaves new
    /// Converts on the storm branch while existing ones switch to normal.
    constructor_alternate_rgb: Option<LightRgbKey>,
}

impl LightProfileCache {
    pub fn new() -> Self {
        let mut cache = Self {
            profiles: Vec::new(),
            by_key: HashMap::new(),
            constructor_alternate_rgb: None,
        };
        cache.profile_id_for_rgb(DEFAULT_TINT);
        cache
    }

    pub fn default_profile_id(&self) -> LightProfileId {
        LightProfileId(0)
    }

    pub fn profile_id_for_rgb(&mut self, rgb: [f32; 3]) -> LightProfileId {
        let key = rgb_to_key(rgb);
        self.profile_id_for_key(key)
    }

    pub fn profile_id_for_key(&mut self, key: LightRgbKey) -> LightProfileId {
        if let Some(id) = self.by_key.get(&key).copied() {
            return id;
        }
        let id = LightProfileId(self.profiles.len());
        self.profiles.push(LightProfile {
            id,
            rgb_key: key,
            normal_rgb_key: key.map(|v| v.clamp(0, 2000)),
            alternate_rgb_key: self
                .constructor_alternate_rgb
                .unwrap_or(key)
                .map(|v| v.clamp(0, 2000)),
            use_alternate: self.constructor_alternate_rgb.is_some(),
        });
        self.by_key.insert(key, id);
        id
    }

    pub fn get(&self, id: LightProfileId) -> Option<&LightProfile> {
        self.profiles.get(id.0)
    }

    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.profiles.len()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.profiles.is_empty()
    }
}

impl Default for LightProfileCache {
    fn default() -> Self {
        Self::new()
    }
}

impl LightProfile {
    fn neutral_scheme() -> Self {
        Self {
            id: LightProfileId(0),
            rgb_key: [1000; 3],
            normal_rgb_key: [1000; 3],
            alternate_rgb_key: [1000; 3],
            use_alternate: false,
        }
    }

    fn palette_rgb(&self) -> LightRgbKey {
        if self.use_alternate {
            self.alternate_rgb_key
        } else {
            self.normal_rgb_key
        }
    }
}

/// Per-cell light state backed by a cached RGB profile.
#[derive(Debug, Clone, PartialEq)]
pub struct CellLight {
    pub profile_id: LightProfileId,
    /// Quantized normalized RGB key used for the profile/cache bridge.
    pub rgb_key: LightRgbKey,
    /// Raw RGB accumulators before normalization.
    pub raw_rgb: LightRgbKey,
    /// 16.16 scale computed by the verified RGB normalization helper.
    pub scale16: i32,
    /// Raw additive source intensity before RGB normalization.
    pub raw_additive_intensity: i32,
    /// Source intensity published to Cell+0x108, independent of the scalar
    /// normalized into Cell+0x10C (004845CB -> 005558E0).
    pub additive_intensity: i32,
    /// Raw top/common scalar before final clamp.
    pub raw_top_scalar: i32,
    /// Raw bottom scalar before `scale16` multiplication and final clamp.
    pub raw_bottom_scalar: i32,
    pub top_scalar: i32,
    pub common_scalar: i32,
    pub bottom_scalar: i32,
}

impl CellLight {
    /// Cell484680 (active-retail gamemd): ambient/profile refresh retains
    /// Cell104 normalization and Cell108 source intensity. Unlike full483E30
    /// sampling, it scales the signed-word top BEFORE the final 0..2000 clamp.
    /// See tools/spatial_oracle/light_retained_scalar.py and its native records.
    pub fn refresh_retained_scalars(&mut self, profile: LightingProfileUnits, level: u8) {
        let ambient = (profile.ambient_percent.wrapping_mul(1000) / 100) as i16;
        let base = ambient.wrapping_add(self.additive_intensity as i16);
        let level_units = profile.level_units as i16;
        let ground = profile.ground_units as i16;
        let height = i16::from(level as i8);
        let top = base.wrapping_add(level_units.wrapping_mul(height).wrapping_sub(ground));
        let bottom = base.wrapping_add(
            level_units
                .wrapping_mul(height.wrapping_add(4))
                .wrapping_sub(ground),
        );
        let scaled = |value: i16| {
            // Native IMUL retains low32, then takes the signed high word.
            (i32::from(value).wrapping_mul(self.scale16) >> 16) as i16
        };
        self.raw_top_scalar = i32::from(top);
        self.raw_bottom_scalar = i32::from(bottom);
        self.top_scalar = i32::from(top).clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
        self.common_scalar = i32::from(scaled(top)).clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
        self.bottom_scalar = i32::from(scaled(bottom)).clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
    }

    pub fn new(
        profile_id: LightProfileId,
        rgb_key: LightRgbKey,
        raw_rgb: LightRgbKey,
        scale16: i32,
        raw_additive_intensity: i32,
        additive_intensity: i32,
        raw_top_scalar: i32,
        raw_bottom_scalar: i32,
        top_scalar: i32,
        common_scalar: i32,
        bottom_scalar: i32,
    ) -> Self {
        Self {
            profile_id,
            rgb_key,
            raw_rgb,
            scale16,
            raw_additive_intensity,
            additive_intensity,
            raw_top_scalar,
            raw_bottom_scalar,
            top_scalar,
            common_scalar,
            bottom_scalar,
        }
    }

    /// Point-light-free base top intensity (`Ambient + height*Level - Ground`),
    /// matching the cell scalar before additive point-light contributions.
    pub fn base_top_no_lights(&self) -> i32 {
        self.raw_top_scalar.wrapping_sub(self.additive_intensity)
    }

    /// Point-light-free base bottom intensity (`Ambient + (height+4)*Level - Ground`),
    /// used by elevated bridge decks before additive point-light contributions.
    pub fn base_bottom_no_lights(&self) -> i32 {
        self.raw_bottom_scalar.wrapping_sub(self.additive_intensity)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn compatibility(
        profile_id: LightProfileId,
        rgb_key: LightRgbKey,
        common_scalar: i32,
    ) -> Self {
        let scalar = common_scalar.clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX);
        Self::new(
            profile_id,
            rgb_key,
            rgb_key,
            LIGHT_SCALE16_IDENTITY,
            0,
            0,
            common_scalar,
            common_scalar,
            scalar,
            scalar,
            scalar,
        )
    }
}

/// Coordinates of578350/578290's actual Cell-lighting traversal. Keep the
/// shared native cursor in its core owner; app drawing needs only coordinates.
pub fn native_lighting_cells(
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
    size_width: i32,
) -> impl Iterator<Item = (u16, u16)> {
    terrain.native_cell_positions(size_width)
}

/// Before point lights are applied, only elevation varies across the map.
/// A picture shares those exact samples and stores later lighting writes
/// (lamps, radiation and scenario overrides) in the ordinary cell map.
#[derive(Debug, Clone)]
struct PictureLights {
    width: usize,
    levels: Vec<u16>,
    samples: Vec<Option<CellLight>>,
}

impl PictureLights {
    fn get(&self, (x, y): (u16, u16)) -> Option<&CellLight> {
        if usize::from(x) >= self.width {
            return None;
        }
        let level = *self
            .levels
            .get(usize::from(y) * self.width + usize::from(x))?;
        self.samples.get(usize::from(level))?.as_ref()
    }
}

/// Map-level cell lighting container with compatibility tint accessors.
#[derive(Debug, Clone)]
pub struct CellLightGrid {
    /// Every visible tile and object looks its cell up here each draw, so it
    /// takes the lookup hasher. The walks over it treat each cell on its own
    /// or sort first, so its order reaches no result.
    cells: LookupMap<(u16, u16), CellLight>,
    picture: Option<Box<PictureLights>>,
    profiles: LightProfileCache,
    detail_level: u32,
    /// ColorScheme Converts survive545000's separate Cell-Convert cache
    /// destruction. Their mutable normal/alternate colours stay independent.
    scheme_profile: LightProfile,
    /// Detached user-load staging also carries the process ColorScheme normal
    /// cache. It is deliberately absent from the saved file's value history.
    restore_history: Option<LightRgbKey>,
    /// Whether a global normal-RGB retint (`retint_normal_rgb`) has replaced
    /// existing cell palettes with a uniform override colour.
    normal_retinted: bool,
}

/// Native Cell+104/+108/+10A values in VERA's saved local view.
/// This is value authority, independent of palette pointers or renderer state.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SavedCellLighting {
    /// Allocation coordinate, retained104 normalization, signed108 additive,
    /// and10A top. Post-load refresh replaces top only for iterator members.
    pub cells: Vec<((u16, u16), i32, i32, i32)>,
}

impl CellLightGrid {
    pub fn new() -> Self {
        Self {
            cells: LookupMap::default(),
            profiles: LightProfileCache::new(),
            picture: None,
            detail_level: 2,
            scheme_profile: LightProfile::neutral_scheme(),
            restore_history: None,
            normal_retinted: false,
        }
    }

    #[cfg(test)]
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            cells: LookupMap::with_capacity_and_hasher(capacity, Default::default()),
            profiles: LightProfileCache::new(),
            picture: None,
            detail_level: 2,
            scheme_profile: LightProfile::neutral_scheme(),
            restore_history: None,
            normal_retinted: false,
        }
    }

    fn with_detail_level(detail_level: u32) -> Self {
        Self {
            cells: LookupMap::default(),
            profiles: LightProfileCache::new(),
            picture: None,
            detail_level: detail_level.min(2),
            scheme_profile: LightProfile::neutral_scheme(),
            restore_history: None,
            normal_retinted: false,
        }
    }

    /// The same first-encounter order as the mutable grid, including the
    /// order in which palette profiles receive their ids.
    pub fn for_picture(
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        profile: CellRelightProfile,
        detail_level: u32,
    ) -> Self {
        if !terrain.is_picture() {
            return build_cell_light_grid_from_heights_and_units_with_detail(
                terrain.heights(),
                profile,
                detail_level,
            );
        }
        let mut grid = Self::with_detail_level(detail_level);
        let width = usize::from(terrain.width());
        let mut picture = PictureLights {
            width,
            levels: vec![u16::MAX; width * usize::from(terrain.height())],
            samples: vec![None; 256],
        };
        for (cell @ (x, y), z) in terrain.heights() {
            let index = usize::from(y) * width + usize::from(x);
            if cell != (0, 0)
                && usize::from(x) < width
                && let Some(level) = picture.levels.get_mut(index)
                && let Some(sample) = picture.samples.get_mut(usize::from(z))
            {
                *level = u16::from(z);
                sample.get_or_insert_with(|| {
                    sample_cell_light(cell, z, profile, &[])
                        .finalize(&mut grid.profiles, grid.detail_level)
                });
            } else {
                // Keep the neutral origin and any cell outside the dense
                // rectangle as individual samples in encounter order.
                let sample = sample_cell_light(cell, z, profile, &[]);
                let light = sample.finalize(&mut grid.profiles, grid.detail_level);
                grid.insert_light(cell, light);
            }
        }
        grid.picture = Some(Box::new(picture));
        grid
    }

    fn light_mut(&mut self, cell: (u16, u16)) -> Option<&mut CellLight> {
        if let Some(base) = self.picture.as_ref().and_then(|p| p.get(cell)) {
            return Some(self.cells.entry(cell).or_insert_with(|| base.clone()));
        }
        self.cells.get_mut(&cell)
    }

    pub fn saved_local_lighting(&self) -> SavedCellLighting {
        let mut cells: Vec<_> = self
            .cells()
            .map(|(cell, light)| {
                (
                    cell,
                    light.scale16,
                    i32::from(light.additive_intensity as i16),
                    light.top_scalar,
                )
            })
            .collect();
        cells.sort_by_key(|row| row.0);
        SavedCellLighting { cells }
    }

    /// The app validates allocation and scalars before staging this on its
    /// detached load candidate. Ordinary palette construction stays live.
    pub fn stage_saved_local_lighting(
        &mut self,
        saved: &SavedCellLighting,
        process_normal_rgb: LightRgbKey,
    ) {
        self.apply_saved_local_lighting(saved);
        self.restore_history = Some(process_normal_rgb);
    }

    pub fn take_saved_local_lighting(&mut self) -> Option<(SavedCellLighting, LightRgbKey)> {
        self.restore_history
            .take()
            .map(|normal| (self.saved_local_lighting(), normal))
    }

    /// RESIDUAL: `CellClass::Load` clears the cell's Convert (`0x00483A1E`),
    /// so native's first draw of each cell reruns the full
    /// `InitLightConvert @ 0x00483E30` from the loaded sources, replacing these
    /// saved values; a cell not yet drawn keeps them. VERA keeps them for every
    /// cell. They differ only where a retained refresh (`0x00484680`) left a
    /// cell apart from a full relight, and only after loading a save.
    pub fn apply_saved_local_lighting(&mut self, saved: &SavedCellLighting) {
        for &(cell, scale16, additive, top) in &saved.cells {
            if let Some(light) = self.light_mut(cell) {
                light.scale16 = scale16;
                light.additive_intensity = additive;
                light.raw_additive_intensity = additive;
                light.top_scalar = top;
            }
        }
    }

    pub fn profiles(&self) -> &LightProfileCache {
        &self.profiles
    }

    /// LightConvert556090 retains normal RGB/row identity while selecting
    /// Ion alternate table RGB; neither normalization nor Cell104 changes.
    pub fn set_alternate_rgb(&mut self, rgb: Option<LightRgbKey>) {
        for profile in self
            .profiles
            .profiles
            .iter_mut()
            .chain(std::iter::once(&mut self.scheme_profile))
        {
            if let Some(rgb) = rgb {
                profile.alternate_rgb_key = rgb.map(|v| v.clamp(0, 2000));
            }
            profile.use_alternate = rgb.is_some();
        }
    }

    /// Constructor context changes only future cache entries; it never
    /// rewrites an existing Convert's retained colors or selected mode.
    pub fn set_constructor_alternate_rgb(&mut self, rgb: Option<LightRgbKey>) {
        self.profiles.constructor_alternate_rgb = rgb.map(|rgb| rgb.map(|v| v.clamp(0, 2000)));
    }

    pub fn constructor_alternate_rgb(&self) -> Option<LightRgbKey> {
        self.profiles.constructor_alternate_rgb
    }

    /// RecalcLighting flag0 with explicit RGB changes every existing normal
    /// Convert cache (5560C5..556111 clamps,556179..55618B stores), and
    /// selects normal mode. Preserve row counts and Cell104. Lookup544EF8
    /// compares the mutable normal cache, so rebuild that derived index.
    pub fn retint_normal_rgb(&mut self, rgb: LightRgbKey) {
        let rgb = rgb.map(|v| v.clamp(0, 2000));
        for profile in self
            .profiles
            .profiles
            .iter_mut()
            .chain(std::iter::once(&mut self.scheme_profile))
        {
            profile.normal_rgb_key = rgb;
            profile.use_alternate = false;
        }
        self.normal_retinted = true;
        self.profiles.by_key.clear();
        //544E94 special-cases neutral RGB to the first Convert regardless
        // of its current tint. The remaining search starts at index1.
        self.profiles.by_key.insert([1000; 3], LightProfileId(0));
        for profile in self.profiles.profiles.iter().skip(1) {
            self.profiles
                .by_key
                .entry(profile.normal_rgb_key)
                .or_insert(profile.id);
        }
    }

    /// A cell retains its Convert pointer across a global retint, even when
    /// a later lookup of the same sampling RGB creates a different Convert.
    pub fn palette_rgb(&self, id: LightProfileId) -> LightRgbKey {
        self.profiles
            .get(id)
            .map_or([1000; 3], LightProfile::palette_rgb)
    }

    pub fn color_scheme_rgb(&self) -> LightRgbKey {
        self.scheme_profile.palette_rgb()
    }

    pub fn color_scheme_normal_rgb(&self) -> LightRgbKey {
        self.scheme_profile.normal_rgb_key
    }

    /// Whether a global alternate palette (Ion Storm / Dominator / Nuke) or
    /// global normal retint currently overrides per-cell point-light hues.
    pub fn smooth_override_active(&self) -> bool {
        self.scheme_profile.use_alternate || self.normal_retinted
    }

    /// Same-theater LoadContent leaves this process cache alive. Post-load
    /// 685120 ->53AB50 ->53C280 selects its mode separately; no saved mode
    /// bit or loaded Scenario normal-RGB field overwrites this cache.
    pub fn restore_color_scheme_normal_rgb(&mut self, rgb: LightRgbKey) {
        self.scheme_profile.normal_rgb_key = rgb;
    }

    /// Display4AE450 ->545000 resets only ISO Cell Converts, then null-
    /// Convert483E30 synchronously rebuilds iterated cells. Existing house
    /// schemes and Anim+FC survive; new Cell Converts use555DA0's current
    /// constructor profile rather than a prior global normal-cache retint.
    pub fn reset_cell_converts(&mut self, constructor_rgb: Option<LightRgbKey>) {
        self.normal_retinted = false;
        self.profiles = LightProfileCache::new();
        self.set_constructor_alternate_rgb(constructor_rgb);
        if let Some(rgb) = self.profiles.constructor_alternate_rgb {
            self.profiles.profiles[0].alternate_rgb_key = rgb;
            self.profiles.profiles[0].use_alternate = true;
        }
        if let Some(base) = self.picture.as_mut() {
            for light in base.samples.iter_mut().flatten() {
                light.profile_id = LightProfileId(0);
            }
        }
        for light in self.cells.values_mut() {
            light.profile_id = LightProfileId(0);
        }
    }

    pub fn palette_rows(&self, id: LightProfileId) -> u32 {
        self.profiles.get(id).map_or(53, |profile| {
            if profile.rgb_key.iter().sum::<i32>() < 2000 {
                27
            } else {
                53
            }
        })
    }

    pub fn refresh_retained_scalars<I>(&mut self, heights: I, profile: LightingProfileUnits)
    where
        I: IntoIterator<Item = ((u16, u16), u8)>,
    {
        for (cell, height) in heights {
            if let Some(light) = self.light_mut(cell) {
                light.refresh_retained_scalars(profile, height);
            }
        }
    }

    pub fn insert_light(&mut self, cell: (u16, u16), light: CellLight) {
        self.cells.insert(cell, light);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn insert_profiled_light(&mut self, cell: (u16, u16), rgb: [f32; 3], common_scalar: f32) {
        let profile_id = self.profiles.profile_id_for_rgb(rgb);
        let rgb_key = rgb_to_key(rgb);
        self.insert_light(
            cell,
            CellLight::compatibility(profile_id, rgb_key, light_float_to_units(common_scalar)),
        );
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_compat_tint(&mut self, cell: (u16, u16), tint: [f32; 3]) {
        self.insert_profiled_light(cell, tint, 1.0);
    }

    pub fn cells(&self) -> impl Iterator<Item = ((u16, u16), &CellLight)> {
        let base = self.picture.iter().flat_map(move |p| {
            p.levels.iter().enumerate().filter_map(move |(i, &level)| {
                let light = p.samples.get(usize::from(level))?.as_ref()?;
                let cell = ((i % p.width) as u16, (i / p.width) as u16);
                (!self.cells.contains_key(&cell)).then_some((cell, light))
            })
        });
        self.cells
            .iter()
            .map(|(cell, light)| (*cell, light))
            .chain(base)
    }

    pub fn cell_light_at(&self, cell: (u16, u16)) -> Option<&CellLight> {
        self.cells
            .get(&cell)
            .or_else(|| self.picture.as_ref()?.get(cell))
    }

    pub fn tint_at(&self, cell: (u16, u16)) -> Option<[f32; 3]> {
        let light = self.cell_light_at(cell)?;
        Some(self.tint_for_light(light))
    }

    /// Fetch the palette inputs and common tint together for a single draw.
    pub fn light_and_tint_at(&self, cell: (u16, u16)) -> (Option<&CellLight>, [f32; 3]) {
        let light = self.cell_light_at(cell);
        let tint = light.map_or(DEFAULT_TINT, |light| self.tint_for_light(light));
        (light, tint)
    }

    pub fn tint_or_default(&self, cell: (u16, u16)) -> [f32; 3] {
        self.light_and_tint_at(cell).1
    }

    pub fn techno_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_or_default(cell)
    }

    /// A unit's, infantry's or aircraft's body draw signed-adds its class's
    /// extra light to the cell's top scalar (UnitClass `0x0073CEC0`,
    /// InfantryClass `0x00518F90`, AircraftClass `0x004144B0`); the caller
    /// passes it (`app::presentation::lighting::body_extra_light`).
    pub fn body_tint_at(&self, cell: (u16, u16), extra_light: i32) -> [f32; 3] {
        self.tint_for_top_scalar_with_extra_or_default(cell, extra_light)
    }

    pub fn building_body_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.techno_tint_at(cell)
    }

    pub fn overlay_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_or_default(cell)
    }

    pub fn terrain_object_tint_for_type(
        &self,
        cell: (u16, u16),
        spawns_tiberium: bool,
    ) -> [f32; 3] {
        if spawns_tiberium {
            self.tint_for_top_scalar_or_default(cell)
        } else {
            self.tint_or_default(cell)
        }
    }

    pub fn terrain_tile_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_or_default(cell)
    }

    /// Tint for an animation drawn on `cell`.
    ///
    /// gamemd's animation draw starts the shape's brightness argument at full
    /// (`LIGHT_UNIT`) and, in each of that function's branches, only replaces it
    /// with a scalar read off the animation's cell when the type's
    /// `UseNormalLight=` is clear. A set flag therefore skips the cell entirely,
    /// which is why explosions and fires keep their own brightness on a darkened
    /// or colour-shifted map. `None` means no animation art record was found for
    /// the draw, which leaves the flag at its INI default of false.
    ///
    /// RESIDUAL: animations draw through native palette lighting
    /// (`presentation::lighting::anim_palette_light`), which picks the Convert
    /// apart from this scalar. Only the compatibility draws read this tint:
    /// remapped anims without an instance scheme. It folds the cell's hue into
    /// the brightness, so on a map whose `[Lighting]` RGB is not neutral, or
    /// beside a coloured lamp, those anims are hue-shifted where gamemd only
    /// dims them.
    pub fn anim_tint_at(&self, cell: (u16, u16), art: Option<&AnimTypeRuntimeConfig>) -> [f32; 3] {
        if art.is_some_and(|config| config.use_normal_light) {
            return DEFAULT_TINT;
        }
        self.tint_or_default(cell)
    }

    pub fn bridge_body_tint_at(&self, cell: (u16, u16)) -> [f32; 3] {
        self.tint_or_default(cell)
    }

    fn tint_for_light(&self, light: &CellLight) -> [f32; 3] {
        self.tint_for_light_scalar(light, light.common_scalar)
    }

    fn tint_for_top_scalar_or_default(&self, cell: (u16, u16)) -> [f32; 3] {
        let Some(light) = self.cell_light_at(cell) else {
            return DEFAULT_TINT;
        };
        self.tint_for_light_scalar(light, light.top_scalar)
    }

    fn tint_for_top_scalar_with_extra_or_default(
        &self,
        cell: (u16, u16),
        extra_light: i32,
    ) -> [f32; 3] {
        let Some(light) = self.cell_light_at(cell) else {
            return self.tint_for_profile_scalar(
                self.profiles.default_profile_id(),
                extra_light_scalar(LIGHT_UNIT, extra_light),
            );
        };
        self.tint_for_light_scalar(light, extra_light_scalar(light.top_scalar, extra_light))
    }

    fn tint_for_light_scalar(&self, light: &CellLight, scalar: i32) -> [f32; 3] {
        self.tint_for_profile_scalar(light.profile_id, scalar)
    }

    fn tint_for_profile_scalar(&self, profile_id: LightProfileId, scalar: i32) -> [f32; 3] {
        let profile = self
            .profiles
            .get(profile_id)
            .or_else(|| self.profiles.get(self.profiles.default_profile_id()))
            .expect("default light profile is always present");
        let scalar = scalar as f32 / LIGHT_UNIT as f32;
        key_to_rgb(profile.palette_rgb()).map(|channel| channel * scalar)
    }
}

fn extra_light_scalar(top_scalar: i32, extra_light: i32) -> i32 {
    top_scalar.wrapping_add(extra_light)
}

impl Default for CellLightGrid {
    fn default() -> Self {
        Self::new()
    }
}

fn rgb_to_key(rgb: [f32; 3]) -> LightRgbKey {
    [
        (rgb[0] * LIGHT_UNIT as f32).round() as i32,
        (rgb[1] * LIGHT_UNIT as f32).round() as i32,
        (rgb[2] * LIGHT_UNIT as f32).round() as i32,
    ]
}

fn key_to_rgb(key: LightRgbKey) -> [f32; 3] {
    [
        key[0] as f32 / LIGHT_UNIT as f32,
        key[1] as f32 / LIGHT_UNIT as f32,
        key[2] as f32 / LIGHT_UNIT as f32,
    ]
}

/// Combined `[Lighting]` output derived from a single INI pass: both the
/// presentation [`LightingConfig`] (`f32`) and the scenario-unit
/// [`ParsedLightingProfiles`] (`i32`).
#[derive(Debug, Clone, Default)]
pub struct ParsedMapLighting {
    pub config: LightingConfig,
    pub profiles: ParsedLightingProfiles,
}

#[derive(Clone, Copy)]
struct LightingKeySet {
    ambient: &'static str,
    red: &'static str,
    green: &'static str,
    blue: &'static str,
    ground: &'static str,
    level: &'static str,
}

#[derive(Clone, Copy)]
struct RawLightingProfile {
    ambient: f64,
    red: f64,
    green: f64,
    blue: f64,
    ground: f64,
    level: f64,
}

const NORMAL_LIGHTING_KEYS: LightingKeySet = LightingKeySet {
    ambient: "Ambient",
    red: "Red",
    green: "Green",
    blue: "Blue",
    ground: "Ground",
    level: "Level",
};

const NORMAL_LIGHTING_DEFAULTS: RawLightingProfile = RawLightingProfile {
    ambient: 1.0,
    red: 1.0,
    green: 1.0,
    blue: 1.0,
    ground: 0.05,
    level: 0.008,
};

const ION_LIGHTING_KEYS: LightingKeySet = LightingKeySet {
    ambient: "IonAmbient",
    red: "IonRed",
    green: "IonGreen",
    blue: "IonBlue",
    ground: "IonGround",
    level: "IonLevel",
};

const ION_LIGHTING_DEFAULTS: RawLightingProfile = RawLightingProfile {
    ambient: 0.87,
    red: 0.30,
    green: 0.40,
    blue: 0.75,
    ground: 0.0,
    level: 0.0,
};

const DOMINATOR_LIGHTING_KEYS: LightingKeySet = LightingKeySet {
    ambient: "DominatorAmbient",
    red: "DominatorRed",
    green: "DominatorGreen",
    blue: "DominatorBlue",
    ground: "DominatorGround",
    level: "DominatorLevel",
};

const DOMINATOR_LIGHTING_DEFAULTS: RawLightingProfile = RawLightingProfile {
    ambient: 1.5,
    red: 0.85,
    green: 0.2,
    blue: 0.3,
    ground: 0.0,
    level: 0.0,
};

impl RawLightingProfile {
    fn read(
        section: &crate::rules::ini_parser::IniSection,
        keys: LightingKeySet,
        defaults: Self,
    ) -> Self {
        Self {
            ambient: section.read_double(keys.ambient, defaults.ambient),
            red: section.read_double(keys.red, defaults.red),
            green: section.read_double(keys.green, defaults.green),
            blue: section.read_double(keys.blue, defaults.blue),
            ground: section.read_double(keys.ground, defaults.ground),
            level: section.read_double(keys.level, defaults.level),
        }
    }

    /// 006838F7/00683901 reset internal Ground/Level to 50/8. Missing keys
    /// retain those values; map-authored .20/.032 instead parse to 200/32.
    fn to_scenario_units(self) -> LightingProfileUnits {
        LightingProfileUnits {
            ambient_percent: quantize_scenario_light(self.ambient, 100),
            red_percent: quantize_scenario_light(self.red, 100),
            green_percent: quantize_scenario_light(self.green, 100),
            blue_percent: quantize_scenario_light(self.blue, 100),
            ground_units: quantize_scenario_light(self.ground, GROUND_LEVEL_UNIT_SCALE),
            level_units: quantize_scenario_light(self.level, GROUND_LEVEL_UNIT_SCALE),
        }
    }
}

fn lighting_config_from_raw(
    normal: RawLightingProfile,
    ion: RawLightingProfile,
) -> LightingConfig {
    LightingConfig {
        ambient: normal.ambient as f32,
        red: normal.red as f32,
        green: normal.green as f32,
        blue: normal.blue as f32,
        ground: normal.ground as f32,
        level: normal.level as f32,
        ion_ambient: ion.ambient as f32,
        ion_red: ion.red as f32,
        ion_green: ion.green as f32,
        ion_blue: ion.blue as f32,
        ion_ground: ion.ground as f32,
        ion_level: ion.level as f32,
    }
}

/// Parse `[Lighting]` once into both the presentation [`LightingConfig`] and
/// the scenario-unit [`ParsedLightingProfiles`].
pub fn parse_map_lighting(ini: &IniFile) -> ParsedMapLighting {
    let Some(section) = ini.section("Lighting") else {
        return ParsedMapLighting::default();
    };
    let normal = RawLightingProfile::read(section, NORMAL_LIGHTING_KEYS, NORMAL_LIGHTING_DEFAULTS);
    let ion = RawLightingProfile::read(section, ION_LIGHTING_KEYS, ION_LIGHTING_DEFAULTS);
    // `ScenarioClass::Read_INI_Basic @ 0x00689E90` (`0x0068AAFD..
    // 0x0068AC9A`): each default is the Set_Defaults value (`0x00683915..
    // 0x006839B7`) times 0.01 (double) or 0.001f, and each read
    // converts like the Ion keys.
    let dominator =
        RawLightingProfile::read(section, DOMINATOR_LIGHTING_KEYS, DOMINATOR_LIGHTING_DEFAULTS);
    let dominator_change_rate = quantize_scenario_light(
        section.read_double(
            "DominatorAmbientChangeRate",
            f64::from(DOMINATOR_CHANGE_RATE_DEFAULT as f32 * 0.001_f32),
        ),
        GROUND_LEVEL_UNIT_SCALE,
    );
    // `0x0068AAD5..0x0068AAFD`, before the Dominator keys: the stored
    // Set_Defaults value is the default, and the answer goes straight to
    // `Math::ftol` (no scale or bias).
    let nuke_change_rate = crate::util::native_x87::MaskedX87Chop53::ftol_i32_low_masked(
        crate::util::native_x87::MaskedX87Chop53::load_f64(
            crate::util::native_x87::NativeF64Bits::from_bits(
                section
                    .read_double("NukeAmbientChangeRate", f64::from(NUKE_CHANGE_RATE_DEFAULT))
                    .to_bits(),
            ),
        ),
    );
    ParsedMapLighting {
        config: lighting_config_from_raw(normal, ion),
        profiles: ParsedLightingProfiles {
            normal: normal.to_scenario_units(),
            ion: ion.to_scenario_units(),
            dominator: dominator.to_scenario_units(),
            dominator_change_rate,
            nuke_change_rate,
        },
    }
}

/// Parse [Lighting] section from a map INI file.
pub fn parse_lighting(ini: &IniFile) -> LightingConfig {
    let Some(section) = ini.section("Lighting") else {
        return LightingConfig::default();
    };
    let normal = RawLightingProfile::read(section, NORMAL_LIGHTING_KEYS, NORMAL_LIGHTING_DEFAULTS);
    let ion = RawLightingProfile::read(section, ION_LIGHTING_KEYS, ION_LIGHTING_DEFAULTS);
    lighting_config_from_raw(normal, ion)
}

/// Parse the fixed integer ScenarioClass lighting fields without a second
/// floating-point narrowing step. `ReadDouble` already models the native
/// single-precision scan widened to double; each consumer then applies its
/// own scale, +0.01 bias, and truncate-toward-zero conversion.
pub fn parse_lighting_profiles(ini: &IniFile) -> ParsedLightingProfiles {
    parse_map_lighting(ini).profiles
}

/// `DominatorAmbientChangeRate=`'s Set_Defaults value (`0x00683941`).
const DOMINATOR_CHANGE_RATE_DEFAULT: i32 = 1;

/// `NukeAmbientChangeRate=`'s Set_Defaults value (`0x0068393B`).
pub const NUKE_CHANGE_RATE_DEFAULT: i32 = 1;

impl Default for ParsedLightingProfiles {
    fn default() -> Self {
        Self {
            normal: LightingProfileUnits {
                ambient_percent: 100,
                red_percent: 100,
                green_percent: 100,
                blue_percent: 100,
                ground_units: 50,
                level_units: 8,
            },
            ion: LightingProfileUnits {
                ambient_percent: 87,
                red_percent: 30,
                green_percent: 40,
                blue_percent: 75,
                ground_units: 0,
                level_units: 0,
            },
            dominator: LightingProfileUnits {
                ambient_percent: 150,
                red_percent: 85,
                green_percent: 20,
                blue_percent: 30,
                ground_units: 0,
                level_units: 0,
            },
            dominator_change_rate: DOMINATOR_CHANGE_RATE_DEFAULT,
            nuke_change_rate: NUKE_CHANGE_RATE_DEFAULT,
        }
    }
}

fn quantize_scenario_light(value: f64, scale: i32) -> i32 {
    (value * f64::from(scale) + 0.01) as i32
}

/// Build the profile-backed base cell light grid from known cell heights.
#[cfg(any(test, feature = "test-support"))]
pub fn build_cell_light_grid_from_heights<I>(heights: I, config: &LightingConfig) -> CellLightGrid
where
    I: IntoIterator<Item = ((u16, u16), u8)>,
{
    build_cell_light_grid_from_heights_and_units(heights, scenario_profile_units(config))
}

/// Build a cell-light grid from exact ScenarioClass integer fields.
#[cfg(any(test, feature = "test-support"))]
pub fn build_cell_light_grid_from_heights_and_units<I>(
    heights: I,
    profile: LightingProfileUnits,
) -> CellLightGrid
where
    I: IntoIterator<Item = ((u16, u16), u8)>,
{
    build_cell_light_grid_from_heights_and_units_with_detail(heights, profile.into(), 2)
}

/// Build a cell-light grid using the native Options detail-level RGB cache mask.
pub fn build_cell_light_grid_from_heights_and_units_with_detail<I>(
    heights: I,
    profile: CellRelightProfile,
    detail_level: u32,
) -> CellLightGrid
where
    I: IntoIterator<Item = ((u16, u16), u8)>,
{
    let mut grid = CellLightGrid::with_detail_level(detail_level);
    for (cell, z) in heights {
        let sample = sample_cell_light(cell, z, profile, &[]);
        let light = sample.finalize(&mut grid.profiles, grid.detail_level);
        grid.insert_light(cell, light);
    }
    grid
}

/// A `LightSourceClass`: a lit building's (`Building+0x614`) or a radiation
/// site's. Each contributes localized brightness to nearby cells using linear
/// distance falloff.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PointLight {
    /// Location X (`+0x38`) in leptons.
    pub center_x: i32,
    /// Location Y (`+0x3C`) in leptons.
    pub center_y: i32,
    /// Inclusive visibility radius in leptons.
    pub radius_leptons: i32,
    /// Brightness intensity in `1000 == 1.0` units. Can be negative.
    pub intensity: i32,
    /// RGB tint components in `1000 == 1.0` units.
    pub tint: [i32; 3],
    /// Whether the light source currently contributes.
    pub active: bool,
    /// Detail-level gate placeholder for ordinary light sources.
    pub detail: bool,
}

impl PointLight {
    /// LightSource554AA0, original gamemd.exe: the equal-intensity fast path
    /// compares the retained red to both incoming red and incoming blue.
    /// Green and the retained blue do not participate in this native gate.
    /// Return whether the native write branch ran; the caller owns area
    /// publication. That branch can run even for identical parameters.
    pub fn update_parameters(&mut self, intensity: i32, tint: [i32; 3]) -> bool {
        if self.intensity == intensity && self.tint[0] == tint[0] && self.tint[0] == tint[2] {
            return false;
        }
        self.intensity = intensity;
        self.tint = tint;
        true
    }
}

/// Renderer-local counterpart of the pending records consumed by YR
/// `LightSourceClass::UpdateLightConverts`. Sampling is deliberately separate
/// from replacing the visible grid: no partially gathered light area is shown.
#[derive(Debug, Clone)]
pub struct DeferredCellLightRefresh {
    cells: Vec<((u16, u16), u8)>,
    profile: CellRelightProfile,
    detail_level: u32,
    lights: Vec<PointLight>,
    samples: Vec<Option<CellLightSample>>,
    gathered: usize,
}

#[derive(Debug, Clone)]
struct CellLightSample {
    cell: (u16, u16),
    neutral: bool,
    raw_rgb: LightRgbKey,
    raw_additive_intensity: i32,
    raw_top_scalar: i32,
    raw_bottom_scalar: i32,
}

impl CellLightSample {
    fn finalize(self, profiles: &mut LightProfileCache, detail_level: u32) -> CellLight {
        if self.neutral {
            neutral_cell_light(profiles)
        } else {
            build_cell_light_from_raw(
                profiles,
                self.raw_rgb,
                self.raw_additive_intensity,
                self.raw_top_scalar,
                self.raw_bottom_scalar,
                detail_level,
            )
        }
    }
}

impl DeferredCellLightRefresh {
    #[cfg(test)]
    pub fn new<I>(heights: I, config: &LightingConfig, lights: Vec<PointLight>) -> Self
    where
        I: IntoIterator<Item = ((u16, u16), u8)>,
    {
        Self::new_with_profile(heights, normal_profile_units(config).into(), 2, lights)
    }

    pub fn new_with_profile<I>(
        heights: I,
        profile: CellRelightProfile,
        detail_level: u32,
        lights: Vec<PointLight>,
    ) -> Self
    where
        I: IntoIterator<Item = ((u16, u16), u8)>,
    {
        let cells: Vec<((u16, u16), u8)> = heights.into_iter().collect();
        Self {
            samples: vec![None; cells.len()],
            cells,
            profile,
            detail_level: detail_level.min(2),
            lights,
            gathered: 0,
        }
    }

    /// Gather up to `budget` records in reverse order. The currently displayed
    /// grid remains untouched until every record has a future sample.
    pub fn gather(&mut self, budget: usize) -> bool {
        let remaining = self.cells.len().saturating_sub(self.gathered);
        let count = budget.min(remaining);
        for _ in 0..count {
            let index = self.cells.len() - 1 - self.gathered;
            let (cell, height) = self.cells[index];
            self.samples[index] = Some(sample_cell_light(cell, height, self.profile, &self.lights));
            self.gathered += 1;
        }
        self.is_gathered()
    }

    pub fn gather_all(&mut self) {
        self.gather(self.cells.len());
    }

    pub fn is_gathered(&self) -> bool {
        self.gathered == self.cells.len()
    }

    /// Build the replacement forward only after all samples are gathered.
    /// Returning `None` before then enforces the native atomic-commit boundary.
    #[cfg(test)]
    pub fn commit(self) -> Option<CellLightGrid> {
        if !self.is_gathered() {
            return None;
        }
        let mut grid = CellLightGrid::with_detail_level(self.detail_level);
        for sample in self.samples.into_iter().flatten() {
            let cell = sample.cell;
            let light = sample.finalize(&mut grid.profiles, self.detail_level);
            grid.insert_light(cell, light);
        }
        Some(grid)
    }

    /// Commit a gathered source-area delta into the existing visible grid.
    /// Samples are applied forward, matching native pending-vector commit order.
    pub fn commit_into(self, grid: &mut CellLightGrid) -> bool {
        if !self.is_gathered() {
            return false;
        }
        grid.detail_level = self.detail_level;
        for sample in self.samples.into_iter().flatten() {
            let cell = sample.cell;
            let light = sample.finalize(&mut grid.profiles, self.detail_level);
            grid.insert_light(cell, light);
        }
        true
    }
}

/// Native `LightSourceClass::ApplyAreaLightConvert @ 0x00554AF0` area walk.
/// The inclusive square is outer-Y/inner-X and the final gate uses truncated
/// center-to-source XY distance `<= radius`.
pub fn point_light_area_cells(
    light: &PointLight,
    width: u16,
    height: u16,
    mut height_at: impl FnMut(u16, u16) -> Option<u8>,
) -> Vec<((u16, u16), u8)> {
    if light.radius_leptons <= 0 || width == 0 || height == 0 {
        return Vec::new();
    }
    let radius_cells = light.radius_leptons / LEPTONS_PER_CELL + 1;
    let source_rx = light.center_x.div_euclid(LEPTONS_PER_CELL);
    let source_ry = light.center_y.div_euclid(LEPTONS_PER_CELL);
    let mut cells = Vec::new();
    for ry in source_ry - radius_cells..=source_ry + radius_cells {
        for rx in source_rx - radius_cells..=source_rx + radius_cells {
            if rx < 0 || ry < 0 || rx >= i32::from(width) || ry >= i32::from(height) {
                continue;
            }
            let rx = rx as u16;
            let ry = ry as u16;
            let Some(cell_height) = height_at(rx, ry) else {
                continue;
            };
            let center_x = i32::from(rx) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
            let center_y = i32::from(ry) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
            let dx = i64::from(center_x - light.center_x);
            let dy = i64::from(center_y - light.center_y);
            if integer_sqrt(dx * dx + dy * dy) <= i64::from(light.radius_leptons) {
                cells.push(((rx, ry), cell_height));
            }
        }
    }
    cells
}

/// Build a point light from the retained BuildingType integer light fields.
/// Their Rules reader already converted them; LightSource554760 receives the
/// stored words directly from Building440D9A..440DE6/446703..446750, at the
/// building's GetCoords (`center`, vt+0x48 = `0x00447AC0`).
pub fn point_light_from_object(
    center: [i32; 2],
    visibility_leptons: i32,
    intensity: i32,
    tint: [i32; 3],
) -> Option<PointLight> {
    if intensity == 0 {
        return None;
    }
    let radius_leptons = visibility_leptons.max(0);
    if radius_leptons == 0 {
        return None;
    }
    Some(PointLight {
        center_x: center[0],
        center_y: center[1],
        radius_leptons,
        intensity,
        tint,
        active: true,
        detail: true,
    })
}

/// Build a radiation-glow point light at a cell center.
///
/// `intensity` and `tint` are already in `1000 == 1.0` units (the radiation
/// light math is done by the caller). Detail is forced on: radiation is never
/// culled by the detail level, unlike ordinary lamps.
pub fn radiation_point_light(
    rx: u16,
    ry: u16,
    radius_leptons: i32,
    intensity: i32,
    tint: [i32; 3],
) -> PointLight {
    PointLight {
        center_x: i32::from(rx) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
        center_y: i32::from(ry) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
        radius_leptons: radius_leptons.max(0),
        intensity,
        tint,
        active: true,
        detail: true,
    }
}

/// Accumulate point light contributions into an existing CellLightGrid.
///
/// Contributions are signed and summed before one final clamp per channel.
pub fn accumulate_point_lights(grid: &mut CellLightGrid, lights: &[PointLight]) {
    if lights.is_empty() {
        return;
    }
    let cells: Vec<((u16, u16), CellLight)> = grid
        .cells()
        .map(|(cell, light)| (cell, light.clone()))
        .collect();
    for (cell, base_light) in cells {
        let mut raw_rgb = base_light.raw_rgb;
        let mut raw_additive = base_light.raw_additive_intensity;
        let mut raw_top = base_light.raw_top_scalar;
        let mut raw_bottom = base_light.raw_bottom_scalar;
        accumulate_light_sample(
            cell,
            lights,
            &mut raw_rgb,
            &mut raw_additive,
            &mut raw_top,
            &mut raw_bottom,
        );
        let updated = build_cell_light_from_raw(
            &mut grid.profiles,
            raw_rgb,
            raw_additive,
            raw_top,
            raw_bottom,
            grid.detail_level,
        );
        grid.insert_light(cell, updated);
    }
}

/// Cell484180 height contribution uses MOVSX on Cell+11B at484564/484583. Eager
/// installation, deferred source sampling and Cell+10A consumers share it.
/// Original full483E30 comparison for every raw byte:
/// tools/spatial_oracle/tmp_clear_render.{py,json} (default/no-source profile).
fn initial_height_scalars(profile: CellRelightProfile, level: u8) -> (i32, i32) {
    let units = scenario_units_from_profile(profile.units);
    let height = i32::from(level as i8);
    (
        units
            .ambient
            .wrapping_add(profile.top_level_units.wrapping_mul(height))
            .wrapping_sub(units.ground),
        units
            .ambient
            .wrapping_add(
                units
                    .level
                    .wrapping_mul(height.wrapping_add(BOTTOM_LEVEL_OFFSET)),
            )
            .wrapping_sub(units.ground),
    )
}

fn sample_cell_light(
    cell: (u16, u16),
    height: u8,
    profile: CellRelightProfile,
    lights: &[PointLight],
) -> CellLightSample {
    if cell == (0, 0) {
        return CellLightSample {
            cell,
            neutral: true,
            raw_rgb: [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT],
            raw_additive_intensity: 0,
            raw_top_scalar: LIGHT_UNIT,
            raw_bottom_scalar: LIGHT_UNIT,
        };
    }
    let units = scenario_units_from_profile(profile.units);
    let mut raw_rgb = [units.red, units.green, units.blue];
    let mut raw_additive_intensity = 0;
    let (mut raw_top_scalar, mut raw_bottom_scalar) = initial_height_scalars(profile, height);
    accumulate_light_sample(
        cell,
        lights,
        &mut raw_rgb,
        &mut raw_additive_intensity,
        &mut raw_top_scalar,
        &mut raw_bottom_scalar,
    );
    CellLightSample {
        cell,
        neutral: false,
        raw_rgb,
        raw_additive_intensity,
        raw_top_scalar,
        raw_bottom_scalar,
    }
}

/// The one per-light sum: the full rebuild ([`accumulate_point_lights`]) and
/// each per-event refresh ([`sample_cell_light`]) add lights through it.
fn accumulate_light_sample(
    cell: (u16, u16),
    lights: &[PointLight],
    raw_rgb: &mut LightRgbKey,
    raw_additive: &mut i32,
    raw_top: &mut i32,
    raw_bottom: &mut i32,
) {
    let cell_center_x = i32::from(cell.0) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
    let cell_center_y = i32::from(cell.1) * LEPTONS_PER_CELL + HALF_CELL_LEPTONS;
    for light in lights {
        if !light.active || !light.detail || light.radius_leptons <= 0 {
            continue;
        }
        let dx = i64::from(cell_center_x - light.center_x);
        let dy = i64::from(cell_center_y - light.center_y);
        let distance_sq = dx * dx + dy * dy;
        let radius = i64::from(light.radius_leptons);
        if distance_sq > radius * radius {
            continue;
        }
        let distance = integer_sqrt(distance_sq);
        let factor = ((radius - distance) * i64::from(LIGHT_UNIT)) / radius;
        let intensity = signed_div_1000(i64::from(light.intensity) * factor);
        *raw_additive += intensity;
        *raw_top += intensity;
        *raw_bottom += intensity;
        for (channel, raw) in raw_rgb.iter_mut().enumerate() {
            *raw += signed_div_1000(i64::from(light.tint[channel]) * factor);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
fn light_float_to_units(value: f32) -> i32 {
    (value * LIGHT_UNIT as f32).round() as i32
}

/// The truncated root both light kernels take where native calls
/// `Sqrt_Approx @ 0x004CAC40`: the area walk ([`point_light_area_cells`]) and
/// the gather (`0x00484180`, [`accumulate_light_sample`]).
/// RESIDUAL (invisible): the two agree for every distance below 16,000
/// leptons between points of the 128-lepton grid that every light and cell
/// centre sits on, and retail `LightVisibility=` is at most 5000. The native
/// 32-bit wrapping differs from this only past a 46,340-lepton radius.
fn integer_sqrt(value: i64) -> i64 {
    (value as f64).sqrt() as i64
}

#[derive(Debug, Clone, Copy)]
struct ScenarioLightUnits {
    ambient: i32,
    red: i32,
    green: i32,
    blue: i32,
    ground: i32,
    level: i32,
}

#[derive(Debug, Clone, Copy)]
struct NormalizedLight {
    scale16: i32,
    common_scalar: i32,
    rgb_key: LightRgbKey,
}

fn scenario_profile_units(config: &LightingConfig) -> LightingProfileUnits {
    LightingProfileUnits {
        ambient_percent: (f64::from(config.ambient) * 100.0 + 0.01) as i32,
        red_percent: (f64::from(config.red) * 100.0 + 0.01) as i32,
        green_percent: (f64::from(config.green) * 100.0 + 0.01) as i32,
        blue_percent: (f64::from(config.blue) * 100.0 + 0.01) as i32,
        ground_units: quantize_scenario_light(f64::from(config.ground), GROUND_LEVEL_UNIT_SCALE),
        level_units: quantize_scenario_light(f64::from(config.level), GROUND_LEVEL_UNIT_SCALE),
    }
}

/// Convert the compatibility map config into the exact ordinary profile
/// shape used by the integer cell-light builder.
pub fn normal_profile_units(config: &LightingConfig) -> LightingProfileUnits {
    scenario_profile_units(config)
}

fn scenario_units_from_profile(profile: LightingProfileUnits) -> ScenarioLightUnits {
    ScenarioLightUnits {
        ambient: profile.ambient_percent.wrapping_mul(10),
        red: profile.red_percent.wrapping_mul(10),
        green: profile.green_percent.wrapping_mul(10),
        blue: profile.blue_percent.wrapping_mul(10),
        ground: profile.ground_units,
        level: profile.level_units,
    }
}

fn build_cell_light_from_raw(
    profiles: &mut LightProfileCache,
    raw_rgb: LightRgbKey,
    raw_additive_intensity: i32,
    raw_top_scalar: i32,
    raw_bottom_scalar: i32,
    detail_level: u32,
) -> CellLight {
    let top_high = raw_top_scalar.min(LIGHT_CLAMP_MAX);
    // CellClass 004845C0/C2 seeds both fields from capped top, then passes
    // the common pointer in EDX to 005558E0. The helper scales common (and
    // zeros it for near-black RGB); it does not normalize source additive.
    // Original 00483F7A..00483FD8 publishes those distinct outputs. Executed:
    // tools/palette_oracle fixtures.
    let normalized = normalize_light_at_detail(raw_rgb, top_high, detail_level);
    let common_high = normalized.common_scalar;
    let scaled_bottom = ((i64::from(raw_bottom_scalar) * i64::from(normalized.scale16)) >> 16)
        .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
    let bottom_high = scaled_bottom.min(LIGHT_CLAMP_MAX);
    let top_scalar = clamp_light_scalar(top_high);
    let common_scalar = clamp_light_scalar(common_high);
    let bottom_scalar = clamp_light_scalar(bottom_high);
    let profile_id = profiles.profile_id_for_key(normalized.rgb_key);
    CellLight::new(
        profile_id,
        normalized.rgb_key,
        raw_rgb,
        normalized.scale16,
        raw_additive_intensity,
        raw_additive_intensity,
        raw_top_scalar,
        raw_bottom_scalar,
        top_scalar,
        common_scalar,
        bottom_scalar,
    )
}

fn neutral_cell_light(profiles: &mut LightProfileCache) -> CellLight {
    let rgb_key = [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT];
    let profile_id = profiles.profile_id_for_key(rgb_key);
    CellLight::new(
        profile_id,
        rgb_key,
        rgb_key,
        LIGHT_SCALE16_IDENTITY,
        0,
        0,
        LIGHT_UNIT,
        LIGHT_UNIT,
        LIGHT_UNIT,
        LIGHT_UNIT,
        LIGHT_UNIT,
    )
}

#[cfg(any(test, feature = "test-support"))]
fn normalize_light(raw_rgb: LightRgbKey, common_scalar: i32) -> NormalizedLight {
    normalize_light_at_detail(raw_rgb, common_scalar, 2)
}

fn normalize_light_at_detail(
    raw_rgb: LightRgbKey,
    common_scalar: i32,
    detail_level: u32,
) -> NormalizedLight {
    let mut rgb = [
        raw_rgb[0].clamp(0, LIGHT_CLAMP_MAX),
        raw_rgb[1].clamp(0, LIGHT_CLAMP_MAX),
        raw_rgb[2].clamp(0, LIGHT_CLAMP_MAX),
    ];
    let mut common = common_scalar;
    let mut scale16 = LIGHT_SCALE16_IDENTITY;

    if rgb != [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT] {
        let max_channel = rgb[0].max(rgb[1]).max(rgb[2]);
        scale16 = ((i64::from(max_channel) * i64::from(LIGHT_SCALE16_IDENTITY))
            / i64::from(LIGHT_UNIT)) as i32;
        if scale16 < 66 {
            scale16 = LIGHT_SCALE16_IDENTITY;
            rgb = [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT];
            common = 0;
        } else {
            if rgb[0] >= rgb[1] && rgb[0] >= rgb[2] {
                let max = rgb[0].max(1);
                rgb[1] = normalize_channel(rgb[1], max);
                rgb[2] = normalize_channel(rgb[2], max);
                rgb[0] = LIGHT_UNIT;
            } else if rgb[1] >= rgb[2] {
                let scale = scale16.max(1);
                rgb[0] = normalize_channel_by_scale(rgb[0], scale);
                rgb[2] = normalize_channel_by_scale(rgb[2], scale);
                rgb[1] = LIGHT_UNIT;
            } else {
                let scale = scale16.max(1);
                rgb[0] = normalize_channel_by_scale(rgb[0], scale);
                rgb[1] = normalize_channel_by_scale(rgb[1], scale);
                rgb[2] = LIGHT_UNIT;
            }
            common = ((i64::from(scale16) * i64::from(common)) >> 16)
                .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        }
    }
    if common > LIGHT_CLAMP_MAX {
        common = LIGHT_CLAMP_MAX;
    }

    NormalizedLight {
        scale16,
        common_scalar: common,
        rgb_key: quantize_rgb_key(rgb, detail_level),
    }
}

fn normalize_channel(channel: i32, max_channel: i32) -> i32 {
    ((i64::from(channel) * i64::from(LIGHT_UNIT)) / i64::from(max_channel)) as i32
}

fn normalize_channel_by_scale(channel: i32, scale16: i32) -> i32 {
    ((i64::from(channel) * i64::from(LIGHT_SCALE16_IDENTITY)) / i64::from(scale16)) as i32
}

fn quantize_rgb_key(rgb: LightRgbKey, detail_level: u32) -> LightRgbKey {
    if rgb == [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT] {
        return rgb;
    }
    let mask = match detail_level {
        0 => DETAIL_LOW_RGB_MASK,
        1 => DETAIL_MEDIUM_RGB_MASK,
        _ => DETAIL_HIGH_RGB_MASK,
    };
    [
        (rgb[0].clamp(0, LIGHT_UNIT)) & mask,
        (rgb[1].clamp(0, LIGHT_UNIT)) & mask,
        (rgb[2].clamp(0, LIGHT_UNIT)) & mask,
    ]
}

fn clamp_light_scalar(value: i32) -> i32 {
    value.clamp(LIGHT_CLAMP_MIN, LIGHT_CLAMP_MAX)
}

fn signed_div_1000(value: i64) -> i32 {
    (value / i64::from(LIGHT_UNIT)) as i32
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn compact_picture_lighting_matches_levels_and_overrides() {
        use crate::map::resolved_terrain::{test_flat_cell, test_grid};
        let mut terrain = test_grid(32, 16, |x, y| {
            let mut c = test_flat_cell(x, y);
            c.level = (x + y * 32) as u8;
            c
        });
        let profile = normal_profile_units(&LightingConfig::default());
        for detail in 0..=2 {
            let mut normal = build_cell_light_grid_from_heights_and_units_with_detail(
                terrain.heights(),
                profile.into(),
                detail,
            );
            terrain.freeze_map_picture();
            let mut picture = CellLightGrid::for_picture(&terrain, profile.into(), detail);
            assert_eq!(picture.cells.len(), 1, "only the origin is exceptional");
            assert_eq!(picture.cell_light_at((32, 0)), None);
            for grid in [&mut normal, &mut picture] {
                grid.refresh_retained_scalars([((0, 0), 7)], profile);
                grid.set_compat_tint((11, 11), [0.75, 0.25, 0.125]);
            }
            assert_eq!(normal.cells().count(), picture.cells().count());
            for (coord, sample) in normal.cells() {
                assert_eq!(Some(sample), picture.cell_light_at(coord));
                assert_eq!(
                    normal.terrain_tile_tint_at(coord),
                    picture.terrain_tile_tint_at(coord)
                );
            }
        }
    }

    #[test]
    fn native_cell_light_finalization_matches_original_caller_fields() {
        // Original 483EB0 pointer setup, 4845A2 -> complete5558E0, literal
        // 483F7A Cell stores, and 555AC0 key quantization. The fixture spans
        // every clamped maximum in each dominant-channel branch, detail0..2,
        // top/common caps, negative values and the near-black reset.
        let bytes =
            crate::test_fixture::bytes("tools/palette_oracle/fixtures/cell-light-finalization.bin");
        assert_eq!(bytes.len() % 60, 0);
        for record in bytes.as_chunks::<60>().0 {
            let row: Vec<i32> = record
                .as_chunks::<4>()
                .0
                .iter()
                .map(|v| i32::from_le_bytes(*v))
                .collect();
            let mut profiles = LightProfileCache::new();
            let light = build_cell_light_from_raw(
                &mut profiles,
                row[..3].try_into().unwrap(),
                row[3],
                row[4],
                row[5],
                row[6] as u32,
            );
            assert_eq!(
                [
                    light.scale16,
                    light.additive_intensity,
                    light.top_scalar,
                    light.common_scalar,
                    light.bottom_scalar,
                    light.rgb_key[0],
                    light.rgb_key[1],
                    light.rgb_key[2],
                ],
                row[7..],
                "native post-gather inputs {:?}",
                &row[..7]
            );
        }
    }

    #[test]
    fn native_ground_level_ini_quantization_matches_all_four_original_sites() {
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/palette_oracle/fixtures/ground-level.json",
        ))
        .expect("original instruction fixture");
        for record in fixture["authored"].as_array().unwrap() {
            let token = record["token"].as_str().unwrap();
            let expected = record["units"].as_i64().unwrap() as i32;
            let ini = IniFile::from_str(&format!(
                "[Lighting]\nGround={token}\nLevel={token}\nIonGround={token}\nIonLevel={token}\n"
            ));
            let parsed = parse_lighting_profiles(&ini);
            assert_eq!(
                [
                    parsed.normal.ground_units,
                    parsed.normal.level_units,
                    parsed.ion.ground_units,
                    parsed.ion.level_units
                ],
                [expected; 4],
                "original 68A92E/68A968/68AA8A/68AAC4 token {token}"
            );
            let config_units = normal_profile_units(&parse_lighting(&ini));
            assert_eq!(config_units, parsed.normal, "config path token {token}");
        }
    }

    #[test]
    fn native_ground_level_defaults_and_authored_values_reach_cell_grid() {
        let fixture: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/palette_oracle/fixtures/ground-level.json",
        ))
        .expect("original instruction fixture");
        // Distinguish absent section, empty section, either key absent, explicit
        // editor values, Ground fixture, and the actual flat8 Level=.032 scene.
        for (text, height, record) in [
            ("", 0, 0),
            ("[Lighting]\n", 0, 0),
            ("[Lighting]\nGround=.05\n", 4, 1),
            ("[Lighting]\nLevel=.008\n", 4, 1),
            ("[Lighting]\nGround=.20\nLevel=.032\n", 0, 2),
            ("[Lighting]\nGround=.20\nLevel=.032\n", 4, 3),
            ("[Lighting]\nGround=.40\nLevel=0\n", 0, 4),
            ("[Lighting]\nGround=0\nLevel=.032\n", 0, 5),
        ] {
            let ini = IniFile::from_str(text);
            let units = parse_lighting_profiles(&ini).normal;
            let config = parse_lighting(&ini);
            let expected: Vec<i32> = fixture["cell_finalizations"][record]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_i64().unwrap() as i32)
                .collect();
            for grid in [
                build_cell_light_grid_from_heights_and_units([((48, 48), height)], units),
                build_cell_light_grid_from_heights([((48, 48), height)], &config),
            ] {
                let light = grid.cell_light_at((48, 48)).unwrap();
                assert_eq!(
                    [
                        light.scale16,
                        light.additive_intensity,
                        light.top_scalar,
                        light.common_scalar,
                        light.bottom_scalar,
                        light.rgb_key[0],
                        light.rgb_key[1],
                        light.rgb_key[2]
                    ],
                    expected[7..],
                    "INI {text:?} height {height}"
                );
            }
        }
    }

    #[test]
    fn parse_map_lighting_matches_individual_config_and_profile_parsers() {
        for text in [
            "",
            "[Lighting]\n",
            "[Lighting]\nAmbient=0.85\nRed=1.1\nGreen=0.9\nBlue=0.8\nGround=0.20\nLevel=0.032\n\
             IonAmbient=0.72\nIonRed=0.45\nIonGreen=0.55\nIonBlue=0.95\nIonGround=0.10\nIonLevel=0.015\n\
             DominatorAmbient=1.25\nDominatorRed=0.9\nDominatorGreen=0.3\nDominatorBlue=0.4\n\
             DominatorAmbientChangeRate=0.004\nNukeAmbientChangeRate=3\n",
        ] {
            let ini = IniFile::from_str(text);
            let combined = parse_map_lighting(&ini);
            let config = parse_lighting(&ini);
            let profiles = parse_lighting_profiles(&ini);
            assert_eq!(combined.config.ambient.to_bits(), config.ambient.to_bits());
            assert_eq!(combined.config.red.to_bits(), config.red.to_bits());
            assert_eq!(combined.config.green.to_bits(), config.green.to_bits());
            assert_eq!(combined.config.blue.to_bits(), config.blue.to_bits());
            assert_eq!(combined.config.ground.to_bits(), config.ground.to_bits());
            assert_eq!(combined.config.level.to_bits(), config.level.to_bits());
            assert_eq!(
                combined.config.ion_ambient.to_bits(),
                config.ion_ambient.to_bits()
            );
            assert_eq!(combined.config.ion_red.to_bits(), config.ion_red.to_bits());
            assert_eq!(
                combined.config.ion_green.to_bits(),
                config.ion_green.to_bits()
            );
            assert_eq!(
                combined.config.ion_blue.to_bits(),
                config.ion_blue.to_bits()
            );
            assert_eq!(
                combined.config.ion_ground.to_bits(),
                config.ion_ground.to_bits()
            );
            assert_eq!(
                combined.config.ion_level.to_bits(),
                config.ion_level.to_bits()
            );
            assert_eq!(combined.profiles, profiles);
        }
    }

    #[test]
    fn lightconvert_normalization_preserves_scale16_and_rgb_key() {
        let mut profiles = LightProfileCache::new();
        let light =
            build_cell_light_from_raw(&mut profiles, [1050, 1050, 1010], 200, 1150, 1182, 2);

        assert_eq!(light.raw_rgb, [1050, 1050, 1010]);
        assert_eq!(light.raw_additive_intensity, 200);
        assert_eq!(light.scale16, 68812);
        assert_eq!(light.additive_intensity, 200);
        assert_eq!(light.rgb_key, [992, 992, 960]);
        assert_eq!(light.common_scalar, 1207);
        assert_eq!(light.bottom_scalar, 1241);
    }

    #[test]
    fn light_normalize_max_one_resets_to_neutral() {
        let normalized = normalize_light([1, 1, 1], 123);

        assert_eq!(normalized.scale16, LIGHT_SCALE16_IDENTITY);
        assert_eq!(normalized.common_scalar, 0);
        assert_eq!(normalized.rgb_key, [LIGHT_UNIT, LIGHT_UNIT, LIGHT_UNIT]);
    }

    #[test]
    fn light_intensity_zero_allocates_no_static_source() {
        assert!(point_light_from_object(cell_center(1, 2), 4096, 0, [1000; 3]).is_none());
    }

    fn cell_center(rx: i32, ry: i32) -> [i32; 2] {
        [
            rx * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
            ry * LEPTONS_PER_CELL + HALF_CELL_LEPTONS,
        ]
    }

    #[test]
    fn retained_scalar_refresh_matches_original_cell_484680() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/light_retained_scalar.json",
        ))
        .unwrap();
        let cases = native["cases"].as_array().unwrap();
        assert_eq!(cases.len(), 16);
        for case in cases {
            let record: Vec<i32> = serde_json::from_value(case["initial_record"].clone()).unwrap();
            let mut light = CellLight::new(
                LightProfileId(0),
                [record[12], record[13], record[14]],
                [record[0], record[1], record[2]],
                record[7],
                record[3],
                record[8],
                record[4],
                record[5],
                record[9],
                record[10],
                record[11],
            );
            let original = light.clone();
            let ion = case["ion"].as_bool().unwrap();
            let field = |name: &str| case[name].as_i64().unwrap() as i32;
            light.refresh_retained_scalars(
                LightingProfileUnits {
                    ambient_percent: field("ambient_percent"),
                    ground_units: field(if ion { "ion_ground" } else { "normal_ground" }),
                    level_units: field(if ion { "ion_level" } else { "normal_level" }),
                    red_percent: 100,
                    green_percent: 100,
                    blue_percent: 100,
                },
                field("level") as u8,
            );
            let expected: Vec<i32> = serde_json::from_value(case["fields"].clone()).unwrap();
            assert_eq!(
                [
                    light.scale16,
                    light.additive_intensity,
                    light.top_scalar,
                    light.common_scalar,
                    light.bottom_scalar
                ]
                .as_slice(),
                expected.as_slice(),
                "native case {case}",
            );
            assert_eq!(light.rgb_key, original.rgb_key);
            assert_eq!(light.raw_rgb, original.raw_rgb);
            assert_eq!(
                light.raw_additive_intensity,
                original.raw_additive_intensity
            );
            if field("finalization_index") == 7 {
                assert_eq!(original.common_scalar, 0);
                assert!(
                    light.common_scalar > 0,
                    "retained near-black state differs from resampling"
                );
            }
        }
    }

    #[test]
    fn clear_cell_light_initialization_matches_original_all_level_bytes() {
        let packet: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/tmp_clear_render.json",
        ))
        .unwrap();
        let controls = packet["light_height_controls"].as_array().unwrap();
        assert_eq!(controls.len(), 256);
        let mut seen = [false; 256];
        for row in controls {
            let input = &row["input"];
            let native = &row["output"];
            let level = input["level"].as_i64().unwrap() as u8;
            assert_eq!(u64::from(level), input["raw_level_byte"].as_u64().unwrap());
            assert!(!seen[usize::from(level)]);
            seen[usize::from(level)] = true;
            let p = &input["scene_lighting"];
            let profile = LightingProfileUnits {
                ambient_percent: p["ambient_percent"].as_i64().unwrap() as i32,
                red_percent: p["red_percent"].as_i64().unwrap() as i32,
                green_percent: p["green_percent"].as_i64().unwrap() as i32,
                blue_percent: p["blue_percent"].as_i64().unwrap() as i32,
                ground_units: p["ground_units"].as_i64().unwrap() as i32,
                level_units: p["level_units"].as_i64().unwrap() as i32,
            };
            let expected = ["top_scalar", "common_scalar", "bottom_scalar"]
                .map(|key| native[key].as_i64().unwrap() as i32);
            let eager = build_cell_light_grid_from_heights_and_units([((10, 20), level)], profile);
            let mut deferred = DeferredCellLightRefresh::new_with_profile(
                [((10, 20), level)],
                profile.into(),
                2,
                vec![],
            );
            deferred.gather_all();
            let deferred = deferred.commit().unwrap();
            for (name, grid) in [("eager", eager), ("deferred", deferred)] {
                let light = grid.cell_light_at((10, 20)).unwrap();
                let native_key: [i32; 3] =
                    std::array::from_fn(|i| native["convert_rgb_key"][i].as_i64().unwrap() as i32);
                assert_eq!(light.rgb_key, native_key);
                assert_eq!(
                    [light.top_scalar, light.common_scalar, light.bottom_scalar],
                    expected,
                    "native483E30 {name} raw level byte{level}"
                );
                let mut refreshed = light.clone();
                refreshed.refresh_retained_scalars(profile, level);
                assert_eq!(
                    [
                        refreshed.top_scalar,
                        refreshed.common_scalar,
                        refreshed.bottom_scalar
                    ],
                    expected,
                    "native default white full/retained values at raw level byte{level}"
                );
            }
        }
    }
}
