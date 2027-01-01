//! `[VoxelAnims]` type data — the flying debris a vehicle or building throws
//! when it dies.
//!
//! gamemd-derived: `VoxelAnimTypeClass::Constructor @ 0x0074AD80` and
//! `VoxelAnimTypeClass::ReadINI @ 0x0074B050`. This is a different class from
//! `AnimClass`: `AnimClass` draws SHP sprites, `VoxelAnimClass` draws a VXL
//! model carried by a `BounceClass` physics body.
//!
//! ## Dependency rules
//! - Part of rules/ — depends only on the INI layer and util/.
//! - Never depends on sim/, render/, ui/, audio/, net/.

use serde::{Deserialize, Serialize};

use crate::rules::ini_parser::IniSection;
use crate::util::native_x87::{NativeF64Bits, X87Chop53};

/// Index into `RuleSet`'s voxel-anim type table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct VoxelAnimTypeId(pub u32);

/// The degrees-to-radians factor read by VoxelAnimType74B128/74B159 from
/// file-backed 7F65E8: bytes `05 A1 1E 17 24 DF 91 3F`. It differs from
/// mathematical pi/180. Native reader/constructor comparisons consume its
/// resulting TIRE angular bits in tools/projectile_oracle/typed_warhead_debris.
pub const DEGREES_TO_RADIANS: NativeF64Bits = NativeF64Bits::from_bits(0x3f91_df24_171e_a105);

/// Constructor defaults, all read from `VoxelAnimTypeClass::Constructor @
/// 0x0074AD80`. Named rather than inlined because several are load-bearing for
/// types that omit the key — `[TIRE]` omits `Damage`, every stock type omits
/// `VoxelIndex`.
const DEFAULT_DURATION: i32 = 30;
/// `(double)0.8f`, stored as `0x3FE99999_A0000000` (`0x0074ADB4`, `0x0074ADF1`).
const DEFAULT_ELASTICITY: NativeF64Bits = NativeF64Bits::from_bits(0x3fe9_9999_a000_0000);
/// Zero (`0x0074ADBE`, `0x0074ADFB`).
const DEFAULT_MIN_ANGULAR_VELOCITY: NativeF64Bits = NativeF64Bits::POSITIVE_ZERO;
/// Constructor literal `0x3FC656ED_1CE64946`, written at74ADC4/74AE01.
/// The reader's separate degree conversion must use its own file constant.
const DEFAULT_MAX_ANGULAR_VELOCITY: NativeF64Bits = NativeF64Bits::from_bits(0x3fc6_56ed_1ce6_4946);
pub(crate) const DEFAULT_ANGULAR_VELOCITIES: [NativeF64Bits; 2] =
    [DEFAULT_MIN_ANGULAR_VELOCITY, DEFAULT_MAX_ANGULAR_VELOCITY];
const DEFAULT_MIN_Z_VEL: f64 = 3.5;
const DEFAULT_MAX_Z_VEL: f64 = 5.0;
const DEFAULT_MAX_XY_VEL: f64 = 15.0;
/// Phobos `Trailer.SpawnDelay` (`Valueable<int>`, `VoxelAnimTypeExt` constructor):
/// the stock TrailerAnim cadence is every other tick.
pub const DEFAULT_TRAILER_SPAWN_DELAY: i32 = 2;

