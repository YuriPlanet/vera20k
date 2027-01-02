//! The one INI reader API: gamemd's `CCINIClass` `ReadX` family.
//!
//! Every INI value VERA consumes goes through the `IniSection` readers below
//! and the token parsers under them. `ini_parser.rs` is the raw store (the
//! `INIClass` analog): loading and exact-case lookup. This module is its child,
//! so only these readers see raw value text; other code tests presence with
//! `IniSection::is_present`. The store's two walks, `raw_entries` and
//! `registry_ids`, are not readers, and `architecture_guards` pins their
//! callers. Its unit tests run under `rules::ini_parser::ini_value::`.
//!
//! Each reader reproduces one native reader's contract on the resolved value.
//! Where gamemd reads some keys through a different parser, that parser is its
//! own reader here, named for the native function it mirrors:
//!
//! | Reader | Native |
//! |---|---|
//! | `read_int` | `CCINIClass::ReadInt` 0x005276D0 |
//! | `read_bool`, `read_bool_value` | `CCINIClass::ReadBool` 0x005295F0 |
//! | `read_double` (`_bits`, `_to_float`, `_with`, `read_float`) | `CCINIClass::ReadDouble` 0x005283D0 |
//! | `read_string`, `read_name`, `read_type_name` | `CCINIClass::ReadString` 0x00528A10 |
//! | `read_movie` | `CCINIClass::ReadMovie` 0x004757D0 |
//! | `read_pip` | `CCINIClass::ReadPip` 0x004748A0 |
//! | `read_action_name` | `CCINIClass::ReadAction` 0x00474EE0 |
//! | `read_edge` | `CCINIClass::ReadEdge` 0x00475980 |
//! | `read_color_scheme` | `CCINIClass::ReadColor` 0x00474A90 |
//! | `read_list` | ReadString, then `strtok(",")` (every type, house, sound and ability list) |
//! | `read_sound_list` | `CCINIClass::ReadSoundList` 0x00525430 (ReadString 0x80, `strtok`) |
//! | `read_trimmed_list` | ReadString, then `CString::Tokenize(",")` 0x007B5F10 and space trims |
//! | `read_string_with` | ReadString, then the caller's own parse of the buffer |
//! | `read_int_fields` (`_complete`) | ReadString, then `sscanf("%d,%d,...")` over the current fields |
//! | `read_int_list` | `DifficultyClass::ReadINI_IntVector` 0x00475D70 |
//! | `read_coord3` | `CCINIClass::Read3Int` 0x00529CA0, `sscanf("%d,%d,%d")` |
//! | `read_coord3_fold` | the same scan folded across rules passes (self-default) |
//! | `read_coord_tokens` | `0x00476420`: three `strtok(",")` + `atoi` |
//! | `read_float_tokens` | `0x00476340`: three `strtok(",")` + `atof` |
//! | `read_color_list` | `0x00476B20`: `strtok(",")` in `(r,g,b)` groups |
//! | `read_minmax` | `CCINIClass::ReadMinMax` 0x00529880, `sscanf("%d,%d")` |
//! | `read_rect` | `INIClass::ReadRect` 0x00527CC0, `sscanf("%d,%d,%d,%d")` |
//! | `read_color_rgb` | `CCINIClass::ReadColorRGB` 0x00474B50 |
//! | `read_speed`, `read_range`, `read_speed_type` | 0x00474810, 0x00474620, 0x00476FC0 |
//! | `read_comma_hex_utf16` | `INIClass::ReadCommaHexUTF16` 0x00528F00 |
//! | `read_packed_text` | packed-section reader 0x00526FB0 (IsoMapPack5, OverlayPack, PreviewPack) |
//!
//! Token parsers for text a reader has already copied: [`strtok`] (CRT
//! 0x007C9CC2), [`crt_atoi`] (CRT 0x007C9B72), [`parse_leading_f64`] (CRT
//! `atof`), [`scan_decimal_i32`] (one `sscanf` `%d`).
//!
//! INVARIANT: the raw loader omits empty keys and empty values. A stored
//! nonempty key returns its parsed value (malformed numeric text may still
//! parse as zero); `default` is returned when a key is absent or omitted.
//!
//! Native call sites and their buffer capacities come from the retail
//! executable: `python -m tools.native_inspect calls <reader VA>` lists a
//! reader's direct callers, and `disasm` before a call shows the pushed key,
//! default and capacity.
//!
//! ## Dependency rules
//! - rules/ only: depends on `crate::rules::ini_parser` and `crate::util::native_x87`.
//!   No sim/render/ui/audio/net.
//! - Returns un-truncated f64 from `read_double`; the single f64->SimFixed
//!   conversion stays in `util::fixed_math`. No float enters sim/.

// Outside data reaches this module: it refuses bad input, never panics.
#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::panic, clippy::unreachable)
)]

use super::{IniSection, is_native_none_type_name};
use crate::rules::locomotor_type::SpeedType;
use crate::rules::mission_data::MissionType;
use crate::util::native_x87::{MaskedX87Chop53, NativeF32Bits, NativeF64Bits};

/// 0x20 = ASCII space; gamemd `strtrim` strips bytes <= 0x20 (space + all ASCII
/// control) at BOTH ends — NOT Unicode whitespace.
const STRTRIM_MAX: u8 = 0x20;

/// The comma delimiter every native list reader passes to `strtok`
/// (`DAT_00817F70`).
const COMMA: &[char] = &[','];

/// ActionType names at7E4C50, in ReadAction474EE0's numeric order.
/// The scan accepts these whole names only; unknown text is action0.
const ACTION_NAMES: [&str; 73] = [
    "None",
    "Move",
    "NoMove",
    "Enter",
    "Self",
    "Attack",
    "Harvest",
    "Select",
    "ToggleSelect",
    "Capture",
    "Eaten",
    "Repair",
    "Sell",
    "SellUnit",
    "NoSell",
    "NoRepair",
    "Sabotage",
    "Tote",
    "DontUse2",
    "DontUse3",
    "Nuke",
    "DontUse4",
    "DontUse5",
    "DontUse6",
    "DontUse7",
    "DontUse8",
    "GuardArea",
    "Heal",
    "Damage",
    "GRepair",
    "NoDeploy",
    "NoEnter",
    "NoGRepair",
    "TogglePower",
    "NoTogglePower",
    "EnterTunnel",
    "NoEnterTunnel",
    "IronCurtain",
    "LightningStorm",
    "ChronoSphere",
    "ChronoWarp",
    "ParaDrop",
    "PlaceWaypoint",
    "TibSunBug",
    "EnterWaypointMode",
    "FollowWaypoint",
    "SelectWaypoint",
    "LoopWaypointPath",
    "DragWaypoint",
    "AttackWaypoint",
    "EnterWaypoint",
    "PatrolWaypoint",
    "AreaAttack",
    "IvanBomb",
    "NoIvanBomb",
    "Detonate",
    "DetonateAll",
    "DisarmBomb",
    "SelectNode",
    "AttackSupport",
    "PlaceBeacon",
    "SelectBeacon",
    "AttackMoveNav",
    "AttackMoveTar",
    "Demolish",
    "AmerParaDrop",
    "PsychicDominator",
    "SpyPlane",
    "GeneticConverter",
    "ForceShield",
    "NoForceShield",
    "Airstrike",
    "PsychicReveal",
];

/// NPatch Extended's own `Action=` names, which its `ReadAction474EE0`
/// replacement accepts beside gamemd's 73: the patch keys them by its
/// `[MouseCursors]` entries, so `NewIronCurtain` and friends name an animated
/// cursor, not a stock action.
///
/// Kept verbatim rather than folded onto the stock name: the armed type's
/// `Action=` is also the string the release lookup matches, so both sides must
/// spell the action the same way (see `special_place_type` in
/// `app/input/commands.rs`). Retail rules contain none of these names.
pub(crate) const NPATCH_ACTION_NAMES: [&str; 3] =
    ["NewIronCurtain", "NewChronoSphere", "NewChronoWarp"];

/// DeeZire mode-swap `Action=PsychicGas` (used by `PsychicGasSpecial`).
/// `gamemd.exe`'s action table has no such name, so VERA accepts it as an
/// explicit compatibility action without changing the stock 73-name table.
pub(crate) const PSYCHICGAS_ACTION_NAMES: [&str; 1] = ["PsychicGas"];

/// AbstractType_From_Name40DCE0's compiled table at816EE0, read from Steam
/// gamemd. Values are explicit: Temporal precedes RadSite in
/// the name table but their RTTI values are70 and69, respectively.
const ABSTRACT_TYPES: &[(&str, i32)] = &[
    ("<none>", 0),
    ("Unit", 1),
    ("Aircraft", 2),
    ("AircraftType", 3),
    ("Anim", 4),
    ("AnimType", 5),
    ("Building", 6),
    ("BuildingType", 7),
    ("Bullet", 8),
    ("BulletType", 9),
    ("Campaign", 10),
    ("Cell", 11),
    ("Factory", 12),
    ("House", 13),
    ("HouseType", 14),
    ("Infantry", 15),
    ("InfantryType", 16),
    ("Isotile", 17),
    ("IsotileType", 18),
    ("Light", 19),
    ("Overlay", 20),
    ("OverlayType", 21),
    ("Particle", 22),
    ("ParticleType", 23),
    ("ParticleSystem", 24),
    ("ParticleSystemType", 25),
    ("Script", 26),
    ("ScriptType", 27),
    ("Side", 28),
    ("Smudge", 29),
    ("SmudgeType", 30),
    ("Special", 31),
    ("SuperWeaponType", 32),
    ("TaskForce", 33),
    ("Team", 34),
    ("TeamType", 35),
    ("Terrain", 36),
    ("TerrainType", 37),
    ("Trigger", 38),
    ("TriggerType", 39),
    ("UnitType", 40),
    ("VoxelAnim", 41),
    ("VoxelAnimType", 42),
    ("Wave", 43),
    ("Tag", 44),
    ("TagType", 45),
    ("Tiberium", 46),
    ("Action", 47),
    ("Event", 48),
    ("WeaponType", 49),
    ("WarheadType", 50),
    ("Waypoint", 51),
    ("Abstract", 52),
    ("Tube", 53),
    ("LightSource", 54),
    ("EMPulse", 55),
    ("TacticalMap", 56),
    ("SuperWeapon", 57),
    ("AITrigger", 58),
    ("AITriggerType", 59),
    ("Neuron", 60),
    ("FoggedObject", 61),
    ("AlphaShape", 62),
    ("VeinholeMonster", 63),
    ("NavyType", 64),
    ("SpawnManager", 65),
    ("CaptureManager", 66),
    ("Parasite", 67),
    ("Bomb", 68),
    ("Temporal", 70),
    ("RadSite", 69),
    ("Airstrike", 71),
    ("SlaveManager", 72),
    ("DiskLaser", 73),
];

/// Native `TechnoType+0x3BC` `Category=` value. Keep this enum and its name
/// mapping with the shared `ReadCategory`-style INI reader, separate from the
/// Rust registry family in `ObjectCategory`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[repr(i32)]
pub enum TechnoTypeCategory {
    #[default]
    Unknown = -1,
    Soldier = 0,
    Civilian = 1,
    VipAgent = 2,
    ReconVehicle = 3,
    ArmoredFightingVehicle = 4,
    InfantryFightingVehicle = 5,
    LongRangeFireSupport = 6,
    MiscSupportVehicle = 7,
    TransportVehicle = 8,
    AirCombatSupport = 9,
    AirTransport = 10,
}

/// `Category_From_Name @0x00473980`, table at `0x0081B7C8`; native compares
/// both the display label and the abbreviated token with case-insensitive
/// `strcmpi`.
const TECHNO_TYPE_CATEGORY_NAMES: [(&str, &str, TechnoTypeCategory); 11] = [
    ("Soldier", "Soldier", TechnoTypeCategory::Soldier),
    ("Civilian", "Civilian", TechnoTypeCategory::Civilian),
    ("VIP/Agent", "VIP", TechnoTypeCategory::VipAgent),
    ("Recon Vehicle", "Recon", TechnoTypeCategory::ReconVehicle),
    (
        "Armored Fighting Vehicle",
        "AFV",
        TechnoTypeCategory::ArmoredFightingVehicle,
    ),
    (
        "Infantry Fighting Vehicle",
        "IFV",
        TechnoTypeCategory::InfantryFightingVehicle,
    ),
    (
        "Indirect Fire Support",
        "LRFS",
        TechnoTypeCategory::LongRangeFireSupport,
    ),
    (
        "Misc. Support Vehicle",
        "Support",
        TechnoTypeCategory::MiscSupportVehicle,
    ),
    (
        "Transport Vehicle",
        "Transport",
        TechnoTypeCategory::TransportVehicle,
    ),
    (
        "Air Combat Support",
        "AirPower",
        TechnoTypeCategory::AirCombatSupport,
    ),
    ("Air Transport", "AirLift", TechnoTypeCategory::AirTransport),
];

