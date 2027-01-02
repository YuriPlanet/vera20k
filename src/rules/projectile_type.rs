//! Projectile type definitions parsed from rules.ini.
//!
//! Each projectile in RA2 has its own `[ProjectileName]` section in rules.ini,
//! defining targeting capabilities (AA/AG), flight behavior (arcing,
//! homing turn rate), and accuracy. Weapons reference projectiles via their
//! `Projectile=` key.
//!
//! ## Targeting flags
//! - `AA=yes` — projectile can hit aircraft (anti-air)
//! - `AG=yes` — projectile can hit ground units and buildings (default true)
//!
//! These flags determine which weapon (Primary vs Secondary) a unit uses
//! against a given target type. A typical tank has AG=yes Primary and
//! AA=yes Secondary, enabling automatic weapon switching.
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on sim/, render/, ui/, etc.

use crate::rules::ini_parser::{IniFile, IniSection};
use crate::rules::object_image::{ImageTheater, ObjectImageKind, ObjectImageState};
use crate::util::native_x87::NativeF64Bits;

/// Shared inputs captured by ObjectType::LoadSHP5F9070; asset binding resolves
/// the attempted name independently of constructor or later Image text.
use crate::rules::object_image::ObjectImageLoad;

/// VERA's bound on `ShrapnelCount=`'s magnitude, read by
/// `BulletTypeClass::ReadINI`'s ReadInt (`0x0046C325`, `+0x2B8`).
/// SpawnShrapnel (`0x0046A322..0x0046A3D2`) builds one projectile per
/// fragment, so a value near `i32::MAX` freezes the match; retail throws at
/// most 8.
pub const SHRAPNEL_COUNT_LIMIT: i32 = 256;

/// VERA's bound on `Cluster=`, read by `BulletTypeClass::ReadINI`'s ReadInt
/// (`0x0046C1A1`, `+0x2AC`). A non-airburst impact detonates once per
/// cluster and an airburst lists one target per cluster, so a value near
/// `i32::MAX` freezes the match or runs out of memory; retail clusters at
/// most 9.
pub const CLUSTER_LIMIT: i32 = 256;

/// A projectile definition parsed from a rules.ini section.
///
/// Projectiles define how a weapon's shot travels and what it can target.
/// The targeting flags (AA/AG) are critical for weapon selection: if a
/// projectile can't hit the target type, the combat system falls back to
/// the unit's Secondary weapon.
///
/// Fields are mapped from the verified BulletTypeClass::ReadINI behavior.
#[derive(Debug, Clone)]
pub struct ProjectileType {
    /// Section name in rules.ini (e.g., "InvisibleLow", "MissileAA").
    pub id: String,
    /// Inherited `ObjectTypeClass::ReadINI @ 0x005F92D0` AlphaImage buffer
    /// (`+0x213`, `char[25]`); BulletType reads its base at `0x0046BEE0`.
    pub alpha_image: String,

    // --- Targeting flags ---
    /// Can hit aircraft. Anti-air weapons need this flag.
    pub aa: bool,
    /// Can hit ground units and buildings. True by default for most projectiles.
    pub ag: bool,
    /// Kratos `AAOnly` (`BulletTypeExt::TypeData`, `src/Extension/BulletTypeExt.h`):
    /// the shot is refused against a target that is not in the air.
    /// `TechnoStatus::CanFire_CheckBullet` runs it from the hook at `0x6FC339`.
    pub aa_only: bool,
    /// Tiberian Sun's `AV=` (docs/en/ts-limpets.md): the projectile hunts only
    /// vehicles. Firestorm 2.0 reads it into BulletType+0x136 with ReadBool
    /// over the current value (`0x00448027..0x00448047`; the constructor
    /// zeroes it at `0x00447BB9`); gamemd has no such key. Its one reader is
    /// `WeaponTypeClass::Allowable_Threat @ 0x00681150`
    /// (`combat_weapon::weapon_class_bits`).
    pub av: bool,

    // --- Flight behavior ---
    /// Ballistic arc trajectory (e.g., artillery shells). Cannot be intercepted.
    pub arcing: bool,
    /// Homing missile turn rate (higher = tighter tracking). 0 = no homing.
    pub rot: i32,
    /// Random spread on impact (e.g., rapid-fire infantry weapons).
    pub inaccurate: bool,

    // --- Bool flags (offsets from BulletTypeClass base) ---
    /// Projectile explodes in the air, releasing sub-munitions. (+0x294)
    pub airburst: bool,
    /// Projectile floats above water instead of splashing. (+0x295)
    pub floater: bool,
    /// Trajectory affected by cliff elevation changes. (+0x296)
    pub subject_to_cliffs: bool,
    /// Trajectory affected by terrain elevation. (+0x297)
    pub subject_to_elevation: bool,
    /// Trajectory blocked by walls. (+0x298)
    pub subject_to_walls: bool,
    /// Flies at very high altitude (e.g., V3 rocket). (+0x299)
    pub very_high: bool,
    /// Casts a shadow on the ground while in flight. (+0x29A)
    pub shadow: bool,
    /// Projectile drops from above (e.g., paratroopers, bombs). (+0x29C)
    pub dropping: bool,
    /// Uses level flight trajectory. (+0x29D)
    pub level: bool,
    /// Invisible projectile (no sprite drawn). (+0x29E)
    pub inviso: bool,
    /// Native `Proximity=` (`BulletTypeClass::ReadINI @ 0x0046BEE0`, +0x29F).
    /// The reader passes the current byte as `CCINIClass::ReadBool @ 0x005295F0`
    /// default (`0x0046C0AE`); the constructor at `0x0046BBC0` starts false.
    pub proximity: bool,
    /// Has a maximum range (non-homing). (+0x2A0)
    pub ranged: bool,
    /// Inverted binary storage for the art `Rotates=` key. (+0x2A1)
    /// `Rotates=yes` stores false, `Rotates=no` stores true.
    pub rotates: bool,
    /// Scatters like flak — random spread pattern for AA. (+0x2A3)
    pub flak_scatter: bool,
    /// Bullet AI467C86 decrements raw damage on continuing flights above five.
    /// ReadBooleanByte46BEE0 retains the previous value across Rules passes.
    pub degenerates: bool,
    /// Native `Bouncy=` (`BulletTypeClass::ReadINI @ 0x0046BEE0`, +0x2A7).
    /// The reader passes the current byte as `CCINIClass::ReadBool @ 0x005295F0`
    /// default (`0x0046C16A`); the constructor at `0x0046BBC0` starts false.
    pub bouncy: bool,
    /// Uses a custom animation palette instead of the unit palette. (+0x2A8)
    pub anim_palette: bool,
    /// Uses the firing unit's palette for rendering. (+0x2A9)
    pub firers_palette: bool,
    /// Enrolls in the process-wide scalable-Bullet list used to adjust the
    /// type's Trailer cadence (InitScalable46B280, +0x2EC), not sprite size.
    pub scalable: bool,
    /// Launches vertically before turning toward target. (+0x2C0)
    pub vertical: bool,
    /// ART Flat (+0x2F7), retained by the per-pass native rules processor.
    /// BulletClass::GetLayer 0x00468B90 selects Surface when true, Air otherwise.
    pub flat: bool,