/// One `[VoxelAnims]` entry.
///
/// Doubles are carried as `NativeF64Bits` rather than `SimFixed` because
/// `BounceClass` integrates them at double precision and the bounce-stop
/// threshold is an exact compare; quantising them here would change how many
/// times a piece of debris bounces.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoxelAnimType {
    pub name: String,
    /// Inherited `ObjectTypeClass::ReadINI @ 0x005F92D0` AlphaImage buffer
    /// (`+0x213`, `char[25]`), separate from the VoxelAnim model Image.
    pub alpha_image: String,
    /// `ImageFile` (`+0x1F8`): the type's ID until `ObjectTypeClass::ReadINI`
    /// reads `Image=` over it (`0x005F92F8..0x005F933B`, 25 bytes, the current
    /// value as default). `ReadINI` loads the model from it, `%s.VXL` with no
    /// HVA (`0x0074B56C..0x0074B5DB`); the `Share*Data=` arms copy another
    /// type's model instead.
    pub image: String,
    /// `+0x294`. Normalise voxel colours on draw.
    pub normalized: bool,
    /// `+0x295`. Draw with alpha blending.
    pub translucent: bool,
    /// `+0x300`. Meteor-style: lays ore or a crater on impact.
    pub is_tiberium: bool,
    /// `+0x2D0`. Spawns high and descends instead of being thrown from a wreck.
    pub is_meteor: bool,
    /// `+0x298`. Section index inside the VXL model.
    pub voxel_index: i32,
    /// `+0x29C`. Ticks the debris lives before expiring.
    pub duration: i32,
    /// `+0x2A0`. Bounce coefficient: 0 stops dead, 1 is perfectly elastic.
    pub elasticity: NativeF64Bits,
    /// `+0x2A8`, radians per tick — the INI authors degrees.
    pub min_angular_velocity: NativeF64Bits,
    /// `+0x2B0`, radians per tick.
    pub max_angular_velocity: NativeF64Bits,
    /// `+0x2B8`. Lower bound of the upward launch speed.
    pub min_z_vel: NativeF64Bits,
    /// `+0x2C0`. Upper bound of the upward launch speed.
    pub max_z_vel: NativeF64Bits,
    /// `+0x2C8`. Bound of the horizontal scatter speed.
    pub max_xy_vel: NativeF64Bits,
    /// `+0x2D4`. Child type spawned on impact — `[METEOR01] Spawns=PEBBLE`.
    pub spawns: Option<String>,
    /// `+0x2D8`. How many children.
    pub spawn_count: i32,
    /// `+0x2DC` / `+0x2E0`. Sound names; native stores `VocClass` indices with
    /// `-1` for absent.
    pub start_sound: Option<String>,
    pub stop_sound: Option<String>,
    /// Tiberian Sun's `BounceSound=` and `ExpireSound=` (Firestorm 2.0
    /// VoxelAnimType +170/+174), which gamemd no longer reads: played where
    /// the piece bounces and where it comes down on dry ground. See
    /// docs/en/ts-anim-sounds.md.
    #[serde(default)]
    pub bounce_sound: Option<String>,
    #[serde(default)]
    pub expire_sound: Option<String>,
    /// `+0x2E4`. `AnimType` played on every ground bounce.
    pub bounce_anim: Option<String>,
    /// `+0x2E8`. `AnimType` played when `Duration` runs out.
    pub expire_anim: Option<String>,
    /// `+0x2EC`. `AnimType` played every other tick while alive.
    pub trailer_anim: Option<String>,
    /// `+0x2F0` / `+0x2F4` / `+0x2F8`. Area damage applied on expiry.
    pub damage: i32,
    pub damage_radius: i32,
    pub warhead: Option<String>,
    /// `+0x2FC`. Particle system carried while alive.
    pub attached_system: Option<String>,
    /// Phobos `VoxelAnimTypeExt::Trailer_SpawnDelay` (`Trailer.SpawnDelay=`,
    /// `Valueable<int>`, default 2): ticks between `TrailerAnim=` spawns. The
    /// stock Trailer74A70E cadence is every other tick, which 2 restores.
    #[serde(default = "default_trailer_spawn_delay")]
    pub trailer_spawn_delay: i32,
    /// Phobos `VoxelAnimTypeExt::ExplodeOnWater` (`ExplodeOnWater=`, default
    /// false): a water landing runs the dry expiry — `ExpireAnim=`, its area
    /// damage and light — instead of the Wake/Splash pair.
    #[serde(default)]
    pub explode_on_water: bool,
    /// Phobos `VoxelAnimTypeExt::Warhead_Detonate` (`Warhead.Detonate=`,
    /// default false): detonate the expiry warhead whole — its `AnimList=`,
    /// light and damage — instead of only applying its damage and flash. No
    /// `Bright=` requirement; `Bright` only decides the flash.
    #[serde(default)]
    pub warhead_detonate: bool,
    /// Phobos `VoxelAnimTypeExt::WakeAnim` (`WakeAnim=`, list): the water
    /// landing's Wake candidates, one picked at random, meteors included.
    /// Empty follows `[General] Wake=` for a non-meteor and plays none for a
    /// meteor, as in stock.
    #[serde(default)]
    pub wake_anims: Vec<String>,
    /// Phobos `VoxelAnimTypeExt::SplashAnims` (`SplashAnims=`,
    /// `NullableVector`): `None` when the key is absent, so
    /// `[CombatDamage] SplashList=` still supplies the splash; `Some` —
    /// including an authored empty list — replaces that fallback whole. The
    /// pick is the first entry on water and the last for a meteor.
    #[serde(default)]
    pub splash_anims: Option<Vec<String>>,
    /// Phobos `VoxelAnimTypeExt::SplashAnims_PickRandom`
    /// (`SplashAnims.PickRandom=`, default false): draw a random entry of the
    /// effective splash list instead of the first/last pick.
    #[serde(default)]
    pub splash_anims_pick_random: bool,
    /// Phobos `VoxelAnimTypeExt::LaserTrail_Types` (`LaserTrail.Types=`, list
    /// of `[LaserTrailTypes]` names, default empty): trails attached to a
    /// VoxelAnim. Phobos reads this on the Rules `[VoxelAnimType]`; the user
    /// can also place it in `artmd.ini` on the image section, which the ART
    /// entry takes first when non-empty.
    #[serde(default)]
    pub laser_trail_types: Vec<String>,
    /// The `ShareBodyData`/`ShareTurretData`/`ShareBarrelData` flags. All
    /// three destinations are the single body VXL slot (`+0xB0`/`+0xB4`) —
    /// the type has only one model — so only the `ShareSource=` offset
    /// differs between them. Only the ordered Process owner reads the flags
    /// (`voxel_anim_type_projections`) and resolves `ShareSource=` into
    /// `model_slots`.
    pub share_body_data: bool,
    pub share_turret_data: bool,
    pub share_barrel_data: bool,
    pub(crate) model_slots: super::voxel_model_plan::ModelSlots,
}