impl IniSection {
    /// ReadAction474EE0 copies31 native bytes and compares the entire trimmed
    /// buffer case-insensitively against all73 names. Unknown names reset to
    /// None0; they do not retain the previous action. SuperWeaponType ReadINI
    /// calls it at6CEA9B with its current action as default (constructor0).
    /// Missing physical keys retain the preceding pass; the physical loader
    /// omits empty values. A supplied empty cache entry instead maps to0.
    /// This projection keeps an absent constructor value as Option::None and
    /// returns canonical names for actual reads, including action0's "None".
    pub(crate) fn read_action_name(&self, key: &str) -> Option<&'static str> {
        self.read_action_name_with(key, &[])
    }

    /// [`Self::read_action_name`] that also knows `extra`, actions past
    /// gamemd's table (a VERA type's own action, such as Tiberian Sun's
    /// IonCannon, or a patch's [`NPATCH_ACTION_NAMES`]).
    pub(crate) fn read_action_name_with(
        &self,
        key: &str,
        extra: &[&'static str],
    ) -> Option<&'static str> {
        self.fold_rules_values(key, None, |_, raw| {
            let name = strtrim_ascii(truncate_native_bytes(raw, 0x1f));
            Some(
                ACTION_NAMES
                    .iter()
                    .copied()
                    .chain(extra.iter().copied())
                    .find(|candidate| candidate.eq_ignore_ascii_case(name))
                    .unwrap_or(ACTION_NAMES[0]),
            )
        })
    }

    /// `INIClass::ReadCategory @0x004749E0`: ReadString[0x20] defaults from
    /// the current integer's token, then Category_From_Name maps either name
    /// column. Missing/empty therefore retains current; unknown text returns
    /// -1. Called by `TechnoTypeClass::ReadINI @0x00712170`.
    pub fn read_techno_type_category(&self, current: TechnoTypeCategory) -> TechnoTypeCategory {
        self.read_string_with("Category", 0x20, current, |_, value| {
            TECHNO_TYPE_CATEGORY_NAMES
                .iter()
                .find_map(|(display_name, token, category)| {
                    (value.eq_ignore_ascii_case(display_name) || value.eq_ignore_ascii_case(token))
                        .then_some(*category)
                })
                .unwrap_or(TechnoTypeCategory::Unknown)
        })
    }

    /// ReadPip4748A0: the default is a TABLE INDEX; the result is a frame.
    /// ReadString32 always runs, including missing/empty cache entries, then
    /// an11-entry case-insensitive scan returns1 for an unknown name. Returned
    /// frames11/12 index the adjacent Ammo/Tiberium names on the next pass;
    /// neither name belongs to the11-entry pip scan. Original executable:
    /// procedural_drawing_oracle/passenger_pips.json/read_pip.
    #[cfg(any(test, feature = "test-support"))]
    pub fn read_pip(&self, key: &str, current: u32) -> u32 {
        self.read_pip_with(key, current, false)
    }

    /// Read a pip with the per-game NPatch fix-chain answer. NPatch
    /// keeps the current frame when this pass holds neither the key nor an
    /// empty value; a held name still scans and an unknown name still returns
    /// 1. Ares's reader wins before either behavior.
    pub fn read_pip_with(&self, key: &str, current: u32, npatch_fixes: bool) -> u32 {
        const PIPS: [(&str, u32); 11] = [
            ("green", 1),
            ("yellow", 2),
            ("white", 3),
            ("red", 4),
            ("blue", 5),
            ("persongreen", 7),
            ("personyellow", 8),
            ("personwhite", 9),
            ("personred", 10),
            ("personblue", 11),
            ("personpurple", 12),
        ];
        if crate::rules::ares_switch::ares_way() {
            // Ares INIClass_GetPipIdx (hook 0x004748A0, body 1005CC40, resumes
            // 0x00474907) replaces the whole function: ReadString(2048) with
            // an empty default, so a missing or empty value keeps the current
            // FRAME; then the same 11 names (0x0081B958..0x0081B9B0, strcmpi),
            // else Parser<int>::TryParse, else the current frame. A negative
            // integer keeps the current frame here; Ares would draw it.
            return self.read_string_with(key, 2048, current, |current, value| {
                PIPS.iter()
                    .find_map(|&(name, frame)| name.eq_ignore_ascii_case(value).then_some(frame))
                    .or_else(|| parse_ares_int(value).and_then(|frame| u32::try_from(frame).ok()))
                    .unwrap_or(current)
            });
        }
        // Constructor1/7 and every mapped frame close over indices0..=12.
        // The adjacent literal pointers are original81B9B0/81B9B8; their
        // unrelated numeric table values must not become pip return values.
        // NPATCH (NPExt changelog item 88, issue #2929): a keyless pass keeps
        // the current frame instead of deriving the default name from the
        // retained frame's slot in the adjacent array.
        if npatch_fixes {
            let Some(name) = self.read_name(key, 0x20) else {
                return current;
            };
            return PIPS
                .iter()
                .find_map(|&(candidate, frame)| {
                    candidate.eq_ignore_ascii_case(name).then_some(frame)
                })
                .unwrap_or(1);
        }
        let default = match current {
            11 => "Ammo",
            12 => "Tiberium",
            _ => {
                PIPS.get(current as usize)
                    .expect("ReadPip current must be a constructor or returned frame")
                    .0
            }
        };
        let name = self.read_string(key, default, 0x20);
        PIPS.iter()
            .find_map(|&(candidate, frame)| candidate.eq_ignore_ascii_case(&name).then_some(frame))
            .unwrap_or(1)
    }

    /// ReadFactory474FF0 -> AbstractType_From_Name40DCE0. Each BuildingType
    /// pass460529 supplies its current RTTI name as ReadString32's default;
    /// absent therefore retains it. A present unknown/empty cache value is0.
    /// The raw loader still omits physical empty values. Do not conflate the
    /// full class value with the four production-type comparisons.
    /// Executed reader/table controls: trigger_no_factories_events.json.
    pub(crate) fn read_factory(&self, key: &str, current: i32) -> i32 {
        self.fold_rules_values(key, current, |_, raw| {
            let name = strtrim_ascii(truncate_native_bytes(raw, 0x1f));
            ABSTRACT_TYPES
                .iter()
                .find_map(|&(candidate, value)| {
                    candidate.eq_ignore_ascii_case(name).then_some(value)
                })
                .unwrap_or(0)
        })
    }

    /// ReadColor474A90: ReadString32 defaults to the current scheme's name,
    /// then a case-insensitive scan skips the shade-count1 member of each
    /// registered pair. Unknown names keep the supplied native index. A
    /// missing key can therefore normalize valid shade1 index0 to shade53
    /// index1; a stored-empty copy does not match and retains the current index.
    ///
    /// The catalog is the one present at this read, not a later rules-pass
    /// projection. Native House500DF7 validates the result separately.
    pub fn read_color_scheme<'a>(
        &self,
        key: &str,
        current: i32,
        mut schemes: impl Iterator<Item = &'a str> + Clone,
    ) -> i32 {
        let default_name = usize::try_from(current)
            .ok()
            .and_then(|index| schemes.clone().nth(index / 2))
            .unwrap_or("");
        let name = self.read_string(key, default_name, 0x20);
        schemes
            .position(|scheme| scheme.eq_ignore_ascii_case(&name))
            .map_or(current, |index| {
                (index as i32).wrapping_mul(2).wrapping_add(1)
            })
    }

    /// Ares `ValueableIdx<ColorScheme>` 1001CC70: ReadString 2048, then
    /// `find`, the ColorScheme Find 1001BB30 with shade count 1. A found
    /// scheme stores its index and `none`/`<none>` (10003950) stores -1;
    /// anything else, or an absent key, keeps `current`. Phobos's
    /// `ValueableIdx<ColorScheme>::Read` (`Utilities/TemplateDef.h`) is the
    /// same read over `ColorScheme::FindIndex(name, 1)` and `IsBlank`.
    pub(crate) fn read_ares_color_scheme_index(
        &self,
        key: &str,
        current: i32,
        find: impl Fn(&str) -> Option<i32>,
    ) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_ares_found_index(key, current, find)
    }

    /// Ares 3.0 `detail::read<MouseCursorType>` 1000FB50, the same read as
    /// 1001CC70 over the `[MouseCursors]` list
    /// ([`crate::rules::ares_mouse_cursor::MouseCursors::find`]): a named
    /// entry stores its index, `none`/`<none>` stores -1, anything else keeps
    /// `current`.
    pub(crate) fn read_ares_mouse_cursor(
        &self,
        key: &str,
        current: i32,
        find: impl Fn(&str) -> Option<i32>,
    ) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_ares_found_index(key, current, find)
    }

    fn read_ares_found_index(
        &self,
        key: &str,
        current: i32,
        find: impl Fn(&str) -> Option<i32>,
    ) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        let Some(name) = self.read_name(key, 2048) else {
            return current;
        };
        find(name).unwrap_or(
            if crate::rules::ini_parser::is_native_none_type_name(name) {
                -1
            } else {
                current
            },
        )
    }

    /// CCINIClass::ReadEdge475980: ReadString into128 bytes with an empty
    /// default. Empty retains the caller's value; Edge_From_Name 0x0048DB80
    /// matches the five names of table 0x007E1B60 case-insensitively (North,
    /// East, South, West, Air → 0..4) and every other nonempty name returns -1.
    pub fn read_edge(&self, key: &str, default: i32) -> i32 {
        self.read_string_with(key, 128, default, |_, value| {
            ["North", "East", "South", "West", "Air"]
                .iter()
                .position(|name| name.eq_ignore_ascii_case(value))
                .map_or(-1, |index| index as i32)
        })
    }

    /// `CCINIClass::ReadMovie @ 0x004757D0`: ReadString with an empty
    /// default and a 128-byte buffer, followed by the process movie lookup.
    /// Empty, `<none>` and unknown names retain the caller's current index.
    pub fn read_movie(
        &self,
        key: &str,
        default: i32,
        movies: &crate::rules::movies::MovieRegistry,
    ) -> i32 {
        let name = self.read_string(key, "", 128);
        let index = movies.find_index(&name);
        if index == -1 { default } else { index }
    }

    fn fold_rules_values<T>(
        &self,
        key: &str,
        default: T,
        mut apply: impl FnMut(T, &str) -> T,
    ) -> T {
        if let Some(values) = self.projected_values(key) {
            values
                .iter()
                .fold(default, |current, raw| apply(current, raw))
        } else {
            match self.value(key) {
                Some(raw) => apply(default, raw),
                None => default,
            }
        }
    }

    /// ReadInt (P1–P4, P18): `$xx`/`xxh` (case-insensitive `h`) hex, else C-atoi
    /// leniency. Default ONLY on absent key. Present-but-nonnumeric -> atoi (0).
    pub fn read_int(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, parse_read_int)
    }

    /// ReadInt5276D0 with its default supplied later: absent keys and failed
    /// hexadecimal scans retain the default. Decimal text still uses C-atoi,
    /// so present nonnumeric text is a concrete zero. Preserve prior successful
    /// reads when this section represents multiple retained rules passes.
    pub fn read_int_value(&self, key: &str) -> Option<i32> {
        self.fold_rules_values(key, None, |current, raw| {
            parse_read_int_value(raw).or(current)
        })
    }

    /// Ares Valueable<int>: ReadString(2048), then Parser<int>::TryParse.
    /// Absent, empty or failed conversions keep the current value. The `$`
    /// branch scans decimal (`$%d`), while a final `h`/`H` scans hex (`%xh`).
    /// Source: Ares 4f1d9299, Utilities/{TemplateDef.h,Parser.h,INIParser.h}.
    /// Scanner overflow keeps VERA's deterministic low-32-bit convention;
    /// out-of-range Ares CRT behavior is not claimed equivalent.
    pub fn read_ares_int(&self, key: &str, default: i32) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, value| {
            parse_ares_int(value).unwrap_or(current)
        })
    }

    /// Ares Nullable<int>::Read 10008CC0 (SideExt SurvivorDivisor at 1002E59F,
    /// TechnoTypeExt TurretROT at 1003F267) sets presence only after its
    /// Valueable<int> read succeeds. Absent, empty and invalid input keep the
    /// previous value and presence.
    pub fn read_ares_nullable_int(&self, key: &str, current: Option<i32>) -> Option<i32> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_int(value).or(previous)
        })
    }

    /// Phobos `ValueableIdx<Lookuper>::Read`: a found index replaces the
    /// reference, `none` / `<none>` clears it, and an empty, absent or unknown
    /// nonblank name retains it. `find` performs the case-insensitive lookup.
    pub fn read_phobos_index_reference(
        &self,
        key: &str,
        current: Option<String>,
        mut find: impl FnMut(&str) -> Option<String>,
    ) -> Option<String> {
        self.fold_rules_values(key, current, |previous, raw| {
            let value = strtrim_ascii(truncate_native_bytes(raw, 2047));
            if is_native_none_type_name(value) {
                None
            } else {
                find(value).or(previous)
            }
        })
    }

    /// Ares/Phobos `PartialVector2D<int>` (`Utilities/TemplateDef.h`'s
    /// `read<PartialVector2D<int>>` over `MultiParser<int>::Parse(value, out, 2)`):
    /// ReadString(2048), then at most two comma-separated [`parse_ares_int`]
    /// tokens. Each token is space-trimmed on both sides and the scan stops at
    /// the first token that does not convert, so a one-token read leaves the
    /// second slot at its previous value and marks the pair single. A zero-token
    /// scan writes neither slot and leaves the count, so the whole pair retains.
    pub fn read_ares_partial_int_pair(&self, key: &str, current: PartialIntPair) -> PartialIntPair {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            let mut fields = [previous.low, previous.high];
            let values = scan_partial_int_fields(value, &mut fields);
            if values == 0 {
                return previous;
            }
            PartialIntPair {
                low: fields[0],
                high: fields[1],
                values,
            }
        })
    }

    /// Ares coordinate reader100406D0 -> MultiParser1000C7E0. Each comma
    /// token uses the shared Parser<int> and a 128-byte scanf_s buffer.
    /// A partial native parse copies uninitialized trailing locals; retain
    /// the prior coordinate for that malformed-input boundary in Rust.
    pub(crate) fn read_ares_coord3(&self, key: &str, current: [i32; 3]) -> [i32; 3] {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_coord3(value).unwrap_or(previous)
        })
    }

    /// Kratos PP v0.2.4 INIBuffer::GetParsed<CoordStruct> zeroes its three
    /// integers and accepts any nonzero count from Parser<int, 3>::Parse.
    pub(crate) fn read_kratos_coord3(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        self.read_string_with(key, 2048, default, |previous, value| {
            let mut coords = [0; 3];
            if scan_ares_fields(value, &mut coords) > 0 {
                coords
            } else {
                previous
            }
        })
    }

    /// Kratos `PrintTextData`/`HealthText` pair (`Point2D`): the zeroed
    /// buffer keeps 0 in unparsed trailing slots, and any converted token
    /// replaces the pair.
    pub(crate) fn read_kratos_int_pair(&self, key: &str, default: [i32; 2]) -> [i32; 2] {
        self.read_string_with(key, 2048, default, |previous, value| {
            let mut fields = [0; 2];
            if scan_ares_fields(value, &mut fields) > 0 {
                fields
            } else {
                previous
            }
        })
    }

    /// Kratos `Parser<unsigned char, 3>` (color): zeroed buffer, each token
    /// scanned with the Ares `<int>` parser, narrowed through `u16` and stored
    /// only when it fits a `u8`; an out-of-range token stops the scan, keeping
    /// any earlier channels.
    pub(crate) fn read_kratos_color(&self, key: &str, default: [u8; 3]) -> [u8; 3] {
        self.read_string_with(key, 2048, default, |previous, value| {
            let mut fields = [0; 3];
            let count = scan_ares_fields(value, &mut fields);
            if count == 0 {
                return previous;
            }
            let mut color = [0; 3];
            let mut converted = 0usize;
            for (slot, &field) in color.iter_mut().zip(fields.iter().take(count as usize)) {
                let narrowed = field as u16;
                if narrowed > 255 {
                    break;
                }
                *slot = narrowed as u8;
                converted += 1;
            }
            if converted > 0 { color } else { previous }
        })
    }

    /// Ares `Nullable<Vector3D<int>>::Read` 10055C70 over the same
    /// coordinate reader 100406D0 as [`Self::read_ares_coord3`]: a read
    /// that converts sets the value and its presence, anything else retains
    /// both (the partial-parse boundary keeps the prior pair here).
    pub(crate) fn read_ares_nullable_coord3(
        &self,
        key: &str,
        current: Option<[i32; 3]>,
    ) -> Option<[i32; 3]> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_coord3(value).or(previous)
        })
    }

    /// Ares `Valueable<CSFText>::Read` (CsfText::Read 10076510 over
    /// ReadString 2048): a present value replaces the label with its first
    /// 31 bytes; absent or empty keeps it.
    pub(crate) fn read_ares_csf_label(&self, key: &str, current: &str) -> String {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current.to_owned(), |_, name| {
            truncate_native_bytes(name, 31).to_owned()
        })
    }

    /// Ares `Nullable<ColorStruct>::Read` 10008D20 -> detail::read<ColorStruct>
    /// 10008EE0: ReadString(2048), then `detail::parse<unsigned char>`
    /// 100089C0 must convert all three channels. Only then are the color and
    /// its presence set; absent, empty and invalid text retain both.
    pub(crate) fn read_ares_nullable_color(
        &self,
        key: &str,
        current: Option<[u8; 3]>,
    ) -> Option<[u8; 3]> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |previous, value| {
            parse_ares_color(value).or(previous)
        })
    }

    /// Ares/Phobos `ValueableVector<int>` (`detail::parse_values<int>` over
    /// `strtok(",")`): ReadString(2048), split on commas, and each token
    /// through [`parse_ares_int`]. A token that does not convert is skipped, so
    /// the list keeps the index alignment its caller pairs with another list
    /// only over the tokens that parsed. An absent key keeps the caller's list;
    /// a present one replaces it, even with no usable token.
    pub fn read_ares_int_list(&self, key: &str) -> Option<Vec<i32>> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_comma_int_list(key)
    }

    /// Phobos `ValueableVector<int>` (`detail::parse_values<int>` at
    /// `Utilities/TemplateDef.h:1799..1814`): the same comma split, valid
    /// tokens kept, invalid tokens skipped. The caller wraps this read in
    /// [`crate::rules::phobos_switch::phobos_read`] so the key selects Phobos.
    pub fn read_phobos_int_list(&self, key: &str) -> Option<Vec<i32>> {
        self.read_comma_int_list(key)
    }

    /// Phobos `NullableVector<int>::Read` (`Utilities/TemplateDef.h:2135..2145`):
    /// `<default>` clears the override; any other present value replaces the
    /// list, keeping only tokens [`parse_ares_int`] converts; an absent or
    /// empty read keeps the current nullable.
    pub(crate) fn read_phobos_nullable_int_list(
        &self,
        key: &str,
        current: Option<Vec<i32>>,
    ) -> Option<Vec<i32>> {
        self.read_string_with(key, 2048, current, |_current, raw| {
            if raw.eq_ignore_ascii_case("<default>") {
                None
            } else {
                Some(
                    raw.split(',')
                        .filter_map(|token| parse_ares_int(token.trim()))
                        .collect(),
                )
            }
        })
    }

    /// Phobos `ValueableVector<double>` (`detail::parse_values<double>`):
    /// comma split, each token through [`parse_phobos_double`], invalid
    /// tokens skipped. Absent/empty keeps `None` (caller falls back to its
    /// own default); a present list returns its parsed tokens.
    pub fn read_phobos_double_list(&self, key: &str) -> Option<Vec<f64>> {
        Some(
            self.read_list(key, 2048)?
                .iter()
                .filter_map(|token| parse_phobos_double(token))
                .collect(),
        )
    }

    /// Phobos `Nullable<LandTypeFlags>::Read<false, true>`: only `<default>`
    /// clears the nullable; `none` parses as an explicit zero flag set (allow
    /// every land type), and unknown tokens keep the previous value.
    pub(crate) fn read_phobos_nullable_land_type_flags(
        &self,
        key: &str,
        current: Option<u16>,
    ) -> Option<u16> {
        self.read_string_with(key, 2048, current, |current, raw| {
            if raw.eq_ignore_ascii_case("<default>") {
                None
            } else {
                parse_phobos_land_type_flags(raw)
                    .map(Some)
                    .unwrap_or(current)
            }
        })
    }

    fn read_comma_int_list(&self, key: &str) -> Option<Vec<i32>> {
        Some(
            self.read_list(key, 2048)?
                .iter()
                .filter_map(|token| parse_ares_int(token))
                .collect(),
        )
    }

    /// Ares Valueable<double>1000EB00/10076B60: the native string-sized
    /// reader scans binary64, not ReadDouble's intermediate binary32. An
    /// unsuccessful scan retains the old field; a percent anywhere scales it.
    /// The shared scanner/percent kernel also serves the stock reader.
    pub fn read_ares_double_bits(&self, key: &str, default: NativeF64Bits) -> NativeF64Bits {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, value| {
            parse_ares_double_bits(value).unwrap_or(current)
        })
    }

    /// Ares `read<Leptons>` (Utilities/TemplateDef.h): INI_EX::ReadDouble
    /// (the [`Self::read_ares_double_bits`] scan, cells), then
    /// `Game::F2I(cells * 256.0)`. A failed read keeps the current leptons.
    pub fn read_ares_leptons(&self, key: &str, current: i32) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |current, value| {
            parse_ares_double_bits(value).map_or(current, |cells| {
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                    f64::from_bits(cells.bits()) * 256.0,
                )
            })
        })
    }

    /// Ares `Nullable<Leptons>::Read @ 10019660` over the same
    /// `detail::read<Leptons> @ 1000A6D0` as [`Self::read_ares_leptons`]:
    /// only a successful parse sets the value and its presence.
    pub fn read_ares_nullable_leptons(&self, key: &str, current: Option<i32>) -> Option<i32> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |current, value| {
            parse_ares_double_bits(value)
                .map(|cells| {
                    crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                        f64::from_bits(cells.bits()) * 256.0,
                    )
                })
                .or(current)
        })
    }

    /// Ares Valueable<float>1000EAE0 -> detail::read<float>1000FA90 ->
    /// Parser<float>10076B00: the same binary64 scan and percent scale as
    /// [`Self::read_ares_double_bits`], stored to the float field (`FSTP
    /// dword`). An unsuccessful scan retains the old field.
    pub fn read_ares_float_bits(&self, key: &str, default: NativeF32Bits) -> NativeF32Bits {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, value| {
            parse_ares_double_bits(value).map_or(current, |number| {
                MaskedX87Chop53::store_f32_masked_chop(MaskedX87Chop53::load_f64(number))
            })
        })
    }

    /// Ares Nullable<double>10008CE0 ->10008E90 ->10076B60: only a
    /// successful shared double parse sets presence. `none` is invalid,
    /// so it retains the pair instead of clearing a prior value.
    pub fn read_ares_nullable_double_bits(
        &self,
        key: &str,
        current: Option<NativeF64Bits>,
    ) -> Option<NativeF64Bits> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, current, |current, value| {
            parse_ares_double_bits(value).or(current)
        })
    }

    /// Ares TechnoType EMP.Threshold: inair, int TryParse, then a boolean
    /// scratch initialized false. Missing/empty keeps the current field.
    pub fn read_ares_emp_threshold(&self, key: &str, default: i32) -> i32 {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |_, value| {
            if value.eq_ignore_ascii_case("inair") {
                -1
            } else {
                parse_ares_int(value).unwrap_or_else(|| i32::from(parse_read_bool(false, value)))
            }
        })
    }

    /// Campaign `Read_Time @ 0x0052A760`: the stored map text is parsed with
    /// `sscanf("%02d:%02d:%02d")` into three zero-initialized ints, then
    /// converted to Scenario clock ticks. A missing key keeps its current
    /// field; malformed or partial text leaves unassigned components at zero.
    /// Native conversion is `(hours * 3600 + minutes * 60 + seconds) * 60` and
    /// has no range clamp. Arithmetic wraps like the native 32-bit fields.
    pub fn read_campaign_score_time(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |_, raw| parse_campaign_score_time(raw))
    }

    /// ReadBool (P6, P18): `toupper(first char)` in {'1','T','Y'}=true,
    /// {'0','F','N'}=false, else default. `on`/`off` (first char 'o') -> default.
    /// Present-empty (no first char) -> default.
    pub fn read_bool(&self, key: &str, default: bool) -> bool {
        self.fold_rules_values(key, default, parse_read_bool)
    }

    /// Phobos `Valueable<bool>` (`INI_EX::ReadBool`): ReadString(2048), then
    /// the same first-byte verdict as [`Self::read_bool`]. Absent, empty and
    /// invalid text keep the current value. The caller opens the Phobos read
    /// scope, as for the other `read_phobos_*` readers.
    pub fn read_phobos_bool(&self, key: &str, current: bool) -> bool {
        self.read_string_with(key, 2048, current, |current, raw| {
            read_bool_decision(raw).unwrap_or(current)
        })
    }

    /// Ares Valueable<bool>: ReadString(2048), then the same first-byte
    /// verdict as ReadBool. The string reader trims the copied buffer;
    /// absent, empty and invalid values retain the current field.
    /// Ares3.0 1000EBF0 -> 1000FC50 -> 10007860 -> 10076CC0;
    /// tools/spatial_oracle/no_manual_fire.json records executed controls.
    pub fn read_ares_bool(&self, key: &str, default: bool) -> bool {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, parse_read_bool)
    }

    /// Ares Nullable<bool>1000E9B0: successful reads set both the value and
    /// presence; absent, empty and invalid reads retain the previous pair.
    /// `none` parses as false, whereas `<none>` is invalid, not an unset token.
    pub fn read_ares_nullable_bool(&self, key: &str, default: Option<bool>) -> Option<bool> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_string_with(key, 2048, default, |current, raw| {
            read_bool_decision(raw).or(current)
        })
    }

    /// Phobos `Nullable<T>::Read<false, false>`: `<default>`, `none` and
    /// `<none>` clear the value; absent, empty and rejected reads retain it.
    /// Source: Phobos b90ab4bc, Utilities/TemplateDef.h:1878..1892,
    /// Utilities/Template.h (`allowNone=false`) and Phobos.h (`readLength`).
    /// `none`/`<none>` are exactly what `INIClass::IsBlank` accepts (YRpp
    /// `CCINIClass.h`: case-insensitive equality with those two literals, the
    /// tokens the type factories also answer null for); empty text never
    /// reaches it because `ReadString` returns zero. `read_string_with`
    /// retains the ordered passes in a projected section.
    pub(crate) fn read_phobos_nullable_with<T>(
        &self,
        key: &str,
        current: Option<T>,
        mut parse: impl FnMut(&str) -> Option<T>,
    ) -> Option<T> {
        self.read_string_with(key, 2048, current, |current, raw| {
            if raw.eq_ignore_ascii_case("<default>") || is_native_none_type_name(raw) {
                None
            } else {
                parse(raw).or(current)
            }
        })
    }

    /// Phobos `NullableIdx<Lookuper>::Read`: a registered name sets the index,
    /// `none`/`<none>` sets an explicit `None` (suppressing a fallback), and
    /// absent, empty, `<default>` or an unknown name retains `current`.
    /// Source: Phobos b90ab4bc, `Utilities/TemplateDef.h:1922..1939`; the
    /// native `FindIndex` returns `-1` for both an unknown name and blanks,
    /// and `INIClass::IsBlank` accepts exactly `none`/`<none>`.
    pub(crate) fn read_phobos_nullable_index(
        &self,
        key: &str,
        current: Option<Option<String>>,
        mut find: impl FnMut(&str) -> Option<String>,
    ) -> Option<Option<String>> {
        self.read_string_with(key, 2048, current, |current, raw| {
            if let Some(found) = find(raw) {
                Some(Some(found))
            } else if is_native_none_type_name(raw) {
                Some(None)
            } else {
                current
            }
        })
    }

    /// `NullableIdx<Lookuper>::Read` (`Utilities/TemplateDef.h:1922..1939`)
    /// over the retained rules passes with blank values observed: a present
    /// blank stores native `-1` (`Some(None)`), otherwise the catalog
    /// resolver decides (`Some(Some(name))` registered, `Some(None)` blank
    /// name, `None` unknown retaining `current`).
    pub(crate) fn read_phobos_nullable_index_presence(
        &self,
        key: &str,
        current: Option<Option<String>>,
        mut resolve: impl FnMut(&str) -> Option<Option<String>>,
    ) -> Option<Option<String>> {
        let payload = 2048usize.saturating_sub(1);
        self.fold_rules_values(key, current, |current, raw| {
            let raw = strtrim_ascii(truncate_native_bytes(raw, payload));
            if raw.is_empty() {
                Some(None)
            } else {
                resolve(raw).or(current)
            }
        })
    }

    /// Phobos `Valueable<Point2D>`: `INI_EX::Read2Integers` (ReadString(2048),
    /// then `Parser<int, 2>`, the [`scan_partial_int_fields`] scan) converts
    /// each token straight into the value, so a one-token read changes only X
    /// and a read that converts nothing keeps both.
    pub fn read_phobos_int_pair(&self, key: &str, current: [i32; 2]) -> [i32; 2] {
        self.read_string_with(key, 2048, current, |current, raw| {
            let mut fields = current;
            scan_partial_int_fields(raw, &mut fields);
            fields
        })
    }

    /// Phobos `Nullable<Point2D>`: the clearing tokens of
    /// [`Self::read_phobos_nullable_with`], then the same in-place
    /// `Read2Integers` scan. Only a read that converts both tokens sets the
    /// value; a partial read updates a value that is already set.
    pub fn read_phobos_nullable_int_pair(
        &self,
        key: &str,
        current: Option<[i32; 2]>,
    ) -> Option<[i32; 2]> {
        self.read_string_with(key, 2048, current, |current, raw| {
            if raw.eq_ignore_ascii_case("<default>") || is_native_none_type_name(raw) {
                return None;
            }
            let mut fields = current.unwrap_or_default();
            let values = scan_partial_int_fields(raw, &mut fields);
            (values == 2 || current.is_some()).then_some(fields)
        })
    }

    /// Phobos `Nullable<PartialVector2D<int>>` with its default
    /// `allowNone=false`: `<default>`, `none`, and `<none>` clear; absent,
    /// empty, and rejected reads keep `current`; the in-place
    /// `ReadMultipleIntegers` scan stores one or two values, keeping the last
    /// scan's count so a one-token read stays a single value.
    pub(crate) fn read_phobos_nullable_partial_int_pair(
        &self,
        key: &str,
        current: Option<PartialIntPair>,
    ) -> Option<PartialIntPair> {
        self.read_string_with(key, 2048, current, |current, raw| {
            if raw.eq_ignore_ascii_case("<default>") || is_native_none_type_name(raw) {
                return None;
            }
            let mut pair = current.unwrap_or(PartialIntPair {
                low: 0,
                high: 0,
                values: 0,
            });
            let mut fields = [pair.low, pair.high];
            let values = scan_partial_int_fields(raw, &mut fields);
            if values == 0 {
                return current;
            }
            pair.low = fields[0];
            pair.high = fields[1];
            pair.values = values;
            Some(pair)
        })
    }

    /// Phobos `Valueable<PartialVector2D<double>>`
    /// (`Utilities/TemplateDef.h:290..300`): ReadString(2048), then
    /// `ReadMultipleDoubles(..., 2)`, whose `MultiParser<double>::Parse`
    /// (`Utilities/Parser.h:368..407`) splits comma-separated tokens and stops
    /// at the first token [`parse_phobos_double`] rejects. A one-token read
    /// changes only X and stores `values = 1`; a rejected read keeps `current`.
    pub fn read_phobos_partial_double_pair(
        &self,
        key: &str,
        current: PartialDoublePair,
    ) -> PartialDoublePair {
        self.read_string_with(key, 2048, current, |current, raw| {
            let mut fields = [current.low, current.high];
            let values = scan_partial_double_fields(raw, &mut fields);
            if values == 0 {
                return current;
            }
            let [low, high] = fields;
            PartialDoublePair { low, high, values }
        })
    }

    /// Phobos shares Ares's `Parser<int>::TryParse`, including `$%d`.
    pub fn read_phobos_nullable_int(&self, key: &str, current: Option<i32>) -> Option<i32> {
        self.read_phobos_nullable_with(key, current, parse_ares_int)
    }

    /// Phobos `Valueable<Mission>` (`Utilities/TemplateDef.h`, `read<Mission>`):
    /// `MissionControlClass::FindIndex` accepts the 32 case-insensitive mission
    /// names and rejects `Mission::None`; absent, empty and rejected text keep
    /// the current value. [`MissionType::from_map_name`] is that same name
    /// table and returns `None` for an unknown or `none` token.
    pub(crate) fn read_phobos_mission(&self, key: &str, current: MissionType) -> MissionType {
        self.read_string_with(key, 2048, current, |current, raw| {
            MissionType::from_map_name(raw).unwrap_or(current)
        })
    }

    /// Phobos `Nullable<Mission>`: the clearing tokens of
    /// [`Self::read_phobos_nullable_with`] (`<default>`, `none`, `<none>`), then
    /// the same mission-name parse. A rejected name keeps the existing value.
    pub(crate) fn read_phobos_nullable_mission(
        &self,
        key: &str,
        current: Option<MissionType>,
    ) -> Option<MissionType> {
        self.read_phobos_nullable_with(key, current, MissionType::from_map_name)
    }

    /// Phobos `Valueable<int>`: `INI_EX::ReadInteger` is ReadString(2048),
    /// then `Read<int, 1>`, whose `Parser<int, 1>::Parse`
    /// (`src/Utilities/Parser.h` at c783774a) converts only the text before
    /// the first comma, through the `Parser<int>::TryParse` it shares with
    /// Ares (`$%d` included): the [`scan_ares_fields`] scan with one slot.
    /// Absent, empty and failed reads keep the current value.
    pub fn read_phobos_int(&self, key: &str, current: i32) -> i32 {
        self.read_string_with(key, 2048, current, |current, raw| {
            let mut value = [current];
            scan_ares_fields(raw, &mut value);
            value[0]
        })
    }

    /// Phobos `Valueable<ColorStruct>` (`INI_EX::Read3Bytes` at
    /// `Utilities/TemplateDef.h:258..273`, then `Parser<BYTE,3>::Parse` at
    /// `Utilities/Parser.h:70..106,307..337`): three comma-separated channels
    /// parsed with the `Parser<BYTE>` forms (`$%hu`, `%hxh`, `%hu`) and
    /// rejected above 255. Absent, empty and rejected text keep the current
    /// color.
    pub(crate) fn read_phobos_color(&self, key: &str, current: [u8; 3]) -> [u8; 3] {
        self.read_string_with(key, 2048, current, |current, raw| {
            parse_phobos_color(raw).unwrap_or(current)
        })
    }

    /// Phobos `Valueable<CoordStruct>`: `Parser<int, 3>` with the Ares field
    /// scan; absent, empty and rejected text keep the current coordinate.
    pub fn read_phobos_coord3(&self, key: &str, current: [i32; 3]) -> [i32; 3] {
        self.read_string_with(key, 2048, current, |current, raw| {
            let mut value = current;
            scan_ares_fields(raw, &mut value);
            value
        })
    }

    /// Phobos `Nullable<CoordStruct>`: the clearing tokens of
    /// [`Self::read_phobos_nullable_with`], then the shared
    /// `Parser<int, 3>` coordinate scan.
    pub(crate) fn read_phobos_nullable_coord3(
        &self,
        key: &str,
        current: Option<[i32; 3]>,
    ) -> Option<[i32; 3]> {
        self.read_phobos_nullable_with(key, current, parse_ares_coord3)
    }

    /// Phobos `Nullable<ColorStruct>`: the clearing tokens of
    /// [`Self::read_phobos_nullable_with`], then [`parse_phobos_color`].
    pub(crate) fn read_phobos_nullable_color(
        &self,
        key: &str,
        current: Option<[u8; 3]>,
    ) -> Option<[u8; 3]> {
        self.read_phobos_nullable_with(key, current, parse_phobos_color)
    }

    pub fn read_phobos_nullable_bool(&self, key: &str, current: Option<bool>) -> Option<bool> {
        self.read_phobos_nullable_with(key, current, read_bool_decision)
    }

    /// Phobos `Nullable<double>`: the clearing tokens of
    /// [`Self::read_phobos_nullable_with`], then [`parse_phobos_double`].
    /// Unlike stock ReadDouble, a failed conversion keeps the old nullable.
    pub fn read_phobos_nullable_double(&self, key: &str, current: Option<f64>) -> Option<f64> {
        self.read_phobos_nullable_with(key, current, parse_phobos_double)
    }

    /// Phobos `Valueable<double>` (`INI_EX::ReadDouble`): ReadString(2048),
    /// then [`parse_phobos_double`]. Absent, empty and failed reads keep the
    /// current value.
    pub fn read_phobos_double(&self, key: &str, current: f64) -> f64 {
        self.read_string_with(key, 2048, current, |current, raw| {
            parse_phobos_double(raw).unwrap_or(current)
        })
    }

    /// Phobos `read<Leptons>` (`Utilities/TemplateDef.h`): `ReadDouble` in
    /// cells, then `Game::F2I(cells * Unsorted::LeptonsPerCell)`. The
    /// `Valueable<Leptons>` field keeps its current leptons on a failed read.
    pub fn read_phobos_leptons(&self, key: &str, current: i32) -> i32 {
        self.read_string_with(key, 2048, current, |current, raw| {
            parse_phobos_double(raw).map_or(current, |cells| {
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                    cells * f64::from(crate::util::lepton::LEPTONS_PER_CELL_I32),
                )
            })
        })
    }

    /// Phobos `Nullable<Leptons>::Read`: a successful `ReadDouble` in cells
    /// sets the lepton value and presence; the clearing tokens of
    /// [`Self::read_phobos_nullable_with`] (`<default>`, `none`, `<none>`)
    /// clear it, while an absent key, an empty value or text `ReadDouble`
    /// rejects keeps the current pair.
    pub fn read_phobos_nullable_leptons(&self, key: &str, current: Option<i32>) -> Option<i32> {
        self.read_phobos_nullable_with(key, current, |raw| {
            parse_phobos_double(raw).map(|cells| {
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(
                    cells * f64::from(crate::util::lepton::LEPTONS_PER_CELL_I32),
                )
            })
        })
    }

    /// [`Self::read_bool`] where the caller supplies the default later: `None`
    /// wherever ReadBool would return its default argument (an absent key,
    /// or a first character outside `1TY0FN`).
    pub fn read_bool_value(&self, key: &str) -> Option<bool> {
        self.fold_rules_values(key, None, |current, raw| {
            read_bool_decision(raw).or(current)
        })
    }

    /// ReadDouble (P7, `0x005283D0`): sscanf "%f" (leading float,
    /// single-precision) widened to f64, then ×0.01 chopped at 53 bits iff the
    /// value string contains '%' ANYWHERE ([`parse_read_double`]). Returns the
    /// gamemd double UN-truncated; the consumer truncates toward zero at ITS
    /// boundary (never `.round()` / never truncate here). Default ONLY on absent.
    /// Present junk is absent from stock retail data; native exposes stale
    /// 32-bit ABI argument bits on failed `%f`, while Rust deterministically
    /// returns zero rather than importing that non-portable accident.
    ///
    /// A native double field VERA keeps as `f32` narrows the result at the
    /// call site (`as f32`, round-to-nearest). A native float field reads
    /// through [`Self::read_float`] / [`Self::read_double_to_float`], which
    /// store with the chop control word; the two differ only for a percent
    /// value that is not exact in `f32`.
    pub fn read_double(&self, key: &str, default: f64) -> f64 {
        self.fold_rules_values(key, default, |_current, raw| parse_read_double(raw))
    }

    /// ReadDouble on each rules pass, handing the scanned value and the
    /// field's current value to `apply`: the shape of native readers that
    /// test or scale the result before storing it (a zero that keeps the
    /// field, a minutes-to-frames scale). Absent keeps `current`.
    pub fn read_double_with<T>(
        &self,
        key: &str,
        current: T,
        mut apply: impl FnMut(T, f64) -> T,
    ) -> T {
        self.fold_rules_values(key, current, |current, raw| {
            apply(current, parse_read_double(raw))
        })
    }

    /// ReadGeneral671E3B..671E81: unsigned current ticks * the native f32
    /// reciprocal of60, ReadDouble5283D0, then *60 and ftol low32. This runs
    /// even for an omitted key on an admitted General pass. Steam gamemd.
    pub fn read_talk_bubble_time(&self, current: i32) -> i32 {
        let default = MaskedX87Chop53::mul(
            MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(
                f64::from(current as u32).to_bits(),
            )),
            MaskedX87Chop53::load_f32(NativeF32Bits::from_bits(0x3c88_8889)),
        );
        let seconds = self.read_double(
            "TalkBubbleTime",
            f64::from_bits(MaskedX87Chop53::store_f64_masked_chop(default).bits()),
        );
        MaskedX87Chop53::ftol_i32_low_masked(MaskedX87Chop53::mul(
            MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(seconds.to_bits())),
            MaskedX87Chop53::load_i32(60),
        ))
    }

    /// ReadDouble into a double field, keeping the stored bits.
    pub fn read_double_bits(&self, key: &str, current: NativeF64Bits) -> NativeF64Bits {
        NativeF64Bits::from_bits(
            self.read_double(key, f64::from_bits(current.bits()))
                .to_bits(),
        )
    }

    /// ReadDouble into a float field: `FLD dword` widens the field into the
    /// default and `FSTP dword` stores the result back under the process's
    /// chop control word.
    pub fn read_double_to_float(&self, key: &str, current: NativeF32Bits) -> NativeF32Bits {
        MaskedX87Chop53::store_f32_masked_chop(MaskedX87Chop53::load_f64(self.read_double_bits(
            key,
            NativeF64Bits::from_bits(f64::from(f32::from_bits(current.bits())).to_bits()),
        )))
    }

    /// [`Self::read_double_to_float`] for a float field VERA holds as `f32`.
    pub fn read_float(&self, key: &str, current: f32) -> f32 {
        f32::from_bits(
            self.read_double_to_float(key, NativeF32Bits::from_bits(current.to_bits()))
                .bits(),
        )
    }

    /// ReadString (P5, P18): copy at most `capacity - 1` bytes, force the final
    /// NUL, then trim bytes ≤0x20 at both ends. Capacities are caller-specific
    /// in retail, so they are explicit here too.
    ///
    /// `CCINIClass__ReadString @ 0x00528A10` is `strncpy(dst, src, capacity)`
    /// followed by `dst[capacity - 1] = 0`: the cut counts source bytes, which
    /// are this store's characters ([`truncate_native_bytes`]).
    /// A present value is copied even when it trims to nothing; each rules
    /// pass passes the previous result as its default, so the last pass that
    /// holds the key decides.
    pub fn read_string(&self, key: &str, default: &str, capacity: usize) -> String {
        let Some(payload) = capacity.checked_sub(1) else {
            return String::new();
        };
        strtrim_ascii(truncate_native_bytes(
            self.value(key).unwrap_or(default),
            payload,
        ))
        .to_string()
    }

    /// ReadString's copy when it returns nonzero: `None` when no rules pass
    /// holds a value that survives the cut and trim, where native callers keep
    /// their current field (`if (ReadString(section, key, "", buffer,
    /// capacity)) ...`), so a later pass whose copy is empty keeps the earlier
    /// pass's value. Same cut and trim as [`Self::read_string`].
    pub fn read_name(&self, key: &str, capacity: usize) -> Option<&str> {
        let payload = capacity.checked_sub(1)?;
        let copy = |raw: &str| !strtrim_ascii(truncate_native_bytes(raw, payload)).is_empty();
        let raw = match self.projected_values(key) {
            Some(values) => values
                .iter()
                .rev()
                .map(String::as_str)
                .find(|raw| copy(raw))?,
            None => self.value(key).filter(|raw| copy(raw))?,
        };
        Some(strtrim_ascii(truncate_native_bytes(raw, payload)))
    }

    /// ReadString when presence matters (`NullableIdx` style readers):
    /// `None` when no rules pass holds the key, `Some("")` when a pass holds a
    /// present value that trims to nothing, otherwise the cut-and-trimmed
    /// value. Same copy and trim as [`Self::read_string`].
    pub(crate) fn read_string_presence(&self, key: &str, capacity: usize) -> Option<String> {
        let payload = capacity.checked_sub(1)?;
        self.fold_rules_values(key, None, |_, raw| {
            Some(strtrim_ascii(truncate_native_bytes(raw, payload)).to_string())
        })
    }

    /// `ObjectTypeClass::ReadINI @ 0x005F92D0` reads AlphaImage into its
    /// 25-byte field with the current text as default; missing/empty reads
    /// retain it, while literals such as `NONE` remain ordinary names.
    pub(crate) fn read_object_alpha_image(&self, current: &str) -> String {
        self.read_string_with("AlphaImage", 0x19, current.to_owned(), |_, value| {
            value.to_owned()
        })
    }

    /// Ares 3.0 PCXFile reader100762C0: ReadString through the shared 2048-byte
    /// buffer, then copy31 bytes into char[32] and lowercase. An absent/empty
    /// read retains the previous filename (the projected read_name policy).
    /// Original reader controls: tools/sidebar_oracle/pcx_cameos.json.
    pub(crate) fn read_ares_pcx_filename(&self, key: &str) -> Option<String> {
        let _ares = crate::rules::ares_switch::ares_reads();
        self.read_name(key, 0x800)
            .map(|name| truncate_native_bytes(name, 0x1f).to_ascii_lowercase())
    }

    /// [`Self::read_name`] for a name a type factory resolves: `None` also for
    /// `none` and `<none>`, which the factories answer null
    /// ([`is_native_none_type_name`]).
    pub fn read_type_name(&self, key: &str, capacity: usize) -> Option<&str> {
        self.read_name(key, capacity)
            .filter(|name| !is_native_none_type_name(name))
    }

    /// The list read every native type, house, sound and ability list shares:
    /// ReadString(key, "", buffer, `capacity`), then [`strtok`] on `","`.
    /// `None` when ReadString returns 0 (absent key), where the native
    /// readers keep the caller's current list. A present value replaces it,
    /// even with no tokens (`,,,`). Tokens keep their spaces; resolving each
    /// one (type lookup, `atoi`, ability name) is the caller's.
    ///
    /// Native buffers: 0x80 for type, house, sound and ability lists
    /// (`0x0067B550`, `0x004750D0`, `0x00525430`, `0x00477640`,
    /// `Prerequisite_INI_Parser @ 0x004770E0`); 0x200 for the int vectors.
    pub fn read_list(&self, key: &str, capacity: usize) -> Option<Vec<&str>> {
        self.read_name(key, capacity)
            .map(|value| strtok(value, COMMA).collect())
    }

    /// ReadHousesList475260: ReadString128, comma-only strtok, then the
    /// caller's byte-exact House::FromName50C170 lookup. An unknown (-1)
    /// index sets bit31 through x86's masked shift. Missing/empty keeps the
    /// supplied mask. House array order, not token order, consumes this mask.
    /// Ares hooks47527C/475297 expand only the buffer to0x800; lookup,
    /// delimiters and directional bits remain with this same reader.
    pub fn read_houses_list(
        &self,
        key: &str,
        default: u32,
        mut find_house: impl FnMut(&str) -> Option<usize>,
    ) -> u32 {
        let capacity = if crate::rules::ares_switch::ares_way() {
            0x800
        } else {
            0x80
        };
        let Some(tokens) = self.read_list(key, capacity) else {
            return default;
        };
        tokens.into_iter().fold(0, |mask, token| {
            mask | 1u32.wrapping_shl(find_house(token).map_or(u32::MAX, |index| index as u32))
        })
    }

    /// `CCINIClass::ReadSoundList @ 0x00525430`: [`Self::read_list`] at 0x80.
    /// `None` for an absent key, which keeps the current list.
    ///
    /// RESIDUAL: native adds only the tokens `VocClass::FindPtrByName`
    /// (`0x00751520`) resolves (`0x005254AD`). VoiceSelect uses the fixed
    /// SoundRegistry binder; other current consumers keep every token.
    /// Trigger: a token naming a sound `soundmd.ini` lacks,
    /// spaces included. Effect: a longer list, so a pick drawn over it (death
    /// sounds, Gattling and per-shot reports) can choose a different item.
    /// Frequency: never on retail data.
    pub fn read_sound_list(&self, key: &str) -> Option<Vec<&str>> {
        self.read_list(key, 0x80)
    }

    /// [`Self::read_list`] through the `CString` tokenizer instead: the
    /// ReadString copy goes through `Tokenize(",")` (`0x007B5F10`, the same
    /// boundaries as [`strtok`]) and each token is trimmed of spaces only
    /// (`0x007B51D0`/`0x007B5230` with `" "`). A token of spaces stays as an
    /// empty token. Used by the game-mode roster rows and the map and PKT
    /// `GameMode=` filter lists.
    pub fn read_trimmed_list(&self, key: &str, capacity: usize) -> Option<Vec<&str>> {
        self.read_list(key, capacity).map(|tokens| {
            tokens
                .into_iter()
                .map(|token| token.trim_matches(' '))
                .collect()
        })
    }

    /// ReadString into `char[capacity]` on each rules pass, handing the
    /// copied text and the field's current value to `apply`: the shape of
    /// native readers that parse the ReadString buffer themselves and keep
    /// the field on text they reject (enum names, catalog lookups). Absent
    /// keeps `current`.
    pub fn read_string_with<T>(
        &self,
        key: &str,
        capacity: usize,
        current: T,
        mut apply: impl FnMut(T, &str) -> T,
    ) -> T {
        let Some(payload) = capacity.checked_sub(1) else {
            return current;
        };
        self.fold_rules_values(key, current, |current, raw| {
            match strtrim_ascii(truncate_native_bytes(raw, payload)) {
                "" => current,
                value => apply(current, value),
            }
        })
    }

    /// ReadString into `char[capacity]`, then one `sscanf("%d,%d,...")`
    /// over `current`: each converted field replaces its slot and the scan
    /// stops at the first it cannot convert (a comma must follow each number
    /// at once). Absent keeps `current`.
    pub fn read_int_fields<const N: usize>(
        &self,
        key: &str,
        capacity: usize,
        current: [i32; N],
    ) -> [i32; N] {
        self.read_int_fields_present(key, capacity, current)
            .unwrap_or(current)
    }

    /// The same partial decimal scan, retaining ReadString's presence result.
    /// Ares custom-foundation lists terminate on a missing/empty string, not
    /// on a failed numeric conversion (which still contributes zeroes).
    pub fn read_int_fields_present<const N: usize>(
        &self,
        key: &str,
        capacity: usize,
        current: [i32; N],
    ) -> Option<[i32; N]> {
        self.read_string_with(key, capacity, None, |retained, value| {
            let mut out = retained.unwrap_or(current);
            scan_int_fields(value, &mut out);
            Some(out)
        })
    }

    /// [`Self::read_int_fields`]' scan alone: `Some` only when all `N`
    /// fields convert, where a caller rejects text the native scan would
    /// leave partly unwritten.
    pub fn read_int_fields_complete<const N: usize>(
        &self,
        key: &str,
        capacity: usize,
    ) -> Option<[i32; N]> {
        let mut out = [0; N];
        let value = self.read_name(key, capacity)?;
        (scan_int_fields(value, &mut out) == N).then_some(out)
    }

    /// `DifficultyClass::ReadINI_IntVector @ 0x00475D70`: ReadString into a
    /// 0x200 buffer, `strtok(",")`, [`crt_atoi`] per token. `None` for an
    /// absent key, where the native reader copies the caller's vector.
    pub fn read_int_list(&self, key: &str) -> Option<Vec<i32>> {
        self.read_list(key, 0x200)
            .map(|tokens| tokens.into_iter().map(crt_atoi).collect())
    }

    /// `0x00476340` (ParticleSystemType `SpawnDirection=`): ReadString into
    /// 0x200 bytes, then three `strtok(",")` tokens through CRT `atof`
    /// ([`parse_leading_f64`]) into a float vector, each stored with `FSTP
    /// float` (`0x004763A1`, `0x004763B7`, `0x004763D8`). Absent keeps
    /// `default`; a missing token reads as 0 where native passes NULL to `atof`.
    pub fn read_float_tokens(&self, key: &str, default: [NativeF32Bits; 3]) -> [NativeF32Bits; 3] {
        let Some(tokens) = self.read_list(key, 0x200) else {
            return default;
        };
        std::array::from_fn(|index| {
            let value = tokens
                .get(index)
                .map_or(0.0, |token| parse_leading_f64(token));
            MaskedX87Chop53::store_f32_masked_chop(MaskedX87Chop53::load_f64(
                NativeF64Bits::from_bits(value.to_bits()),
            ))
        })
    }

    /// `0x00476B20` (ParticleType `ColorList=`): ReadString into 0x200 bytes,
    /// then `strtok(",")` in groups of three. The first token of a group
    /// loses its first byte (the `(`), the third its last (the `)`), and each
    /// goes through [`crt_atoi`] into a byte; a group missing a token adds
    /// nothing. `None` for an absent key, which keeps the current list.
    pub fn read_color_list(&self, key: &str) -> Option<Vec<[u8; 3]>> {
        let tokens = self.read_list(key, 0x200)?;
        let mut tokens = tokens.into_iter();
        let mut colors = Vec::new();
        while let Some(red) = tokens.next() {
            let (Some(green), Some(blue)) = (tokens.next(), tokens.next()) else {
                break;
            };
            let red = red
                .char_indices()
                .nth(1)
                .map_or("", |(start, _)| &red[start..]);
            let blue = blue
                .char_indices()
                .last()
                .map_or("", |(end, _)| &blue[..end]);
            colors.push([red, green, blue].map(|component| crt_atoi(component) as u8));
        }
        Some(colors)
    }

    /// TechnoTypeClass::ReadINI's text-coordinate read `0x00476420`
    /// (`DamageSmokeOffset`, `DestroySmokeOffset`, `RefinerySmokeOffset*`,
    /// `NaturalParticleLocation`; ParticleSystemType `NextParticleOffset`):
    /// ReadString into 0x200 bytes, then three `strtok(",")` tokens through
    /// [`crt_atoi`]. Unlike [`Self::read_coord3`], a space before a comma is
    /// harmless, and stock `100, 100, 275` reads whole. Absent keeps
    /// `default`.
    ///
    /// Fewer than three tokens pass NULL to `atoi`, which faults natively;
    /// VERA reads each missing component as 0. Stock values are all triples.
    pub fn read_coord_tokens(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        let Some(tokens) = self.read_list(key, 0x200) else {
            return default;
        };
        std::array::from_fn(|index| tokens.get(index).map_or(0, |token| crt_atoi(token)))
    }

    /// TechnoType7121D1..7121EB -> ReadSpeedType476FC0: exact key,
    /// 128-byte ReadString, empty retains the current field, other unknown
    /// names store -1 without clamping. Each rules pass supplies its prior
    /// field as default. Executed controls: rules_oracle/infantry_speed_type.
    pub fn read_speed_type(&self, key: &str, default: SpeedType) -> SpeedType {
        self.fold_rules_values(key, default, |current, raw| {
            let value = strtrim_ascii(truncate_native_bytes(raw, 127));
            if value.is_empty() {
                current
            } else {
                SpeedType::from_ini(value)
            }
        })
    }

    /// ReadCoord529CA0 (`CCINIClass` coordinate read `0x00529CA0`, the art FLH
    /// keys): a 64-byte buffer, trim, then `%d,%d,%d` (`0x008189B0`), each `,`
    /// a literal that must follow the previous number at once.
    /// Missing/empty input returns the current coordinate. Complete decimal
    /// triples retain signed32 wrapping and ignore text after the third number.
    /// Original incomplete nonempty scans expose stale ABI argument bits (the
    /// key, section and default pointers); modded malformed coordinates
    /// deterministically retain `default` here. Stock coordinates are all
    /// full triples.
    /// Executable coverage: tools/projectile_oracle/ifv_fire_coord.
    pub fn read_coord3(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        self.read_coord3_value(key).unwrap_or(default)
    }

    /// [`Self::read_coord3`]'s scan alone: `None` wherever it keeps its default.
    pub fn read_coord3_value(&self, key: &str) -> Option<[i32; 3]> {
        self.read_int_fields_complete(key, 64)
    }

    /// `CCINIClass::ReadMinMax @ 0x00529880`: the value cut to 63 bytes and
    /// trimmed, then `sscanf("%d,%d")` (`0x0081C000`); the comma must follow
    /// the first number at once. Absent keeps `default`.
    ///
    /// The scan's destinations are the reader's own section and key argument
    /// slots, so an incomplete scan stores stale pointer bits natively; like
    /// [`Self::read_coord3`], VERA keeps `default` for that malformed input.
    /// Each rules pass supplies its prior pair.
    pub fn read_minmax(&self, key: &str, default: [i32; 2]) -> [i32; 2] {
        self.fold_rules_values(key, default, |current, raw| {
            let mut out = [0; 2];
            let complete = scan_int_fields(strtrim_ascii(truncate_native_bytes(raw, 63)), &mut out)
                == out.len();
            if complete { out } else { current }
        })
    }

    /// [`Self::read_coord3`]'s `Read3Int @ 0x00529CA0` scan folded across the
    /// retained rules passes: `BuildingTypeClass::ReadINI @ 0x0045FE50` reads
    /// the `VoxelBarrelOffsetTo*` keys (`0x00464697..0x00464734`) once per
    /// layer with the destination's current content as the default, so a
    /// missing or malformed later read keeps the earlier layer's triple. The
    /// first pass's native default is uninitialized type memory (the
    /// constructor `0x0045DD90` never writes the triples), which callers
    /// replace with `(0,0,0)`. Each rules pass supplies its prior triple.
    pub fn read_coord3_fold(&self, key: &str, default: [i32; 3]) -> [i32; 3] {
        self.fold_rules_values(key, default, |current, raw| {
            let mut out = [0; 3];
            let complete = scan_int_fields(strtrim_ascii(truncate_native_bytes(raw, 63)), &mut out)
                == out.len();
            if complete { out } else { current }
        })
    }

    /// `INIClass::ReadRect @ 0x00527CC0`: a missing key scans the reader's
    /// literal `"0,0,0,0"` (`0x00825BC8`) whatever the caller's default. A
    /// present value is cut to 63 bytes, trimmed, and scanned with
    /// `sscanf("%d,%d,%d,%d")` over destinations preloaded from `default`, so
    /// a valid prefix overlays the defaults field by field and text after the
    /// fourth number is ignored.
    pub fn read_rect(&self, key: &str, default: [i32; 4]) -> [i32; 4] {
        let Some(value) = self.read_name(key, 64) else {
            return [0; 4];
        };
        let mut out = default;
        scan_int_fields(value, &mut out);
        out
    }

    /// Original474B50: ReadString64 then one `%d,%d,%d` scan, byte narrowing.
    /// Literal commas must immediately follow each of the first two numbers;
    /// a suffix there stops the WHOLE scan. Absent/empty input keeps the default.
    /// Original incomplete nonempty scans copy uninitialized/reused locals.
    /// A proven native caller loop may supply its reused scanf destinations;
    /// an empty value returns the default without touching those destinations.
    /// Other callers pass None, retaining the current RGB on incomplete scans
    /// as deterministic recovery for their uninitialized-stack domain.
    /// Full-reader controls: tools/projectile_oracle/line_trail.json and
    /// tools/berserk_color.json (all three ColorAdd caller loops).
    pub fn read_color_rgb(
        &self,
        key: &str,
        default: [u8; 3],
        mut scan_locals: Option<&mut [i32; 3]>,
    ) -> [u8; 3] {
        self.fold_rules_values(key, default, |current, raw| {
            Self::read_color_rgb_raw(raw, current, scan_locals.as_deref_mut())
        })
    }

    /// One native ReadColorRGB @0x00474B50 input with the caller's current
    /// color as its default. TerrainTypeClass defers this read until its
    /// Image's SHP frame-0 header color has been bound.
    pub(crate) fn read_color_rgb_value(raw: &str, default: [u8; 3]) -> [u8; 3] {
        Self::read_color_rgb_raw(raw, default, None)
    }

    fn read_color_rgb_raw(
        raw: &str,
        current: [u8; 3],
        mut scan_locals: Option<&mut [i32; 3]>,
    ) -> [u8; 3] {
        let value = strtrim_ascii(truncate_native_bytes(raw, 63));
        if value.is_empty() {
            return current;
        }
        let retained = scan_locals.is_some();
        let mut fresh = [0; 3];
        let out = scan_locals.as_deref_mut().unwrap_or(&mut fresh);
        let assigned = scan_int_fields(value, out);
        if retained || assigned == out.len() {
            out.map(|component| component as u8)
        } else {
            current
        }
    }

    /// ReadSpeed (P19): `read_int(-1)` sentinel; -1 -> default; else clamp 0..100,
    /// `(v<<8)/100` truncate-toward-zero (Rust i32 `/` truncates toward 0),
    /// clamp255. `100→255`, `50→128`, `7→17`, `0→0`. (ledger #18)
    ///
    /// NB present-empty `Speed=` -> `read_int("")` = atoi("") = 0 (NOT the -1
    /// sentinel) -> `(0<<8)/100` = 0, NOT the call-site default. Correct per
    /// P4/P18; corpus harness scans stock for present-empty Speed/Range.
    ///
    /// Retail provenance: INI speed conversion — `CCINIClass__ReadSpeed` @ `0x00474810`.
    pub fn read_speed(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |current, raw| {
            let parsed = parse_read_int(-1, raw);
            if parsed == -1 {
                current
            } else {
                let capped = parsed.clamp(0, 100);
                let scaled = (capped << 8) / 100;
                scaled.min(255)
            }
        })
    }

    /// Phobos `INIParser::ReadSpeed`: `ReadDouble` rather than `ReadInt`, so a
    /// fractional `SubterraneanSpeed=7.5` becomes the native 19 whole
    /// leptons/frame. A negative/absent read keeps `current`; otherwise the
    /// value is clamped to 100, converted by `(v * 256) / 100`, truncated and
    /// capped at 255 (`src/Utilities/INIParser.h`).
    pub fn read_speed_double(&self, key: &str, current: i32) -> i32 {
        self.read_double_with(key, current, |current, parsed| {
            if parsed >= 0.0 {
                phobos_speed_from_double(parsed)
            } else {
                current
            }
        })
    }

    /// [`Self::read_speed_double`] for a `Nullable<int>` per-type speed: an
    /// absent key and a negative read both keep `current`; a present zero is
    /// `Some(0)`.
    pub fn read_nullable_speed_double(&self, key: &str, current: Option<i32>) -> Option<i32> {
        self.read_double_with(key, current, |current, parsed| {
            if parsed >= 0.0 {
                Some(phobos_speed_from_double(parsed))
            } else {
                current
            }
        })
    }

    /// TechnoType ReadINI71464A..71469F reads Speed through ReadInt(-1).
    /// Each -1 keeps the prior rules-pass value; other values are signed
    /// clamped to0..100. Retain that canonical percent representation here;
    /// util::fixed_math::ra2_speed_to_leptons_per_frame owns conversion to the
    /// native Type+678 whole leptons. This is distinct from ReadSpeed474810.
    /// Native execution: spatial_oracle/base_defense_response speed_history.
    pub fn read_techno_speed(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |current, raw| {
            let parsed = parse_read_int(-1, raw);
            if parsed == -1 {
                current
            } else {
                parsed.clamp(0, 100)
            }
        })
    }

    /// `CCINIClass__ReadRange @ 0x00474620`: read the key through
    /// `ReadDouble` with a hardcoded `-1.0` default (`0x00474628`), compare
    /// against `0x007E4900` (= `-1.0`) and return the CALLER's default
    /// unconverted on a match — covering both an absent key and a literal `-1`.
    ///
    /// Otherwise the value is a CELL count that the reader converts to leptons:
    /// `FMUL double ptr [0x007E1710]` at `0x0047464C`, where that address holds
    /// `0x4070000000000000` = `256.0`, then `Math__ftol @ 0x007C5F00`, whose
    /// control word `0x0E7F` selects chop. Fixed-point `to_num::<i32>()`
    /// instead floors toward −∞; it is not interchangeable with this reader's
    /// chop conversion.
    ///
    /// `Math__ftol` executes `FISTP qword` and the caller keeps only the low
    /// dword, so from 8388608 cells on the leptons wrap, and past 2^63 (or at
    /// `±inf`) `FISTP` stores integer-indefinite, whose low dword is zero. A
    /// host's `Range=2147483647` (2^31 cells after the binary32 scan) is
    /// therefore 0 leptons, as in gamemd, not a range over the whole map.
    ///
    /// One residual, out of reach of any data:
    ///
    /// * A NaN never reaches `ftol` at all: `FCOM` against `-1.0` sets C3 for
    ///   unordered as well as equal, and the `TEST AH,0x40` at `0x0047463E`
    ///   takes the sentinel exit, returning the caller's default. Rust returns
    ///   `0`. Inert in practice because `parse_read_double` scans a numeric
    ///   prefix and cannot produce NaN.
    ///
    /// The lepton scale is load-bearing and was missing here until it was
    /// re-derived from the disassembly on 2026-09-02 — the Ghidra decompiler
    /// elides the `FMUL` because it is folded into the x87 argument chain that
    /// `Math__ftol` consumes, so the pseudocode shows a bare `ftol`. Stock
    /// `[CrateRules] CrateRadius=3.0` is 768 leptons, consistent with the
    /// RulesClass constructor default of `0x280` (2.5 cells).
    pub fn read_range(&self, key: &str, default: i32) -> i32 {
        self.fold_rules_values(key, default, |current, raw| {
            let parsed = parse_read_double(raw);
            if parsed == -1.0 {
                current
            } else {
                crate::util::native_x87::X87Chop53::ftol_f64_low_masked(parsed * 256.0)
            }
        })
    }

    /// `ReadINIBase64BinarySectionSourceOrder @ 0x00526FB0` (IsoMapPack5,
    /// OverlayPack, OverlayDataPack, PreviewPack, Digest): each physical entry
    /// name queries the shared value index, including duplicate occurrences.
    /// Values are cut to 127 bytes and trimmed, then joined for Base64Pipe.
    /// Entry names are not parsed or sorted.
    pub fn read_packed_text(&self) -> String {
        self.physical_keys()
            .filter_map(|key| self.get(key))
            .map(|value| strtrim_ascii(truncate_native_bytes(value, 0x7F)))
            .collect()
    }

    /// `INIClass::ReadCommaHexUTF16 @ 0x00528F00` on this section's `key`; see
    /// [`read_comma_hex_utf16`]. The failed-first-token scratch is this
    /// section name's `CRCEngine` hash, as on the native fresh-file cache miss.
    pub fn read_comma_hex_utf16(&self, key: &str, default: &[u16], max_units: usize) -> Vec<u16> {
        let name: Vec<u8> = self.name.chars().map(|character| character as u8).collect();
        read_comma_hex_utf16(
            self.value(key),
            default,
            max_units,
            crate::assets::mix_hash::crc_engine(&name),
        )
    }
}