    // --- Integer fields ---
    /// Number of sub-projectiles on detonation. (+0x2AC) At most
    /// [`CLUSTER_LIMIT`].
    pub cluster: i32,
    /// Phobos `ClusterScatter.Min=`/`Max=` (`Valueable<Leptons>`).
    pub cluster_scatter_min: i32,
    pub cluster_scatter_max: i32,
    /// Phobos `BulletTypeExt::BallisticScatter_Min/Max` (`Nullable<Leptons>`):
    /// the Inviso flak hook at `0x4687F8` reads these separately from Ares's
    /// `BulletTypeExt` scatter bounds (which FireAt's scatter hooks read).
    pub(crate) phobos_ballistic_scatter_min: Option<i32>,
    pub(crate) phobos_ballistic_scatter_max: Option<i32>,
    /// Number of shrapnel fragments on impact. (+0x2B8) Its magnitude is at
    /// most [`SHRAPNEL_COUNT_LIMIT`].
    pub shrapnel_count: i32,
    /// Phobos `Shrapnel.*` nullable per-projectile overrides.
    pub shrapnel_affects_ground: Option<bool>,
    pub shrapnel_affects_buildings: Option<bool>,
    pub shrapnel_ignore_hit_buildings: Option<bool>,
    pub shrapnel_use_weapon_targeting: Option<bool>,
    pub shrapnel_obey_warhead_trigger_conditions: Option<bool>,
    /// Altitude at which the projectile detonates (for airburst). (+0x2BC)
    pub detonation_altitude: i32,
    /// Acceleration rate for missiles. (+0x2D0)
    pub acceleration: i32,
    /// Number of frames the projectile flies straight before homing. (+0x2E0)
    pub course_lock_duration: i32,
    /// Signed global-frame cadence for Trailer, read from fixed ART's Image
    /// section (Bullet AI46687C, +0x2E4).
    pub spawn_delay: i32,
    /// Signed proximity-fuse delay (+0x2F0); collisions bypass it and Aircraft targets use zero.
    pub arm: i32,
    /// Lowest animation frame index for in-flight animation. (+0x2F4)
    pub anim_low: i32,
    /// Highest animation frame index for in-flight animation. (+0x2F5)
    pub anim_high: i32,
    /// Animation rate (frames between animation steps). (+0x2F6)
    pub anim_rate: i32,

    // --- Float fields ---
    /// Bounce elasticity coefficient (0.0 = no bounce, 1.0 = perfect bounce). (+0x2C8)
    pub elasticity: f64,
    /// Phobos `BulletTypeExt::Gravity` (`Nullable<double>`): the ballistic
    /// gravity this type uses, defaulting to `[General] Gravity=` and halved
    /// for `Floater=`. Kept as exact binary64 bits, like `Elasticity=`.
    gravity: Option<NativeF64Bits>,

    // --- Color ---
    /// Native BulletType +2D4 runtime ColorScheme index. The retained rules
    /// processor owns ReadColor474A90; a name alone loses layered defaults.
    color_scheme: i32,

    // --- String/reference fields ---
    /// `ShrapnelWeapon=` (+2B4), the WeaponType fired for each shrapnel
    /// fragment, as the ordered Rules processor resolved it.
    pub shrapnel_weapon: Option<String>,
    /// Airburst child weapon (+2B0), retained by the ordered Rules reader.
    pub airburst_weapon: Option<String>,
    /// Phobos `BulletTypeExt` airburst/splits settings. Absent keys keep the
    /// Phobos constructor defaults; only Phobos builds read or consume them.
    pub phobos_airburst: crate::rules::phobos_airburst::PhobosAirburstType,
    /// Ares BulletTypeExt keys (`rules::ares_bullet_type`, read by
    /// `100193C0`). A stock-way read keeps the constructor defaults.
    pub bullet_type_ext: crate::rules::ares_bullet_type::BulletTypeExtRules,
    /// Current native Image25 text; SHP admission is separately retained below.
    pub image: Option<String>,
    /// Admitted native5F9070 requests, independently of later Image text.
    /// An empty list means no load; an empty name is an actual .SHP/.GHP attempt.
    pub image_loads: Vec<ObjectImageLoad>,
    /// Last native5F8110 VXL/HVA load attempt. Empty is an actual empty-name
    /// attempt; None means no reached voxel load since construction.
    voxel_image_load: Option<String>,
    /// ObjectType+236, loaded from ART before BulletRead clears a missing Image.
    /// FireAt 6FED2F uses this flag for its native launch-pitch branch.
    pub voxel: bool,
    /// ObjectType ART +22C/+237, retained before Bullet's separate Image read.
    pub theater: bool,
    pub new_theater: bool,
    /// Animation played as a trail behind the projectile (anim type name, art Image section).
    pub trailer: Option<String>,
    /// ObjectType ART trail inputs, retained at each native reader pass.
    pub use_line_trail: bool,
    pub line_trail_color: [u8; 3],
    pub line_trail_color_decrement: i32,
}

