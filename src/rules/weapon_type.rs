//! Weapon type definitions parsed from rules.ini.
//!
//! Each weapon in RA2 has its own `[WeaponName]` section in rules.ini,
//! defining damage, range, rate of fire, and references to a projectile
//! type and warhead type. Units reference weapons via their `Primary=`
//! and `Secondary=` keys.
//!
//! ## rules.ini format
//! ```ini
//! [105mm]
//! Damage=65
//! ROF=50
//! Range=5.75
//! Speed=40
//! Projectile=InvisibleLow
//! Warhead=AP
//! ```
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on sim/, render/, ui/, etc.

use crate::rules::ini_parser::IniSection;
use crate::rules::phobos_shields::AffectedHouse;
use crate::rules::phobos_switch::phobos_read;

/// Phobos `PositionFollow` (`Utilities/Enum.h`): which endpoint a laser
/// re-reads every frame. `LaserPositionUpdate=` is `Valueable`, default none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum PhobosLaserPositionUpdate {
    #[default]
    None,
    Firer,
    Target,
    All,
}

impl PhobosLaserPositionUpdate {
    pub const fn includes_firer(self) -> bool {
        matches!(self, Self::Firer | Self::All)
    }

    pub const fn includes_target(self) -> bool {
        matches!(self, Self::Target | Self::All)
    }

    fn parse(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "none" => Some(Self::None),
            "firer" => Some(Self::Firer),
            "target" => Some(Self::Target),
            "all" => Some(Self::All),
            _ => None,
        }
    }
}

/// Phobos `WeaponTypeExt` `DelayedFire.*` configuration
/// (`Ext/WeaponType/Body.cpp:189-202`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PhobosDelayedFireConfig {
    /// `DelayedFire.Duration=` (`Nullable<PartialVector2D<int>>`): delay in
    /// frames before the shot fires; `None` disables DelayedFire.
    pub duration: Option<crate::rules::ini_value::PartialIntPair>,
    /// `DelayedFire.OnlyOnInitialBurst=` (`Valueable<bool>`, default `false`):
    /// only delay when `current_burst_index == 0`.
    pub only_on_initial_burst: bool,
    /// `DelayedFire.SkipInTransport=` (`Valueable<bool>`, default `false`):
    /// skip DelayedFire while firing from inside an `OpenTopped` transport.
    pub skip_in_transport: bool,
    /// `DelayedFire.Animation=` (`Nullable<AnimTypeClass*>`): animation spawned
    /// when the delayed-fire countdown begins.
    pub animation: Option<String>,
    /// `DelayedFire.OpenToppedAnimation=` (`Nullable<AnimTypeClass*>`):
    /// override animation while firing from inside an `OpenTopped` transport.
    pub open_topped_animation: Option<String>,
    /// `DelayedFire.AnimIsAttached=` (`Valueable<bool>`, default `false`):
    /// attach the delayed-fire animation to the firer (`owner_entity`).
    pub anim_is_attached: bool,
    /// `DelayedFire.CenterAnimOnFirer=` (`Valueable<bool>`, default `false`):
    /// spawn at the firer's world center instead of the weapon FLH.
    pub center_anim_on_firer: bool,
    /// `DelayedFire.RemoveAnimOnNoDelay=` (`Valueable<bool>`, default `false`):
    /// remove the delayed-fire animation when the countdown resets or cancels.
    pub remove_anim_on_no_delay: bool,
    /// `DelayedFire.PauseFiringSequence=` (`Valueable<bool>`, default `false`):
    /// hold the firer's firing sequence / counter while the countdown runs.
    pub pause_firing_sequence: bool,
    /// `DelayedFire.AnimOffset=` (`Nullable<CoordStruct>`): optional FLH
    /// `[forward, lateral, height]` override for the delayed-fire animation.
    pub anim_offset: Option<[i32; 3]>,
    /// `DelayedFire.AnimOnTurret=` (`Valueable<bool>`, default `true`):
    /// orient the FLH offset with the turret when present.
    pub anim_on_turret: bool,
}

impl Default for PhobosDelayedFireConfig {
    fn default() -> Self {
        Self {
            duration: None,
            only_on_initial_burst: false,
            skip_in_transport: false,
            animation: None,
            open_topped_animation: None,
            anim_is_attached: false,
            center_anim_on_firer: false,
            remove_anim_on_no_delay: false,
            pause_firing_sequence: false,
            anim_offset: None,
            anim_on_turret: true,
        }
    }
}