fn parse_read_int(default: i32, raw: &str) -> i32 {
    parse_read_int_value(raw).unwrap_or(default)
}

fn parse_campaign_score_time(raw: &str) -> i32 {
    let bytes = raw.as_bytes();
    let mut cursor = 0;
    let mut parts = [0i32; 3];
    for index in 0..3 {
        let Some((value, next)) = scan_decimal_i32_width(bytes, cursor, 2) else {
            break;
        };
        parts[index] = value;
        cursor = next;
        if index != 2 {
            if bytes.get(cursor) != Some(&b':') {
                break;
            }
            cursor += 1;
        }
    }
    parts[0]
        .wrapping_mul(3_600)
        .wrapping_add(parts[1].wrapping_mul(60))
        .wrapping_add(parts[2])
        .wrapping_mul(60)
}

fn scan_decimal_i32_width(bytes: &[u8], mut cursor: usize, width: usize) -> Option<(i32, usize)> {
    while bytes.get(cursor).is_some_and(u8::is_ascii_whitespace) {
        cursor += 1;
    }
    let start = cursor;
    if bytes
        .get(cursor)
        .is_some_and(|byte| matches!(byte, b'+' | b'-'))
    {
        cursor += 1;
    }
    let digit_start = cursor;
    while cursor < bytes.len() && cursor - start < width && bytes[cursor].is_ascii_digit() {
        cursor += 1;
    }
    if cursor == digit_start {
        return None;
    }
    let token = std::str::from_utf8(&bytes[start..cursor]).ok()?;
    Some((token.parse().ok()?, cursor))
}