/// Process-resident Bullet Color, ART and Degenerates values, owned by
/// native_processing::ProcessedType alongside its shared ObjectImageState.
/// Native constructors46BBC0/5F7090 and full ReadINI46BEE0; executable inputs:
/// tools/projectile_oracle/bridge_render_art_state.{py,json}.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ProjectileArtState {
    /// Bullet ctor46BCA4 and ReadColor474A90 at46BFA5.
    #[serde(default)]
    color_scheme: i32,
    /// Rules Degenerates (+2A6) shares this retained Bullet reader owner.
    #[serde(default)]
    degenerates: bool,
    /// BulletType+294 uses its current byte as the ReadBoolean default.
    #[serde(default)]
    airburst: bool,
    inviso: bool,
    inverse_rotates: bool,
    flat: bool,
    anim_palette: bool,
    anim_low: u8,
    anim_high: u8,
    anim_rate: u8,
    spawn_delay: i32,
    trailer: Option<String>,
    use_line_trail: bool,
    line_trail_color: [u8; 3],
    line_trail_color_decrement: i32,
}

impl ProjectileArtState {
    pub fn new() -> Self {
        Self {
            color_scheme: 0,
            degenerates: false,
            airburst: false,
            inviso: false,
            inverse_rotates: true,
            flat: false,
            anim_palette: false,
            anim_low: 0,
            anim_high: 0,
            anim_rate: 0,
            spawn_delay: 3,
            trailer: None,
            use_line_trail: false,
            line_trail_color: [128; 3],
            line_trail_color_decrement: 16,
        }
    }

    pub fn read_pass(
        &mut self,
        image: &mut ObjectImageState,
        theater: ImageTheater,
        rules: &IniSection,
        fixed_art: &IniFile,
        color_names: &[String],
        resolve_trailer: impl FnMut(&str) -> Option<String>,
    ) {
        // ObjectType5F92F8..5F933B uses Image25 with the previous Image default.
        // Its ART reads memoize the address of the Image buffer (INI526B10).
        let section = image.read_ini(rules, fixed_art, ObjectImageKind::Ordinary, theater);
        // ObjectRead5F963A..5F964D loads SHP for a non-Voxel Bullet before the
        // subclass updates Inviso or clears Image. Constructor-only types have
        // never taken this path. The shared owner records that load, including
        // its alternate-arctic mutation, while ART keeps the cached section.
        self.read_bullet_fields(image, theater, rules, section, color_names, resolve_trailer);
    }

    fn read_bullet_fields(
        &mut self,
        image: &mut ObjectImageState,
        theater: ImageTheater,
        rules: &IniSection,
        section: Option<&IniSection>,
        color_names: &[String],
        mut resolve_trailer: impl FnMut(&str) -> Option<String>,
    ) {
        if let Some(section) = section {
            // ObjectType5F9574..5F95E2, after the base ART/Image selection.
            // Constructor5F7090 defaults; original executable controls:
            // tools/projectile_oracle/line_trail.json reader_controls.
            self.use_line_trail = section.read_bool("UseLineTrail", self.use_line_trail);
            self.line_trail_color =
                section.read_color_rgb("LineTrailColor", self.line_trail_color, None);
            self.line_trail_color_decrement =
                section.read_int("LineTrailColorDecrement", self.line_trail_color_decrement);
        }
        // Bullet46BF96..46BFAA: constructor0, current-index default and the
        // Colors catalog already registered by this RulesClass pass. Missing
        // whole sections never enter this body; a missing key still reads.
        self.color_scheme = rules.read_color_scheme(
            "Color",
            self.color_scheme,
            color_names.iter().map(String::as_str),
        );
        // Bullet46BEE0 reads with the constructor/current byte as default;
        // a flattened invalid later token cannot replace a prior true value.
        self.degenerates = rules.read_bool("Degenerates", self.degenerates);
        self.airburst = rules.read_bool("Airburst", self.airburst);
        // Bullet46C1CC clears absent Image. Later unguarded animation reads use
        // that same address, hence the ART section cached by ObjectType above.
        // Active retail's preceding Anim sweep679A5D..679A82 resets this cache:
        // even missing D ReadINI427D13 calls526B00. A stack without any prior
        // Anim/other ART read needs the shared INI-cache lifetime mechanism.
        image.replace_image(rules, "");
        self.inviso = rules.read_bool("Inviso", self.inviso);
        if let Some(section) = section {
            // 46C1ED..46C292: only these fields require a nonempty current Image.
            if !image.image().is_empty() {
                let incoming = section.read_string("Trailer", "", 128);
                if !incoming.is_empty() {
                    self.trailer = resolve_trailer(&incoming);
                }
                self.spawn_delay = section.read_int("SpawnDelay", self.spawn_delay);
                self.inverse_rotates = !section.read_bool("Rotates", !self.inverse_rotates);
                self.flat = section.read_bool("Flat", self.flat);
            }
            // 46C37E..46C3F2: defaults are zero-extended retained bytes, and each
            // ReadInt result stores AL without a clamp. These calls are unguarded.
            self.anim_low = section.read_int("AnimLow", i32::from(self.anim_low)) as u8;
            self.anim_high = section.read_int("AnimHigh", i32::from(self.anim_high)) as u8;
            self.anim_rate = section.read_int("AnimRate", i32::from(self.anim_rate)) as u8;
            self.anim_palette = section.read_bool("AnimPalette", self.anim_palette);
        }
        // 46C3F8..46C406 skips only this second load for Inviso. Its current
        // Image may be empty: native then attempts .SHP and .GHP, clearing +A4
        // when neither exists. Inviso can instead retain the base-prefix load.
        if !self.inviso {
            image.load_unowned_shp(ObjectImageKind::Ordinary, theater, None);
        }
        // 46C40B..46C417: independent of Inviso, after the clearing Image
        // read. A false Voxel flag preserves the prior pair; missing/empty
        // files on a reached load clear it in the asset owner's load result.
        if image.voxel() {
            image.load_voxel();
        }
    }