/// A weapon definition parsed from a rules.ini section.
///
/// Weapons are the bridge between units and damage. A unit fires a weapon,
/// which spawns a projectile carrying a warhead. The warhead determines
/// actual damage based on the target's armor type.
///
/// Fields read by the original WeaponTypeClass::ReadINI at 0x772080.
#[derive(Debug, Clone)]
pub struct WeaponType {
    // ── Core fields ──────────────────────────────────────────────────
    /// Section name in rules.ini (e.g., "105mm", "Vulcan", "RedEye2").
    pub id: String,
    /// Base damage per hit (`+0xA4`).
    pub damage: i32,
    /// Maximum range in LEPTONS — the value gamemd actually stores.
    ///
    /// `WeaponTypeClass::ReadINI` 0x00772080 fills `+0xB4` through
    /// `CCINIClass::ReadRange` 0x00474620 at 0x00772336, and that reader
    /// multiplies the INI cell count by `256.0` (`FMUL double ptr
    /// [0x007E1710]` at 0x0047464C) before `Math__ftol` chops it, so a
    /// fractional `Range=` keeps its fraction. Every native consumer —
    /// `TechnoClass::InRange` 0x006F7220 included — reads leptons. The ordered
    /// Rules processor reads it on each reached pass; `Range=-1` keeps it.
    ///
    /// The `-2` "infinite" sentinel survives the conversion as `-512`, which
    /// is the constant 0x006F724E tests.
    pub range_leptons: i32,
    /// Rate of fire: frames between consecutive shots (lower = faster).
    pub rof: i32,
    /// Native stored travel speed in leptons/frame, after ReadSpeed and the
    /// per-pass ballistic postpass. Authored Speed=40 reads as 102. Zero alone
    /// does not designate hitscan; projectile type and launch determine motion.
    pub speed: i32,
    /// Projectile type ID (`+0xA0`, references a [ProjectileName] section).
    pub projectile: Option<String>,
    /// Warhead type ID (`+0xAC`, references a [WarheadName] section).
    pub warhead: Option<String>,
    /// Derived: [`Self::warhead`] and [`Self::projectile`] as the RuleSet
    /// holding this weapon resolved them (`RuleSet::resolve_handles`).
    parts: crate::rules::ruleset::WeaponParts,
    /// `Report=` firing sounds read by `WeaponTypeClass::ReadINI @ 0x00772080`
    /// through `ReadSoundList @ 0x00525430`, resolved against the fixed registry.
    pub report: Vec<String>,
    /// `DownReport=` read through `ReadSoundList @ 0x00525430` by
    /// `WeaponTypeClass::ReadINI @ 0x00772080`; the constructor starts with an
    /// empty list (`WeaponTypeClass::Constructor @ 0x00771C70`).
    pub down_report: Vec<String>,
    /// Number of rapid shots per attack cycle (default 1).
    /// After the full burst, the ROF cooldown begins.
    pub burst: i32,
    /// Ares WeaponTypeExt constructor100549B4 and reader10055898 (+D0).
    /// Valueable<int> retains failed/missing reads; default one round, which
    /// a stock-way read keeps.
    ares_ammo_cost: i32,
    /// Ares WeaponTypeExt rad beam, bolt and wave visuals and
    /// `IsDetachedRailgun` ([`crate::rules::ares_weapon`]).
    pub ares_visuals: crate::rules::ares_weapon::AresWeaponVisuals,
    /// Ares WeaponTypeExt custom Ivan bombs ([`crate::rules::ares_weapon`]).
    pub ares_ivan_bomb: crate::rules::ares_weapon::AresIvanBomb,
    /// Ares `ApplyDamage=` (WeaponTypeExt +0xCC, Nullable<bool>, reader
    /// 10055520): whether FireAt's shot carries `Damage=`, by default unless
    /// `IsSonic=` or `UseFireParticles=` (TechnoClass_Fire_AllowDamage
    /// 1004A370, hook 0x6FE31C).
    pub ares_apply_damage: Option<bool>,
    /// Ares WeaponTypeExt abduction ([`crate::rules::ares_weapon`]).
    pub ares_abductor: crate::rules::ares_weapon::AresAbductor,
    /// Ares `Cursor.Attack`/`Cursor.AttackOutOfRange`
    /// ([`crate::rules::ares_mouse_cursor`]), bound by the ordered Rules
    /// reader; presentation only.
    pub ares_cursors: crate::rules::ares_mouse_cursor::WeaponCursors,
    /// Ares `ProjectileRange=` (WeaponTypeExt +0xC8, Valueable<Leptons>,
    /// 100000): the leptons a FireAt bullet of a `Ranged=` type may travel
    /// (TechnoClass_Fire_CreateBullet 1001ADE0, BulletClass_Update_Ranged
    /// 1001AC90).
    pub ares_projectile_range: i32,
    /// `RevealOnFire=` (`+0x137`, default yes): a launched shot reveals the
    /// firer to a human victim (FireAt `0x006FF66C`). Retail turns it off on
    /// the sniper, Virus, disguise and Mirage weapons.
    pub reveal_on_fire: bool,
    /// `TerrainFire=` (`+0x138`, default no): the weapon may fire unforced at
    /// a Terrain object, an `IsARock=` overlay or a disguised object wearing
    /// no house (`TechnoClass` vt+0x398, `0x0070EF00`,
    /// `Simulation::fires_at_terrain`). Retail authors it only on the unused
    /// `TankMakeupKit`.
    pub terrain_fire: bool,
    /// `DisguiseFireOnly=` (`+0x13B`, constructor default false at
    /// `WeaponTypeClass::Constructor @ 0x00771C70`); `ReadBool` is called by
    /// `WeaponTypeClass::ReadINI @ 0x00772080` at `0x007721F9`.
    pub disguise_fire_only: bool,
    /// Infantry WhatAction51EA80: Attack becomes action64 (C4 cursor).
    pub sabotage_cursor: bool,
    /// Infantry WhatAction51EAD2: eligible buildings show action71 (air strike).
    pub mig_attack_cursor: bool,

    // ── Int fields ───────────────────────────────────────────────────
    /// Ambient damage dealt to units standing near the weapon's owner (+0x98).
    pub ambient_damage: i32,
    /// `DisguiseFakeBlinkTime=` (`+0x13C`): the frames a `DisguiseWhenStill=`
    /// Unit's disguise blinks after it fires this weapon
    /// (`UnitClass::Fire_At @ 0x0074145E`).
    pub disguise_fake_blink_time: i32,
    /// Minimum firing range in LEPTONS — `+0xB8` through the same
    /// `CCINIClass::ReadRange` 0x00474620 call at 0x00772350.
    pub minimum_range_leptons: i32,
    /// Signed byte duration of the laser effect, sign-extended for its timer
    /// consumer (+0x14E; constructor10, ReadInt7727DE, MOVSX6FD21D).
    pub laser_duration: i32,
    /// Radiation level emitted on impact (+0x158).
    pub rad_level: i32,
    /// Phobos `RadType=`: the `[RadiationTypes]` entry this weapon's
    /// radiation field uses (`WeaponTypeExt::RadType`, default the
    /// `Radiation` type). Read in every build; the simulation honours it only
    /// while the game's Phobos switch is on.
    pub rad_type: Option<String>,

    // ── String/reference fields ──────────────────────────────────────
    // The Type references are the stored IDs the ordered Rules processor's
    // factories answered (`native_processing`); `RuleSet` publishes them.
    /// Animation for the native `AssaultAnim=` pointer at +0x114.
    pub assault_anim: Option<String>,
    /// Animation played by occupants when firing from a building.
    pub occupant_anim: Option<String>,
    /// Animation played by units firing from an open-topped transport.
    pub open_topped_anim: Option<String>,
    /// Particle system spawned when this weapon fires.
    pub attached_particle_system: Option<String>,
    /// Comma-separated list of impact animations, indexed by damage magnitude.
    pub anim: Vec<String>,

    // ── Color fields (3 bytes each, "R,G,B" format) ──────────────────
    /// Inner color of laser beam (+0x120).
    pub laser_inner_color: [u8; 3],
    /// Outer color of laser beam (+0x123).
    pub laser_outer_color: [u8; 3],
    /// Outer spread/glow color of laser beam (+0x126).
    pub laser_outer_spread: [u8; 3],

