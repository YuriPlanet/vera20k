//! Terrain land-type semantics parsed from rules.ini / rulesmd.ini.
//!
//! This module converts raw TMP terrain bytes to the twelve YR `LandType`s and,
//! when available, parses each land type's rules section for buildability and
//! per-SpeedType costs. A cell keeps only its `LandType` (`CellClass+0xEC`);
//! everything else about its land is asked of that value or of this table.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::locomotor_type::SpeedType;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{
    MaskedX87Chop53 as X, MaskedX87Ordering, NativeF32Bits, NativeF64Bits,
};

/// Canonical YR land types in their native numeric order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
#[repr(u8)]
pub enum LandType {
    Clear = 0,
    Road = 1,
    Water = 2,
    Rock = 3,
    Wall = 4,
    Tiberium = 5,
    Beach = 6,
    Rough = 7,
    Ice = 8,
    Railroad = 9,
    Tunnel = 10,
    Weeds = 11,
}

impl LandType {
    pub const ALL: [Self; 12] = [
        Self::Clear,
        Self::Road,
        Self::Water,
        Self::Rock,
        Self::Wall,
        Self::Tiberium,
        Self::Beach,
        Self::Rough,
        Self::Ice,
        Self::Railroad,
        Self::Tunnel,
        Self::Weeds,
    ];

    pub const fn as_index(self) -> u8 {
        self as u8
    }

    pub const fn section_name(self) -> &'static str {
        match self {
            Self::Clear => "Clear",
            Self::Road => "Road",
            Self::Water => "Water",
            Self::Rock => "Rock",
            Self::Wall => "Wall",
            Self::Tiberium => "Tiberium",
            Self::Beach => "Beach",
            Self::Rough => "Rough",
            Self::Ice => "Ice",
            Self::Railroad => "Railroad",
            Self::Tunnel => "Tunnel",
            Self::Weeds => "Weeds",
        }
    }

    pub const fn from_index(value: u8) -> Option<Self> {
        Some(match value {
            0 => Self::Clear,
            1 => Self::Road,
            2 => Self::Water,
            3 => Self::Rock,
            4 => Self::Wall,
            5 => Self::Tiberium,
            6 => Self::Beach,
            7 => Self::Rough,
            8 => Self::Ice,
            9 => Self::Railroad,
            10 => Self::Tunnel,
            11 => Self::Weeds,
            _ => return None,
        })
    }
}

/// Native TMP terrain byte to canonical land-type table.
///
/// Retail provenance: subtile land type — `IsometricTileTypeClass::GetSubtileLandType`
/// @ `0x00544BE0`, indexing the 16-dword table at `0x008288E4` with the subtile
/// record's byte `+0x29`. Entry-for-entry identical to this array
/// (`[0, 8, 8, 8, 8, 10, 9, 3, 3, 2, 6, 1, 1, 0, 7, 3]` in `LandType` indices).
///
/// VERA-internal, gamemd has no equivalent: the bounds check in
/// [`tmp_terrain_to_land_type`]. Native reads the byte with `MOVSX` at
/// 0x00544C05 and indexes without a range test, so a terrain byte outside
/// 0..=15 — including `0x80`..=`0xFF`, which index *backwards* from the table —
/// reads whatever lies around it. Whether any retail `.tmp` carries such a byte
/// is UNCHECKED; the guard makes VERA answer `Clear` where gamemd would answer
/// with adjacent data.
pub const TMP_TERRAIN_TO_LAND_TYPE: [LandType; 16] = [
    LandType::Clear,
    LandType::Ice,
    LandType::Ice,
    LandType::Ice,
    LandType::Ice,
    LandType::Tunnel,
    LandType::Railroad,
    LandType::Rock,
    LandType::Rock,
    LandType::Water,
    LandType::Beach,
    LandType::Road,
    LandType::Road,
    LandType::Clear,
    LandType::Rough,
    LandType::Rock,
];