    pub fn apply_to(&self, image: &ObjectImageState, projectile: &mut ProjectileType) {
        projectile.image = (!image.image().is_empty()).then(|| image.image().to_string());
        projectile.image_loads = image.shp_loads().to_vec();
        projectile.voxel_image_load = image.voxel_load().map(str::to_string);
        projectile.color_scheme = self.color_scheme;
        projectile.degenerates = self.degenerates;
        projectile.airburst = self.airburst;
        projectile.inviso = self.inviso;
        projectile.voxel = image.voxel();
        projectile.theater = image.theater();
        projectile.new_theater = image.new_theater();
        projectile.rotates = self.inverse_rotates;
        projectile.flat = self.flat;
        projectile.anim_palette = self.anim_palette;
        projectile.anim_low = i32::from(self.anim_low);
        projectile.anim_high = i32::from(self.anim_high);
        projectile.anim_rate = i32::from(self.anim_rate);
        projectile.spawn_delay = self.spawn_delay;
        projectile.trailer = self.trailer.clone();
        projectile.use_line_trail = self.use_line_trail;
        projectile.line_trail_color = self.line_trail_color;
        projectile.line_trail_color_decrement = self.line_trail_color_decrement;
    }
}

/// The finite value VERA substitutes for a binary32-cast infinite Phobos
/// `Gravity=`. It is `i32::MAX` as binary64 (`0x41df_ffff_ffc0_0000`): large
/// enough that the authored extreme still drives speed and flight, but finite
/// so every x87 store and collision conversion stays representable. The
/// authored infinity remains in [`ProjectileType::authored_gravity`] for the
/// configuration hash.
#[doc(hidden)]
pub const PHOBOS_GRAVITY_CLAMP: NativeF64Bits = NativeF64Bits::from_bits(0x41df_ffff_ffc0_0000);

/// The runtime value of one authored `Gravity=` bit pattern. A finite value is
/// kept exactly; an infinity or NaN is clamped to [`PHOBOS_GRAVITY_CLAMP`].
#[doc(hidden)]
pub fn runtime_gravity(bits: NativeF64Bits) -> NativeF64Bits {
    if bits.is_finite() {
        bits
    } else {
        PHOBOS_GRAVITY_CLAMP
    }
}

/// Phobos `BulletTypeExt::Gravity` (`Nullable<double>`) as exact binary64
/// bits, shared by the type reader and the weapon speed pass. Phobos parses
/// through binary32, so `1e39` becomes infinity and is accepted; the bits stay
/// here for configuration identity. [`ProjectileType::gravity`] clamps that
/// infinity to [`PHOBOS_GRAVITY_CLAMP`] for the finite simulation. The read
/// runs in a Phobos scope, so a mod that ships only `Gravity=` turns the switch
/// on.
pub(crate) fn read_phobos_gravity(section: &IniSection) -> Option<NativeF64Bits> {
    crate::rules::phobos_switch::phobos_read(|| {
        section
            .read_phobos_nullable_double("Gravity", None)
            .map(|value| NativeF64Bits::from_bits(value.to_bits()))
    })
}

impl ProjectileType {
    /// Phobos `Splits=`: the Phobos emitter replaces the native tail and the
    /// parent's outer cluster loop, exactly as `BulletClass::Explodes`'s
    /// airburst checks do with `Airburst || Splits`. Without Phobos, Ares'
    /// `Splits=` does the same (`HasSplitBehavior`, BulletClass_Fire_SplitsA/B
    /// `1001A7E0`/`1001A810`, hooks `0x468EB9`/`0x468FFA`). With the Phobos
    /// switch off, the Ares reader still supplies the key; with it on, Phobos'
    /// `Splits=` wins and the Ares arm is not consulted.
    pub const fn splits(&self, phobos: bool) -> bool {
        if phobos {
            self.phobos_airburst.splits
        } else {
            self.bullet_type_ext.splits
        }
    }

    /// Phobos `BulletTypeExt::Gravity`, unset when the key is absent or when
    /// the Phobos switch is off. A finite authored value is kept exactly; a
    /// binary32-cast infinity is clamped to [`PHOBOS_GRAVITY_CLAMP`] so the
    /// finite x87 paths can carry the authored extreme without a non-finite
    /// projectile state. The authored bits remain in
    /// [`Self::authored_gravity`] for configuration identity.
    pub fn gravity(&self, phobos: bool) -> Option<NativeF64Bits> {
        if phobos {
            self.gravity.map(runtime_gravity)
        } else {
            None
        }
    }

    /// `BallisticScatter.Min/Max` override for the Phobos `0x4687F8` Inviso
    /// flak hook: unset bounds keep the hook's `0` and
    /// `[CombatDamage] BallisticScatter=` defaults. These are the Phobos
    /// `Nullable<Leptons>` values, separate from the Ares `BulletTypeExt`
    /// bounds FireAt reads.
    pub fn phobos_flak_scatter_bounds(&self, ballistic_scatter: i32) -> (i32, i32) {
        (
            self.phobos_ballistic_scatter_min.unwrap_or(0),
            self.phobos_ballistic_scatter_max
                .unwrap_or(ballistic_scatter),
        )
    }