    // ── Bool fields ──────────────────────────────────────────────────
    /// Weapon uses fire particle effects (+0x129).
    pub use_fire_particles: bool,
    /// Weapon uses spark particle effects (+0x12a).
    pub use_spark_particles: bool,
    /// Fires in all directions regardless of facing (+0x12b).
    pub omni_fire: bool,
    /// Phobos `OmniFire.TurnToTarget=`: for an `OmniFire=yes` weapon, turn
    /// the hull toward the target when firing while stationary. `None`
    /// inherits `[General] OmniFire.TurnToTarget=`.
    pub omni_fire_turn_to_target: Option<bool>,
    /// `DistributedWeaponFire=` (`+0x12C`, constructor default false at
    /// `WeaponTypeClass::Constructor @ 0x00771C70`); `ReadBool` is called by
    /// `WeaponTypeClass::ReadINI @ 0x00772080` at `0x0077271D`.
    pub distributed_weapon_fire: bool,
    /// Weapon is a railgun (special projectile visual) (+0x12d).
    pub is_railgun: bool,
    /// Projectile follows a lobbed arc trajectory (+0x12e).
    pub lobber: bool,
    /// Weapon flash is extra bright (+0x12f).
    pub bright: bool,
    /// Weapon deals sonic/disruptor damage (+0x130).
    pub is_sonic: bool,
    /// Weapon spawns aircraft (like aircraft carriers) (+0x131).
    pub spawner: bool,
    /// `LimboLaunch=` (+0x132, ReadINI `0x00772114`): TechnoClass::Fire
    /// `0x006FF751` puts the FIRER in limbo after launching the bullet, which
    /// carries it (attack dog, Terror Drone and Giant Squid jumps).
    pub limbo_launch: bool,
    /// Unit must decloak before firing this weapon (+0x133).
    pub decloak_to_fire: bool,
    /// Uses cell-center rangefinding instead of edge-to-edge (+0x134).
    pub cell_rangefinding: bool,
    /// Weapon fires only once then is consumed (+0x135).
    pub fire_once: bool,
    /// Weapon is never automatically selected for use (+0x136).
    pub never_use: bool,
    /// Mind control effect has no unit limit (+0x140).
    pub infinite_mind_control: bool,
    /// Unit can fire this weapon while moving (+0x141). The constructor sets
    /// it (`0x00771DE6`) and `ReadINI` keeps that as its default
    /// (`0x0077221E..0x00772232`); stock only DiskDrain says no.
    pub fire_while_moving: bool,
    /// Weapon drains target's health to heal the firer (+0x142).
    pub drain_weapon: bool,
    /// `FireInTransport=` (+0x143): an open-topped passenger may fire it.
    /// The constructor sets it (`0x00771DF3`) and `ReadINI` keeps that as its
    /// default (ReadBool at `0x00772252`); stock opts only melee and special
    /// weapons out. GetFireError refuses it from an open-topped transport
    /// (`0x006FC57D`).
    pub fire_in_transport: bool,
    /// Firing this weapon kills the attacker (+0x144).
    pub suicide: bool,
    /// Grants speed boost on hit (+0x145).
    pub turbo_boost: bool,
    /// Suppresses target (Westwood's misspelling preserved) (+0x146).
    pub supress: bool,
    /// Weapon spawns a camera/reveal at impact point (+0x147).
    pub camera: bool,
    /// Weapon has limited charges (+0x148).
    pub charges: bool,
    /// Weapon fires a laser beam visual (+0x149).
    pub is_laser: bool,
    /// Weapon fires a disk-shaped laser (Vortex) (+0x14a).
    pub disk_laser: bool,
    /// Weapon draws a visible line to target (+0x14b).
    pub is_line: bool,
    /// Weapon fires a thicker laser beam (+0x14c).
    pub is_big_laser: bool,
    /// Laser color matches house/player color (+0x14d).
    pub is_house_color: bool,
    /// Weapon is affected by ion storms (+0x14f).
    pub ion_sensitive: bool,
    /// Weapon fires at area/ground instead of specific target (+0x150).
    pub area_fire: bool,
    /// Weapon fires an electric bolt visual (Tesla) (+0x151).
    pub is_electric_bolt: bool,
    /// Draw electric bolt using laser rendering (+0x152).
    pub draw_bolt_as_laser: bool,
    /// Laser uses alternate (darker) color scheme (+0x153).
    pub is_alternate_color: bool,
    /// Weapon fires a radiation beam visual (+0x154).
    pub is_rad_beam: bool,
    /// Weapon triggers a radiation eruption effect (+0x155).
    pub is_rad_eruption: bool,
    /// Weapon fires a magnetron beam (+0x15c).
    pub is_mag_beam: bool,