/// Convert a raw TMP terrain byte to its canonical YR land type.
pub fn tmp_terrain_to_land_type(tmp_terrain_type: u8) -> LandType {
    TMP_TERRAIN_TO_LAND_TYPE
        .get(tmp_terrain_type as usize)
        .copied()
        .unwrap_or(LandType::Clear)
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct SpeedCostProfile {
    pub foot: Option<NativeF32Bits>,
    pub track: Option<NativeF32Bits>,
    pub wheel: Option<NativeF32Bits>,
    pub float: Option<NativeF32Bits>,
    pub amphibious: Option<NativeF32Bits>,
    pub float_beach: Option<NativeF32Bits>,
    pub hover: Option<NativeF32Bits>,
    pub winged: Option<NativeF32Bits>,
}

impl SpeedCostProfile {
    /// The image's untouched global row, including Winged. Unbound derived
    /// cell metadata remains distinguishable through Default's None fields.
    pub const ZERO: Self = Self {
        foot: Some(NativeF32Bits::POSITIVE_ZERO),
        track: Some(NativeF32Bits::POSITIVE_ZERO),
        wheel: Some(NativeF32Bits::POSITIVE_ZERO),
        float: Some(NativeF32Bits::POSITIVE_ZERO),
        amphibious: Some(NativeF32Bits::POSITIVE_ZERO),
        float_beach: Some(NativeF32Bits::POSITIVE_ZERO),
        hover: Some(NativeF32Bits::POSITIVE_ZERO),
        winged: Some(NativeF32Bits::POSITIVE_ZERO),
    };

    #[inline]
    pub fn cost_for_speed_type(&self, speed_type: SpeedType) -> Option<NativeF32Bits> {
        match speed_type {
            SpeedType::Invalid => None,
            SpeedType::Foot => self.foot,
            SpeedType::Track => self.track,
            SpeedType::Wheel => self.wheel,
            SpeedType::Float => self.float,
            SpeedType::Amphibious => self.amphibious,
            SpeedType::FloatBeach => self.float_beach,
            SpeedType::Hover => self.hover,
            SpeedType::Winged => self.winged,
        }
    }

    /// Drive4B3CA3 / Ship6A32F2 widen the stored binary32 row. Keep its
    /// fraction and sign; FootSetSpeedFraction4D3710 owns the later zero floor.
    #[inline]
    pub fn native_speed_multiplier_for(&self, speed_type: SpeedType) -> NativeF64Bits {
        let bits = self
            .cost_for_speed_type(speed_type)
            .unwrap_or(NativeF32Bits::ONE);
        let f = f32::from_bits(bits.bits());
        if f.is_finite() {
            let clamped = if f > 1.0f32 {
                NativeF64Bits::ONE
            } else {
                NativeF64Bits::from_bits((f as f64).to_bits())
            };
            #[cfg(debug_assertions)]
            {
                let value = X::load_f32(bits);
                let slow = if X::compare(value, X::load_i32(1)) == MaskedX87Ordering::Greater {
                    NativeF64Bits::ONE
                } else {
                    X::store_f64_masked_chop(value)
                };
                debug_assert_eq!(clamped, slow);
            }
            return clamped;
        }
        let value = X::load_f32(bits);
        if X::compare(value, X::load_i32(1)) == MaskedX87Ordering::Greater {
            NativeF64Bits::ONE
        } else {
            X::store_f64_masked_chop(value)
        }
    }

    /// Fixed-point projection for callers that need it. Entry/zone predicates
    /// and Drive/Ship use the native bits, so fixed precision or saturation
    /// cannot turn a nonzero row into an impassable cell.
    pub fn speed_multiplier_for(&self, speed_type: SpeedType) -> SimFixed {
        SimFixed::saturating_from_num(f64::from_bits(
            self.native_speed_multiplier_for(speed_type).bits(),
        ))
    }
}

/// Shared native 1% comparison in RecalcZoneType483D57, RMG classification
/// and UnitWhatAction7400A1. The double at7E3808 differs from a stored 1% f32.
/// Callers retain their own strict or inclusive branch, including unordered.
pub fn compare_speed_to_one_percent(speed: NativeF32Bits) -> MaskedX87Ordering {
    X::compare(
        X::load_f32(speed),
        X::load_f64(NativeF64Bits::from_bits(0x3f84_7ae1_47ae_147b)),
    )
}

/// One land type's rules row: its `Buildable=` and SpeedType rows as the
/// native reader stores them, plus VERA's ground-walk block for that land.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct LandTypeSemantics {
    pub buildable: bool,
    /// VERA's ground-walk block (`ResolvedTerrainCell::ground_walk_blocked`):
    /// true for Water, Rock and Wall. Neither an INI key nor a gamemd field;
    /// gamemd's movers read the SpeedType rows instead.
    pub ground_blocked: bool,
    pub speed_costs: SpeedCostProfile,
}