    /// The type's own `Gravity=` value, independent of the switch. The
    /// configuration identity hashes authored keys even while Phobos is off.
    pub(crate) fn authored_gravity(&self) -> Option<NativeF64Bits> {
        self.gravity
    }

    /// `Airburst=` or, in a Phobos build or a game read the Ares way,
    /// `Splits=`: the BulletClass impact and detonation arms the
    /// `BulletClass::Explodes` hooks select.
    pub const fn airburst_arm(&self, phobos: bool) -> bool {
        self.airburst || self.splits(phobos)
    }

    /// Runtime ColorScheme index (two native shade variants per Colors entry).
    pub fn color_scheme(&self) -> i32 {
        self.color_scheme
    }

    /// Current retained VXL/HVA load attempt, including an empty filename.
    /// Asset loading owns whether that attempted pair resolved successfully.
    pub fn voxel_image_load(&self) -> Option<&str> {
        self.voxel_image_load.as_deref()
    }

    /// The constructor-default projectile for Phobos
    /// `BulletTypeExt::GetDefaultBulletType`: no INI section has been read, so
    /// the fields hold the BulletTypeClass constructor defaults.
    pub(crate) fn constructor_default(id: &str) -> Self {
        Self {
            id: id.to_string(),
            alpha_image: String::new(),
            aa: false,
            ag: true,
            aa_only: false,
            av: false,
            arcing: false,
            rot: 0,
            inaccurate: false,
            airburst: false,
            floater: false,
            subject_to_cliffs: false,
            subject_to_elevation: false,
            subject_to_walls: false,
            very_high: false,
            shadow: true,
            dropping: false,
            level: false,
            inviso: false,
            proximity: false,
            ranged: false,
            rotates: true,
            flak_scatter: false,
            degenerates: false,
            bouncy: false,
            anim_palette: false,
            firers_palette: false,
            scalable: false,
            vertical: false,
            flat: false,
            cluster: 1,
            cluster_scatter_min: 0x100,
            cluster_scatter_max: 0x200,
            phobos_ballistic_scatter_min: None,
            phobos_ballistic_scatter_max: None,
            shrapnel_count: 0,
            shrapnel_affects_ground: None,
            shrapnel_affects_buildings: None,
            shrapnel_ignore_hit_buildings: None,
            shrapnel_use_weapon_targeting: None,
            shrapnel_obey_warhead_trigger_conditions: None,
            detonation_altitude: 0,
            acceleration: 3,
            course_lock_duration: 0,
            spawn_delay: 3,
            arm: 0,
            anim_low: 0,
            anim_high: 0,
            anim_rate: 0,
            elasticity: 0.75,
            gravity: None,
            color_scheme: 0,
            shrapnel_weapon: None,
            airburst_weapon: None,
            phobos_airburst: crate::rules::phobos_airburst::PhobosAirburstType::default(),
            bullet_type_ext: crate::rules::ares_bullet_type::BulletTypeExtRules::default(),
            image: None,
            image_loads: Vec::new(),
            voxel_image_load: None,
            voxel: false,
            theater: false,
            new_theater: false,
            trailer: None,
            use_line_trail: false,
            line_trail_color: [128; 3],
            line_trail_color_decrement: 16,
        }
    }