/// Source bytes `INIClass__ReadCommaHexUTF16` copies before trimming: the
/// `strncpy(0x5000)` at `0x00529097` is terminated at `0x4FFF`.
const COMMA_HEX_ENCODED_BYTES: usize = 0x4fff;

/// `INIClass__ReadCommaHexUTF16` @ `0x00528F00`: decode a comma-separated
/// list of hexadecimal UTF-16 code units.
///
/// The raw value is `strtrim`med (bytes <= 0x20) and comma-tokenized with
/// `strtok`, so empty tokens are skipped. Each token is read with
/// `sscanf("%x")` into one scratch dword whose result is ignored: a failed
/// conversion repeats the previous unit. On the fresh-file section-pointer
/// cache miss that scratch starts as the section-name CRC, so a failed first
/// conversion emits its low 16 bits. At most `max_units` units are written;
/// the visible result ends at the first zero unit. A missing or trimmed-empty
/// value yields `default` (itself capped at `max_units`).
fn read_comma_hex_utf16(
    raw: Option<&str>,
    default: &[u16],
    max_units: usize,
    section_crc: u32,
) -> Vec<u16> {
    let raw = raw.unwrap_or_default();
    let raw = &raw[..raw.find('\0').unwrap_or(raw.len())];
    // strtrim at 0x0052909F removes bytes <= 0x20, unlike sscanf whitespace.
    let value = strtrim_ascii(truncate_native_bytes(raw, COMMA_HEX_ENCODED_BYTES));
    if value.is_empty() {
        return default
            .iter()
            .copied()
            .take(max_units)
            .take_while(|u| *u != 0)
            .collect();
    }
    let mut scratch = section_crc;
    let mut units = Vec::new();
    // strtok skips empty comma-delimited tokens. A whitespace-only token is
    // still a token and a failed conversion repeats the preceding value.
    for token in strtok(value, COMMA).take(max_units) {
        if let Some(value) = scan_hex_u32(token.as_bytes()) {
            scratch = value;
        }
        units.push(scratch as u16);
    }
    // The original scans up to its token count, appends NUL, then returns
    // wcslen: keep its visible result.
    units.truncate(units.iter().position(|u| *u == 0).unwrap_or(units.len()));
    units
}