impl LandTypeSemantics {
    #[inline]
    pub fn cost_for_speed_type(&self, speed_type: SpeedType) -> Option<NativeF32Bits> {
        self.speed_costs.cost_for_speed_type(speed_type)
    }

    /// The row of a land type no rules layer authors: the native reader skips
    /// it (see [`parse_speed_costs`]), so it keeps the image's zeros, every
    /// SpeedType row 0.0 and not `Buildable`. `ground_blocked` keeps its land
    /// value, while the untouched native Winged slot also stays zero.
    fn zero(land_type: LandType) -> Self {
        Self {
            buildable: false,
            ground_blocked: ground_blocked(land_type),
            speed_costs: SpeedCostProfile::ZERO,
        }
    }
}

/// VERA's ground-walk block for a land type: Water, Rock and Wall.
const fn ground_blocked(land_type: LandType) -> bool {
    matches!(land_type, LandType::Water | LandType::Rock | LandType::Wall)
}

/// The scenario's land-type table (`0x0089EA40`): one row per `LandType`,
/// read from its section or, for an unauthored section, the zero row.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TerrainRules {
    rows: [LandTypeSemantics; LandType::ALL.len()],
    /// The map's ground as the original has it: road ramps with the slope in
    /// their files and no deck height of its own for a high bridge. Follows
    /// [`RuleSet::recording`], which is saved and hashed, so neither is this.
    ///
    /// [`RuleSet::recording`]: crate::rules::ruleset::RuleSet::recording
    #[serde(skip)]
    original_ground: bool,
}

impl std::hash::Hash for TerrainRules {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.rows.hash(state);
    }
}

impl Default for TerrainRules {
    /// The table before any rules layer is read: every row zero.
    fn default() -> Self {
        Self {
            rows: LandType::ALL.map(LandTypeSemantics::zero),
            original_ground: false,
        }
    }
}