impl VoxelAnimType {
    /// `VoxelAnimTypeClass::Constructor @ 0x0074AD80` — the state a type has
    /// before `ReadINI` touches it.
    pub fn with_defaults(name: &str) -> Self {
        Self {
            name: name.to_string(),
            alpha_image: String::new(),
            image: name.to_string(),
            normalized: false,
            translucent: false,
            is_tiberium: false,
            is_meteor: false,
            voxel_index: 0,
            duration: DEFAULT_DURATION,
            elasticity: DEFAULT_ELASTICITY,
            min_angular_velocity: DEFAULT_MIN_ANGULAR_VELOCITY,
            max_angular_velocity: DEFAULT_MAX_ANGULAR_VELOCITY,
            min_z_vel: NativeF64Bits::from_bits(DEFAULT_MIN_Z_VEL.to_bits()),
            max_z_vel: NativeF64Bits::from_bits(DEFAULT_MAX_Z_VEL.to_bits()),
            max_xy_vel: NativeF64Bits::from_bits(DEFAULT_MAX_XY_VEL.to_bits()),
            spawns: None,
            spawn_count: 0,
            start_sound: None,
            stop_sound: None,
            bounce_sound: None,
            expire_sound: None,
            bounce_anim: None,
            expire_anim: None,
            trailer_anim: None,
            damage: 0,
            damage_radius: 0,
            warhead: None,
            attached_system: None,
            trailer_spawn_delay: DEFAULT_TRAILER_SPAWN_DELAY,
            explode_on_water: false,
            warhead_detonate: false,
            wake_anims: Vec::new(),
            splash_anims: None,
            splash_anims_pick_random: false,
            laser_trail_types: Vec::new(),
            share_body_data: false,
            share_turret_data: false,
            share_barrel_data: false,
            model_slots: Default::default(),
        }
    }