    /// Parse a ProjectileType from a rules.ini section.
    ///
    /// AG defaults to true because most projectiles can hit ground targets.
    /// Rotates is read from the optional art Image section and exposed in the
    /// same inverted form stored by the binary.
    ///
    /// `image_section` is the optional art.ini section resolved via Image= key.
    /// Art-side fields (Rotates, Trailer, Flat, SpawnDelay, AnimLow/High/Rate,
    /// AnimPalette) are read from this section when present.
    pub fn from_ini_section(
        id: &str,
        section: &IniSection,
        image_section: Option<&IniSection>,
    ) -> Self {
        let phobos_ballistic_scatter_min = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_nullable_leptons("BallisticScatter.Min", None)
        });
        let phobos_ballistic_scatter_max = crate::rules::phobos_switch::phobos_read(|| {
            section.read_phobos_nullable_leptons("BallisticScatter.Max", None)
        });
        let mut result = Self {
            id: id.to_string(),
            alpha_image: section.read_object_alpha_image(""),
            // Targeting
            aa: section.read_bool("AA", false),
            ag: section.read_bool("AG", true),
            aa_only: crate::rules::kratos_switch::kratos_read(|| {
                section.read_bool("AAOnly", false)
            }),
            av: section.read_bool("AV", false),
            // Flight behavior
            arcing: section.read_bool("Arcing", false),
            rot: section.read_int("ROT", 0),
            inaccurate: section.read_bool("Inaccurate", false),
            // Bool flags
            airburst: section.read_bool("Airburst", false),
            floater: section.read_bool("Floater", false),
            subject_to_cliffs: section.read_bool("SubjectToCliffs", false),
            subject_to_elevation: section.read_bool("SubjectToElevation", false),
            subject_to_walls: section.read_bool("SubjectToWalls", false),
            very_high: section.read_bool("VeryHigh", false),
            shadow: section.read_bool("Shadow", true),
            dropping: section.read_bool("Dropping", false),
            level: section.read_bool("Level", false),
            inviso: false,
            proximity: section.read_bool("Proximity", false),
            ranged: section.read_bool("Ranged", false),
            rotates: true,
            flak_scatter: section.read_bool("FlakScatter", false),
            degenerates: false,
            bouncy: section.read_bool("Bouncy", false),
            anim_palette: false,
            firers_palette: section.read_bool("FirersPalette", false),
            scalable: section.read_bool("Scalable", false),
            vertical: section.read_bool("Vertical", false),
            flat: false,
            // Integer fields
            cluster: section.read_int("Cluster", 1).min(CLUSTER_LIMIT),
            cluster_scatter_min: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_leptons("ClusterScatter.Min", 0x100)
            }),
            cluster_scatter_max: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_leptons("ClusterScatter.Max", 0x200)
            }),
            phobos_ballistic_scatter_min,
            phobos_ballistic_scatter_max,
            shrapnel_count: section
                .read_int("ShrapnelCount", 0)
                .clamp(-SHRAPNEL_COUNT_LIMIT, SHRAPNEL_COUNT_LIMIT),
            shrapnel_affects_ground: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Shrapnel.AffectsGround", None)
            }),
            shrapnel_affects_buildings: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Shrapnel.AffectsBuildings", None)
            }),
            shrapnel_ignore_hit_buildings: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Shrapnel.IgnoreHitBuildings", None)
            }),
            shrapnel_use_weapon_targeting: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Shrapnel.UseWeaponTargeting", None)
            }),
            shrapnel_obey_warhead_trigger_conditions: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_bool("Shrapnel.ObeyWarheadTriggerConditions", None),
            ),
            detonation_altitude: section.read_int("DetonationAltitude", 0),
            acceleration: section.read_int("Acceleration", 3),
            course_lock_duration: section.read_int("CourseLockDuration", 0),
            spawn_delay: 3,
            arm: section.read_int("Arm", 0),
            anim_low: 0,
            anim_high: 0,
            anim_rate: 0,
            // ReadDouble -> `FSTP qword [ESI+0x2C8]` (`0x0046BF71`) over the
            // constructor's 0.75 (`0x0046BC65`/`0x0046BC9A`).
            elasticity: section.read_double("Elasticity", 0.75),
            gravity: read_phobos_gravity(section),
            // Constructor46BCA4. Resolution requires the pass-local Colors
            // registry and is supplied by the retained rules processor.
            color_scheme: 0,
            // Constructor null; only the ordered Process owner reads it.
            shrapnel_weapon: None,
            airburst_weapon: None,
            phobos_airburst: crate::rules::phobos_airburst::PhobosAirburstType::from_section(
                section,
            ),
            bullet_type_ext: if crate::rules::ares_switch::ares_way() {
                crate::rules::ares_bullet_type::BulletTypeExtRules::from_section(section)
            } else {
                // Keep the Ares FireAt fallback fields populated for a game
                // that enables Ares by keys without shipping `ares.mix`.
                let mut ext = crate::rules::ares_bullet_type::BulletTypeExtRules::default();
                ext.ballistic_scatter_min = phobos_ballistic_scatter_min;
                ext.ballistic_scatter_max = phobos_ballistic_scatter_max;
                ext
            },
            image: None,
            image_loads: Vec::new(),
            voxel_image_load: None,
            voxel: false,
            theater: false,
            new_theater: false,
            trailer: None,
            use_line_trail: false,
            line_trail_color: [128; 3],
            line_trail_color_decrement: 16,
        };
        // Standalone reader callers use the same field kernel. Production
        // RuleSet receives the retained per-pass state from native_processing.
        let mut image = ObjectImageState::new(id);
        image.read_input(section);
        image.read_art(image_section);
        image.load_for_read(ObjectImageKind::Ordinary, ImageTheater::Uninitialized, None);
        let mut art = ProjectileArtState::new();
        art.read_bullet_fields(
            &mut image,
            ImageTheater::Uninitialized,
            section,
            image_section,
            &[],
            |incoming| {
                (!incoming.eq_ignore_ascii_case("none") && !incoming.eq_ignore_ascii_case("<none>"))
                    .then(|| incoming.chars().take(24).collect())
            },
        );
        art.apply_to(&image, &mut result);
        result
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn degenerates_retains_reader_defaults_through_layers_and_save() {
        use crate::rules::native_processing::{NativeRulesRegistryState, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;
        use crate::util::save_codec;

        let first = RulesLayerStack::new(IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nDegenerates=yes\n",
        )).process().unwrap();
        let (_, trace) = first.into_ini_and_native_type_construction_trace();
        let mut registry = trace.into_registry_state_discarding_events();
        for (body, expected) in [
            ("[SHOT]\nDegenerates=invalid\n", true),
            ("[SHOT]\nName=no key\n", true),
            ("[Other]\nName=no section\n", true),
            ("[SHOT]\nDegenerates=no\n", false),
            ("[SHOT]\nDegenerates=invalid\n", false),
        ] {
            // SavedScenarioResources retains this same process registry;
            // loading must not reparse an invalid token against false.
            let bytes = save_codec::serialize(&registry).unwrap();
            let loaded: NativeRulesRegistryState = save_codec::deserialize(&bytes).unwrap();
            let next = RulesLayerStack::new(IniFile::from_str(body))
                .process_with_fixed_art_and_registry_state(&IniFile::empty(), loaded)
                .unwrap();
            assert_eq!(
                RuleSet::from_processed_rules(&next)
                    .unwrap()
                    .projectile("SHOT")
                    .unwrap()
                    .degenerates,
                expected,
                "{body}"
            );
            let (_, trace) = next.into_ini_and_native_type_construction_trace();
            registry = trace.into_registry_state_discarding_events();
        }
    }

    #[test]
    fn degenerates_retained_value_changes_effective_rules_hash() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let rules = |initial| {
            let first = IniFile::from_str(&format!(
                "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=GUN\n[GUN]\nProjectile=SHOT\n[SHOT]\nDegenerates={initial}\n",
            ));
            let mut layers = RulesLayerStack::new(first);
            layers.push(
                RulesLayerKind::Scenario,
                IniFile::from_str("[SHOT]\nDegenerates=invalid\n"),
            );
            RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap()
        };
        let enabled = rules("yes");
        let disabled = rules("no");
        assert!(enabled.projectile("SHOT").unwrap().degenerates);
        assert!(!disabled.projectile("SHOT").unwrap().degenerates);
        assert_ne!(
            enabled.simulation_config_hash(),
            disabled.simulation_config_hash(),
            "equal final raw tokens do not erase retained gameplay inputs"
        );
    }

    /// Phobos `Nullable<double> Gravity`: absent keeps the Rules fallback
    /// (None), `<default>` clears it, a value keeps its exact binary64, an
    /// infinite binary32 cast stays authored but the finite simulation path
    /// clamps it to [`PHOBOS_GRAVITY_CLAMP`], and the switch off hides a
    /// retained value.
    #[test]
    fn phobos_gravity_reads_nullable_double_and_clears() {
        let ini =
            IniFile::from_str("[P]\nGravity=6.5\n[Q]\nGravity=<default>\n[R]\nGravity=1e39\n");
        let projectile =
            |name: &str| ProjectileType::from_ini_section(name, ini.section(name).unwrap(), None);
        let gravity = |name: &str, phobos| projectile(name).gravity(phobos);
        assert_eq!(
            gravity("P", true),
            Some(NativeF64Bits::from_bits(6.5f64.to_bits()))
        );
        assert_eq!(gravity("P", false), None);
        assert_eq!(gravity("Q", true), None);
        assert_eq!(
            projectile("R").authored_gravity(),
            Some(NativeF64Bits::from_bits(f64::INFINITY.to_bits())),
            "Phobos' binary32 cast accepts 1e39 as infinity"
        );
        assert_eq!(
            gravity("R", true),
            Some(PHOBOS_GRAVITY_CLAMP),
            "the finite simulation path clamps the authored infinity"
        );
    }

    #[test]
    fn huge_fragment_counts_stop_at_their_bounds() {
        let ini = IniFile::from_str(
            "[A]\nShrapnelCount=2147483647\nCluster=2147483647\n[B]\nShrapnelCount=-2147483648\n",
        );
        let read = |name| ProjectileType::from_ini_section(name, ini.section(name).unwrap(), None);
        assert_eq!(read("A").shrapnel_count, SHRAPNEL_COUNT_LIMIT);
        assert_eq!(read("A").cluster, CLUSTER_LIMIT);
        assert_eq!(read("B").shrapnel_count, -SHRAPNEL_COUNT_LIMIT);
    }

    #[test]
    fn test_defaults() {
        let ini: IniFile = IniFile::from_str("[Empty]\nFixtureOnly=1\n");
        let section: &IniSection = ini.section("Empty").unwrap();
        let proj: ProjectileType = ProjectileType::from_ini_section("Empty", section, None);

        assert!(!proj.aa);
        assert!(proj.ag, "AG should default to true");
        assert!(!proj.arcing);
        assert_eq!(proj.rot, 0);
        assert!(!proj.inaccurate);
        // Binary constructor defaults.
        assert!(!proj.airburst);
        assert!(!proj.floater);
        assert!(!proj.subject_to_cliffs);
        assert!(!proj.subject_to_elevation);
        assert!(!proj.subject_to_walls);
        assert!(!proj.very_high);
        assert!(proj.shadow);
        assert!(!proj.dropping);
        assert!(!proj.level);
        assert!(!proj.inviso);
        assert!(!proj.proximity);
        assert!(!proj.ranged);
        assert!(proj.rotates, "Rotates should default to true");
        assert!(!proj.flak_scatter);
        assert!(!proj.degenerates);
        assert!(!proj.bouncy);
        assert!(!proj.anim_palette);
        assert!(!proj.firers_palette);
        assert!(!proj.scalable);
        assert!(!proj.vertical);
        assert!(!proj.flat);
        // Int fields with verified non-zero constructor defaults.
        assert_eq!(proj.cluster, 1);
        assert_eq!(proj.shrapnel_count, 0);
        assert_eq!(proj.detonation_altitude, 0);
        assert_eq!(proj.acceleration, 3);
        assert_eq!(proj.course_lock_duration, 0);
        assert_eq!(proj.spawn_delay, 3);
        assert_eq!(proj.arm, 0);
        assert_eq!(proj.anim_low, 0);
        assert_eq!(proj.anim_high, 0);
        assert_eq!(proj.anim_rate, 0);
        // Float defaults
        assert_eq!(proj.elasticity, 0.75);
        // Color defaults
        assert_eq!(proj.color_scheme(), 0);
        // String fields default to None
        assert!(proj.shrapnel_weapon.is_none());
        assert!(proj.trailer.is_none());
    }

    #[test]
    fn test_rotates_inversion() {
        // Rotates is an art Image key. The binary stores its inverse, and this
        // field intentionally exposes that stored form.
        let ini: IniFile = IniFile::from_str(
            "[Rules]\nImage=ART\nRotates=yes\n[RotYesImage]\nRotates=yes\n[RotNoImage]\nRotates=no\n[NoKey]\nFixtureOnly=1\n",
        );
        let rules_section = ini.section("Rules").unwrap();

        let proj_yes =
            ProjectileType::from_ini_section("RotYes", rules_section, ini.section("RotYesImage"));
        assert!(!proj_yes.rotates, "art Rotates=yes should invert to false");

        let proj_no =
            ProjectileType::from_ini_section("RotNo", rules_section, ini.section("RotNoImage"));
        assert!(proj_no.rotates, "art Rotates=no should invert to true");

        let proj_rules_key_ignored = ProjectileType::from_ini_section("Rules", rules_section, None);
        assert!(
            proj_rules_key_ignored.rotates,
            "rules Rotates key is ignored; missing art key keeps default true"
        );

        let sec_none = ini.section("NoKey").unwrap();
        let proj_none = ProjectileType::from_ini_section("NoKey", sec_none, None);
        assert!(
            proj_none.rotates,
            "missing Rotates key should default to true"
        );
    }

    #[test]
    fn test_image_section_fields() {
        let ini: IniFile = IniFile::from_str(
            "[Proj]\nImage=ProjImage\nFlat=no\nSpawnDelay=99\nAnimLow=1\nAnimHigh=2\nAnimRate=3\nAnimPalette=no\nTrailer=RULES_TRAIL\n[ProjImage]\nFlat=yes\nSpawnDelay=10\nAnimLow=4\nAnimHigh=5\nAnimRate=6\nAnimPalette=yes\nTrailer=ART_TRAIL\n",
        );
        let proj_section = ini.section("Proj").unwrap();
        let image_section = ini.section("ProjImage").unwrap();
        let proj = ProjectileType::from_ini_section("Proj", proj_section, Some(image_section));

        assert!(proj.flat);
        assert_eq!(proj.spawn_delay, 10);
        assert_eq!(proj.anim_low, 4);
        assert_eq!(proj.anim_high, 5);
        assert_eq!(proj.anim_rate, 6);
        assert!(proj.anim_palette);
        assert_eq!(proj.trailer.as_deref(), Some("ART_TRAIL"));
    }

    #[test]
    fn ares_split_key_still_drives_without_phobos() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let ini = IniFile::from_str("[Proj]\nSplits=yes\n");
        let proj = ProjectileType::from_ini_section("Proj", ini.section("Proj").unwrap(), None);
        assert!(proj.splits(false));
    }

    #[test]
    fn phobos_airburst_scatter_and_shrapnel_keys_read() {
        let _ares = crate::rules::ares_switch::read_ares_way(false);
        let ini = IniFile::from_str(
            "[Proj]\nSplits=yes\nClusterScatter.Min=3\nClusterScatter.Max=4\n\
             BallisticScatter.Min=1\nBallisticScatter.Max=2\n\
             Shrapnel.AffectsGround=yes\nShrapnel.AffectsBuildings=yes\n\
             Shrapnel.IgnoreHitBuildings=yes\nShrapnel.UseWeaponTargeting=yes\n\
             Shrapnel.ObeyWarheadTriggerConditions=no\n",
        );
        let proj = ProjectileType::from_ini_section("Proj", ini.section("Proj").unwrap(), None);
        assert!(proj.splits(true), "Phobos Splits= drives the Phobos arm");
        assert!(
            !proj.splits(false),
            "with Phobos off and no Ares reader, Splits= stays stock"
        );
        assert_eq!(
            proj.cluster_scatter_min,
            3 * crate::util::lepton::LEPTONS_PER_CELL_I32
        );
        assert_eq!(
            proj.cluster_scatter_max,
            4 * crate::util::lepton::LEPTONS_PER_CELL_I32
        );
        assert_eq!(
            proj.phobos_ballistic_scatter_min,
            Some(crate::util::lepton::LEPTONS_PER_CELL_I32)
        );
        assert!(
            proj.phobos_ballistic_scatter_max.is_some(),
            "Phobos reads its own Ares-owned scatter fields when Ares is off"
        );
        assert_eq!(
            proj.bullet_type_ext.ballistic_scatter_min,
            proj.phobos_ballistic_scatter_min
        );
        assert_eq!(
            proj.bullet_type_ext.ballistic_scatter_max,
            proj.phobos_ballistic_scatter_max
        );
        assert_eq!(proj.shrapnel_affects_ground, Some(true));
        assert_eq!(proj.shrapnel_affects_buildings, Some(true));
        assert_eq!(proj.shrapnel_ignore_hit_buildings, Some(true));
        assert_eq!(proj.shrapnel_use_weapon_targeting, Some(true));
        assert_eq!(proj.shrapnel_obey_warhead_trigger_conditions, Some(false));
    }

    #[test]
    fn ares_and_phobos_scatter_bounds_use_their_own_nullable_parsers() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let base = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [VehicleTypes]\n0=UNIT\n\
             [UNIT]\nPrimary=GUN\n\
             [GUN]\nProjectile=SHOT\nRange=4\n\
             [SHOT]\nBallisticScatter.Min=1\nBallisticScatter.Max=2\n",
        );
        let mut layers = RulesLayerStack::new(base).with_ares_mix(true);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[SHOT]\nBallisticScatter.Min=<default>\nBallisticScatter.Max=none\n",
            ),
        );
        let rules = RuleSet::from_processed_rules(&layers.process().unwrap()).unwrap();
        assert!(rules.ares(), "ares.mix turns Ares on");
        assert!(rules.phobos());
        let shot = rules.projectile("SHOT").unwrap();
        assert_eq!(
            shot.bullet_type_ext.ballistic_scatter_min,
            Some(crate::util::lepton::LEPTONS_PER_CELL_I32),
            "Ares Nullable keeps the previous value on <default>"
        );
        assert_eq!(
            shot.bullet_type_ext.ballistic_scatter_max,
            Some(2 * crate::util::lepton::LEPTONS_PER_CELL_I32),
            "Ares Nullable keeps the previous value on none"
        );
        assert_eq!(shot.phobos_ballistic_scatter_min, None);
        assert_eq!(shot.phobos_ballistic_scatter_max, None);
        let default_max = rules.combat_damage.ballistic_scatter;
        assert_eq!(
            shot.phobos_flak_scatter_bounds(default_max),
            (0, default_max)
        );
        assert_eq!(
            shot.bullet_type_ext
                .launch_scatter_bounds(true, default_max),
            (
                crate::util::lepton::LEPTONS_PER_CELL_I32,
                2 * crate::util::lepton::LEPTONS_PER_CELL_I32
            )
        );
    }
}

#[cfg(all(test, tests_rules_o_z))]
#[path = "projectile_line_trail_tests.rs"]
mod line_trail_tests;
