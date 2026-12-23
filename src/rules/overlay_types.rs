//! Rules-owned overlay type registry — overlay ID to name, flags, and
//! tiberium/wall/crate semantics parsed from rules.ini `[OverlayTypes]` and
//! per-overlay sections and the retained native fixed-ART reader.
//!
//! Declaration order is authoritative: `[OverlayTypes]` list position IS the
//! overlay ID, and every name/first-match lookup preserves it. High-bridge
//! stamp geometry lives in `map::bridge_facts`; reached SHP requests are
//! immutable projections of the process type owner.
//!
//! ## Dependency rules
//! - Part of rules/ and depends only on rules siblings plus std.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::terrain_rules::{LandType, SpeedCostProfile, TerrainRules};
use crate::rules::tiberium_type::{TiberiumType, TiberiumTypeId, TiberiumTypeRegistry};
use std::hash::{Hash, Hasher};

use crate::rules::object_image::ObjectImageState;

#[cfg(any(test, feature = "test-support"))]
const STOCK_FLAT_RIPARIUS_VARIANT_COUNT: usize = 12;

/// Per-overlay-type vertical draw bias, in screen pixels.
///
/// Applied by the native overlay draw-offset helper to Tiberium, Wall and Crate
/// overlays; every other overlay type gets 0.
const OVERLAY_TYPE_Y_DRAW_BIAS_PX: f32 = -12.0;

/// A reached native array access or division that has no defined result.
/// A `[Tiberiums]` entry without a usable `Image=` is not one of these: the
/// rules owner marks it inert (`TiberiumType::is_inert`) and the lookups below
/// find no Tiberium there, so rules data alone cannot raise these in a frame.
/// Presentation owners report an error and omit the draw.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum TiberiumImageError {
    #[error("Tiberium slot {0:?} does not exist")]
    MissingType(TiberiumTypeId),
    #[error("Tiberium slot {0:?} has no bound Image overlay")]
    UnboundImage(TiberiumTypeId),
    #[error("Tiberium image refers to absent Overlay slot {0}")]
    MissingOverlay(i32),
    #[error("Tiberium slot {tiberium:?} has invalid {field} divisor {value}")]
    InvalidDivisor {
        tiberium: TiberiumTypeId,
        field: &'static str,
        value: i32,
    },
    #[error("Tiberium slot {tiberium:?} cannot draw slope {slope}")]
    InvalidSlope { tiberium: TiberiumTypeId, slope: u8 },
}

/// Overlay type index stored by a cell.
///
/// Phobos raises the `[OverlayTypes]` ceiling above 255 for maps written with
/// `NewINIFormat >= 5`; `0xFFFF` is reserved as the pack sentinel, so the
/// addressable range is `0..=0xFFFE`.
pub type OverlayId = u16;

/// The `OverlayPack` sentinel for "no overlay" in the wide format.
pub const NO_OVERLAY_ID: OverlayId = u16::MAX;

/// Overlay id bands whose radar colour comes back with green and blue swapped.
///
/// Two contiguous bands are re-packed on the way out; everything else is copied
/// straight through. Copying all of them straight through leaves these bands the
/// wrong hue while the rest look correct, which is a miserable thing to spot by
/// eye.
const SWAPPED_CHANNEL_BANDS: [(OverlayId, OverlayId); 2] = [(0x7F, 0x8A), (0x93, 0x9E)];

/// OverlayTypeClass::GetRadarColor5FED34..5FED8E swaps these SHP-header channels.
/// Callers selecting a Rules RadarColor use that separate triple unchanged.
pub const fn overlay_radar_channel_order(overlay_id: OverlayId, rgb: [u8; 3]) -> [u8; 3] {
    let mut band = 0;
    while band < SWAPPED_CHANNEL_BANDS.len() {
        let (low, high) = SWAPPED_CHANNEL_BANDS[band];
        if overlay_id >= low && overlay_id <= high {
            return [rgb[0], rgb[2], rgb[1]];
        }
        band += 1;
    }
    rgb
}

/// Check if an overlay index is a bridge overlay. The original engine identifies
/// bridges by hardcoded index position in `[OverlayTypes]`, not by INI flags.
/// These indices must not be reordered without breaking bridge logic.
pub fn is_bridge_overlay_index(id: OverlayId) -> bool {
    matches!(
        id,
        24 | 25             // BRIDGE1, BRIDGE2 (high concrete)
        | 237 | 238         // BRIDGEB1, BRIDGEB2 (high wood)
        | 74..=101          // LOBRDG01-28 (low wood)
        | 122..=125         // LOBRDGE1-4 (low wood ends, TS)
        | 205..=232         // LOBRDB01-28 (low urban)
        | 233..=236         // LOBRDGB1-4 (low urban ends)
    )
}

/// Check if a bridge overlay index is a HIGH bridge (elevated, 3-cell-wide).
pub fn is_high_bridge_index(id: OverlayId) -> bool {
    matches!(id, 24 | 25 | 237 | 238)
}