/// CRT `sscanf("%x")` for one token: optional whitespace and sign, an
/// optional `0x` prefix only when digits follow, then hex digits.
pub fn scan_hex_u32(token: &[u8]) -> Option<u32> {
    let start = token.iter().position(|b| !is_crt_space(*b))?;
    let mut bytes = &token[start..];
    let negative = bytes.first() == Some(&b'-');
    if matches!(bytes.first(), Some(b'+' | b'-')) {
        bytes = &bytes[1..];
    }
    // CRT sscanf rejects a bare/invalid 0x prefix; parsing just its leading
    // zero would incorrectly replace the prior conversion with zero.
    if bytes.starts_with(b"0x") || bytes.starts_with(b"0X") {
        bytes = &bytes[2..];
    }
    let mut any = false;
    let mut value = 0u32;
    for byte in bytes {
        let digit = match byte {
            b'0'..=b'9' => byte - b'0',
            b'a'..=b'f' => byte - b'a' + 10,
            b'A'..=b'F' => byte - b'A' + 10,
            _ => break,
        };
        any = true;
        value = value.wrapping_mul(16).wrapping_add(u32::from(digit));
    }
    any.then_some(if negative {
        value.wrapping_neg()
    } else {
        value
    })
}

/// `INIClass__PutUTF16AsHexCSV` @ `0x00528E00`: each code unit as unpadded
/// lowercase hex followed by a comma, including after the last unit.
pub fn encode_comma_hex_utf16(units: &[u16]) -> String {
    let mut out = String::with_capacity(units.len() * 5);
    for unit in units.iter().take_while(|unit| **unit != 0) {
        out.push_str(&format!("{unit:x}"));
        out.push(',');
    }
    out
}