    // ── Phobos AttachEffect gating ───────────────────────────────────
    // `WeaponTypeExt::HasRequiredAttachedEffects` gates a shot on the AE the
    // target (or, with `CheckOnFirer`, the firer) carries. The required lists
    // must all match; the disallowed lists refuse the shot on any match.
    // Counts pair with the type/group lists by position, the last value
    // covering the rest.
    pub attach_effect_required_types: Vec<String>,
    pub attach_effect_disallowed_types: Vec<String>,
    pub attach_effect_required_groups: Vec<String>,
    pub attach_effect_disallowed_groups: Vec<String>,
    pub attach_effect_required_min_counts: Vec<i32>,
    pub attach_effect_required_max_counts: Vec<i32>,
    pub attach_effect_disallowed_min_counts: Vec<i32>,
    pub attach_effect_disallowed_max_counts: Vec<i32>,
    pub attach_effect_check_on_firer: bool,
    pub attach_effect_ignore_from_same_source: bool,
    /// `AttachEffect.Required.Any` / `Disallowed.Any`: the native
    /// `requireAll = !Any` switch. Each list defaults to its constructor value
    /// (required `false`, disallowed `true`).
    pub attach_effect_required_any: bool,
    pub attach_effect_disallowed_any: bool,
    /// `AttachEffect.Required.Houses` / `Disallowed.Houses`: the house the
    /// matched instance's invoker must belong to.
    pub attach_effect_required_houses: AffectedHouse,
    pub attach_effect_disallowed_houses: AffectedHouse,
    /// `AttachEffect.SameSourceOnly`: only instances from the shot's exact
    /// invoker and source match.
    pub attach_effect_same_source_only: bool,
    /// Phobos `WeaponTypeExt::AttachEffects`: the attach/remove list a hit
    /// applies (`AttachEffect.AttachTypes`, `RemoveTypes`, `RemoveGroups`, the
    /// cumulative counts and `DurationOverrides`).
    pub attach_effect: crate::rules::attach_effect::AttachEffectAttachInfo,
    /// Phobos `ROF.RandomDelay` (`Ext/WeaponType/Body.cpp:134`,
    /// `Nullable<PartialVector2D<int>>`): this weapon's full-rearm jitter
    /// range; `None` inherits `[CombatDamage]`.
    pub rof_random_delay: Option<crate::rules::ini_value::PartialIntPair>,
    /// Phobos `WeaponTypeExt::CanTargetHouses` (`AffectedHouse::All` default),
    /// read for `Splits.UseWeaponTargeting`.
    pub(crate) phobos_can_target_houses: crate::rules::phobos_shields::AffectedHouse,
    /// Phobos `CanTarget.DriverKilled` (`Valueable<bool>`, default **yes**):
    /// when `no`, `SkipWeaponPicking` cannot be taken even though the
    /// shrapnel/Splits hooks test no driver-killed state themselves.
    pub(crate) phobos_can_target_driver_killed: bool,
    /// Phobos `CanTarget`, `CanTarget.MinHealth`/`MaxHealth` and
    /// `CanTargetVeterancy`, read for `Splits.UseWeaponTargeting`.
    pub(crate) phobos_weapon_targeting: crate::rules::phobos_airburst::PhobosWeaponTargeting,
    /// Phobos `WeaponTypeExt::Laser_IsSingleColor` (`IsSingleColor=`): a
    /// simulated child laser draws one color instead of the inner/outer pair.
    pub phobos_laser_is_single_color: bool,
    /// Phobos `WeaponTypeExt::LaserThickness` (`LaserThickness=`,
    /// constructor default 3): a simulated child laser's line count.
    pub phobos_laser_thickness: i32,
    /// Phobos `LaserPositionUpdate=`: update a live laser's firer or target
    /// endpoint every frame (`Misc/Hooks.LaserDraw.cpp`).
    pub phobos_laser_position_update: PhobosLaserPositionUpdate,
    /// Phobos `LaserPositionUpdate.StopOnFirerConvert=`: when set, a firer
    /// whose type changes stops being tracked; `None` inherits `[AudioVisual]`.
    pub phobos_laser_position_update_stop_on_firer_convert: Option<bool>,
    /// Phobos `WeaponTypeExt::Beam_IsHouseColor` (`Beam.IsHouseColor=`): a
    /// simulated child radiation beam takes the firing House's laser color.
    pub phobos_beam_is_house_color: bool,
    /// Phobos `TurretRecoil.Suppress=` (`Ext/WeaponType/Body.cpp:138`,
    /// `Valueable<bool>` default `false`): the shot skips the Techno recoil
    /// arm (`Ext/Techno/Hooks.Firing.cpp:820-833`, hook `0x6FF0DD`), so the
    /// firer's turret and barrel stay at rest. Only a Phobos game honors it.
    pub phobos_turret_recoil_suppress: bool,
    /// Phobos `DiskLaser.Radius=` (`Ext/WeaponType/Body.cpp:82`);
    /// `Valueable<double>`, constructor default 240.0): the radius of the
    /// rotating disk-laser ring (`Ext/WeaponType/Hooks.DiskLaserRadius.cpp`,
    /// hook `0x4A757B`).
    pub phobos_disk_laser_radius: f64,
    /// Phobos `Bolt.Disable1..3=` (`Ext/WeaponType/Body.cpp:93-97`,
    /// `Valueable<bool>` default `false`): each entry skips drawing that
    /// EBolt strand (`Ext/EBolt/Hooks.cpp:67-95`, hooks `0x4C24BE`, `0x4C25CB`
    /// and `0x4C26CF`).
    pub phobos_bolt_disable: [bool; 3],
    /// Phobos `Bolt.Arcs=` (`Ext/WeaponType/Body.cpp:100`,
    /// `Valueable<int>` default 8): the EBolt subdivision depth compared at
    /// `Ext/EBolt/Hooks.cpp:57-65` (hook `0x4C20BC`).
    pub phobos_bolt_arcs: i32,
    /// Phobos `Bolt.Duration=` (`Ext/WeaponType/Body.cpp:101`,
    /// `Valueable<int>` default 17): clamped to `1..=31` and turned into an
    /// EBolt lifetime of `1 << (duration - 1)` at bolt creation
    /// (`Ext/EBolt/Body.cpp:30`).
    pub phobos_bolt_duration: i32,
    /// Phobos `Bolt.FollowFLH=` (`Ext/WeaponType/Body.cpp:102`,
    /// `Nullable<bool>`): when set, overrides whether the bolt follows its
    /// firer's FLH; otherwise a Unit defaults to true and other units to
    /// false (`Ext/EBolt/Hooks.cpp:106-145`, hooks `0x4C2BD0`, `0x6FD5D6`).
    pub phobos_bolt_follow_flh: Option<bool>,
    /// Phobos `EBoltZAdjust=` (`Ext/WeaponType/Body.cpp:131`,
    /// `Nullable<int>`): overrides `[AudioVisual] EBoltZAdjust` for this
    /// weapon's bolts (`Ext/EBolt/Hooks.cpp:208-218`, hook `0x6FD4ED`).
    pub phobos_ebolt_z_adjust: Option<i32>,
    /// Phobos `EBoltZAdjust.ClampInitialDepthForBuilding=`
    /// (`Ext/WeaponType/Body.cpp:132`, `Nullable<bool>`): overrides the global
    /// clamp of a building's positive initial EBolt depth (`Ext/EBolt/Hooks.cpp:189-205`,
    /// hook `0x6FD4E4`).
    pub phobos_ebolt_z_adjust_clamp_initial_depth_for_building: Option<bool>,
    /// Phobos `WeaponTypeExt::AmbientDamage_Warhead` (`AmbientDamage.Warhead=`,
    /// `Nullable<WarheadTypeClass*>`, default unset): the warhead ambient
    /// damage uses instead of `Warhead=` (`Ext/Techno/Hooks.WeaponEffects.cpp`,
    /// hooks `0x70CBDA` and `0x75F39D`).
    pub phobos_ambient_damage_warhead: Option<String>,
    /// Phobos `WeaponTypeExt::AmbientDamage_IgnoreTarget`
    /// (`AmbientDamage.IgnoreTarget=`, `Nullable<bool>`): `Some(true)` keeps
    /// the ambient damage off the weapon's main target; `None` inherits
    /// `[General] AmbientDamage.IgnoreTarget`.
    pub phobos_ambient_damage_ignore_target: Option<bool>,
    /// Phobos `FireOnce.ResetSequence=` (`Ext/WeaponType/Body.cpp:137`,
    /// `Valueable<bool>` default `true`): a `FireOnce=` shot by an infantryman
    /// with a team clears its target without `Do_Action` resetting the firing
    /// sequence (`Ext/Infantry/Body.h` `SkipTargetChangeResetSequence`,
    /// hook `0x6FF905` -> `0x51B20E`). Only a Phobos game honors it.
    pub phobos_fire_once_reset_sequence: bool,
    /// Phobos `ChargeTurret.Delays=` (`Ext/WeaponType/Body.cpp:135`,
    /// `ValueableVector<int>` default empty): per-burst-slot intervals in
    /// frames replacing the `IsChargeTurret=` rearm timer; a zero or negative
    /// entry leaves the rearm interval in place. Only a Phobos game honors it.
    pub phobos_charge_turret_delays: Vec<i32>,
    /// Phobos `KickOutPassengers=` (`Ext/WeaponType/Body.cpp:193`,
    /// `Nullable<bool>`): whether an aircraft firing this weapon drops a
    /// passenger first; `None` inherits
    /// `[General] AircraftWeapon.KickOutPassengers`.
    pub phobos_kick_out_passengers: Option<bool>,
    /// Phobos `LaserZAdjust=` (`Ext/WeaponType/Body.cpp:130`,
    /// `Nullable<int>`): leptons added to this weapon's laser ZAdjust;
    /// `None` inherits `[AudioVisual] LaserZAdjust`.
    pub phobos_laser_z_adjust: Option<i32>,
    /// Phobos `Anim.Update=` (`Ext/WeaponType/Body.cpp:218`,
    /// `Nullable<bool>`): whether this weapon's firing anim follows the
    /// firer every frame; `None` inherits `[AudioVisual] FiringAnim.Update`.
    pub phobos_anim_update: Option<bool>,
    /// Phobos `DelayedFire.*` (`Ext/WeaponType/Body.cpp:189-202`): `Some` when
    /// any `DelayedFire.*` key differs from its default. Only a Phobos game
    /// honors it.
    pub phobos_delayed_fire: Option<Box<PhobosDelayedFireConfig>>,
    /// Kratos `NoMoneyNoTalk` (`WeaponTypeExt::TypeData`): the shot needs this
    /// much available money (`can_fire` in `sim::combat::fire_error`); a
    /// negative value refuses while the house holds more than its magnitude.
    pub no_money_no_talk: i32,
    /// Kratos `DontNeedMoney`: this weapon ignores `NoMoneyNoTalk`.
    pub dont_need_money: bool,
}