/// Per-overlay-type rendering flags parsed from each type's rules.ini section.
///
/// These flags select the correct palette and Y-offset for rendering.
#[derive(Debug, Clone)]
pub struct OverlayTypeFlags {
    /// Tiberium=yes — rendered with unit palette, gets -12px Y offset.
    pub tiberium: bool,
    /// ChainReaction=yes permits Apply_area_damage resource reduction.
    pub chain_reaction: bool,
    /// OverlayRead5FE839..5FE853 reads the current Explodes+2B0 byte;
    /// OverlayCtor5FE2C0 starts false. AreaDamage and building deaths consume it.
    pub explodes: bool,
    /// Wall=yes — rendered with unit palette, gets -12px Y offset.
    pub wall: bool,
    /// `CrushSound=` -> `OverlayTypeClass+0x1F0`: the Voc `UnitClass::PerCellProcess
    /// @ 0x0073B045..B04D` plays at the crusher's coordinates when it flattens
    /// the overlay. `None` when the key is absent (an invalid Voc is silence).
    pub crush_sound: Option<String>,
    /// `DrawFlat=` -> OverlayTypeClass+0x2B3. The ordinary non-wall
    /// `CellClass::DrawOverlay_Body @ 0x0047F6A0` selects gradient 0 when
    /// true and gradient 2 when false. Native walls force gradient 2.
    pub draw_flat: bool,
    /// Overlay `Armor=wood`, used by the Wood warhead wall-damage route.
    pub armor_is_wood: bool,
    /// `LegalTarget=` -> ObjectTypeClass+0x231 (ReadINI `0x005F94AE`, key
    /// string `0x00832B84`) over the ObjectTypeClass constructor's 1
    /// (`0x005F7168`); the OverlayTypeClass constructor leaves it.
    pub legal_target: bool,
    /// IsVeins=yes — rendered with unit palette, gets -12px Y offset.
    pub is_veins: bool,
    /// IsVeinholeMonster=yes — rendered with unit palette.
    pub is_veinhole_monster: bool,
    /// Gate=yes — retained for gate-specific consumers; RecalcZoneType does not read it.
    pub is_gate: bool,
    /// Crushable=yes inherited from ObjectTypeClass; RecalcZoneType column 1.
    pub crushable: bool,
    /// Crate=yes — gets -12px Y offset.
    pub crate_type: bool,
    /// `CrateTrigger=` -> `OverlayTypeClass+0x2AB`, read beside `Crate=` at
    /// `OverlayTypeClass::Read_INI @ 0x005FE82E`. A set flag makes
    /// `CellClass__PickupCrate` spring trigger event `0x31` and latch
    /// `ScenarioClass+0x34BE`, which `LogicClass__PerTickUpdate` consumes and
    /// clears. Both stock crate overlays set it.
    pub crate_trigger: bool,
    /// `Overrides=yes` protects an existing overlay from ordinary runtime placement.
    pub overrides: bool,
    /// Parsed `CellAnim=` AnimType identity (`OverlayTypeClass+0x29C`).
    ///
    /// OverlayRead5FE897 resolves through AnimTypeFindOrAllocate428B80;
    /// this is separate from the Overlay's own SHP. Implicit construction
    /// remains the factory residual noted at this registry's projection.
    pub cell_anim: Option<String>,
    /// IsRubble=yes — explicitly returns reduced ZoneType 0 after earlier overlay checks.
    pub is_rubble: bool,
    /// IsARock=yes — reduced ZoneType 6.
    pub is_a_rock: bool,
    /// True when the overlay Land= section has Wheel speed exactly 0%.
    pub land_wheel_speed_zero: bool,
    /// Overlay name identifies a bridge deck/high-bridge overlay.
    pub bridge_deck: bool,
    /// `RadarColor=R,G,B` from the type's rules section.
    ///
    /// GenerateTerrainPreview641409 prefers this for Tiberium when its
    /// packed value exceeds5. Other overlay previews prefer the SHP header;
    /// in-match Cell radar has its own Tiberium/CellAnim selection.
    pub radar_color: Option<[u8; 3]>,
    /// Canonical Land= value. Constructor default is Clear.
    pub land: LandType,
    /// Whether CellClass retains the overlay's land instead of restoring tile land.
    /// Constructor default is true and ReadINI uses the existing field as default.
    pub no_use_tile_land_type: bool,
    /// Final Land row's speed profile, when that canonical rules section exists.
    pub land_speed_costs: Option<SpeedCostProfile>,
    /// Whether the final Land row blocks ground movement on its own.
    ///
    /// Taken from the same `terrain_rules` row as `land_speed_costs`, because a
    /// cell whose LandType the overlay replaces must derive *every* land
    /// attribute from the replacement. `CellClass__RecalcAttributes` @
    /// `0x0047D2B0` stores exactly one land attribute — `Cell->LandType` — and
    /// its early overlay branch writes `OverlayTypeClass+0x298` (`Land=`) and
    /// returns before the tile's own subtile land type is ever read, whenever
    /// `Land` is Wall/Railroad or `+0x2AC` (`NoUseTileLandType`) is set. gamemd
    /// has no cached per-cell "blocked" bit to go stale; ground passability is
    /// re-derived from that stored LandType. VERA caches the derivation, so the
    /// cache has to move with the LandType that produced it.
    pub land_ground_blocked: bool,
    /// Signed wall damage-roll bound. OverlayTypeCtor5FE26B defaults to1;
    /// OverlayTypeRead5FE7B1..5FE7DA retains the full current-default ReadInt.
    pub strength: i32,
    /// DamageLevels= from art.ini — number of damage stages for walls.
    /// Only meaningful when wall=true. Default 1.
    pub damage_levels: i32,
}

impl Default for OverlayTypeFlags {
    fn default() -> Self {
        Self {
            tiberium: false,
            chain_reaction: false,
            explodes: false,
            wall: false,
            crush_sound: None,
            draw_flat: true,
            armor_is_wood: false,
            legal_target: true,
            is_veins: false,
            is_veinhole_monster: false,
            is_gate: false,
            crushable: false,
            crate_type: false,
            crate_trigger: false,
            overrides: false,
            cell_anim: None,
            is_rubble: false,
            is_a_rock: false,
            land_wheel_speed_zero: false,
            bridge_deck: false,
            land: LandType::Clear,
            no_use_tile_land_type: true,
            land_speed_costs: None,
            land_ground_blocked: false,
            radar_color: None,
            strength: 1,
            damage_levels: 1,
        }
    }
}

impl OverlayTypeFlags {
    /// Y pixel offset applied before the sprite is centred on its cell.
    ///
    /// `OverlayIndex__GetDrawOffset @ 0x005FDCC0`, the only offset
    /// `CellClass__Get_Draw_Offset @ 0x00480110` adds for the body and the
    /// shadow: -12px for Tiberium, Wall and Crate overlays (`0x005FDCD2..
    /// 0x005FDCF9`), then -1px for `Land=Railroad` (`0x005FDCFE..0x005FDD07`),
    /// which every retail TRACKS overlay sets. It is NOT the 15px half-cell
    /// height: the caller's cell-centre term carries that, the same in both
    /// engines, and gamemd adds no track-specific shift. `IsVeins=` is
    /// deliberately absent — it is not in the binary's predicate.
    ///
    /// Not modelled: the ordinal-0x7E test (`0x005FDCE6` -12, `0x005FDD08` -1),
    /// which in retail names only `DUMMYOLD`, an overlay no map places.
    pub fn y_draw_offset(&self) -> f32 {
        let bias = if self.tiberium || self.wall || self.crate_type {
            OVERLAY_TYPE_Y_DRAW_BIAS_PX
        } else {
            0.0
        };
        if self.land == LandType::Railroad {
            bias - 1.0
        } else {
            bias
        }
    }
}