/// ReadInt's parse of the stored value, untrimmed (`0x0052784A..0x005278C6`):
/// a leading `$` scans `"$%x"`, a last byte `h`/`H` scans `"%xh"` (a failed
/// `%x`, `None`, keeps the caller's default), anything else is [`crt_atoi`].
/// Executed controls: tools/rules_oracle/ini_token_readers.
pub fn parse_read_int_value(raw: &str) -> Option<i32> {
    let hex = if let Some(rest) = raw.strip_prefix('$') {
        rest
    } else if raw
        .as_bytes()
        .last()
        .is_some_and(|b| b.eq_ignore_ascii_case(&b'h'))
    {
        raw
    } else {
        return Some(crt_atoi(raw));
    };
    scan_hex_u32(hex.as_bytes()).map(|value| value as i32)
}

/// ReadBool's parse of a present value; see [`IniSection::read_bool`].
pub(crate) fn parse_read_bool(default: bool, raw: &str) -> bool {
    read_bool_decision(raw).unwrap_or(default)
}

/// ReadBool's verdict on the stored value's untrimmed first byte
/// (`0x0052976B`): `None` where it returns its default.
pub fn read_bool_decision(raw: &str) -> Option<bool> {
    match raw.bytes().next().map(|byte| byte.to_ascii_uppercase()) {
        Some(b'1') | Some(b'T') | Some(b'Y') => Some(true),
        Some(b'0') | Some(b'F') | Some(b'N') => Some(false),
        _ => None,
    }
}

/// The binary64 0.01 at `0x007E3808`: the percent scale of ReadDouble
/// (`0x0052857E`), ReadPowerups (`0x00673FAF`) and the Verses reader.
pub const PERCENT_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3f84_7ae1_47ae_147b);

pub(crate) fn parse_read_double(raw: &str) -> f64 {
    let value = strtrim_ascii(raw);
    let widened = f64::from(parse_leading_f32(value));
    if !value.as_bytes().contains(&b'%') {
        return widened;
    }
    // `fld qword; fmul qword [0x007E3808]; fstp qword` (`0x0052857A..0x00528584`).
    scale_percent(widened)
}

/// Phobos `ReadSpeed`'s conversion after its `ReadDouble`: clamp to 100,
/// `(v * 256) / 100`, C++ `F2I` truncation and the 255 lepton/frame cap.
fn phobos_speed_from_double(parsed: f64) -> i32 {
    let scaled = (parsed.min(100.0) * 256.0) / 100.0;
    (scaled as i32).min(255)
}

/// A double times [`PERCENT_SCALE`] under the game's control word 0x0E7F,
/// which Math__ftol (`0x007C5F00`) installs and never restores: the product is
/// chopped at 53 bits, one ulp below the nearest-rounded product for values
/// such as `70%` (0.7's own double) or `90%` (the double below 0.9).
pub(crate) fn scale_percent(value: f64) -> f64 {
    let scaled = MaskedX87Chop53::mul(
        MaskedX87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits())),
        MaskedX87Chop53::load_f64(PERCENT_SCALE),
    );
    f64::from_bits(MaskedX87Chop53::store_f64_masked_chop(scaled).bits())
}

/// A `strncpy` cut to `max_bytes` source bytes. The store widens each source
/// byte to one character (`util::native_string::widen_bytes`), so the cut
/// counts characters, not UTF-8 bytes; test text outside that byte domain has
/// no native identity and is cut the same way.
pub fn truncate_native_bytes(value: &str, max_bytes: usize) -> &str {
    value
        .char_indices()
        .nth(max_bytes)
        .map_or(value, |(end, _)| &value[..end])
}

/// `strtrim` @ `0x00727CF0`, over chars (one per native byte): drop the
/// leading chars <= 0x20, shift the text down, then clear trailing chars
/// <= 0x20 until one is kept or the char at the old start offset has been
/// cleared. A trailing run therefore reaches back no further than that
/// offset: `"  x  "` -> `"x "`, `"  x "` -> `"x "`, `" ab "` -> `"ab"`.
/// Executed controls: tools/rules_oracle/ini_token_readers.
pub fn strtrim_ascii(s: &str) -> &str {
    let leading = s.bytes().take_while(|&b| b <= STRTRIM_MAX).count();
    let text = &s[leading..];
    let trimmed = text.trim_end_matches(|c: char| u32::from(c) <= u32::from(STRTRIM_MAX));
    if leading == 0 {
        return trimmed;
    }
    let chars = text.chars().count();
    let kept = trimmed.chars().count();
    let end = match leading.cmp(&chars) {
        std::cmp::Ordering::Less => kept.max(leading),
        // The cleared char is the shifted text's terminator: nothing is trimmed.
        std::cmp::Ordering::Equal => chars,
        // The old offset lies past the shifted text and is never cleared.
        std::cmp::Ordering::Greater => kept,
    };
    truncate_native_bytes(text, end)
}

/// CRT `strtok` (`0x007C9CC2`) over one copied value: tokens are the maximal
/// runs of non-delimiter characters, so leading, repeated and trailing
/// delimiters produce no empty token, and no token is trimmed. Every native
/// comma list passes `","`; the sound registry passes `" \t\n"`.
pub fn strtok<'a>(value: &'a str, delimiters: &'a [char]) -> impl Iterator<Item = &'a str> {
    value.split(delimiters).filter(|token| !token.is_empty())
}

/// The C-locale `isspace` set CRT `atoi` and `sscanf` skip (ctype `_SPACE`):
/// tab, LF, VT, FF, CR and space.
fn is_crt_space(byte: u8) -> bool {
    matches!(byte, b'\t' | b'\n' | 0x0b | 0x0c | b'\r' | b' ')
}

/// CRT `atoi` (`0x007C9B72`, reached through `0x007C9BFD`): skip C-locale
/// `isspace` bytes, take one optional sign, then decimal digits, stopping at
/// the first other byte; the running total wraps in 32 bits and a leading `-`
/// negates it. `5cells`->5, `abc`->0, ``->0, ` 7`->7, `-50`->-50, `+9`->9,
/// `0x1A`->0 (ReadInt's `$`/`h` hex branches are separate).
pub fn crt_atoi(s: &str) -> i32 {
    let bytes = s.as_bytes();
    let mut index = bytes
        .iter()
        .position(|byte| !is_crt_space(*byte))
        .unwrap_or(bytes.len());
    let negative = bytes.get(index) == Some(&b'-');
    if matches!(bytes.get(index), Some(b'-' | b'+')) {
        index += 1;
    }
    let mut total = 0_i32;
    while let Some(digit) = bytes.get(index).filter(|byte| byte.is_ascii_digit()) {
        total = total.wrapping_mul(10).wrapping_add(i32::from(digit - b'0'));
        index += 1;
    }
    if negative {
        total.wrapping_neg()
    } else {
        total
    }
}

/// One native CRT sscanf `%d` conversion, retaining the unconsumed input for
/// the caller's literal separators. Decimal arithmetic retains the low32 bits.
/// Original7CA530 consumers: Building4615CA and Infantry523DB0; executable
/// fixtures building_body_rules and infantry_sequence_rules preserve both.
pub fn scan_decimal_i32(bytes: &mut &[u8]) -> Option<i32> {
    while bytes.first().is_some_and(|b| is_crt_space(*b)) {
        *bytes = &bytes[1..];
    }
    let negative = bytes.first() == Some(&b'-');
    if negative || bytes.first() == Some(&b'+') {
        *bytes = &bytes[1..];
    }
    if !bytes.first().is_some_and(u8::is_ascii_digit) {
        return None;
    }
    let mut value = 0_u32;
    while let Some(&digit) = bytes.first().filter(|digit| digit.is_ascii_digit()) {
        value = value.wrapping_mul(10).wrapping_add(u32::from(digit - b'0'));
        *bytes = &bytes[1..];
    }
    Some(if negative {
        value.wrapping_neg()
    } else {
        value
    } as i32)
}