impl TerrainRules {
    pub fn original_ground(&self) -> bool {
        self.original_ground
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_original_ground_for_test(&mut self, original: bool) {
        self.original_ground = original;
    }

    pub(super) fn follow_recording(
        &mut self,
        recording: Option<crate::rules::recording_rules::RecordingRules>,
    ) {
        self.original_ground = recording.is_some();
    }

    /// On the ice variant, use the spare naval speed column for icebreakers.
    /// Keep the ordinary ship cost on every other surface, including beach.
    pub(crate) fn prepare_icebreaker_speeds(&mut self) {
        for row in &mut self.rows {
            row.speed_costs.float_beach = row.speed_costs.float;
        }
        self.rows[usize::from(LandType::Ice.as_index())].speed_costs.float_beach =
            Some(NativeF32Bits::from_bits(0.4_f32.to_bits()));
    }

    pub fn from_ini(ini: &IniFile) -> Self {
        let mut rules = Self::default();
        rules.apply_pass(ini);
        rules
    }

    /// Process668ED8 -> ReadSpeedTypeLandTypeTable674000. A reached section
    /// replaces the whole row using literal defaults; absent sections retain.
    /// TypeReset6686C0 leaves the process table alive. SaveMisc67F87D and
    /// LoadMisc67FAF1 serialize it independently of RulesClass and type arrays.
    pub fn apply_pass(&mut self, ini: &IniFile) {
        for land in LandType::ALL {
            if let Some(section) = ini.section(land.section_name()) {
                self.rows[usize::from(land.as_index())] = build_semantics(land, section);
            }
        }
    }

    pub(crate) fn valid_saved_state(&self) -> bool {
        LandType::ALL.into_iter().all(|land| {
            let row = self.row(land);
            row.ground_blocked == ground_blocked(land)
                && [
                    SpeedType::Foot,
                    SpeedType::Track,
                    SpeedType::Wheel,
                    SpeedType::Hover,
                    SpeedType::Winged,
                    SpeedType::Float,
                    SpeedType::Amphibious,
                    SpeedType::FloatBeach,
                ]
                .into_iter()
                .all(|speed| row.cost_for_speed_type(speed).is_some())
        })
    }

    /// The row of `land_type`: its section's, or the zero row.
    #[inline]
    pub fn row(&self, land_type: LandType) -> &LandTypeSemantics {
        &self.rows[usize::from(land_type.as_index())]
    }

    /// [`Self::row`] for a `CellClass+0xEC` value; `None` only for a value
    /// outside the twelve land types.
    #[inline]
    pub fn semantics_for_land_type(&self, land_type: u8) -> Option<&LandTypeSemantics> {
        LandType::from_index(land_type).map(|land_type| self.row(land_type))
    }
}

fn build_semantics(land_type: LandType, section: &IniSection) -> LandTypeSemantics {
    let speed_costs = parse_speed_costs(section);
    LandTypeSemantics {
        buildable: section.read_bool("Buildable", false),
        ground_blocked: ground_blocked(land_type),
        speed_costs,
    }
}

/// The seven authored per-SpeedType rows of one land-type section.
///
/// Retail provenance: land-type speed table —
/// `RulesClass::ReadSpeedTypeLandTypeTable` @ `0x00674000`, filling the twelve
/// 36-byte rows at `0x0089EA40`. The native row is nine dwords: `Foot`, `Track`,
/// `Wheel`, `Hover`, a **`Winged` slot hard-stored as `1.0`** (`MOV dword ptr
/// [EBX + 0xC], 0x3F800000` @ `0x00674148`, never read from INI), `Float`, `Amphibious`, `FloatBeach`, and
/// the `Buildable` byte. Every value goes through `CCINIClass::ReadDouble`
/// @ `0x005283D0` — `sscanf("%f")`, then `× 0.01` when `strchr` finds a `%`
/// (0x00528576) — with a default of `1.0`, and is then capped by
/// `if (1.0 <= value) value = 1.0`. A missing key inside a present section
/// resolves to full speed.
///
/// A missing *section* does not: the native loop skips the whole row when
/// `INIClass::FindSectionByName` returns 0 (`JZ` at `0x00674022`), and the
/// block at `0x0089EA40` is zero-filled in the image, so an unauthored land
/// type is impassable to every SpeedType and not `Buildable`.
/// [`TerrainRules`] answers that zero row for it.
fn parse_speed_costs(section: &IniSection) -> SpeedCostProfile {
    SpeedCostProfile {
        hover: parse_cost(section, "Hover"),
        foot: parse_cost(section, "Foot"),
        track: parse_cost(section, "Track"),
        wheel: parse_cost(section, "Wheel"),
        winged: Some(NativeF32Bits::ONE),
        float: parse_cost(section, "Float"),
        amphibious: parse_cost(section, "Amphibious"),
        float_beach: parse_cost(section, "FloatBeach"),
    }
}

/// ReadDouble5283D0 uses its native percent parser, then674000 caps above
/// one and stores binary32. Negative finite rows remain negative. Preserve the
/// previous safe zero policy for nonfinite negative/NaN input; no native trap
/// or uninitialized parser result is invented for malformed rules.
fn parse_cost(section: &IniSection, key: &str) -> Option<NativeF32Bits> {
    let value = section.read_double(key, 1.0);
    let value = if value >= 1.0 {
        1.0
    } else if value.is_finite() {
        value
    } else {
        0.0
    };
    Some(X::store_f32_masked_chop(X::load_f64(
        NativeF64Bits::from_bits(value.to_bits()),
    )))
}

/// Synthetic cell fixtures go through the same native numeric reader; they
/// do not maintain a second percent-to-binary32 conversion.
#[cfg(any(test, feature = "test-support"))]
pub fn test_speed_percent(percent: impl std::fmt::Display) -> NativeF32Bits {
    let mut section = IniSection::new("fixture".into());
    section.set("speed", &format!("{percent}%"));
    parse_cost(&section, "speed").unwrap()
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::util::fixed_math::SIM_ONE;

    #[test]
    fn fractional_land_speed_survives_rules_layers_and_absent_keys_reset() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[Clear]\nTrack=25%\nWheel=40%\nBuildable=yes\n\
             [OverlayTypes]\n0=LANDOVERLAY\n[LANDOVERLAY]\nLand=Clear\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[Clear]\nTrack=0.5%\n[Ice]\nTrack=-0.5%\n"),
        );
        let processed = layers.process().unwrap();
        let rules = RuleSet::from_processed_rules(&processed).unwrap();
        let clear = rules.terrain_rules.row(LandType::Clear);
        let track = clear.speed_costs.speed_multiplier_for(SpeedType::Track);
        assert!(
            track > SimFixed::ZERO,
            "a positive fractional row must remain passable"
        );
        assert!(track < SimFixed::from_num(0.01));
        assert_eq!(
            clear.speed_costs.speed_multiplier_for(SpeedType::Wheel),
            SIM_ONE
        );
        assert!(
            !clear.buildable,
            "a reached row uses the literal false Buildable default"
        );
        assert_eq!(
            rules.overlay_registry().flags(0).unwrap().land_speed_costs,
            Some(clear.speed_costs),
            "overlay projections must use the same retained land table"
        );
        assert!(
            rules
                .terrain_rules
                .row(LandType::Tunnel)
                .speed_costs
                .winged
                .unwrap()
                .is_zero()
        );
        assert!(
            f64::from_bits(
                rules
                    .terrain_rules
                    .row(LandType::Ice)
                    .speed_costs
                    .native_speed_multiplier_for(SpeedType::Track)
                    .bits()
            ) < 0.0
        );
        let bytes = crate::util::save_codec::serialize(&processed).unwrap();
        let restored = crate::util::save_codec::deserialize(&bytes).unwrap();
        let restored_rules = RuleSet::from_processed_rules(&restored).unwrap();
        assert_eq!(
            rules.simulation_config_hash(),
            restored_rules.simulation_config_hash()
        );
        let (_, trace) = restored.into_ini_and_native_type_construction_trace();
        let state = trace
            .into_registry_state_discarding_events()
            .destructive_reset();
        let empty = RulesLayerStack::new(IniFile::empty());
        let retained = empty
            .process_with_fixed_art_and_registry_state(&IniFile::empty(), state)
            .unwrap();
        let retained = RuleSet::from_processed_rules(&retained).unwrap();
        assert_eq!(retained.terrain_rules.row(LandType::Clear), clear);
        let fresh = RuleSet::from_rules_layers(&empty).unwrap();
        assert_eq!(retained.source_ini_hash(), fresh.source_ini_hash());
        assert_ne!(
            retained.simulation_config_hash(),
            fresh.simulation_config_hash()
        );
    }

    /// The sixteen dwords read out of `g_nTmpTerrainToLandTypeTable` at
    /// `0x008288E4`, in order, as raw `LandType` indices.
    const NATIVE_TMP_TERRAIN_TABLE: [u8; 16] = [0, 8, 8, 8, 8, 10, 9, 3, 3, 2, 6, 1, 1, 0, 7, 3];

    #[test]
    fn tmp_terrain_table_matches_the_native_dwords() {
        for (tmp_byte, native_index) in NATIVE_TMP_TERRAIN_TABLE.iter().copied().enumerate() {
            assert_eq!(
                tmp_terrain_to_land_type(tmp_byte as u8).as_index(),
                native_index,
                "TMP terrain byte {tmp_byte}"
            );
        }
    }

    #[test]
    fn winged_ignores_the_authored_rows() {
        // `RulesClass::ReadSpeedTypeLandTypeTable` stores 1.0 into the Winged
        // slot without reading INI, so no land-type section can slow an
        // aircraft down — including a section that zeroes every other row.
        let ini = IniFile::from_str("[Rock]\nFoot=0%\nTrack=0%\nWheel=0%\nHover=0%\nFloat=0%\n");
        let rock = TerrainRules::from_ini(&ini)
            .semantics_for_land_type(LandType::Rock.as_index())
            .copied()
            .expect("rock semantics");
        assert_eq!(
            rock.cost_for_speed_type(SpeedType::Foot),
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
        );
        assert_eq!(
            rock.cost_for_speed_type(SpeedType::Winged),
            Some(crate::util::native_x87::NativeF32Bits::ONE)
        );
        assert_eq!(
            rock.speed_costs.speed_multiplier_for(SpeedType::Winged),
            SIM_ONE
        );
    }

    #[test]
    fn an_authored_row_above_full_speed_caps_at_full_speed() {
        // The native reader's own cap: `if (1.0 <= value) value = 1.0`.
        let ini = IniFile::from_str("[Road]\nFoot=250%\nTrack=100%\n");
        let road = TerrainRules::from_ini(&ini)
            .semantics_for_land_type(LandType::Road.as_index())
            .copied()
            .expect("road semantics");
        assert_eq!(
            road.cost_for_speed_type(SpeedType::Foot),
            Some(crate::util::native_x87::NativeF32Bits::ONE)
        );
        // And an unauthored row defaults to full speed, not to zero.
        assert_eq!(
            road.cost_for_speed_type(SpeedType::Hover),
            Some(crate::util::native_x87::NativeF32Bits::ONE)
        );
    }

    #[test]
    fn terrain_rules_parse_known_sections_and_buildability() {
        let ini = IniFile::from_str(
            "[Clear]\nBuildable=yes\nFoot=100%\nTrack=100%\nWheel=100%\n\
             [Rough]\nBuildable=yes\nFoot=90%\nTrack=75%\nWheel=60%\n\
             [Water]\nBuildable=no\nFoot=0%\nTrack=0%\nFloat=100%\nHover=100%\n\
             [Rock]\nBuildable=no\nFoot=0%\nTrack=0%\n",
        );
        let terrain_rules = TerrainRules::from_ini(&ini);

        let clear = terrain_rules
            .semantics_for_land_type(0)
            .expect("clear semantics");
        assert!(clear.buildable);
        assert!(!clear.ground_blocked);
        assert_eq!(
            clear.cost_for_speed_type(SpeedType::Track),
            Some(crate::util::native_x87::NativeF32Bits::ONE)
        );

        let rough = terrain_rules
            .semantics_for_land_type(LandType::Rough.as_index())
            .expect("rough semantics");
        assert!(!rough.ground_blocked);
        assert_eq!(
            rough.cost_for_speed_type(SpeedType::Wheel),
            Some(crate::rules::terrain_rules::test_speed_percent(60))
        );
        assert_eq!(
            rough
                .speed_costs
                .native_speed_multiplier_for(SpeedType::Wheel)
                .bits(),
            0x3fe3_3333_2000_0000,
        );

        let water = terrain_rules
            .semantics_for_land_type(LandType::Water.as_index())
            .expect("water semantics");
        assert!(water.ground_blocked);
        assert!(!water.buildable);
        assert_eq!(
            water.cost_for_speed_type(SpeedType::Float),
            Some(crate::util::native_x87::NativeF32Bits::ONE)
        );
        assert_eq!(
            water.cost_for_speed_type(SpeedType::Track),
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
        );

        let rock = terrain_rules
            .semantics_for_land_type(LandType::Rock.as_index())
            .expect("rock semantics");
        assert!(rock.ground_blocked);
        assert_eq!(
            rock.cost_for_speed_type(SpeedType::Foot),
            Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
        );
    }

    #[test]
    fn a_missing_section_is_the_zero_row() {
        // `RulesClass::ReadSpeedTypeLandTypeTable @ 0x00674000` skips an
        // unauthored section (`JZ` at `0x00674022`), leaving the image's
        // zeros at `0x0089EA40`: every SpeedType row 0.0, not Buildable.
        let terrain_rules = TerrainRules::from_ini(&IniFile::from_str("[Clear]\nBuildable=yes\n"));
        let zero = SpeedCostProfile {
            foot: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            track: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            wheel: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            amphibious: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            float_beach: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            hover: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
            winged: Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO),
        };
        for land_type in LandType::ALL {
            let name = land_type.section_name();
            let row = terrain_rules
                .semantics_for_land_type(land_type.as_index())
                .unwrap_or_else(|| panic!("{name} row"));
            if land_type == LandType::Clear {
                // An authored section reads 1.0 for each absent key.
                assert!(row.buildable);
                assert_eq!(
                    row.cost_for_speed_type(SpeedType::Track),
                    Some(crate::util::native_x87::NativeF32Bits::ONE)
                );
                continue;
            }
            assert_eq!(row.speed_costs, zero, "{name}");
            assert!(!row.buildable, "{name}");
            assert_eq!(
                row.ground_blocked,
                matches!(land_type, LandType::Water | LandType::Rock | LandType::Wall),
                "{name}"
            );
        }
        assert!(terrain_rules.semantics_for_land_type(12).is_none());
    }

    #[test]
    fn gsi_04_04_reads_exactly_twelve_canonical_rows_with_native_defaults() {
        let mut text = String::new();
        for land_type in LandType::ALL {
            text.push_str(&format!(
                "[{}]\nFoot=0%\nTrack=125%\n{}",
                land_type.section_name(),
                if land_type == LandType::Clear {
                    ""
                } else {
                    "Buildable=yes\n"
                },
            ));
        }
        text.push_str("[Cliff]\nFoot=25%\nBuildable=yes\n");

        let terrain_rules = TerrainRules::from_ini(&IniFile::from_str(&text));
        for land_type in LandType::ALL {
            let row = terrain_rules
                .semantics_for_land_type(land_type.as_index())
                .unwrap_or_else(|| panic!("missing {} row", land_type.section_name()));
            assert_eq!(
                row.cost_for_speed_type(SpeedType::Foot),
                Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO)
            );
            assert_eq!(
                row.cost_for_speed_type(SpeedType::Track),
                Some(crate::util::native_x87::NativeF32Bits::ONE)
            );
            assert_eq!(
                row.cost_for_speed_type(SpeedType::Wheel),
                Some(crate::util::native_x87::NativeF32Bits::ONE)
            );
            assert_eq!(
                row.cost_for_speed_type(SpeedType::Hover),
                Some(crate::util::native_x87::NativeF32Bits::ONE)
            );
            assert_eq!(
                row.cost_for_speed_type(SpeedType::Winged),
                Some(crate::util::native_x87::NativeF32Bits::ONE)
            );
            assert_eq!(
                row.cost_for_speed_type(SpeedType::Float),
                Some(crate::util::native_x87::NativeF32Bits::ONE)
            );
            assert_eq!(
                row.cost_for_speed_type(SpeedType::Amphibious),
                Some(crate::util::native_x87::NativeF32Bits::ONE)
            );
            assert_eq!(
                row.cost_for_speed_type(SpeedType::FloatBeach),
                Some(crate::util::native_x87::NativeF32Bits::ONE)
            );
            assert_eq!(row.buildable, land_type != LandType::Clear);
        }

        let clear = terrain_rules
            .semantics_for_land_type(LandType::Clear.as_index())
            .expect("clear row");
        assert_eq!(
            clear.speed_costs.speed_multiplier_for(SpeedType::Foot),
            SimFixed::from_num(0),
        );
    }

    #[test]
    fn native_speed_multiplier_fast_path_matches_masked_x87_edge_bits() {
        let cases: &[u32] = &[
            0x0000_0000, // +0.0
            0x8000_0000, // -0.0
            0x0000_0001, // smallest positive subnormal
            0x8000_0001, // smallest negative subnormal
            0x007f_ffff, // largest subnormal
            0x3f80_0000, // 1.0
            0x3f80_0001, // 1.0 + ulp (clamped to 1.0)
            0xbf80_0000, // -1.0
            0x7f80_0000, // +Inf (clamped to 1.0)
            0xff80_0000, // -Inf
            0x7fc0_0000, // qNaN
            0x7f80_0001, // sNaN
        ];
        for &raw in cases {
            let bits = NativeF32Bits::from_bits(raw);
            let mut profile = SpeedCostProfile::ZERO;
            profile.track = Some(bits);
            let actual = profile.native_speed_multiplier_for(SpeedType::Track);
            let value = X::load_f32(bits);
            let expected = if X::compare(value, X::load_i32(1)) == MaskedX87Ordering::Greater {
                NativeF64Bits::ONE
            } else {
                X::store_f64_masked_chop(value)
            };
            assert_eq!(actual, expected, "raw f32 bits 0x{raw:08x}");
        }
    }
}