/// Cell overlay-data byte written by the successful ordinary Mark tail.
///
/// `OverlayClass__Mark @ 0x005FC570` writes zero at `0x005FD0CC`, replaces it
/// with one when `OverlayType+0x298` (Land) is 5, `Land=Tiberium`
/// (`0x005FD0D9..0x005FD0E5`), then replaces either value with `0xFF` when
/// `OverlayType+0x2AA` (`Crate=yes`) at `0x005FD0FB..0x005FD105`. The one
/// stands only when `SpreadCellGerminate @ 0x004818E0` finds no TiberiumClass
/// for the cell; a `Tiberium=yes` type stores its germinated density instead.
pub fn native_mark_overlay_data(flags: &OverlayTypeFlags) -> u8 {
    if flags.crate_type {
        u8::MAX
    } else if flags.land == LandType::Tiberium {
        1
    } else {
        0
    }
}

/// Registry of overlay type names indexed by overlay ID.
///
/// Built from the [OverlayTypes] section of rules.ini.
/// Overlay IDs 0..N map to the names listed in order.
#[derive(Debug, Clone)]
pub struct OverlayTypeRegistry {
    /// Overlay ID -> name (indexed by preserved internal [OverlayTypes] IDs).
    names: Vec<String>,
    /// Per-type rendering flags (same indexing as names).
    flags: Vec<OverlayTypeFlags>,
    /// Inherited ObjectTypeClass AlphaImage buffer (`+0x213`, char[25]), by ID.
    alpha_images: Vec<String>,
    /// Immutable projection; ProcessedType remains the mutable reader owner.
    images: Vec<ObjectImageState>,
    /// The scenario's `[General] CliffBackImpassability=` byte
    /// (`read_cliff_back_impassability`): `CellClass::RecalcAttributes`
    /// (`0x0047D2B0`) reads a cell's CliffBack neighbours unless it is 0.
    cliff_back_impassability: u8,
    /// The Rock row when that byte is 2, which the Recalc then writes on an
    /// overlay cell behind a cliff (`0x0047D53E`).
    cliff_back_rock: Option<crate::rules::terrain_rules::LandTypeSemantics>,
    /// Bitset over `0..=65535` marking overlay IDs with `flags.wall == true`.
    wall_mask: Box<[u64; 1024]>,
    /// Bitset over `0..=65535` marking overlay IDs that are walls, crates, or
    /// unregistered (`flags(id).is_none_or(|f| f.wall || f.crate_type)`).
    wall_or_crate_mask: Box<[u64; 1024]>,
}

impl OverlayTypeRegistry {
    /// Parse [OverlayTypes] from rules.ini into an indexed registry.
    ///
    /// The section lists types with numeric keys: `0=GASAND\n1=GEM01\n...`.
    /// RA2/YR may skip some numeric keys, but internal overlay ids still follow
    /// the ordered list rather than reserving holes for every missing raw key.
    /// Returns an empty registry if the section is missing.
    /// Compatibility fixtures execute the shared fresh reader/postpass; real
    /// loads project their already processed owner with from_processed_rules.
    pub fn from_ini(ini: &IniFile, art_ini: Option<&IniFile>) -> Self {
        let empty_art = IniFile::empty();
        let processed = match crate::rules::native_processing::RulesLayerStack::new(ini.clone())
            .process_with_fixed_art_and_registry_state_recovering(
                art_ini.unwrap_or(&empty_art),
                crate::rules::native_processing::NativeRulesRegistryState::default(),
                crate::rules::native_processing::RulesProcessContext::ScenarioReset {
                    theater: crate::rules::object_image::ImageTheater::from_map(ini),
                    skip_root_color_add_and_mode: false,
                },
                &crate::rules::sound_ini::EvaRegistry::default(),
                &crate::rules::sound_ini::SoundRegistry::default(),
            ) {
            Ok(processed) => processed,
            Err(failure) => {
                // The game's own loads project their processed rules through
                // `from_processed_rules` and have refused this input already;
                // this fresh read serves the shell's drive distances and the
                // tests, and a refused rules file gets an empty registry.
                log::error!(
                    "Overlay types: the rules did not process: {}",
                    failure.into_parts().0
                );
                return Self::from_ini(&IniFile::empty(), None);
            }
        };
        Self::from_processed_rules(&processed)
    }

    /// Project the one retained process authority without replaying a read or
    /// image load. RMG preview uses this same projection without a RuleSet.
    pub fn from_processed_rules(
        processed: &crate::rules::native_processing::ProcessedRulesLayers,
    ) -> Self {
        let states = processed.overlay_type_states().collect::<Vec<_>>();
        let names = states.iter().map(|state| state.0.to_owned()).collect();
        let mut registry = Self::from_overlay_sections(
            processed.ini(),
            processed.terrain_rules(),
            names,
            states.iter().map(|state| state.1),
        );
        for (flags, (_, _, damage_levels, explodes, cell_anim, image, crush_sound)) in
            registry.flags.iter_mut().zip(states)
        {
            flags.damage_levels = damage_levels;
            flags.explodes = explodes;
            flags.cell_anim = cell_anim.map(str::to_ascii_uppercase);
            flags.crush_sound = crush_sound.map(str::to_owned);
            registry.images.push(image.clone());
        }
        registry
    }