/// `sscanf(value, "%d,%d,...")` with one `%d` per slot of `out`: each comma is
/// a literal that must follow the previous number at once. Scanned fields
/// overwrite `out` in order until the first failure; returns how many did.
fn scan_int_fields(value: &str, out: &mut [i32]) -> usize {
    let mut bytes = value.as_bytes();
    let last = out.len().saturating_sub(1);
    for (index, slot) in out.iter_mut().enumerate() {
        let Some(scanned) = scan_decimal_i32(&mut bytes) else {
            return index;
        };
        *slot = scanned;
        if index < last {
            let Some(rest) = bytes.strip_prefix(b",") else {
                return index + 1;
            };
            bytes = rest;
        }
    }
    out.len()
}

/// sscanf "%f"-equivalent leading float (P7): optional sign, decimal mantissa,
/// and optional exponent. Parsing stops at the first byte outside that token
/// (`12.5%` -> 12.5, `1.25e2junk` -> 125). Empty/junk -> 0.0.
pub(crate) fn parse_leading_f32(s: &str) -> f32 {
    leading_float_token(s)
        .and_then(|token| token.parse::<f32>().ok())
        .unwrap_or(0.0)
}

/// Kratos `Parser<double>::TryParse`: CRT `sscanf("%f")` followed by a
/// binary32 multiply by `0.01f` when the raw token contains `%`.
pub(crate) fn parse_kratos_double(s: &str) -> Option<f64> {
    let text = s.trim_start_matches(['\t', '\n', '\x0b', '\x0c', '\r', ' ']);
    let mut value = leading_float_token(text)?.parse::<f32>().ok()?;
    if s.as_bytes().contains(&b'%') {
        value *= 0.01_f32;
    }
    Some(f64::from(value))
}

/// CRT `atof` (`0x007C9D66`), the Verses (`0x0075DE39`) and ReadPowerups
/// (`0x00673FAA`, `0x00673FC2`) route: leading `isspace` bytes skipped, then
/// the decimal/exponent prefix. Unlike ReadDouble's `%f` route, this retains
/// binary64. Executed finite, malformed and exponent forms are pinned in
/// bridge_landing_inputs.json; arbitrary extreme CRT rounding/range behavior
/// is not certified here.
pub(crate) fn parse_leading_f64(s: &str) -> f64 {
    try_parse_leading_f64(s, FloatScanRounding::Nearest).unwrap_or(0.0)
}

#[derive(Clone, Copy)]
enum FloatScanRounding {
    /// Keep the existing stock atof projection independently of Ares %lf.
    Nearest,
    AresChop,
}

fn try_parse_leading_f64(s: &str, rounding: FloatScanRounding) -> Option<f64> {
    let s = s.trim_start_matches(['\t', '\n', '\x0b', '\x0c', '\r', ' ']);
    let token = leading_float_token(s)?;
    let nearest = token.parse::<f64>().ok()?;
    Some(match rounding {
        FloatScanRounding::Nearest => nearest,
        FloatScanRounding::AresChop => chop_decimal_f64(token, nearest),
    })
}

/// Ares ValueableDouble1000EB00 ->10076B60 ->CRT10010040/10083A57
/// retains ambient PC53/chop (WinMain6BBFB7..6BBFCE; canonical startup
/// producer tools/rules_oracle/read_double_percent.py). Reuse the one lexical
/// prefix and binary64 parser, comparing its nearest result exactly against
/// the decimal magnitude before adjusting toward zero. This deterministic
/// numerical policy matches the bounded native EMP reader corpus; arbitrary
/// long-decimal/legacy CRT intermediate double rounding is not certified.
/// It deliberately does not change the existing stock atof reader mode.
fn chop_decimal_f64(token: &str, nearest: f64) -> f64 {
    use num_bigint::BigUint;
    if !nearest.is_finite() || nearest == 0.0 {
        // Native scanner overflow remains infinity (not maximum finite),
        // and a signed zero must retain its original sign bit.
        return nearest;
    }
    let unsigned = token.trim_start_matches(['+', '-']);
    let (mantissa, exponent) =
        unsigned
            .split_once(['e', 'E'])
            .map_or((unsigned, 0), |(mantissa, exponent)| {
                // A nonzero finite parse bounds this exponent by the token's
                // digit count plus the binary64 range. It fits the native scanner.
                (
                    mantissa,
                    scan_decimal_i32(&mut exponent.as_bytes()).expect("valid float exponent"),
                )
            });
    let fractional_digits = mantissa.find('.').map_or(0, |dot| mantissa.len() - dot - 1);
    let digits: Vec<u8> = mantissa.bytes().filter(|byte| *byte != b'.').collect();
    let mut decimal = BigUint::parse_bytes(&digits, 10).expect("validated float mantissa");
    let decimal_exponent = exponent - fractional_digits as i32;
    let ten = BigUint::from(10u8);
    let denominator = if decimal_exponent < 0 {
        ten.pow(decimal_exponent.unsigned_abs())
    } else {
        decimal *= ten.pow(decimal_exponent as u32);
        BigUint::from(1u8)
    };
    let bits = nearest.to_bits();
    let exponent_bits = ((bits >> 52) & 0x7ff) as i32;
    let fraction = bits & ((1u64 << 52) - 1);
    let (significand, binary_exponent) = if exponent_bits == 0 {
        (fraction, -1074)
    } else {
        (fraction | (1u64 << 52), exponent_bits - 1023 - 52)
    };
    let mut binary = BigUint::from(significand) * denominator;
    if binary_exponent >= 0 {
        binary <<= binary_exponent as usize;
    } else {
        decimal <<= binary_exponent.unsigned_abs() as usize;
    }
    if binary > decimal {
        // Decreasing the magnitude bits moves either sign toward zero,
        // including a subnormal's transition to its signed zero.
        f64::from_bits(bits - 1)
    } else {
        nearest
    }
}

/// Ares/Phobos `PartialVector2D<int>` storage: the two scanned slots plus how
/// many the last successful read wrote. `values < 2` means the second slot is
/// stale, so every ranged consumer must use [`Self::low`] and draw nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct PartialIntPair {
    pub low: i32,
    pub high: i32,
    pub values: u8,
}

impl PartialIntPair {
    /// A one-value spelling: Phobos' `PartialVector2D<int>{ 3 }` initializer.
    pub const fn single(value: i32) -> Self {
        Self {
            low: value,
            high: 0,
            values: 1,
        }
    }

    /// `GeneralUtils::GetRangedRandomOrSingleValue`'s non-random arm: the
    /// consumer takes `low` and draws nothing when this is true.
    pub const fn is_single(&self) -> bool {
        self.values < 2 || self.low >= self.high
    }
}

/// Phobos `PartialVector2D<double>` storage: the two scanned double slots plus
/// how many the last successful read wrote. `values < 2` means the second slot
/// is stale, so every ranged consumer must use [`Self::low`] and draw nothing.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PartialDoublePair {
    pub low: f64,
    pub high: f64,
    pub values: u8,
}

impl PartialDoublePair {
    /// A one-value spelling: Phobos' `PartialVector2D<double>{ 1.0 }`.
    pub const fn single(value: f64) -> Self {
        Self {
            low: value,
            high: 0.0,
            values: 1,
        }
    }

    /// `GeneralUtils::GetRangedRandomOrSingleValue`'s non-random arm: the
    /// consumer takes `low` and draws nothing when this is true.
    pub fn is_single(&self) -> bool {
        self.values < 2 || self.low >= self.high
    }
}

/// Phobos `MultiParser<double>::Parse` for `PartialVector2D<double>`:
/// comma-separated tokens, CRTs whitespace trim, `parse_phobos_double` per
/// token; stops at the first token that does not convert or whose
/// `sscanf_s("%[^,]")` token reaches 128 bytes (its temporary buffer is 0x80).
fn scan_partial_double_fields(value: &str, out: &mut [f64; 2]) -> u8 {
    let mut rest = value;
    for (index, slot) in out.iter_mut().enumerate() {
        rest = rest.trim_start_matches(|c: char| c.is_ascii() && is_crt_space(c as u8));
        let token_end = rest
            .as_bytes()
            .iter()
            .position(|byte| *byte == b',')
            .unwrap_or(rest.len());
        if token_end == 0 || token_end >= 128 {
            return index as u8;
        }
        let Some(token) = rest.get(..token_end) else {
            return index as u8;
        };
        let token = token.trim_end_matches(|c: char| c.is_ascii() && is_crt_space(c as u8));
        let Some(parsed) = parse_phobos_double(token) else {
            return index as u8;
        };
        *slot = parsed;
        rest = rest
            .get(token_end..)
            .unwrap_or("")
            .strip_prefix(',')
            .unwrap_or_else(|| rest.get(token_end..).unwrap_or(""));
    }
    out.len() as u8
}

/// Phobos `LandTypeFlags` token list (`none` or a comma list of `LandType`
/// names). Unknown or blank text keeps the previous value.
pub(crate) fn parse_phobos_land_type_flags(text: &str) -> Option<u16> {
    let mut flags = 0u16;
    for token in text.split(',') {
        let token = token.trim();
        if token.is_empty() {
            continue;
        }
        flags |= match token.to_ascii_lowercase().as_str() {
            "none" => 0,
            "clear" => 1 << 0,
            "road" => 1 << 1,
            "water" => 1 << 2,
            "rock" => 1 << 3,
            "wall" => 1 << 4,
            "tiberium" => 1 << 5,
            "beach" => 1 << 6,
            "rough" => 1 << 7,
            "ice" => 1 << 8,
            "railroad" => 1 << 9,
            "tunnel" => 1 << 10,
            "weeds" => 1 << 11,
            _ => return None,
        };
    }
    Some(flags)
}

/// Phobos b90ab4bc Utilities/Parser.h:248..271 `Parser<double>`: `strtod`,
/// cast to binary32, optional binary32 percent scaling, then widen to double.
/// `None` where `strtod` converts nothing or reports ERANGE.
fn parse_phobos_double(raw: &str) -> Option<f64> {
    let parsed = try_parse_leading_f64(raw, FloatScanRounding::Nearest)?;
    // strtod reports ERANGE on overflow and underflow. Reuse the decimal
    // scanner's token to distinguish underflow from literal 0.
    let token = leading_float_token(raw)?;
    let mantissa = token.split(['e', 'E']).next().unwrap_or(token);
    if !parsed.is_finite()
        || (parsed != 0.0 && parsed.abs() < f64::MIN_POSITIVE)
        || (parsed == 0.0 && mantissa.bytes().any(|byte| matches!(byte, b'1'..=b'9')))
    {
        return None;
    }
    let mut value = parsed as f32;
    if raw.contains('%') {
        value *= 0.01_f32;
    }
    Some(f64::from(value))
}

/// Installed Ares Parser<double>10076B60, shared by value and nullable reads.
fn parse_ares_double_bits(value: &str) -> Option<NativeF64Bits> {
    let number = try_parse_leading_f64(value, FloatScanRounding::AresChop)?;
    Some(NativeF64Bits::from_bits(if value.contains('%') {
        scale_percent(number).to_bits()
    } else {
        number.to_bits()
    }))
}

/// The single Ares Parser<int> core, also used by compound int/bool readers.
pub(crate) fn parse_ares_int(value: &str) -> Option<i32> {
    if let Some(decimal) = value.strip_prefix('$') {
        scan_decimal_i32(&mut decimal.as_bytes())
    } else if value
        .as_bytes()
        .last()
        .is_some_and(|last| last.eq_ignore_ascii_case(&b'h'))
    {
        scan_hex_u32(value.as_bytes()).map(|value| value as i32)
    } else {
        scan_decimal_i32(&mut value.as_bytes())
    }
}

/// Phobos `Valueable<ColorStruct>` (`INI_EX::Read3Bytes` at
/// `Utilities/TemplateDef.h:258..273`, then `Parser<BYTE,3>::Parse` at
/// `Utilities/Parser.h:70..106,307..337`): MultiParser splits trimmed comma
/// tokens and `Parser<BYTE>::TryParse` accepts `$%hu`, `%hxh` and `%hu`,
/// rejecting a channel above 255. This is the same split and byte scan as
/// Ares's `parse_ares_color`.
fn parse_phobos_color(value: &str) -> Option<[u8; 3]> {
    parse_ares_color(value)
}

/// Ares 3.0 `detail::parse<T>(value, out, count)` (1000C7E0 for int,
/// 100089C0 for BYTE): the same 0x80-byte token-limited scan as Phobos
/// `MultiParser<int>::Parse` (`scan_partial_int_fields`).
fn scan_ares_fields(value: &str, out: &mut [i32]) -> u8 {
    scan_partial_int_fields(value, out)
}

/// The three-value coordinate reader 100406D0, when all three convert.
fn parse_ares_coord3(value: &str) -> Option<[i32; 3]> {
    let mut fields = [0; 3];
    (scan_ares_fields(value, &mut fields) == 3).then_some(fields)
}

/// `detail::parse<unsigned char>` 100089C0 with three channels, shared by
/// Ares colors and Phobos `Parser<BYTE,3>`: `Parser<BYTE>::TryParse` (10076A10)
/// scans each token like `Parser<int>` (`$%hu`, `%hxh`, `%hu`) into a WORD,
/// keeping its low 16 bits, and accepts it only up to 255.
fn parse_ares_color(value: &str) -> Option<[u8; 3]> {
    let mut fields = [0; 3];
    if scan_ares_fields(value, &mut fields) != 3 {
        return None;
    }
    let channel = |field: i32| u8::try_from(field as u16).ok();
    Some([
        channel(fields[0])?,
        channel(fields[1])?,
        channel(fields[2])?,
    ])
}

/// `MultiParser<int>::Parse(pValue, outValue, count)`: for each slot skip the
/// leading spaces, take everything up to the next comma (`%[^,]`, which needs
/// at least one character and fails once the token reaches 128 bytes in the
/// 0x80-byte buffer), trim the token's trailing spaces and convert it with
/// `Parser<int>::TryParse`. The scan returns at the first slot that yields no
/// token, no buffer fit or no conversion, so a trailing comma counts as one
/// parsed value.
fn scan_partial_int_fields(value: &str, out: &mut [i32]) -> u8 {
    let mut rest = value.as_bytes();
    for (index, slot) in out.iter_mut().enumerate() {
        while rest.first().is_some_and(|byte| is_crt_space(*byte)) {
            rest = &rest[1..];
        }
        let token_end = rest
            .iter()
            .position(|byte| *byte == b',')
            .unwrap_or(rest.len());
        if token_end == 0 || token_end >= 128 {
            return index as u8;
        }
        let mut token = &rest[..token_end];
        while token.last().is_some_and(|byte| is_crt_space(*byte)) {
            token = &token[..token.len() - 1];
        }
        let parsed = std::str::from_utf8(token).ok().and_then(parse_ares_int);
        let Some(parsed) = parsed else {
            return index as u8;
        };
        *slot = parsed;
        rest = rest[token_end..]
            .strip_prefix(b",")
            .unwrap_or(&rest[token_end..]);
    }
    out.len() as u8
}