impl WeaponType {
    /// The weapon's warhead and projectile as its RuleSet resolved them;
    /// reads go through `RuleSet::weapon_warhead`/`weapon_projectile`, which
    /// check the resolving set.
    #[inline]
    pub fn parts(&self) -> crate::rules::ruleset::WeaponParts {
        self.parts
    }

    /// Store the warhead and projectile resolved against the current set.
    pub(crate) fn project_parts(&mut self, parts: crate::rules::ruleset::WeaponParts) {
        self.parts = parts;
    }

    /// `FireAt`'s zeroing test (`0x006FE306..0x006FE32A`): an `IsSonic=` or
    /// `UseFireParticles=` weapon's shot carries no damage, its wave or
    /// particles hurt instead. Ares TechnoClass_Fire_AllowDamage (1004A370,
    /// hook 0x6FE31C) lets `ApplyDamage=` decide, defaulting to that test;
    /// a stock-way read leaves it unset.
    pub fn fire_damage_zeroed(&self) -> bool {
        let stock = self.is_sonic || self.use_fire_particles;
        !self.ares_apply_damage.unwrap_or(!stock)
    }

    /// `WeaponTypeExt::HasRequiredAttachedEffects` reads no list: every shot
    /// passes without asking the target.
    pub fn has_attach_effect_gates(&self) -> bool {
        !self.attach_effect_required_types.is_empty()
            || !self.attach_effect_disallowed_types.is_empty()
            || !self.attach_effect_required_groups.is_empty()
            || !self.attach_effect_disallowed_groups.is_empty()
    }

    /// Phobos `CanTargetHouses=`, default `AffectedHouse::All`.
    pub const fn can_target_houses(&self) -> crate::rules::phobos_shields::AffectedHouse {
        self.phobos_can_target_houses
    }

    /// Phobos `CanTarget`, health range and `CanTargetVeterancy`, defaults
    /// `All`/`0.0`/`1.0`/`All`.
    pub const fn weapon_targeting(&self) -> crate::rules::phobos_airburst::PhobosWeaponTargeting {
        self.phobos_weapon_targeting
    }

    /// Phobos `LaserZAdjust=`, `[AudioVisual] LaserZAdjust` as its default;
    /// zero unless Phobos plays.
    pub fn laser_z_adjust(&self, phobos: bool, global: i32) -> i32 {
        if phobos {
            self.phobos_laser_z_adjust.unwrap_or(global)
        } else {
            0
        }
    }

    /// Phobos `Anim.Update=`, `[AudioVisual] FiringAnim.Update` as its
    /// default; off unless Phobos plays.
    pub fn anim_update(&self, phobos: bool, global: bool) -> bool {
        if phobos {
            self.phobos_anim_update.unwrap_or(global)
        } else {
            false
        }
    }

    /// Phobos `DelayedFire.*` configuration when `phobos` is active and the
    /// weapon configures at least one non-default `DelayedFire.*` key.
    pub fn delayed_fire(&self, phobos: bool) -> Option<&PhobosDelayedFireConfig> {
        phobos
            .then_some(self.phobos_delayed_fire.as_deref())
            .flatten()
    }

    /// Phobos `WeaponTypeExt::SkipWeaponPicking`
    /// (`Ext/WeaponType/Body.cpp:224-237`): `CanTarget`, `CanTargetHouses`,
    /// the health range, `CanTargetVeterancy`, the AttachEffect lists and
    /// `CanTarget.DriverKilled` all hold their defaults, so
    /// `Splits.UseWeaponTargeting` and `Shrapnel.UseWeaponTargeting` can skip
    /// the per-Techno picking pass and only keep `LegalTarget`/`Verses`.
    pub fn skip_weapon_picking(&self) -> bool {
        let targeting = self.weapon_targeting();
        targeting.can_target.bits() == crate::rules::phobos_crit::AffectedTarget::ALL.bits()
            && self.can_target_houses().bits()
                == crate::rules::phobos_shields::AffectedHouse::ALL.bits()
            && targeting.min_health <= 0.0
            && targeting.max_health >= 1.0
            && targeting.veterancy == crate::rules::phobos_airburst::AffectedVeterancy::ALL
            && !self.has_attach_effect_gates()
            && self.phobos_can_target_driver_killed
    }

    /// Phobos `CanTarget.DriverKilled=`, constructor default **yes**.
    pub const fn can_target_driver_killed(&self) -> bool {
        self.phobos_can_target_driver_killed
    }

    /// Phobos `LaserPositionUpdate=`; the switch gates the extension read.
    pub fn laser_position_update(&self, phobos: bool) -> PhobosLaserPositionUpdate {
        if phobos {
            self.phobos_laser_position_update
        } else {
            PhobosLaserPositionUpdate::None
        }
    }