    /// `names` are the processed Overlay family in allocation order, the
    /// array a map's overlay byte indexes. The raw `[OverlayTypes]` entries
    /// are not that list: a repeated name, or a map pass, allocates
    /// differently from the merged text.
    fn from_overlay_sections<'a>(
        ini: &IniFile,
        terrain_rules: &TerrainRules,
        names: Vec<String>,
        sections: impl Iterator<Item = &'a IniSection>,
    ) -> Self {
        let cliff_back_impassability =
            crate::rules::ruleset::read_cliff_back_impassability(ini.section("General"));
        if names.is_empty() {
            log::warn!("[OverlayTypes] lists no overlay types");
            return OverlayTypeRegistry {
                cliff_back_impassability,
                ..Self::empty()
            };
        }
        if names.len() > usize::from(NO_OVERLAY_ID) {
            // Ids are registry positions; `NO_OVERLAY_ID` is the word pack's
            // no-overlay sentinel, so the entries past it can never be placed.
            log::warn!(
                "[OverlayTypes] registers {} overlay types; only the first {} are reachable",
                names.len(),
                usize::from(NO_OVERLAY_ID),
            );
        }

        // Land is a retained global table, not a re-read of merged INI keys.
        // RecalcAttributes47D2B0 and RecalcZoneType483C80 use that same table.
        let clear_semantics = terrain_rules.semantics_for_land_type(LandType::Clear.as_index());
        let clear_speed_costs = clear_semantics.map(|semantics| semantics.speed_costs);
        let clear_ground_blocked =
            clear_semantics.is_some_and(|semantics| semantics.ground_blocked);
        let mut flags: Vec<OverlayTypeFlags> = Vec::with_capacity(names.len());
        let mut alpha_images: Vec<String> = Vec::with_capacity(names.len());
        for (idx, type_section) in sections.enumerate() {
            // Bridge overlays are identified by hardcoded index position in
            // [OverlayTypes], matching the original engine's direct index checks.
            let bridge_deck = OverlayId::try_from(idx).is_ok_and(is_bridge_overlay_index);
            // The overlay can predate a building with the same name.
            // Use the overlay's own accumulated keys at this map index.
            if type_section.entry_count() != 0 {
                alpha_images.push(type_section.read_object_alpha_image(""));
                let tiberium = type_section.read_bool("Tiberium", false);
                // `0x005FE7AC`: ReadString 0x80 ahead of the land-name lookup.
                let mut land = type_section
                    .read_name("Land", 0x80)
                    .and_then(parse_land_type)
                    .unwrap_or(LandType::Clear);
                if tiberium && land == LandType::Clear {
                    land = LandType::Tiberium;
                }
                let land_semantics = terrain_rules.semantics_for_land_type(land.as_index());
                let land_speed_costs = land_semantics.map(|semantics| semantics.speed_costs);
                let land_ground_blocked =
                    land_semantics.is_some_and(|semantics| semantics.ground_blocked);
                let land_wheel_speed_zero = land_speed_costs.is_some_and(|speed_costs| {
                    speed_costs.wheel.is_some_and(|speed| speed.is_zero())
                });
                // OverlayTypeClass::ReadINI5FE7B1..5FE7DA stores all of EAX,
                // with no clamp. The retained pass reader uses current values.
                let strength = type_section.read_int("Strength", 1);
                // ReadColorRGB (`0x005FE947`) for an authored key; an absent one
                // leaves the overlay's art colour to the caller.
                let radar_color = type_section
                    .is_present("RadarColor")
                    .then(|| type_section.read_color_rgb("RadarColor", [0; 3], None));
                flags.push(OverlayTypeFlags {
                    tiberium,
                    chain_reaction: type_section.read_bool("ChainReaction", false),
                    // The retained reader below supplies this, never flattened text.
                    explodes: false,
                    wall: type_section.read_bool("Wall", false),
                    // Project the retained ObjectType+1F0 binding above.
                    crush_sound: None,
                    draw_flat: type_section.read_bool("DrawFlat", true),
                    armor_is_wood: type_section
                        .read_name("Armor", 0x80)
                        .is_some_and(|armor| armor.eq_ignore_ascii_case("wood")),
                    legal_target: type_section.read_bool("LegalTarget", true),
                    is_veins: type_section.read_bool("IsVeins", false),
                    is_veinhole_monster: type_section.read_bool("IsVeinholeMonster", false),
                    is_gate: type_section.read_bool("Gate", false),
                    crushable: type_section.read_bool("Crushable", false),
                    crate_type: type_section.read_bool("Crate", false),
                    crate_trigger: type_section.read_bool("CrateTrigger", false),
                    overrides: type_section.read_bool("Overrides", false),
                    // OverlayRead5FE867..5FE8A0's retained factory result
                    // is projected from ProcessedType above, never re-read.
                    cell_anim: None,
                    is_rubble: type_section.read_bool("IsRubble", false),
                    is_a_rock: type_section.read_bool("IsARock", false),
                    land_wheel_speed_zero,
                    bridge_deck,
                    land,
                    no_use_tile_land_type: type_section.read_bool("NoUseTileLandType", true),
                    land_speed_costs,
                    land_ground_blocked,
                    radar_color,
                    strength,
                    damage_levels: 1,
                });
            } else {
                alpha_images.push(String::new());
                flags.push(OverlayTypeFlags {
                    bridge_deck,
                    land_speed_costs: clear_speed_costs,
                    land_ground_blocked: clear_ground_blocked,
                    land_wheel_speed_zero: clear_speed_costs.is_some_and(|speed_costs| {
                        speed_costs.wheel.is_some_and(|speed| speed.is_zero())
                    }),
                    ..OverlayTypeFlags::default()
                });
            }
        }
        let max_index: usize = names.len().saturating_sub(1);

        log::info!(
            "OverlayTypeRegistry: {} types loaded (max_id={})",
            names.len(),
            max_index,
        );
        let (wall_mask, wall_or_crate_mask) = Self::build_masks(&flags);
        OverlayTypeRegistry {
            names,
            flags,
            alpha_images,
            images: Vec::new(),
            cliff_back_impassability,
            cliff_back_rock: (cliff_back_impassability == 2)
                .then(|| *terrain_rules.row(LandType::Rock)),
            wall_mask: Box::new(wall_mask),
            wall_or_crate_mask: Box::new(wall_or_crate_mask),
        }
    }

    fn build_masks(flags: &[OverlayTypeFlags]) -> ([u64; 1024], [u64; 1024]) {
        let mut wall_mask = [0u64; 1024];
        let mut wall_or_crate_mask = [0u64; 1024];
        for id in 0..=usize::from(u16::MAX) {
            let word = id >> 6;
            let bit = 1u64 << (id & 63);
            match flags.get(id) {
                Some(f) => {
                    if f.wall {
                        wall_mask[word] |= bit;
                        wall_or_crate_mask[word] |= bit;
                    } else if f.crate_type {
                        wall_or_crate_mask[word] |= bit;
                    }
                }
                None => {
                    // Unregistered overlay IDs conservatively fall back in `PlainCell::of`.
                    wall_or_crate_mask[word] |= bit;
                }
            }
        }
        (wall_mask, wall_or_crate_mask)
    }

    /// OverlayRead5FE928, InitTheater5FE620 and saved Load5FEAF0's
    /// reached requests, in first-success order. Resource availability never
    /// changes the retained Image/latch or infers lazy owned Shape+A8.
    pub fn shp_candidates(&self, name: &str, theater_ext: &str, theater_name: &str) -> Vec<String> {
        self.names
            .iter()
            .position(|id| id.eq_ignore_ascii_case(name))
            .and_then(|index| self.images.get(index))
            .into_iter()
            .flat_map(|image| image.shp_loads())
            .flat_map(|load| load.shp_names(theater_ext, theater_name))
            .collect()
    }

    pub(crate) fn hash_configuration<H: Hasher>(&self, state: &mut H) {
        b"overlay-image-history-v1".hash(state);
        self.names.hash(state);
        self.images.hash(state);
        for flags in &self.flags {
            flags.damage_levels.hash(state);
            flags.crush_sound.hash(state);
        }
        if self.flags.iter().any(|flags| flags.explodes) {
            b"overlay-explodes-v1".hash(state);
            for flags in &self.flags {
                flags.explodes.hash(state);
            }
        }
        if self.flags.iter().any(|flags| flags.cell_anim.is_some()) {
            b"overlay-cellanim-reference-v1".hash(state);
            for flags in &self.flags {
                flags.cell_anim.hash(state);
            }
        }
    }

    /// Create an empty registry (used as fallback when map loading fails).
    pub fn empty() -> Self {
        OverlayTypeRegistry {
            names: Vec::new(),
            flags: Vec::new(),
            alpha_images: Vec::new(),
            images: Vec::new(),
            cliff_back_impassability: 0,
            cliff_back_rock: None,
            wall_mask: Box::new([0u64; 1024]),
            wall_or_crate_mask: Box::new([u64::MAX; 1024]),
        }
    }

    /// 65536-bit mask of overlay IDs with `wall == true`.
    #[inline]
    pub fn wall_mask(&self) -> &[u64; 1024] {
        &self.wall_mask
    }

    /// 65536-bit mask of overlay IDs that are walls, crates, or unregistered.
    #[inline]
    pub fn wall_or_crate_mask(&self) -> &[u64; 1024] {
        &self.wall_or_crate_mask
    }

    /// The scenario's `CliffBackImpassability=` byte, which gates the
    /// CliffBack neighbour reads of every RecalcAttributes.
    pub fn cliff_back_impassability(&self) -> u8 {
        self.cliff_back_impassability
    }

    /// The Rock row the early overlay branch of RecalcAttributes writes behind
    /// a cliff, when `CliffBackImpassability=2`.
    pub fn cliff_back_rock(&self) -> Option<&crate::rules::terrain_rules::LandTypeSemantics> {
        self.cliff_back_rock.as_ref()
    }

    /// AlphaImage strings retained by the allocated OverlayType entries.
    pub(crate) fn alpha_images(&self) -> impl Iterator<Item = &str> {
        self.alpha_images.iter().map(String::as_str)
    }

    /// Look up the name for an overlay ID. Returns None if out of range.
    pub fn name(&self, overlay_id: OverlayId) -> Option<&str> {
        self.names
            .get(usize::from(overlay_id))
            .filter(|s| !s.is_empty())
            .map(|s| s.as_str())
    }

    /// Look up the rendering flags for an overlay ID.
    #[inline]
    pub fn flags(&self, overlay_id: OverlayId) -> Option<&OverlayTypeFlags> {
        self.flags.get(usize::from(overlay_id))
    }

    /// Look up flags by overlay name (case-sensitive).
    pub fn flags_by_name(&self, name: &str) -> Option<&OverlayTypeFlags> {
        self.names
            .iter()
            .position(|n| n == name)
            .and_then(|i| self.flags.get(i))
    }

    /// VERA-only, experimental (`docs/en/picture-model-art.md`): the art section
    /// overlay type `name` reads its image through (its rules `Image=`, else
    /// its own name) and that section's `Picture=`, when it declares one. Such
    /// an overlay's frames are the picture's and its SHP is never opened.
    pub fn declared_picture<'a>(
        &self,
        name: &str,
        art: &'a crate::rules::art_data::ArtRegistry,
    ) -> Option<(&'a str, &'a crate::rules::art_data::PictureDecl)> {
        let index = self
            .names
            .iter()
            .position(|id| id.eq_ignore_ascii_case(name))?;
        let image = self.images.get(index).map_or("", |image| image.image());
        art.resolve_declared_picture(&self.names[index], image)
    }

    /// Look up overlay_id by name (case-insensitive). Returns None if not found
    /// or if its index is the reserved wide-pack sentinel.
    pub fn id_for_name(&self, name: &str) -> Option<OverlayId> {
        self.names
            .iter()
            .position(|n| n.eq_ignore_ascii_case(name))
            .and_then(|i| OverlayId::try_from(i).ok())
            .filter(|&id| id != NO_OVERLAY_ID)
    }

    /// Stock flat Riparius overlay variants (`TIB01..TIB12`) in registry order.
    ///
    /// gamemd's no-overlay TIBTRE placement picks one of these 12 entries using
    /// the Riparius image index plus `RandomRanged(0, 0xB)`. The returned IDs
    /// come from the parsed registry positions and require `Tiberium=yes`, so no
    /// internal overlay IDs are baked into Rust.
    #[cfg(any(test, feature = "test-support"))]
    pub fn stock_flat_riparius_variant_ids(&self) -> Option<[OverlayId; 12]> {
        let mut ids: Vec<OverlayId> = Vec::with_capacity(STOCK_FLAT_RIPARIUS_VARIANT_COUNT);
        let mut found = [false; STOCK_FLAT_RIPARIUS_VARIANT_COUNT];

        for (idx, name) in self.names.iter().enumerate() {
            let Some(variant) = stock_flat_riparius_variant_index(name) else {
                continue;
            };
            if found[variant] || !self.flags.get(idx).is_some_and(|flags| flags.tiberium) {
                return None;
            }
            found[variant] = true;
            ids.push(OverlayId::try_from(idx).ok()?);
        }

        if !found.iter().all(|present| *present) {
            return None;
        }

        ids.try_into().ok()
    }

    /// The pointer retained by TiberiumRead721C5C..721CD6 names the Overlay
    /// object's constructor ordinal (+294), not its name or current flags.
    fn tiberium_image_base(&self, ty: &TiberiumType) -> Result<i32, TiberiumImageError> {
        let base = ty
            .image()
            .base_overlay()
            .ok_or(TiberiumImageError::UnboundImage(ty.id))? as i32;
        self.tiberium_image_slot(base)?;
        Ok(base)
    }

    fn tiberium_image_slot(&self, ordinal: i32) -> Result<OverlayId, TiberiumImageError> {
        let id = OverlayId::try_from(ordinal)
            .map_err(|_| TiberiumImageError::MissingOverlay(ordinal))?;
        self.name(id)
            .ok_or(TiberiumImageError::MissingOverlay(ordinal))?;
        Ok(id)
    }

    /// PlaceTiberium48725C..487286: select exactly one physical slot after
    /// the caller draws RandomRanged(0,11). Neither name nor Tiberium flag is
    /// tested. Do not eagerly validate the other eleven possible selections.
    pub fn tiberium_placement_overlay_id(
        &self,
        ty: &TiberiumType,
        variant: u32,
    ) -> Result<OverlayId, TiberiumImageError> {
        let base = self.tiberium_image_base(ty)?;
        self.tiberium_image_slot(base.wrapping_add(variant as i32))
    }

    /// Fixture convenience only. Runtime selects and checks one slot after
    /// its RNG draw, never eagerly validates the twelve possible outcomes.
    #[cfg(any(test, feature = "test-support"))]
    pub fn flat_tiberium_variant_ids(
        &self,
        ty: &TiberiumType,
    ) -> Result<[OverlayId; 12], TiberiumImageError> {
        let mut slots = [0; 12];
        for (variant, slot) in slots.iter_mut().enumerate() {
            *slot = self.tiberium_placement_overlay_id(ty, variant as u32)?;
        }
        Ok(slots)
    }

    /// OverlayToTiberiumIndex5FDD20: flag gate, then ordered pointer/range
    /// reads. Flagged misses return slot0. gamemd faults on a reached null
    /// Image (`[pImage+0x294]`); an inert entry is skipped instead, and a miss
    /// whose slot0 is inert or absent is no Tiberium at all.
    pub fn tiberium_type_for_overlay(
        &self,
        tiberium_types: &TiberiumTypeRegistry,
        overlay_id: OverlayId,
    ) -> Result<Option<TiberiumTypeId>, TiberiumImageError> {
        let flags = self
            .flags(overlay_id)
            .ok_or(TiberiumImageError::MissingOverlay(i32::from(overlay_id)))?;
        if !flags.tiberium {
            return Ok(None);
        }
        let ordinal = i32::from(overlay_id);
        for ty in tiberium_types.types() {
            if ty.is_inert() {
                continue;
            }
            let base = self.tiberium_image_base(ty)?;
            let primary_end = base.wrapping_add(ty.image().primary_count());
            let extra_end = primary_end.wrapping_add(ty.image().slope_count());
            if (base..primary_end).contains(&ordinal) || (primary_end..extra_end).contains(&ordinal)
            {
                return Ok(Some(ty.id));
            }
        }
        Ok(tiberium_types.live(TiberiumTypeId(0)).map(|ty| ty.id))
    }

    /// Speculative atlas prefetch, not a native read. Only return available
    /// slots; an unused null or truncated possible range must not reject a map.
    /// Actual placement/drawing checks its single reached slot separately.
    pub fn tiberium_display_variant_ids(&self, ty: &TiberiumType) -> std::ops::Range<usize> {
        let Some(base) = ty.image().base_overlay().map(|base| base as usize) else {
            return 0..0;
        };
        let limit = self.names.len().min(usize::from(u16::MAX) + 1);
        let count = ty
            .image()
            .primary_count()
            .saturating_add(ty.image().slope_count())
            .max(0) as usize;
        base.min(limit)..base.saturating_add(count).min(limit)
    }

    /// DrawOverlay47F860..47F8FD: classify the stored overlay, then use the
    /// retained primary/extra counts and signed cell-product remainder. The
    /// cell's density stays the SHP frame. Invalid native divisions/slots are
    /// explicit errors, never a fallback to the stored overlay's image.
    pub fn tiberium_display_overlay_id(
        &self,
        tiberium_types: &TiberiumTypeRegistry,
        overlay_id: OverlayId,
        rx: u16,
        ry: u16,
        slope: u8,
    ) -> Result<Option<OverlayId>, TiberiumImageError> {
        let Some(type_id) = self.tiberium_type_for_overlay(tiberium_types, overlay_id)? else {
            return Ok(None);
        };
        let ty = tiberium_types
            .get(type_id)
            .ok_or(TiberiumImageError::MissingType(type_id))?;
        let product = i32::from(rx as i16).wrapping_mul(i32::from(ry as i16));
        let offset = if slope == 0 {
            let divisor = ty.image().primary_count();
            if divisor <= 0 {
                return Err(TiberiumImageError::InvalidDivisor {
                    tiberium: ty.id,
                    field: "primary image",
                    value: divisor,
                });
            }
            product % divisor
        } else {
            // Keep the existing safety bound on malformed slope inputs.
            if slope > 4 {
                return Err(TiberiumImageError::InvalidSlope {
                    tiberium: ty.id,
                    slope,
                });
            }
            let divisor = ty.image().slope_count() / 4;
            if divisor <= 0 {
                return Err(TiberiumImageError::InvalidDivisor {
                    tiberium: ty.id,
                    field: "slope image",
                    value: divisor,
                });
            }
            ty.image()
                .primary_count()
                .wrapping_add((i32::from(slope) - 1).wrapping_mul(divisor))
                .wrapping_add(product % divisor)
        };
        let base = self.tiberium_image_base(ty)?;
        self.tiberium_image_slot(base.wrapping_add(offset))
            .map(Some)
    }

    /// Total number of registered overlay types.
    pub fn len(&self) -> usize {
        self.names.len()
    }

    /// Check if the registry is empty.
    pub fn is_empty(&self) -> bool {
        self.names.is_empty()
    }
}