    /// `VoxelAnimTypeClass::ReadINI @ 0x0074B050`, after the base
    /// `ObjectTypeClass::ReadINI` (`0x0074B06E`).
    pub fn from_ini_section(name: &str, section: &IniSection) -> Self {
        let mut out = Self::with_defaults(name);
        out.alpha_image = section.read_object_alpha_image(&out.alpha_image);
        out.image = section.read_string("Image", &out.image, 25);
        out.normalized = section.read_bool("Normalized", out.normalized);
        out.translucent = section.read_bool("Translucent", out.translucent);
        out.is_tiberium = section.read_bool("IsTiberium", out.is_tiberium);
        out.is_meteor = section.read_bool("IsMeteor", out.is_meteor);
        out.voxel_index = section.read_int("VoxelIndex", out.voxel_index);
        out.duration = section.read_int("Duration", out.duration);

        out.elasticity = section.read_double_bits("Elasticity", out.elasticity);
        [out.min_angular_velocity, out.max_angular_velocity] = read_angular_velocities(
            section,
            [out.min_angular_velocity, out.max_angular_velocity],
        );
        out.min_z_vel = section.read_double_bits("MinZVel", out.min_z_vel);
        out.max_z_vel = section.read_double_bits("MaxZVel", out.max_z_vel);
        out.max_xy_vel = section.read_double_bits("MaxXYVel", out.max_xy_vel);

        // ReadString 0x80 ahead of each type or sound lookup
        // (`0x0074B207`-`0x0074B4C1`). The Type references (`Spawns=`, `BounceAnim=`,
        // `ExpireAnim=`, `TrailerAnim=`, `Warhead=`, `AttachedSystem=`) and the
        // `Share*Data=` flags keep the constructor's values: only the ordered
        // Process owner reads them (`VoxelAnimTypeReferences`,
        // `voxel_anim_type_projections`), and `RuleSet` publishes them.
        out.spawn_count = section
            .read_int("SpawnCount", out.spawn_count)
            .min(crate::rules::art_data::SPAWN_COUNT_LIMIT);
        out.start_sound = section
            .read_type_name("StartSound", 0x80)
            .map(str::to_string);
        out.stop_sound = section
            .read_type_name("StopSound", 0x80)
            .map(str::to_string);
        // Firestorm 2.0 VoxelAnimTypeClass::Read_INI reads both after
        // StartSound= (0x0065F6AA..0x0065F734); gamemd reads neither.
        out.bounce_sound = section
            .read_type_name("BounceSound", 0x80)
            .map(str::to_string);
        out.expire_sound = section
            .read_type_name("ExpireSound", 0x80)
            .map(str::to_string);
        out.damage = read_damage(section, out.damage);
        out.damage_radius = section.read_int("DamageRadius", out.damage_radius);

        // Phobos VoxelAnimTypeExt (`src/Ext/VoxelAnimType/Body.cpp`,
        // `LoadFromINIFile`). The read is recorded as a Phobos input, so a
        // retail file without these keys leaves the switch off and every
        // value at its stock default.
        crate::rules::phobos_switch::phobos_read(|| {
            out.trailer_spawn_delay = section
                .read_phobos_nullable_int("Trailer.SpawnDelay", None)
                .unwrap_or(DEFAULT_TRAILER_SPAWN_DELAY);
            out.explode_on_water = section
                .read_phobos_nullable_bool("ExplodeOnWater", None)
                .unwrap_or(false);
            out.warhead_detonate = section
                .read_phobos_nullable_bool("Warhead.Detonate", None)
                .unwrap_or(false);
            out.wake_anims = read_anim_name_list(section, "WakeAnim").unwrap_or_default();
            out.splash_anims = match section.read_name("SplashAnims", 0x800) {
                Some(value) if value.eq_ignore_ascii_case("<default>") => None,
                _ => read_anim_name_list(section, "SplashAnims"),
            };
            out.splash_anims_pick_random = section
                .read_phobos_nullable_bool("SplashAnims.PickRandom", None)
                .unwrap_or(false);
            out.laser_trail_types =
                crate::rules::laser_trail_type::read_name_tokens(section, "LaserTrail.Types")
                    .unwrap_or_default();
            // `ExtraShadow=` is documented on `[VoxelAnimType]` but Phobos has
            // no consumer for `VoxelAnimTypeExt::ExtraShadow` (its only reader
            // is `AnimTypeExt` for `AnimClass::DrawIt @ 0x423365`), so VERA
            // neither stores nor applies it here.
            let _ = section.read_phobos_nullable_bool("ExtraShadow", None);
        });
        out
    }