    /// Phobos `LaserPositionUpdate.StopOnFirerConvert=`, falling back to the
    /// `[AudioVisual]` global.
    pub fn laser_position_update_stop_on_firer_convert(&self, global: bool) -> bool {
        self.phobos_laser_position_update_stop_on_firer_convert
            .unwrap_or(global)
    }

    /// Phobos `TurretRecoil.Suppress=`: the shot leaves the firer's recoil
    /// state clear. Only a Phobos game reads it.
    pub const fn turret_recoil_suppressed(&self, phobos: bool) -> bool {
        phobos && self.phobos_turret_recoil_suppress
    }

    /// Phobos `DiskLaser.Radius=` (`Ext/WeaponType/Body.cpp:82`); the stock
    /// ring radius 240.0 when the switch is off.
    pub fn disk_laser_radius(&self, phobos: bool) -> f64 {
        if phobos {
            self.phobos_disk_laser_radius
        } else {
            240.0
        }
    }

    /// Phobos `AmbientDamage_Warhead.Get(weapon.Warhead)`, read by the
    /// railgun hook `0x70CBDA` and the wave hook `0x75F39D`. Its
    /// `Nullable<WarheadTypeClass*>::Read` uses `Find` (not `FindOrAllocate`),
    /// so a name that is no parsed `[Warheads]` entry fails the read and keeps
    /// the nullable unset: the weapon falls back to its own `Warhead=`.
    pub fn ambient_damage_warhead<'a>(
        &'a self,
        rules: &'a crate::rules::ruleset::RuleSet,
    ) -> Option<&'a str> {
        if rules.phobos()
            && let Some(name) = self.phobos_ambient_damage_warhead.as_deref()
            && rules.warhead(name).is_some()
        {
            return Some(name);
        }
        self.warhead.as_deref()
    }

    /// Phobos `AmbientDamage_IgnoreTarget.Get([General] default)`: keeps the
    /// weapon's own target out of the ambient damage. Off without Phobos.
    pub const fn ambient_damage_ignore_target(&self, phobos: bool, global: bool) -> bool {
        phobos
            && match self.phobos_ambient_damage_ignore_target {
                Some(value) => value,
                None => global,
            }
    }

    /// Phobos `FireOnce.ResetSequence=`: default `true`; only a Phobos game
    /// honors `no`.
    pub const fn fire_once_reset_sequence(&self, phobos: bool) -> bool {
        !phobos || self.phobos_fire_once_reset_sequence
    }

    /// Phobos `ChargeTurret.Delays=`: empty unless Phobos is on.
    pub fn charge_turret_delays(&self, phobos: bool) -> &[i32] {
        if phobos {
            &self.phobos_charge_turret_delays
        } else {
            &[]
        }
    }

    /// Phobos `KickOutPassengers=`: unset inherits `global`
    /// (`[General] AircraftWeapon.KickOutPassengers`), and a stock game keeps
    /// the original drop.
    pub fn kick_out_passengers(&self, phobos: bool, global: bool) -> bool {
        if phobos {
            self.phobos_kick_out_passengers.unwrap_or(global)
        } else {
            true
        }
    }

    pub fn ammo_cost(&self) -> i32 {
        self.ares_ammo_cost
    }

    /// `Report.Count` (`WeaponTypeClass+0xCC`).
    pub fn report_count(&self) -> i32 {
        self.report.len() as i32
    }

    /// `Report.Items[index]`.
    pub fn report_item(&self, index: usize) -> Option<&str> {
        self.report.get(index).map(String::as_str)
    }

    /// Parse a WeaponType from a rules.ini section.
    ///
    /// Damage, Speed, Range, Projectile and Warhead keep the constructor's
    /// zero and null (`0x00771C70`): the ordered Rules processor owns those
    /// reads (Damage `0x007722E3`, Speed `0x007722FD`, Range `0x00772336`,
    /// Warhead `0x0077295F`, Projectile `0x00772998`) and the speed postpass
    /// (`0x007729F0`), and `RuleSet` builds each weapon with its retained
    /// values.
    pub fn from_ini_section(id: &str, section: &IniSection) -> Self {
        // Phobos `WeaponTypeExt::RadType` read; absent (and every game with
        // the switch off) binds the default radiation type, while the read
        // itself registers the key with the Phobos switch.
        let rad_type = phobos_read(|| section.read_name("RadType", 0x80).map(str::to_owned));
        // `WeaponTypeExt::LoadFromINIFile`'s AttachEffect gates. A missing key
        // keeps the constructor's empty list / false. Every key here belongs to
        // Phobos AttachEffect, so a weapon carrying one turns the switch on.
        let _phobos = crate::rules::ares_switch::phobos_reads();
        let (
            attach_effect_required_types,
            attach_effect_disallowed_types,
            attach_effect_required_groups,
            attach_effect_disallowed_groups,
        ) = (
            name_list(section, "AttachEffect.RequiredTypes"),
            name_list(section, "AttachEffect.DisallowedTypes"),
            name_list(section, "AttachEffect.RequiredGroups"),
            name_list(section, "AttachEffect.DisallowedGroups"),
        );
        let (
            attach_effect_required_min_counts,
            attach_effect_required_max_counts,
            attach_effect_disallowed_min_counts,
            attach_effect_disallowed_max_counts,
        ) = (
            section
                .read_int_list("AttachEffect.RequiredMinCounts")
                .unwrap_or_default(),
            section
                .read_int_list("AttachEffect.RequiredMaxCounts")
                .unwrap_or_default(),
            section
                .read_int_list("AttachEffect.DisallowedMinCounts")
                .unwrap_or_default(),
            section
                .read_int_list("AttachEffect.DisallowedMaxCounts")
                .unwrap_or_default(),
        );
        let attach_effect_check_on_firer = section.read_bool("AttachEffect.CheckOnFirer", false);
        let attach_effect_ignore_from_same_source =
            section.read_bool("AttachEffect.IgnoreFromSameSource", false);
        let (
            attach_effect_required_any,
            attach_effect_disallowed_any,
            attach_effect_required_houses,
            attach_effect_disallowed_houses,
            attach_effect_same_source_only,
        ) = (
            section.read_bool("AttachEffect.Required.Any", false),
            section.read_bool("AttachEffect.Disallowed.Any", true),
            section.read_string_with(
                "AttachEffect.Required.Houses",
                0x100,
                AffectedHouse::ALL,
                |current, raw| AffectedHouse::parse(raw).unwrap_or(current),
            ),
            section.read_string_with(
                "AttachEffect.Disallowed.Houses",
                0x100,
                AffectedHouse::ALL,
                |current, raw| AffectedHouse::parse(raw).unwrap_or(current),
            ),
            section.read_bool("AttachEffect.SameSourceOnly", false),
        );
        let attach_effect =
            crate::rules::attach_effect::AttachEffectAttachInfo::from_section(section);
        drop(_phobos);
        Self {
            id: id.to_string(),
            damage: 0,
            // `WeaponTypeClass::Constructor` 0x00771C70 zeroes +0xB4 at
            // 0x00771CB6.
            range_leptons: 0,
            rof: section.read_int("ROF", 0),
            speed: 0,
            projectile: None,
            warhead: None,
            parts: Default::default(),
            report: sound_list(section, "Report"),
            down_report: Vec::new(),
            burst: section.read_int("Burst", 1),
            // `ammo_cost` and `fire_damage_zeroed` run in every build, so
            // these two Ares reads happen only the Ares way.
            ares_ammo_cost: if crate::rules::ares_switch::ares_way() {
                section.read_ares_int("Ammo", 1)
            } else {
                1
            },
            ares_visuals: crate::rules::ares_weapon::AresWeaponVisuals::read(
                section,
                crate::rules::ares_switch::ares_read(|| section.read_bool("IsMagBeam", false)),
            ),
            ares_ivan_bomb: crate::rules::ares_weapon::AresIvanBomb::read(section),
            ares_apply_damage: if crate::rules::ares_switch::ares_way() {
                section.read_ares_nullable_bool("ApplyDamage", None)
            } else {
                None
            },
            ares_abductor: crate::rules::ares_weapon::AresAbductor::read(section),
            ares_cursors: Default::default(),
            ares_projectile_range: section.read_ares_leptons("ProjectileRange", 100000),
            // Constructor 1 (`0x00771DBB`); ReadINI passes it as the default
            // (`0x00772182..0x00772196`).
            reveal_on_fire: section.read_bool("RevealOnFire", true),
            // Constructor771DC2/771DC8/771DCE zero +138/+139/+13A;
            // ReadINI7721A3..7721E4 passes the retained bytes to the native
            // boolean reader5295F0.
            terrain_fire: section.read_bool("TerrainFire", false),
            disguise_fire_only: section.read_bool("DisguiseFireOnly", false),
            sabotage_cursor: section.read_bool("SabotageCursor", false),
            mig_attack_cursor: section.read_bool("MigAttackCursor", false),

            // Int fields
            ambient_damage: section.read_int("AmbientDamage", 0),
            // Constructor 0 (`0x00771DDA`); ReadINI passes it as the default
            // (`0x0077226C..0x00772280`).
            disguise_fake_blink_time: section.read_int("DisguiseFakeBlinkTime", 0),
            // +0xB8 is zeroed alongside +0xB4 at 0x00771CBF.
            minimum_range_leptons: section.read_range("MinimumRange", 0),
            // ReadINI stores only AL; SpawnLaser6FD21D sign-extends the
            // retained byte. ReadInt uses its default only for absent keys,
            // so narrowing after the projected pass history is equivalent.
            laser_duration: i32::from(section.read_int("LaserDuration", 10) as i8),
            rad_level: section.read_int("RadLevel", 0),
            rad_type,
            phobos_can_target_houses: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_shields::read_affected_house(
                    section,
                    "CanTargetHouses",
                    crate::rules::phobos_shields::AffectedHouse::ALL,
                )
            }),
            phobos_can_target_driver_killed: crate::rules::phobos_switch::phobos_read(|| {
                section.read_ares_bool("CanTarget.DriverKilled", true)
            }),
            phobos_weapon_targeting: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_airburst::read_weapon_targeting(section)
            }),
            // Phobos `Valueable<T>` reads through the shared Ares parser: a
            // failed conversion keeps the constructor's value.
            phobos_laser_is_single_color: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_bool("IsSingleColor", false)
                })
            }),
            phobos_laser_thickness: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_int("LaserThickness", 3)
                })
            }),
            phobos_laser_position_update: crate::rules::phobos_switch::phobos_read(|| {
                section.read_string_with(
                    "LaserPositionUpdate",
                    32,
                    PhobosLaserPositionUpdate::None,
                    |current, raw| PhobosLaserPositionUpdate::parse(raw).unwrap_or(current),
                )
            }),
            phobos_laser_position_update_stop_on_firer_convert:
                crate::rules::phobos_switch::phobos_read(|| {
                    section
                        .read_phobos_nullable_bool("LaserPositionUpdate.StopOnFirerConvert", None)
                }),
            phobos_beam_is_house_color: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::ares_switch::not_ares_read(|| {
                    section.read_ares_bool("Beam.IsHouseColor", false)
                })
            }),
            phobos_turret_recoil_suppress: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("TurretRecoil.Suppress", false)
            }),
            phobos_disk_laser_radius: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("DiskLaser.Radius", 240.0)
            }),
            phobos_bolt_disable: crate::rules::phobos_switch::phobos_read(|| {
                [
                    section.read_bool("Bolt.Disable1", false),
                    section.read_bool("Bolt.Disable2", false),
                    section.read_bool("Bolt.Disable3", false),
                ]
            }),
            phobos_bolt_arcs: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_int("Bolt.Arcs", 8)
            }),
            phobos_bolt_duration: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_int("Bolt.Duration", 17)
            }),
            phobos_bolt_follow_flh: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Bolt.FollowFLH", None)
            }),
            phobos_ebolt_z_adjust: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("EBoltZAdjust", None)
            }),
            phobos_ebolt_z_adjust_clamp_initial_depth_for_building:
                crate::rules::phobos_switch::phobos_read(|| {
                    section.read_phobos_nullable_bool(
                        "EBoltZAdjust.ClampInitialDepthForBuilding",
                        None,
                    )
                }),
            phobos_ambient_damage_warhead: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_with("AmbientDamage.Warhead", None, |raw| {
                    Some(raw.to_owned())
                })
            }),
            phobos_ambient_damage_ignore_target: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("AmbientDamage.IgnoreTarget", None)
            }),
            phobos_fire_once_reset_sequence: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_bool("FireOnce.ResetSequence", true)
            }),
            phobos_charge_turret_delays: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_phobos_int_list("ChargeTurret.Delays")
                    .unwrap_or_default()
            }),
            phobos_kick_out_passengers: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("KickOutPassengers", None)
            }),
            phobos_laser_z_adjust: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("LaserZAdjust", None)
            }),
            phobos_anim_update: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Anim.Update", None)
            }),

            // The constructor's nulls and empty list (`0x00771C70`); the
            // ordered Process owner reads the Animation references.
            assault_anim: None,
            occupant_anim: None,
            open_topped_anim: None,
            attached_particle_system: None,
            anim: Vec::new(),

            // Color fields: ReadColorRGB over the constructor's zero
            // (`0x00771D30`-`0x00771D60`), at `0x00772770`, `0x00772796` and
            // `0x007727BC`.
            laser_inner_color: section.read_color_rgb("LaserInnerColor", [0; 3], None),
            laser_outer_color: section.read_color_rgb("LaserOuterColor", [0; 3], None),
            laser_outer_spread: section.read_color_rgb("LaserOuterSpread", [0; 3], None),

            // Bool fields
            use_fire_particles: section.read_bool("UseFireParticles", false),
            use_spark_particles: section.read_bool("UseSparkParticles", false),
            omni_fire: section.read_bool("OmniFire", false),
            omni_fire_turn_to_target: phobos_read(|| {
                section.read_phobos_nullable_bool("OmniFire.TurnToTarget", None)
            }),
            distributed_weapon_fire: section.read_bool("DistributedWeaponFire", false),
            is_railgun: section.read_bool("IsRailgun", false),
            lobber: section.read_bool("Lobber", false),
            bright: section.read_bool("Bright", false),
            is_sonic: section.read_bool("IsSonic", false),
            spawner: section.read_bool("Spawner", false),
            limbo_launch: section.read_bool("LimboLaunch", false),
            // WeaponTypeClass constructor / ReadINI consumed by
            // TechnoClass::GetFireError @ 0x006FC0B0: omitted
            // DecloakToFire= is YES. Stock CruiseLauncher relies on the
            // constructor default; BoomerTorpedo explicitly opts out.
            decloak_to_fire: section.read_bool("DecloakToFire", true),
            cell_rangefinding: section.read_bool("CellRangefinding", false),
            fire_once: section.read_bool("FireOnce", false),
            never_use: section.read_bool("NeverUse", false),
            infinite_mind_control: section.read_bool("InfiniteMindControl", false),
            fire_while_moving: section.read_bool("FireWhileMoving", true),
            drain_weapon: section.read_bool("DrainWeapon", false),
            fire_in_transport: section.read_bool("FireInTransport", true),
            suicide: section.read_bool("Suicide", false),
            turbo_boost: section.read_bool("TurboBoost", false),
            supress: section.read_bool("Supress", false),
            camera: section.read_bool("Camera", false),
            charges: section.read_bool("Charges", false),
            is_laser: section.read_bool("IsLaser", false),
            disk_laser: section.read_bool("DiskLaser", false),
            is_line: section.read_bool("IsLine", false),
            is_big_laser: section.read_bool("IsBigLaser", false),
            is_house_color: section.read_bool("IsHouseColor", false),
            ion_sensitive: section.read_bool("IonSensitive", false),
            area_fire: section.read_bool("AreaFire", false),
            is_electric_bolt: section.read_bool("IsElectricBolt", false),
            draw_bolt_as_laser: section.read_bool("DrawBoltAsLaser", false),
            is_alternate_color: section.read_bool("IsAlternateColor", false),
            is_rad_beam: section.read_bool("IsRadBeam", false),
            is_rad_eruption: section.read_bool("IsRadEruption", false),
            is_mag_beam: section.read_bool("IsMagBeam", false),

            attach_effect_required_types,
            attach_effect_disallowed_types,
            attach_effect_required_groups,
            attach_effect_disallowed_groups,
            attach_effect_required_min_counts,
            attach_effect_required_max_counts,
            attach_effect_disallowed_min_counts,
            attach_effect_disallowed_max_counts,
            attach_effect_check_on_firer,
            attach_effect_ignore_from_same_source,
            attach_effect_required_any,
            attach_effect_disallowed_any,
            attach_effect_required_houses,
            attach_effect_disallowed_houses,
            attach_effect_same_source_only,
            attach_effect,
            rof_random_delay: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_partial_int_pair("ROF.RandomDelay", None)
            }),
            phobos_delayed_fire: crate::rules::phobos_switch::phobos_read(|| {
                let config = PhobosDelayedFireConfig {
                    duration: section
                        .read_phobos_nullable_partial_int_pair("DelayedFire.Duration", None),
                    only_on_initial_burst: section
                        .read_phobos_bool("DelayedFire.OnlyOnInitialBurst", false),
                    skip_in_transport: section
                        .read_phobos_bool("DelayedFire.SkipInTransport", false),
                    animation: section.read_phobos_nullable_with(
                        "DelayedFire.Animation",
                        None,
                        |raw| Some(raw.to_owned()),
                    ),
                    open_topped_animation: section.read_phobos_nullable_with(
                        "DelayedFire.OpenToppedAnimation",
                        None,
                        |raw| Some(raw.to_owned()),
                    ),
                    anim_is_attached: section.read_phobos_bool("DelayedFire.AnimIsAttached", false),
                    center_anim_on_firer: section
                        .read_phobos_bool("DelayedFire.CenterAnimOnFirer", false),
                    remove_anim_on_no_delay: section
                        .read_phobos_bool("DelayedFire.RemoveAnimOnNoDelay", false),
                    pause_firing_sequence: section
                        .read_phobos_bool("DelayedFire.PauseFiringSequence", false),
                    anim_offset: section.read_phobos_nullable_coord3("DelayedFire.AnimOffset", None),
                    anim_on_turret: section.read_phobos_bool("DelayedFire.AnimOnTurret", true),
                };
                (config != PhobosDelayedFireConfig::default()).then(|| Box::new(config))
            }),
            no_money_no_talk: crate::rules::kratos_switch::kratos_read(|| {
                section.read_int("NoMoneyNoTalk", 0)
            }),
            dont_need_money: crate::rules::kratos_switch::kratos_read(|| {
                section.read_bool("DontNeedMoney", false)
            }),
        }
    }
}

/// A Phobos name list: `ReadString(2048)`, `strtok(",")`, tokens kept as the
/// factory would resolve them. Absent keys leave the constructor's empty list.
fn name_list(section: &IniSection, key: &str) -> Vec<String> {
    section
        .read_list(key, 0x800)
        .map(|tokens| tokens.into_iter().map(str::to_string).collect())
        .unwrap_or_default()
}

/// `Report=` through ReadSoundList (`0x00772394`); production binding resolves
/// both report lists through the fixed SOUNDMD registry.
fn sound_list(section: &IniSection, key: &str) -> Vec<String> {
    section
        .read_sound_list(key)
        .unwrap_or_default()
        .into_iter()
        .map(str::to_string)
        .collect()
}