#[cfg(any(test, feature = "test-support"))]
fn stock_flat_riparius_variant_index(name: &str) -> Option<usize> {
    let prefix = name.get(..3)?;
    if !prefix.eq_ignore_ascii_case("TIB") {
        return None;
    }
    let suffix = name.get(3..)?;
    if suffix.len() != 2 {
        return None;
    }
    let variant = suffix.parse::<usize>().ok()?;
    (1..=STOCK_FLAT_RIPARIUS_VARIANT_COUNT)
        .contains(&variant)
        .then_some(variant - 1)
}

fn parse_land_type(value: &str) -> Option<LandType> {
    LandType::ALL
        .into_iter()
        .find(|land_type| value.eq_ignore_ascii_case(land_type.section_name()))
}

/// Exact predicate for RecalcAttributes' early overlay-Land branch.
pub fn uses_early_recalc_land_branch(flags: &OverlayTypeFlags) -> bool {
    flags.land == LandType::Wall || flags.land == LandType::Railroad || flags.no_use_tile_land_type
}

/// Whether RecalcAttributes removes this resource overlay object/index/data.
pub fn clears_tiberium_on_slope(flags: &OverlayTypeFlags, slope_type: u8) -> bool {
    flags.tiberium && slope_type != 0 && (uses_early_recalc_land_branch(flags) || slope_type >= 5)
}