fn leading_float_token(s: &str) -> Option<&str> {
    let b = s.as_bytes();
    let mut end = usize::from(b.first().is_some_and(|c| matches!(c, b'-' | b'+')));
    let mut mantissa_digits = 0usize;

    while end < b.len() && b[end].is_ascii_digit() {
        mantissa_digits += 1;
        end += 1;
    }
    if b.get(end) == Some(&b'.') {
        end += 1;
        while end < b.len() && b[end].is_ascii_digit() {
            mantissa_digits += 1;
            end += 1;
        }
    }
    if mantissa_digits == 0 {
        return None;
    }

    if b.get(end).is_some_and(|c| matches!(c, b'e' | b'E')) {
        let exponent_mark = end;
        end += 1;
        if b.get(end).is_some_and(|c| matches!(c, b'-' | b'+')) {
            end += 1;
        }
        let exponent_start = end;
        while end < b.len() && b[end].is_ascii_digit() {
            end += 1;
        }
        if end == exponent_start {
            end = exponent_mark;
        }
    }

    Some(&s[..end])
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::{crt_atoi, parse_leading_f32};
    use crate::rules::ini_parser::{IniFile, IniSection};

    /// S0 GATE (design Correction 1): pin the ReadDouble->SimFixed quantization.
    /// gamemd computes `(double)(float)sscanf("%f")`, times the binary64 0.01
    /// under its chop control word if the value holds a '%', and keeps the raw
    /// double ([`super::parse_read_double`], the production reader).
    /// SimFixed (I16F16) is coarser (16 frac bits), so there is no
    /// "bit-identical to gamemd" target — the gate is the quantization rounding mode.
    /// `crate::util::fixed_math::SimFixed::from_num` rounds NEAREST-TIES-EVEN (NOT truncate), so the f32-path
    /// and f64-path must land on the SAME 16.16 value over the stock boundary domain.
    #[test]
    fn test_read_double_precision_matches_gamemd() {
        let rows = [
            "0", "1", "7", "0.5", ".9", "0.016", "100%", "50%", "12.5%",
            "-50%", // NEGATIVE + percent (design §10 requires it)
            "10%0", // "%f" reads 10 (stops at '%'), strchr('%') matches
                    // ANYWHERE -> ×0.01 -> 0.1 (plan-review C-R1). NOT 0.0.
        ];
        for s in rows {
            let reference = super::parse_read_double(s);
            let from_f64 = crate::util::fixed_math::SimFixed::from_num(reference);
            let from_f32 = crate::util::fixed_math::SimFixed::from_num(reference as f32);
            // The f32 and f64 paths agree after 16.16 quantization.
            assert_eq!(
                from_f64, from_f32,
                "path divergence for {s:?}: f64={from_f64} f32={from_f32}"
            );
        }
    }

    fn sec(body: &str) -> IniFile {
        IniFile::from_str(body)
    }

    #[test]
    fn read_factory_matches_original_full_rtti_table_and_layer_defaults() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/trigger_no_factories_events.json",
        ))
        .unwrap();
        let native = &corpus["factory"];
        let names = native["rtti_name_table"].as_array().unwrap();
        assert_eq!(names.len(), 74);
        for row in names {
            let ini = sec(&format!("[S]\nFactory={}\n", row["name"].as_str().unwrap()));
            assert_eq!(
                ini.section("S").unwrap().read_factory("Factory", 0),
                row["value"].as_i64().unwrap() as i32,
                "{row}"
            );
        }
        let controls = native["controls"].as_array().unwrap();
        assert_eq!(controls.len(), 17);
        for row in controls {
            let section_name = row["type"].as_str().unwrap();
            let mut section = IniSection::new(section_name.to_owned());
            if let Some(keys) = row["raw_cache"][section_name].as_object() {
                for (key, value) in keys {
                    section.set(key, value.as_str().unwrap());
                }
            }
            // Stored-empty is deliberately a reader-cache input. Physical
            // Factory= remains omitted by the existing raw loader.
            assert_eq!(
                section.read_factory("Factory", row["before"].as_i64().unwrap() as i32),
                row["after"].as_i64().unwrap() as i32,
                "{row}"
            );
        }
    }

    #[test]
    fn read_edge_maps_air_to_the_fifth_table_name() {
        let mut section = IniSection::new("Control".to_string());
        section.set("Edge", "air");
        assert_eq!(section.read_edge("Edge", -1), 4);
    }

    /// Phobos `Nullable<PartialVector2D<int>>` with `allowNone=false`:
    /// `<default>`, `none`, and `<none>` clear; blank and unparsable text keep
    /// the current value; one token is single and two are a range.
    #[test]
    fn read_phobos_nullable_partial_int_pair_matches_nullable_semantics() {
        use super::PartialIntPair;

        let mut section = IniSection::new("S".to_owned());
        section.set("Default", "<default>");
        section.set("Blank", " ");
        section.set("None", "none");
        section.set("AngleNone", "<none>");
        section.set("Broken", "x");
        section.set("Single", "7");
        section.set("Range", "10,20");
        section.set("Partial", "7,<default>");

        let current = Some(PartialIntPair::single(5));
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("Default", current),
            None
        );
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("None", current),
            None,
            "none clears under allowNone=false"
        );
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("AngleNone", current),
            None,
            "<none> clears under allowNone=false"
        );
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("Blank", current),
            current,
            "an empty value does not pass ReadString and keeps the prior value"
        );
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("Broken", current),
            current
        );
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("Single", None),
            Some(PartialIntPair::single(7))
        );
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("Range", None),
            Some(PartialIntPair {
                low: 10,
                high: 20,
                values: 2,
            })
        );
        assert_eq!(
            section.read_phobos_nullable_partial_int_pair("Partial", None),
            Some(PartialIntPair::single(7)),
            "one parsed token keeps a single value"
        );
    }

    /// Phobos `Nullable<Leptons>`: `<default>`, `none` and `<none>` clear the
    /// value, a number replaces it in leptons, and text `ReadDouble` rejects
    /// leaves the value already there.
    #[test]
    fn read_phobos_nullable_leptons_clears_on_default_and_none() {
        let ini = sec("[S]\nDefault=<default>\nNumber=3\nNone=none\nAngle=<none>\nBroken=x\n");
        let section = ini.section("S").unwrap();
        assert_eq!(
            section.read_phobos_nullable_leptons("Default", Some(768)),
            None
        );
        assert_eq!(
            section.read_phobos_nullable_leptons("Number", None),
            Some(768)
        );
        assert_eq!(
            section.read_phobos_nullable_leptons("None", Some(768)),
            None
        );
        assert_eq!(
            section.read_phobos_nullable_leptons("Angle", Some(768)),
            None
        );
        assert_eq!(
            section.read_phobos_nullable_leptons("Broken", Some(768)),
            Some(768)
        );
    }

    #[test]
    fn read_edge_matches_original_campaign_controls() {
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/input_oracle/campaign_start_houses.json",
        ))
        .expect("executed original House/Edge controls");
        let rows = corpus["edge_controls"].as_array().unwrap();
        assert_eq!(rows.len(), 20);
        for row in rows {
            // Native supplies cached sections, including an empty section or
            // stored-empty value. A physical INI load discards both, so retain
            // the actual reader input through the parser's test owner.
            let mut section = IniSection::new("Control".to_string());
            for (key, value) in row["sections"]["Control"].as_object().unwrap() {
                section.set(key, value.as_str().unwrap());
            }
            let ini = IniFile::from_sections_for_test([section]);
            let default = i32::try_from(row["default"].as_i64().unwrap()).unwrap();
            assert_eq!(
                ini.section("Control").unwrap().read_edge("Edge", default),
                i32::try_from(row["result"].as_i64().unwrap()).unwrap(),
                "{row}, default={default}",
            );
        }
    }

    #[test]
    fn read_color_scheme_matches_original_campaign_controls() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/input_oracle/campaign_start_houses.json",
        ))
        .unwrap();
        let controls = &native["color_controls"];
        let names: Vec<_> = controls["registry"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|scheme| scheme["shade_count"] == 1)
            .map(|scheme| scheme["name"].as_str().unwrap())
            .collect();
        let rows = controls["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 22);
        for row in rows {
            let ini = if let Some(physical) = row["physical_ini"].as_str() {
                IniFile::from_str(physical)
            } else {
                IniFile::from_sections_for_test(row["sections"].as_object().unwrap().iter().map(
                    |(name, values)| {
                        let mut section = IniSection::new(name.clone());
                        for (key, value) in values.as_object().unwrap() {
                            section.set(key, value.as_str().unwrap());
                        }
                        section
                    },
                ))
            };
            let current = row["current"].as_i64().unwrap() as i32;
            assert_eq!(
                ini.section_or_empty("Control").read_color_scheme(
                    "Color",
                    current,
                    names.iter().copied(),
                ),
                row["result"].as_i64().unwrap() as i32,
                "original474A90 {row}",
            );
        }
    }

    #[test]
    fn read_int_value_preserves_deferred_default_and_successful_prior_pass() {
        let mut section = IniSection::new("Header".to_owned());
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), None);
        section.set("NumCoopHumanStartSpots", "$invalid");
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), None);
        section.set("NumCoopHumanStartSpots", "garbage");
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), Some(0));
        let mut patch = IniSection::new("Header".to_owned());
        patch.set("NumCoopHumanStartSpots", "2");
        section.overlay_rules_pass(&patch);
        patch.set("NumCoopHumanStartSpots", "$invalid");
        section.overlay_rules_pass(&patch);
        assert_eq!(section.read_int_value("NumCoopHumanStartSpots"), Some(2));
        assert_eq!(section.read_int("NumCoopHumanStartSpots", 4), 2);
    }

    #[test]
    fn read_houses_list_matches_native_exact_lookup_and_default_controls() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let native = crate::test_fixture::json(if ares_way {
                "tools/input_oracle/ares_allies_reader.json"
            } else {
                "tools/input_oracle/campaign_start_houses.json"
            });
            let controls = &native["allies_reader_controls"];
            assert_eq!(controls["delimiter_hex"], "2c00");
            let names: Vec<_> = controls["registry"]
                .as_array()
                .unwrap()
                .iter()
                .map(|value| value.as_str().unwrap())
                .collect();
            let rows = controls["rows"].as_array().unwrap();
            assert_eq!(rows.len(), 27);
            for row in rows {
                let mut ini = IniFile::empty();
                let section = ini.projection_section_mut("Control");
                for (key, value) in row["sections"]["Control"].as_object().unwrap() {
                    section.set(key, value.as_str().unwrap());
                }
                let actual = section.read_houses_list(
                    "Allies",
                    row["default"].as_u64().unwrap() as u32,
                    |name| names.iter().position(|candidate| *candidate == name),
                );
                assert_eq!(actual, row["result"].as_u64().unwrap() as u32, "{row}");
            }
        }
    }

    #[test]
    fn read_houses_list_matches_extended_native_buffer_controls() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let native = crate::test_fixture::json("tools/input_oracle/ares_allies_reader.json");
            let feature = if ares_way { "ares" } else { "stock" };
            for row in native["extended_controls"].as_array().unwrap() {
                // Exercise ReadString's buffer limit directly. Physical INI line
                // admission belongs to the lexer, independently of this reader.
                let mut ini = IniFile::empty();
                let section = ini.projection_section_mut("Control");
                section.set("Allies", row["value"].as_str().unwrap());
                let names = row["registry"].as_array().unwrap();
                let actual = section.read_houses_list("Allies", 0, |name| {
                    names
                        .iter()
                        .position(|candidate| candidate.as_str() == Some(name))
                });
                assert_eq!(
                    actual,
                    row["observations"][feature]["result"].as_u64().unwrap() as u32,
                    "{} ({feature})",
                    row["name"],
                );
            }
        }
    }

    #[test]
    fn test_crt_atoi_and_leading_f32_helpers() {
        assert_eq!(crt_atoi("5cells"), 5);
        assert_eq!(crt_atoi("-50"), -50);
        assert_eq!(crt_atoi("+9"), 9);
        assert_eq!(crt_atoi(""), 0);
        assert_eq!(crt_atoi(" \t\x0b\x0c\r\n7"), 7);
        assert_eq!(crt_atoi("\x01 7"), 0, "only C isspace bytes are skipped");
        assert_eq!(crt_atoi("- 7"), 0);
        assert_eq!(crt_atoi("4294967297"), 1, "the total wraps in 32 bits");
        assert!((parse_leading_f32("12.5%") - 12.5).abs() < 1e-6);
        assert!((parse_leading_f32(".9") - 0.9).abs() < 1e-6);
        assert!((parse_leading_f32("1.25e2junk") - 125.0).abs() < 1e-6);
        assert!((parse_leading_f32("-2.5E-1%") + 0.25).abs() < 1e-6);
        assert!((parse_leading_f32("1e") - 1.0).abs() < 1e-6);
    }

    /// A supplied existing native cache entry differs from a physical empty
    /// INI line, which both lexical loaders omit. Replay the scalar control.
    #[test]
    fn native_base_response_type_speed_reads_an_empty_supplied_cache_entry() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/spatial_oracle/base_defense_response.json",
        ))
        .unwrap();
        let row = native["speed_history"]
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["raw"] == "")
            .unwrap();
        let mut section = IniSection::new("MTNK".to_owned());
        section.entries.insert("Speed".to_owned(), String::new());
        assert_eq!(
            crate::util::fixed_math::ra2_speed_to_leptons_per_frame(
                section.read_techno_speed("Speed", 7),
            ),
            row["output"]["types"]["MTNK"]["speed"].as_i64().unwrap() as i32,
        );
    }
    /// Phobos `INIParser::ReadSpeed` (`ReadDouble`, then `min(v,100)*256/100`
    /// truncated and capped at 255). `SubterraneanSpeed=7.5` is the native
    /// 19 whole leptons/frame; negative and absent keep the current value.
    #[test]
    fn read_speed_double_quantizes_like_phobos_read_speed() {
        let rows = [
            ("7.5", 19, Some(19)),
            ("5", 12, Some(12)),
            ("10", 25, Some(25)),
            ("100", 255, Some(255)),
            ("101", 255, Some(255)),
            ("0", 0, Some(0)),
            ("-1", 19, None),
        ];
        for (raw, expected, nullable) in rows {
            let ini = sec(&format!("[S]\nSubterraneanSpeed={raw}\n"));
            let section = ini.section("S").unwrap();
            assert_eq!(
                section.read_speed_double("SubterraneanSpeed", 19),
                expected,
                "raw {raw:?}"
            );
            assert_eq!(
                section.read_nullable_speed_double("SubterraneanSpeed", None),
                nullable,
                "nullable raw {raw:?}"
            );
        }
        let ini = sec("[S]\nOther=1\n");
        let section = ini.section("S").unwrap();
        assert_eq!(section.read_speed_double("SubterraneanSpeed", 19), 19);
        assert_eq!(
            section.read_nullable_speed_double("SubterraneanSpeed", Some(7)),
            Some(7)
        );
    }
}

#[cfg(all(test, tests_rules_a_n))]
mod pcx_cameo_tests {
    #[test]
    fn filename_projection_matches_original_ares_reader_controls() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let corpus: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/sidebar_oracle/pcx_cameos.json",
        ))
        .unwrap();
        for control in corpus["readers"].as_array().unwrap() {
            let value = control["value"].as_str().unwrap_or("");
            let ini = crate::rules::ini_parser::IniFile::from_str(&format!(
                "[SYNTHETIC]\nDummy=1\nCameoPCX={value}\n"
            ));
            let section = ini.section("SYNTHETIC").unwrap();
            let projected = section
                .read_ares_pcx_filename("CameoPCX")
                .unwrap_or_else(|| "prior.pcx".to_owned());
            assert_eq!(
                projected,
                control["filename"].as_str().unwrap(),
                "{}",
                control["name"]
            );
        }
    }
}