    /// `+0x296`, which ReadINI computes (`0x0074B48A..0x0074B4AD`) rather
    /// than reads. When set, ReadINI takes the `ShareSource=` type's model, or
    /// none when that type is missing (`0x0074B555`), and never loads
    /// `%s.VXL`.
    pub fn shares_data(&self) -> bool {
        self.share_body_data || self.share_turret_data || self.share_barrel_data
    }
}

/// VoxelAnimTypeReadINI74B3D8..74B3F2: signed Damage+2F0 uses its current
/// value, including a previous contact write. Shared by cold and retained reads.
pub(crate) fn read_damage(section: &IniSection, current: i32) -> i32 {
    section.read_int("Damage", current)
}

fn default_trailer_spawn_delay() -> i32 {
    DEFAULT_TRAILER_SPAWN_DELAY
}

/// Phobos `ValueableVector<AnimTypeClass*>` over its comma-only `strtok_s`:
/// an absent or empty value leaves the list empty, and every token that is not
/// a none marker is kept for the anim lookup.
pub(crate) fn read_anim_name_list(section: &IniSection, key: &str) -> Option<Vec<String>> {
    section.read_list(key, 0x800).map(|tokens| {
        tokens
            .into_iter()
            .filter(|token| !crate::rules::ini_parser::is_native_none_type_name(token))
            .map(str::to_owned)
            .collect()
    })
}

/// VoxelAnimTypeReadINI74B107..167 runs these reads on every reached body,
/// with literal -1 defaults; zero alone preserves the previous type value.
/// Both cold and ordered loading use the same sentinel/conversion owner.
pub(crate) fn read_angular_velocities(
    section: &IniSection,
    current: [NativeF64Bits; 2],
) -> [NativeF64Bits; 2] {
    [
        read_angular_velocity(section, "MinAngularVelocity", current[0]),
        read_angular_velocity(section, "MaxAngularVelocity", current[1]),
    ]
}

/// The two angular-velocity keys, including native's sentinel bug.
///
/// `ReadINI` calls `ReadDouble` with a `-1.0` default and then compares the
/// result against `0.0` (`0x007E2800`), not against `-1.0`. So an ABSENT key
/// yields `-1.0`, which is not zero, and native stores `-1.0 * pi/180`
/// — a small negative spin — instead of keeping the constructor default. Only
/// an explicitly authored `0` retains it. The comparison was plainly meant to
/// test the sentinel, and reproducing the bug rather than the intent is the
/// point: every stock `[VoxelAnims]` type authors both keys, so the arm is
/// dormant in stock, but a mod that omits one gets native's answer here.
fn read_angular_velocity(section: &IniSection, key: &str, default: NativeF64Bits) -> NativeF64Bits {
    const ABSENT_SENTINEL: f64 = -1.0;
    let raw = section.read_double(key, ABSENT_SENTINEL);
    if raw == 0.0 {
        return default;
    }
    // An out-of-range literal scans as infinity, which native would store as
    // an infinite spin; VERA keeps the current value instead.
    radians_from_degrees(raw).unwrap_or(default)
}