/// Cell land retained by the current RecalcAttributes invocation.
///
/// The early branch copies overlay Land before it removes a sloped resource,
/// so that invocation keeps the copied land even though the overlay pointer is
/// gone. A normal/nonclaiming resource removed on slope 5+ restores tile land.
pub fn retained_overlay_land(flags: &OverlayTypeFlags, slope_type: u8) -> Option<LandType> {
    let uses_early_branch = uses_early_recalc_land_branch(flags);
    if clears_tiberium_on_slope(flags, slope_type) && !uses_early_branch {
        return None;
    }
    (uses_early_branch || flags.tiberium).then_some(flags.land)
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn test_sparse_overlay_types() {
        let text: &str = "\
[OverlayTypes]
0=GASAND
1=GEM01
5=BRIDGE
10=BIGFENCE
";
        let ini: IniFile = IniFile::from_str(text);
        let reg: OverlayTypeRegistry = OverlayTypeRegistry::from_ini(&ini, None);
        // Keys sorted by numeric value, compacted to 0-based sequential indices.
        assert_eq!(reg.len(), 4);
        assert_eq!(reg.name(0), Some("GASAND"));
        assert_eq!(reg.name(1), Some("GEM01"));
        assert_eq!(reg.name(2), Some("BRIDGE"));
        assert_eq!(reg.name(3), Some("BIGFENCE"));
        assert_eq!(reg.name(4), None);
    }

    #[test]
    fn test_parse_reduced_zone_overlay_flags() {
        let text: &str = "\
[OverlayTypes]
0=SANDBAG
1=ROCKOVL
2=RUBBLE
[Clear]
Wheel=100%
[Rock]
Wheel=0%
[SANDBAG]
Crushable=yes
Wall=yes
Land=Clear
[ROCKOVL]
Land=Rock
IsARock=yes
[RUBBLE]
IsRubble=yes
";
        let ini: IniFile = IniFile::from_str(text);
        let reg: OverlayTypeRegistry = OverlayTypeRegistry::from_ini(&ini, None);

        let sandbag = reg.flags(0).expect("sandbag flags");
        assert!(sandbag.crushable);
        assert!(sandbag.wall);
        assert!(!sandbag.land_wheel_speed_zero);

        let rock = reg.flags(1).expect("rock flags");
        assert!(rock.is_a_rock);
        assert!(rock.land_wheel_speed_zero);

        let rubble = reg.flags(2).expect("rubble flags");
        assert!(rubble.is_rubble);
    }

    #[test]
    fn gsi_04_04_tiberium_forces_land_before_final_wheel_lookup() {
        let ini = IniFile::from_str(
            "\
[OverlayTypes]
0=ORE
[Clear]
Wheel=100%
[Tiberium]
Wheel=0%
[ORE]
Tiberium=yes
Land=Clear
NoUseTileLandType=no
",
        );
        let reg = OverlayTypeRegistry::from_ini(&ini, None);
        let flags = reg.flags(0).expect("ore flags");

        assert!(flags.tiberium);
        assert_eq!(flags.land, LandType::Tiberium);
        assert!(!flags.no_use_tile_land_type);
        assert!(flags.land_wheel_speed_zero);
        assert_eq!(
            flags.land_speed_costs.expect("Tiberium speed row").wheel,
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
        );
    }

    #[test]
    fn gsi_04_04_overlay_land_retention_matches_recalc_attributes() {
        let mut ordinary = OverlayTypeFlags {
            land: LandType::Road,
            no_use_tile_land_type: false,
            ..OverlayTypeFlags::default()
        };
        assert_eq!(retained_overlay_land(&ordinary, 0), None);

        ordinary.no_use_tile_land_type = true;
        assert!(uses_early_recalc_land_branch(&ordinary));
        assert_eq!(retained_overlay_land(&ordinary, 0), Some(LandType::Road));

        for land in [LandType::Wall, LandType::Railroad] {
            let flags = OverlayTypeFlags {
                land,
                no_use_tile_land_type: false,
                ..OverlayTypeFlags::default()
            };
            assert!(uses_early_recalc_land_branch(&flags));
            assert_eq!(retained_overlay_land(&flags, 0), Some(land));
        }

        let resource = OverlayTypeFlags {
            tiberium: true,
            land: LandType::Tiberium,
            no_use_tile_land_type: false,
            ..OverlayTypeFlags::default()
        };
        assert_eq!(
            retained_overlay_land(&resource, 4),
            Some(LandType::Tiberium)
        );
        assert_eq!(
            retained_overlay_land(&resource, 1),
            Some(LandType::Tiberium)
        );
        assert_eq!(retained_overlay_land(&resource, 5), None);

        let stock_default = OverlayTypeFlags {
            tiberium: true,
            land: LandType::Tiberium,
            ..OverlayTypeFlags::default()
        };
        assert_eq!(
            [0, 1, 4, 5].map(|slope| retained_overlay_land(&stock_default, slope)),
            [Some(LandType::Tiberium); 4]
        );

        for land in [LandType::Wall, LandType::Railroad] {
            let authoritative = OverlayTypeFlags {
                tiberium: true,
                land,
                no_use_tile_land_type: false,
                ..OverlayTypeFlags::default()
            };
            assert_eq!(retained_overlay_land(&authoritative, 0), Some(land));
            assert_eq!(retained_overlay_land(&authoritative, 1), Some(land));
        }
    }

    /// Retail rulesmd `[OverlayTypes]` puts each resource family exactly at
    /// the compact slots the native ranges hard-code, so a retail overlay
    /// resolves to the Tiberium whose `Image=` selects its range. Overlay 168,
    /// which Dustbowl places, is the rock SROCK01, not ore.
    #[test]
    #[ignore = "slow; CI runs it"]
    fn retail_overlay_types_fill_the_native_tiberium_ranges() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let overlays = OverlayTypeRegistry::from_ini(&rules, None);
        let tiberiums = TiberiumTypeRegistry::from_ini(&rules);
        for (slot, first, last) in [
            (0, "TIB01", "TIB20"),
            (1, "GEM01", "GEM12"),
            (2, "TIB2_01", "TIB2_20"),
            (3, "TIB3_01", "TIB3_20"),
        ] {
            let ty = tiberiums.get(TiberiumTypeId(slot)).unwrap();
            let first_id = ty.image().base_overlay().unwrap();
            let last_id =
                first_id + (ty.image().primary_count() + ty.image().slope_count()) as u32 - 1;
            for (overlay_id, name) in [(first_id, first), (last_id, last)] {
                let overlay_id = u16::try_from(overlay_id).unwrap();
                assert_eq!(overlays.name(overlay_id), Some(name), "slot {slot}");
                assert_eq!(
                    overlays
                        .tiberium_type_for_overlay(&tiberiums, overlay_id)
                        .unwrap(),
                    Some(ty.id)
                );
            }
        }
        assert_eq!(overlays.name(168), Some("SROCK01"));
        assert_eq!(
            overlays.tiberium_type_for_overlay(&tiberiums, 168),
            Ok(None)
        );
    }

    #[test]
    fn overlay_y_draw_bias_matches_the_native_predicate() {
        // The binary biases Tiberium / Wall / Crate overlays by -12 and nothing
        // else. -15 (half a cell height) is the caller's cell-centre term, not
        // this one, so folding it in here double-counts by 3px on every ore
        // cell, wall and crate on screen.
        for flags in [
            OverlayTypeFlags {
                tiberium: true,
                ..OverlayTypeFlags::default()
            },
            OverlayTypeFlags {
                wall: true,
                ..OverlayTypeFlags::default()
            },
            OverlayTypeFlags {
                crate_type: true,
                ..OverlayTypeFlags::default()
            },
        ] {
            assert_eq!(flags.y_draw_offset(), -12.0);
        }

        // Bridges, rocks and the rest sit flat on the cell; Land=Railroad
        // tracks sit one pixel higher (0x005FDCFE).
        assert_eq!(OverlayTypeFlags::default().y_draw_offset(), 0.0);
        assert_eq!(
            OverlayTypeFlags {
                land: LandType::Railroad,
                ..OverlayTypeFlags::default()
            }
            .y_draw_offset(),
            -1.0
        );
        assert_eq!(
            OverlayTypeFlags {
                bridge_deck: true,
                ..OverlayTypeFlags::default()
            }
            .y_draw_offset(),
            0.0
        );
        // IsVeins= is not part of the native predicate.
        assert_eq!(
            OverlayTypeFlags {
                is_veins: true,
                ..OverlayTypeFlags::default()
            }
            .y_draw_offset(),
            0.0
        );
    }

    #[test]
    fn radar_color_reads_through_read_color_rgb() {
        let ini = IniFile::from_str(
            "[OverlayTypes]\n0=A\n1=B\n2=C\n\
             [A]\nRadarColor=220,200,0\n[B]\nRadarColor=220 ,200,0\n[C]\nWall=yes\n",
        );
        let reg = OverlayTypeRegistry::from_ini(&ini, None);
        assert_eq!(reg.flags(0).unwrap().radar_color, Some([220, 200, 0]));
        // A scan that stops early keeps the constructor's black.
        assert_eq!(reg.flags(1).unwrap().radar_color, Some([0, 0, 0]));
        assert_eq!(reg.flags(2).unwrap().radar_color, None);
    }
    #[test]
    fn only_the_two_bands_get_their_channels_reordered() {
        let rgb = [10, 20, 30];
        // Straight through outside the bands.
        assert_eq!(overlay_radar_channel_order(0x00, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x7E, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x8B, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x92, rgb), rgb);
        assert_eq!(overlay_radar_channel_order(0x9F, rgb), rgb);
        // Green and blue swap inside them, edges included.
        for id in [0x7F, 0x8A, 0x93, 0x9E] {
            assert_eq!(
                overlay_radar_channel_order(id, rgb),
                [10, 30, 20],
                "id {id:#04x} sits in a swapped band"
            );
        }
    }
}