/// `FMUL qword [0x007F65E8]` / `FSTP qword` under the process's chop mode.
/// `None` for a non-finite angle.
fn radians_from_degrees(degrees: f64) -> Option<NativeF64Bits> {
    let degrees = X87Chop53::load_f64(NativeF64Bits::from_bits(degrees.to_bits())).ok()?;
    X87Chop53::store_f64(X87Chop53::mul(
        degrees,
        X87Chop53::load_f64(DEGREES_TO_RADIANS).ok()?,
    ))
    .ok()
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn section(text: &str) -> IniFile {
        IniFile::from_str(text)
    }

    #[test]
    fn defaults_match_the_constructor() {
        let vat = VoxelAnimType::with_defaults("EMPTY");
        assert_eq!(vat.duration, 30);
        assert_eq!(f64::from_bits(vat.elasticity.bits()), f64::from(0.8f32));
        assert_eq!(f64::from_bits(vat.min_z_vel.bits()), 3.5);
        assert_eq!(f64::from_bits(vat.max_z_vel.bits()), 5.0);
        assert_eq!(f64::from_bits(vat.max_xy_vel.bits()), 15.0);
        assert!(!vat.is_meteor && !vat.is_tiberium);
        assert_eq!(vat.spawn_count, 0);
        // Literal stores at74ADC4/74AE01 establish the constructor default.
        assert_eq!(vat.max_angular_velocity.bits(), 0x3fc6_56ed_1ce6_4946);
    }

    #[test]
    fn a_huge_spawn_count_stops_at_the_spawn_bound() {
        let ini = section("[HUGE]\nSpawnCount=2147483647\n");
        let vat = VoxelAnimType::from_ini_section("HUGE", ini.section("HUGE").unwrap());
        assert_eq!(vat.spawn_count, crate::rules::art_data::SPAWN_COUNT_LIMIT);
    }

    #[test]
    fn stock_piece_section_parses() {
        // Verbatim from `rulesmd.ini` `[PIECE]`, the scrap thrown by a dying
        // vehicle — the only stock VoxelAnim with an expiry warhead.
        // The Type references come from the ordered Rules processor, which
        // `RuleSet` publishes.
        let rules = crate::rules::ruleset::RuleSet::from_ini(&section(
            "[VoxelAnims]\n0=PIECE\n\
             [PIECE]\nName=Scrap Metal Debris\nElasticity=0\n\
             MinAngularVelocity=5.0\nMaxAngularVelocity=9.0\n\
             MinZVel=24.0\nMaxZVel=28.0\nMaxXYVel=15.0\n\
             Duration=75\nDamage=5\nExpireAnim=TWLT036\n\
             DamageRadius=100\nWarhead=TankOGas\n",
        ))
        .unwrap();
        let vat = rules.voxel_anim_type(rules.voxel_anim_type_id_by_name("PIECE").unwrap());
        assert_eq!(f64::from_bits(vat.elasticity.bits()), 0.0);
        assert_eq!(vat.duration, 75);
        assert_eq!(vat.damage, 5);
        assert_eq!(vat.damage_radius, 100);
        assert_eq!(vat.warhead.as_deref(), Some("TankOGas"));
        assert_eq!(vat.expire_anim.as_deref(), Some("TWLT036"));
        assert_eq!(f64::from_bits(vat.min_z_vel.bits()), 24.0);
        assert_eq!(
            f64::from_bits(vat.min_angular_velocity.bits()),
            5.0 * f64::from_bits(DEGREES_TO_RADIANS.bits())
        );
        assert!(vat.bounce_anim.is_none() && vat.spawns.is_none());
        // No `Image=`: the model is named by the ID.
        assert_eq!(vat.image, "PIECE");
    }

    #[test]
    fn retail_images_name_the_model_files() {
        let Some(ini) = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini") else {
            return;
        };
        let image =
            |name: &str| VoxelAnimType::from_ini_section(name, ini.section(name).unwrap()).image;
        // The thrown tyre keeps its ID; the meteors and crystals borrow models.
        assert_eq!(image("TIRE"), "TIRE");
        assert_eq!(image("METEOR01"), "MTRS");
        assert_eq!(image("PEBBLE"), "MTRB");
        assert_eq!(image("CRYSTAL02"), "GASTANK");
    }

    #[test]
    fn absent_angular_velocity_takes_the_engines_sentinel_bug_not_the_default() {
        // `ReadDouble(key, -1.0)` then `if (result == 0.0) keep default`. An
        // absent key returns -1.0, which is not 0.0, so native stores
        // `-1.0 * pi/180` rather than the constructor's 0 / 10 degrees.
        let ini = section("[NOSPIN]\nDuration=10\n");
        let vat = VoxelAnimType::from_ini_section("NOSPIN", ini.section("NOSPIN").unwrap());
        let expected = -f64::from_bits(DEGREES_TO_RADIANS.bits());
        assert_eq!(f64::from_bits(vat.min_angular_velocity.bits()), expected);
        assert_eq!(f64::from_bits(vat.max_angular_velocity.bits()), expected);

        // An explicitly authored zero is the one value that keeps the default.
        let ini = section("[ZEROSPIN]\nMinAngularVelocity=0\nMaxAngularVelocity=0\n");
        let vat = VoxelAnimType::from_ini_section("ZEROSPIN", ini.section("ZEROSPIN").unwrap());
        assert_eq!(f64::from_bits(vat.min_angular_velocity.bits()), 0.0);
        assert_eq!(vat.max_angular_velocity, DEFAULT_MAX_ANGULAR_VELOCITY);
    }

    #[test]
    fn phobos_water_and_trailer_keys_are_read() {
        let ini = section(
            "[WET]\nTrailerAnim=TRLR\nTrailer.SpawnDelay=7\nExplodeOnWater=yes\n\
             Warhead.Detonate=yes\nWakeAnim=WAKEA,WAKEB\nSplashAnims=SPL1,SPL2\n\
             SplashAnims.PickRandom=yes\nExtraShadow=no\n",
        );
        let vat = VoxelAnimType::from_ini_section("WET", ini.section("WET").unwrap());
        assert_eq!(vat.trailer_spawn_delay, 7);
        assert!(vat.explode_on_water);
        assert!(vat.warhead_detonate);
        assert_eq!(vat.wake_anims, ["WAKEA", "WAKEB"]);
        assert_eq!(
            vat.splash_anims.as_deref(),
            Some(["SPL1".to_owned(), "SPL2".to_owned()].as_slice())
        );
        assert!(vat.splash_anims_pick_random);
    }

    #[test]
    fn phobos_water_and_trailer_defaults_keep_the_stock_behavior() {
        let ini = section("[DRY]\nDuration=75\n");
        let vat = VoxelAnimType::from_ini_section("DRY", ini.section("DRY").unwrap());
        // The stock Trailer74A70E cadence is every other tick.
        assert_eq!(vat.trailer_spawn_delay, DEFAULT_TRAILER_SPAWN_DELAY);
        assert!(!vat.explode_on_water);
        assert!(!vat.warhead_detonate);
        assert!(vat.wake_anims.is_empty() && vat.splash_anims.is_none());
        assert!(!vat.splash_anims_pick_random);

        // A `none` token is not an animation name, so the list stays empty:
        // `WakeAnim=` falls back to `[General] Wake=`, while an authored
        // `SplashAnims=` still replaces `SplashList=` with nothing.
        let ini = section("[NONE]\nWakeAnim=none\nSplashAnims=<none>\n");
        let vat = VoxelAnimType::from_ini_section("NONE", ini.section("NONE").unwrap());
        assert!(vat.wake_anims.is_empty());
        assert_eq!(vat.splash_anims.as_deref(), Some([].as_slice()));

        for value in ["", "<DeFaUlT>"] {
            let ini = section(&format!("[RESET]\nDuration=75\nSplashAnims={value}\n"));
            let vat = VoxelAnimType::from_ini_section("RESET", ini.section("RESET").unwrap());
            assert!(
                vat.splash_anims.is_none(),
                "use the global list for {value:?}"
            );
        }
    }
}
