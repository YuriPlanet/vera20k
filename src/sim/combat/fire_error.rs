//! `TechnoClass::GetFireError` (vt+0x3C0, `0x006FC0B0`) and its class
//! overrides: the one answer to "may this object fire this weapon at this
//! target now, and if not, why". Callers act on the code; the function itself
//! draws no RNG. Its lazy map queries can stamp the retained shared Dummy.
//!
//! Native order: the class prefix (Unit `0x00740FD0`, Infantry `0x0051C8B0`,
//! Building `0x00447F10`), then the base's tests, then the class suffix
//! (Unit, Infantry, Building, Aircraft `0x0041A9E0`) on a base 0. A nonzero
//! base code returns unchanged. vt+0x3BC (`0x006FC090`) is this call with
//! `check_range` false in every class.
//!
//! [`FireFacts`] holds the plain fields the tests read. [`FireQuery`] answers
//! the questions whose bodies belong to other owners (weapon lookup, range,
//! flying, cells, sensors, alliances, locomotors, facings). It is asked lazily,
//! where native asks it, so a query that native never reaches never runs.
//!
//! Evidence: `tools/spatial_oracle/fire_error.py` runs the original bodies
//! (1191 rows over the four classes, codes and the ordered query log);
//! `tests::original_fire_error_rows` replays every row here.
//!
//! The Magnetron hold (T4/T11/T28..T31/T42), the Robot Control Center latch
//! (T6), the Chronosphere warp latch (T15) and open-topped passengers
//! (T32/T33) read live state (`fire_error_world.rs`).
//!
//! RESIDUAL rows: each is ported and fires on its field, but VERA has no
//! producer for that field yet, so it holds the constructor value:
//! - T20: EMP. Only the Ares EMP chain writes it; without Ares it holds 0.
//! - Dormant in retail: T44 (FiringSyncFrame),
//!   U3 (DirectRocker), U4 (DeployToFire), U7 (MobileFire=no), I3 (Pushy),
//!   B3 (`EMPulseCannon=`, read live; no retail building sets it).
//!
//! U1 and T20's Unit arm read the live death counter (`+0x6D8`), which only
//! an art `DeathFrames=` type starts; no retail type sets it.
//! - B7: Building HasTurret (`0x004527D0`), read through the installed-type owner.
//! - A1: a paradrop plane's payload (`+0x6C9`, `paradrop_payload`).
//!
//! U6 asks the target's vt+0x80 through [`super::combat_state::vehicle_like`]. A Building's
//! answer is a fact the production query supplies: it undeploys into a unit
//! and stands on one cell (`0x00457620` -> `0x00465D40`).
//! No retail building qualifies (the Construction Yards are 4x4).
//!
//! T19 (ObjectClass `+0x8D`, `GameEntity::is_falling_down`) fires during a
//! paradrop's descent, its one VERA producer; no other fall is represented.

use crate::map::entities::EntityCategory;
use crate::rules::airstrike_targets::AirstrikeKind;
use crate::sim::combat::Health;

/// The codes, as every producer returns them (`MOV EAX, imm32`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(i32)]
pub enum FireError {
    Ok = 0,
    Ammo = 1,
    Facing = 2,
    Rearm = 3,
    Rotating = 4,
    Illegal = 5,
    Cant = 6,
    Moving = 7,
    Range = 8,
    Cloaked = 9,
    Busy = 10,
    MustDeploy = 11,
}

/// The firer's class: which override runs (vt+0x3C0 per vtable).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FirerClass {
    #[default]
    Unit,
    Infantry,
    Aircraft,
    Building,
}

impl FirerClass {
    /// `AbstractFlags & 4`.
    fn is_foot(self) -> bool {
        self != Self::Building
    }
}

/// The target's class as the tests see it: its WhatAmI and flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FireTargetKind {
    /// A NULL target.
    #[default]
    None,
    Unit,
    Infantry,
    Aircraft,
    Building,
    /// A CellClass target (WhatAmI `0xB`).
    Cell,
    /// A non-techno ObjectClass (a TerrainClass, WhatAmI `0x24`).
    Object,
}

impl FireTargetKind {
    /// `AbstractFlags & 1`.
    fn is_techno(self) -> bool {
        matches!(
            self,
            Self::Unit | Self::Infantry | Self::Aircraft | Self::Building
        )
    }

    /// `AbstractFlags & 4`.
    fn is_foot(self) -> bool {
        matches!(self, Self::Unit | Self::Infantry | Self::Aircraft)
    }

    /// `AbstractFlags & 2`.
    fn is_object(self) -> bool {
        self.is_techno() || self == Self::Object
    }

    /// A Techno target's class.
    fn techno_class(self) -> Option<EntityCategory> {
        match self {
            Self::Unit => Some(EntityCategory::Unit),
            Self::Infantry => Some(EntityCategory::Infantry),
            Self::Aircraft => Some(EntityCategory::Aircraft),
            Self::Building => Some(EntityCategory::Structure),
            Self::None | Self::Cell | Self::Object => None,
        }
    }
}

/// A pointer field compared with the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Link {
    #[default]
    None,
    Target,
    Other,
}

/// `Transporter` (`+0x11C`), the transport this object rides.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Transporter {
    #[default]
    None,
    /// The target itself (T9).
    Target,
    Plain,
    /// A transport being warped out (vt+0x1D4, T32).
    WarpedOut,
    /// A transport inside another transport (T33).
    Nested,
}

/// `RadioLinks[0]` of a tethered Unit (U5).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RadioLink {
    #[default]
    None,
    Building,
    Other,
}

/// A CellClass the tests read: LandType (`+0xEC`) and flags (`+0x140`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellFacts {
    pub land_type: i32,
    pub flags: u32,
}

/// Cell flag `0x100`: the cell holds a bridge.
const CELL_BRIDGE: u32 = 0x100;
/// LandType Water and Beach.
const LAND_WATER: i32 = 2;
const LAND_BEACH: i32 = 6;

/// The firer's own cell (vt+0x1BC): NULL, or the target itself (I8), or a
/// cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FirerCell {
    None,
    Target,
    Cell(CellFacts),
}

/// One WeaponTypeClass with its warhead and projectile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WeaponFacts {
    /// `+0xA4` Damage and `+0x98` AmbientDamage (`0x006F3970` sums them).
    pub damage: i32,
    pub ambient_damage: i32,
    /// `+0x9C`.
    pub burst: i32,
    /// `+0xB4`, leptons.
    pub range: i32,
    pub use_fire_particles: bool,  // +0x129
    pub use_spark_particles: bool, // +0x12A
    pub omni_fire: bool,           // +0x12B
    pub is_railgun: bool,          // +0x12D
    pub is_sonic: bool,            // +0x130
    pub spawner: bool,             // +0x131
    pub decloak_to_fire: bool,     // +0x133
    pub fire_while_moving: bool,   // +0x141
    pub drain_weapon: bool,        // +0x142
    pub fire_in_transport: bool,   // +0x143
    pub area_fire: bool,           // +0x150
    pub is_mag_beam: bool,         // +0x15C
    /// `+0xAC`. NULL faults natively at T36; VERA reads no flag from it.
    pub warhead: Option<WarheadFacts>,
    /// `+0xA0`. Never NULL natively (read unchecked at T38, T39, T41, U11 and
    /// U12).
    pub projectile: ProjectileFacts,
    /// Kratos `NoMoneyNoTalk`: money the firer's house needs for this weapon.
    pub no_money_no_talk: i32,
    /// Kratos `DontNeedMoney`: this weapon ignores [`Self::no_money_no_talk`].
    pub dont_need_money: bool,
}

/// A WarheadTypeClass, as the tests read it against this target.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WarheadFacts {
    pub mind_control: bool, // +0x155
    pub ivan_bomb: bool,    // +0x157
    pub parasite: bool,     // +0x159
    pub temporal: bool,     // +0x15A
    pub is_locomotor: bool, // +0x15B
    pub psychedelic: bool,  // +0x16D
    pub bomb_disarm: bool,  // +0x16E
    /// `+0x16C`. Phobos' `AirstrikeTargets` gate reads it with the target's
    /// `AllowAirstrike`.
    pub airstrike: bool,
    pub airstrike_targets: crate::rules::airstrike_targets::AirstrikeTargets,
    /// Rule-owned armor interaction refuses this target. Vanilla T54 uses
    /// `FCOMP` zero/unordered; Ares100542A0 uses its independent fire flag.
    pub armor_rejects_fire: bool,
}

/// A BulletTypeClass.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ProjectileFacts {
    pub aa: bool, // +0x2A4
    pub ag: bool, // +0x2A5
    pub rot: i32, // +0x2DC
    /// Kratos `AAOnly`: this projectile may only be fired at a target in the
    /// air (`src/Extension/BulletTypeExt.h`).
    pub aa_only: bool,
}

/// The firer's own fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirerFacts {
    /// `+0x2DC` SlaveOwner: an enslaved slave (T2).
    pub enslaved: bool,
    /// vt+0x1D4 (`+0x270`) and vt+0x1D8 (`+0x271`).
    pub warped_out: bool,
    pub warping_in: bool,
    /// `+0x1C8`, the deactivated latch (`sim::powered_unit`).
    pub robot_offline: bool,
    /// `+0x3CD`.
    pub sinking: bool,
    /// `+0x298`.
    pub berserk: bool,
    /// `+0x8D`.
    pub falling: bool,
    /// NPATCH (#2963): the crash latch is still held; a crashing aircraft
    /// must not fire on the way down. Native T19 tests only `falling`.
    pub crashing: bool,
    /// `+0x82`, `+0x11C`.
    pub in_open_transport: bool,
    /// `BuildingClass+0x702 UpgradeLevel > 0` (the installed upgrade count);
    /// Phobos `0x6F398E` resumes the native damage path for upgraded buildings.
    pub building_upgraded: bool,
    pub transporter: Transporter,
    /// Ares: the transport's type is `Gunner=` and `OpenTopped=`
    /// (TechnoClass_CanFire_OpenToppedGunnerTemporal 1005D200).
    pub transporter_gunner_open_topped: bool,
    /// Ares: the transport is not uncloaked (`+0x220`,
    /// TechnoClass_GetWeaponState 1005D2B0).
    pub transporter_cloaked: bool,
    /// `+0x8C`, `+0xA4` (Location.Z, leptons).
    pub on_bridge: bool,
    pub z: i32,
    /// Ares TechnoExt+50 DisableWeaponTimer in progress (StartTime set and
    /// time left), read by hook 0x6FC0D3.
    pub weapons_disabled: bool,
    /// A Wasm module `DisableWeapons` modifier holds
    /// (`ext_modules::modifiers`), read where Phobos' DisableWeapons hook
    /// 0x6FC0C5 answers.
    pub module_weapons_disabled: bool,
    /// Phobos `OpenTopped.CheckTransportDisableWeapons`: the firer is in an
    /// open-topped transport whose own weapons are disabled (AttachEffect
    /// `DisableWeapons`, a Wasm module or the Ares timer). The hook answers
    /// OutOfRange after T32/T33 and before T34.
    pub transporter_weapons_disabled: bool,
    /// Phobos `OpenTopped.AllowFiringIfDeactivated`: the transport is
    /// deactivated (`+0x1C8`) and its resolved option disallows firing.
    pub transporter_deactivated: bool,
    /// Phobos `OpenTopped.AllowFiringIfAttackedByLocomotor`: whether the
    /// transport currently holds an `IsAttackedByLocomotor` state (VERA's
    /// Magnetron lift latch).
    pub transporter_attacked_by_locomotor: bool,
    /// Resolved `OpenTopped.AllowFiringIfDeactivated` (default true).
    pub transporter_allow_firing_if_deactivated: bool,
    /// Resolved `OpenTopped.AllowFiringIfAttackedByLocomotor` (default true).
    pub transporter_allow_firing_if_attacked_by_locomotor: bool,
    /// Resolved `OpenTopped.DecloakToFire` (constructor default false).
    pub transporter_decloak_to_fire: bool,
    /// Resolved `OpenTopped.FireWhileMoving` on the transport type.
    pub transporter_fire_while_moving: bool,
    /// Resolved `OpenTransport.FireWhileMoving` on the passenger type.
    pub open_transport_fire_while_moving: bool,
    /// Resolved `OpenTopped.FireWhileMoving.BasedOnDestination`.
    pub transporter_fire_while_moving_based_on_destination: bool,
    /// The transport locomotor is really moving now (`Is_Really_Moving_Now`).
    pub transporter_really_moving: bool,
    /// The transport locomotor is moving now (`Is_Moving_Now`).
    pub transporter_moving_now: bool,
    /// The transport has a destination.
    pub transporter_has_destination: bool,
    /// The transport type has `BalloonHover=yes`.
    pub transporter_balloon_hover: bool,
    /// `+0x504` and, for a Unit, `+0x6D8` DeathFrameCounter (vt+0x37C).
    pub emp_remaining: i32,
    pub death_frame_counter: i32,
    /// Firestorm 2.0 Infantry `+0x370`: the web timer runs
    /// ([`GameEntity::is_webbed`](crate::sim::game_entity_state::GameEntity::is_webbed)).
    pub webbed: bool,
    /// Live continuous effects: `+0x304` fire, `+0x308` spark and `+0x314`
    /// railgun particle systems, `+0x324` the Wave.
    pub fire_particles_live: bool,
    pub spark_particles_live: bool,
    pub railgun_particles_live: bool,
    pub wave_live: bool,
    /// The ROF timer (`+0x2EC`/`+0x2F4`) has time left.
    pub rearming: bool,
    /// `+0x3B8` CurrentBurstIndex, `+0x2FC` Ammo, `+0x220` CloakState,
    /// `+0x138` CurrentWeaponNumber.
    pub burst_index: i32,
    pub ammo: i32,
    pub cloak_state: i32,
    pub current_weapon: i32,
    /// `+0x1D0` DrainingMe, `+0x1CC` DrainTarget, `+0x2AC` LocomotorTarget.
    pub draining_me: bool,
    pub drain_target: Link,
    pub locomotor_target: Link,
    /// `+0x274` TemporalImUsing and what it holds (`Temporal+0x28`).
    pub temporal: Option<Link>,
    /// Ares UnitClass_CanFire (1004BC80, hook 0x741206): a `TurretCount=`
    /// non-Gattling type whose SelectWeapon(NULL) weapon has a `Temporal=`
    /// warhead.
    pub temporal_gunner_weapon: bool,
    /// Owner `IsHumanPlayer` (`House+0x1EC`).
    pub owner_is_human: bool,
    /// Paralysed (vt+0x380: Foot `0x004DE770`, time left != 0).
    pub paralyzed: bool,
    /// SpawnManager (`+0x2D0`) counts: `0x006B7D30` spawns not
    /// regenerating, `0x006B7D80` missiles launched.
    pub spawns: Option<SpawnCounts>,
    /// The current facings (`FacingClass::Current`): PrimaryFacing `+0x388`
    /// and SecondaryFacing `+0x3A0`.
    pub primary_facing: u16,
    pub secondary_facing: u16,
    /// Foot: `+0x6AD` lifted by a Magnetron, `+0x5A4` NavCom set, `+0x578`
    /// speed fraction above 0.1 (I4).
    pub magnetron_lifted: bool,
    pub navcom: bool,
    pub moving_faster_than_tenth: bool,
    /// Unit: `+0x2A8` DirectRocker link, `+0x6E1`/`+0x6E2` deploying,
    /// `+0x418` tethered with `RadioLinks[0]`, `+0x68D` firing sequence,
    /// `+0x6AF` turret-rotation latch, `+0x6C0` firing frame.
    pub rocker_link: bool,
    pub deploying: bool,
    pub tethered: bool,
    pub radio_link: RadioLink,
    pub firing_sequence: bool,
    pub turret_rotation_latch: bool,
    pub firing_frame: i32,
    /// Infantry: `+0x6C4` SequenceAnim.
    pub sequence: i32,
    /// Aircraft: `+0x6C9` paradrop payload, `+0x118` first passenger.
    pub paradrop_payload: bool,
    pub has_passenger: bool,
    /// Building: vt+0x184 effective mission, `+0x714` delayed-fire counter,
    /// and the resolved HasTurret query (`0x004527D0`, host or installed type).
    pub effective_mission: i32,
    pub delayed_fire_counter: i32,
    pub building_has_turret: bool,
    /// Ares: a charging supporter of a `PrismForwarding.BreakSupport=yes`
    /// tower that can fire (`10016360`).
    pub prism_breaks_support: bool,
}

impl Default for FirerFacts {
    /// The constructor values.
    fn default() -> Self {
        Self {
            enslaved: false,
            warped_out: false,
            warping_in: false,
            robot_offline: false,
            sinking: false,
            berserk: false,
            falling: false,
            crashing: false,
            in_open_transport: false,
            building_upgraded: false,
            transporter: Transporter::None,
            transporter_gunner_open_topped: false,
            transporter_cloaked: false,
            on_bridge: false,
            z: 0,
            weapons_disabled: false,
            module_weapons_disabled: false,
            transporter_weapons_disabled: false,
            transporter_deactivated: false,
            transporter_attacked_by_locomotor: false,
            transporter_allow_firing_if_deactivated: true,
            transporter_allow_firing_if_attacked_by_locomotor: true,
            transporter_decloak_to_fire: false,
            transporter_fire_while_moving: true,
            open_transport_fire_while_moving: true,
            transporter_fire_while_moving_based_on_destination: false,
            transporter_really_moving: false,
            transporter_moving_now: false,
            transporter_has_destination: false,
            transporter_balloon_hover: false,
            emp_remaining: 0,
            death_frame_counter: -1,
            webbed: false,
            fire_particles_live: false,
            spark_particles_live: false,
            railgun_particles_live: false,
            wave_live: false,
            rearming: false,
            burst_index: 0,
            ammo: -1,
            cloak_state: 0,
            current_weapon: 0,
            draining_me: false,
            drain_target: Link::None,
            locomotor_target: Link::None,
            temporal: None,
            temporal_gunner_weapon: false,
            owner_is_human: false,
            paralyzed: false,
            spawns: None,
            primary_facing: 0,
            secondary_facing: 0,
            magnetron_lifted: false,
            navcom: false,
            moving_faster_than_tenth: false,
            rocker_link: false,
            deploying: false,
            tethered: false,
            radio_link: RadioLink::None,
            firing_sequence: false,
            turret_rotation_latch: false,
            firing_frame: -1,
            sequence: 0,
            paradrop_payload: false,
            has_passenger: false,
            effective_mission: 0,
            delayed_fire_counter: 0,
            building_has_turret: false,
            prism_breaks_support: false,
        }
    }
}

/// SpawnManager counts (`0x006B7D30`, `0x006B7D80`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SpawnCounts {
    pub not_regenerating: i32,
    pub launched_missiles: i32,
}

/// The firer's TechnoTypeClass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FirerTypeFacts {
    pub natural: bool,        // +0x693
    pub pushy: bool,          // +0x692
    pub naval_targeting: i32, // +0x600
    pub land_targeting: i32,  // +0x604
    pub mobile_fire: bool,    // +0x6AE
    pub turret_count: i32,    // +0x808
    pub turret: bool,         // +0xCA1
    pub is_gattling: bool,    // +0xCD5
    pub hunter_seeker: bool,  // +0xD27
    pub balloon_hover: bool,  // +0xD6A
    pub jumpjet: bool,        // +0xD94
    pub organic: bool,        // +0xD97
    pub deploy_to_fire: bool, // UnitType +0xE12
    /// UnitType `+0xE18`/`+0xE19`.
    pub small_visceroid: bool,
    pub large_visceroid: bool,
    /// UnitType `+0xE3C` Facings and `+0xE40` FiringSyncFrame0/1 (T44).
    pub facings: i32,
    pub firing_sync_frame: [i32; 2],
    pub jumpjet_turn: bool, // InfantryType +0xECB
    /// Phobos `NoTurret.TrackTarget=` as the effective VehicleType override of
    /// `[General]`. The hook at `0x007410BB` asks it only for a turretless Unit.
    pub no_turret_track_target: bool,
    /// Phobos `FootExt::CannotMove`: a `Speed=0` Vehicle is stationary. The
    /// range answer at `0x0074132B` becomes ILLEGAL for it.
    pub fixed_vehicle: bool,
    /// BuildingType.
    pub can_be_occupied: bool, // +0x157B
    pub can_occupy_fire: bool,      // +0x157C
    pub emp_pulse_cannon: bool,     // +0x16C3
    pub turret_anim_is_voxel: bool, // +0x16C5
    /// Phobos MultiWeapon type state (`MultiWeapon`, `Gunner`, `WeaponCount`).
    pub multi_weapon: bool,
    pub gunner: bool,
    pub weapon_count: i32,
}

impl Default for FirerTypeFacts {
    /// The constructor values.
    fn default() -> Self {
        Self {
            natural: false,
            pushy: false,
            naval_targeting: 0,
            land_targeting: 0,
            mobile_fire: true,
            turret_count: 0,
            turret: false,
            is_gattling: false,
            hunter_seeker: false,
            balloon_hover: false,
            jumpjet: false,
            organic: false,
            deploy_to_fire: false,
            small_visceroid: false,
            large_visceroid: false,
            facings: 8,
            firing_sync_frame: [-1, -1],
            jumpjet_turn: false,
            no_turret_track_target: false,
            fixed_vehicle: false,
            can_be_occupied: false,
            can_occupy_fire: false,
            emp_pulse_cannon: false,
            turret_anim_is_voxel: false,
            multi_weapon: false,
            gunner: false,
            weapon_count: 0,
        }
    }
}

/// Ares TechnoClass_CanFire_IvanBomb (Ares.dll 10056C60, hook 0x6FCBAD,
/// between the two stock bomb gates): a BombDisarm warhead may not fire at a
/// bomb that is not `IvanBomb.Detachable` (ILLEGAL, `0x6FCBBE`).
fn ares_bomb_fixed(
    ares: bool,
    bomb_disarm: bool,
    target: &TargetFacts,
    query: &mut impl FireQuery,
) -> bool {
    ares && bomb_disarm && query.target_bomb_fixed(target.bomb_fixed)
}

/// The target's fields (techno fields are read only for a techno target).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TargetFacts {
    pub kind: FireTargetKind,
    /// `+0x38` an attached bomb (any ObjectClass).
    pub bomb: bool,
    /// Ares: that bomb's weapon says `IvanBomb.Detachable=no`
    /// (the runtime's `Simulation::bomb_detachable`).
    pub bomb_fixed: bool,
    pub in_limbo: bool,          // +0x81
    pub on_bridge: bool,         // +0x8C
    pub z: i32,                  // +0xA4
    pub mission: i32,            // +0xAC
    pub iron_curtained: bool,    // vt+0x160 0x0041BF40, time left > 0
    pub draining_me: bool,       // +0x1D0
    pub warped_out: bool,        // vt+0x1D4
    pub chrono_warp_latch: bool, // +0x27C
    pub bunkered: bool,          // +0x2E4
    pub sinking: bool,           // +0x3CD
    /// NPATCH (#2963): the crash latch is still held; a falling wreck is no
    /// target for a new shot.
    pub crashing: bool,
    /// VERA: a Wasm module's `Targetable` 0 (`ext_state::modifiers`).
    pub untargetable: bool,
    pub tethered: bool, // +0x418
    pub health: Health, // +0x6C
    /// Foot: `+0x698` the frame a Parasite launch lock ends.
    pub parasite_lock_until: i32,
    /// Unit: deploying or undeploying; another object than the firer holds
    /// its `+0x2A8` DirectRocker link (I3).
    pub deploying: bool,
    pub rocked_by_another: bool,
    /// A cell target's own LandType.
    pub land_type: i32,
}

/// The target's TechnoTypeClass.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetTypeFacts {
    pub strength: i32,            // +0xA0
    pub drainable: bool,          // +0x5EF
    pub berserk_friendly: bool,   // +0x690
    pub unnatural: bool,          // +0x694
    pub immune_to_psionics: bool, // +0xD35
    pub spawned: bool,            // +0xD54
    pub balloon_hover: bool,      // +0xD6A
    pub jumpjet: bool,            // +0xD94
    pub organic: bool,            // +0xD97
    /// UnitType `+0xE13` and `+0xE1B`.
    pub is_simple_deployer: bool,
    pub non_vehicle: bool,
    /// [`ObjectType::is_1x1_with_undeploy`], a Building's vt+0x80 answer.
    ///
    /// [`ObjectType::is_1x1_with_undeploy`]: crate::rules::object_type::ObjectType::is_1x1_with_undeploy
    pub is_1x1_with_undeploy: bool,
    /// Phobos `AllowAirstrike=`, `None` when the key is absent.
    pub allow_airstrike: Option<bool>,
    /// Phobos `AllowAirstrike=`'s unset default for a building.
    pub can_c4: bool,
}

impl TargetTypeFacts {
    /// Phobos `AllowAirstrike` as the `CanFire` gate reads it: an explicit
    /// value wins, a building otherwise follows `CanC4`, every other kind is
    /// targetable. The gate also checks `FireFacts::phobos`.
    pub(crate) fn allows_airstrike(&self, building: bool) -> bool {
        self.allow_airstrike
            .unwrap_or(if building { self.can_c4 } else { true })
    }
}

impl Default for TargetTypeFacts {
    fn default() -> Self {
        Self {
            strength: 100,
            drainable: false,
            berserk_friendly: false,
            unnatural: false,
            immune_to_psionics: false,
            spawned: false,
            balloon_hover: false,
            jumpjet: false,
            organic: false,
            is_simple_deployer: false,
            non_vehicle: false,
            is_1x1_with_undeploy: false,
            allow_airstrike: None,
            can_c4: false,
        }
    }
}

/// Everything plain one GetFireError call reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FireFacts {
    /// [`RuleSet::ares`](crate::rules::ruleset::RuleSet::ares).
    pub ares: bool,
    /// [`RuleSet::refuses_shore_trees_to_submerged`](crate::rules::ruleset::RuleSet::refuses_shore_trees_to_submerged).
    pub refuses_shore_trees: bool,
    /// [`RuleSet::refuses_naval_targeting_on_water`](crate::rules::ruleset::RuleSet::refuses_naval_targeting_on_water).
    pub refuses_naval_targeting_cells: bool,
    /// [`RuleSet::refuses_crashing_techno`](crate::rules::ruleset::RuleSet::refuses_crashing_techno).
    pub refuses_crashing: bool,
    /// [`RuleSet::kratos`](crate::rules::ruleset::RuleSet::kratos).
    pub kratos: bool,
    /// [`RuleSet::phobos`](crate::rules::ruleset::RuleSet::phobos).
    pub phobos: bool,
    /// Phobos `[CombatDamage] BerzerkTargeting=` (default `all`): the houses a
    /// berserk firer may target (`Ext/Techno/Hooks.Firing.cpp:370`).
    pub berzerk_targeting: crate::rules::phobos_shields::AffectedHouse,
    pub class: FirerClass,
    /// `[0x00A8ED84]`.
    pub frame: i32,
    pub weapon_index: i32,
    pub firer: FirerFacts,
    pub firer_type: FirerTypeFacts,
    pub target: TargetFacts,
    pub target_type: TargetTypeFacts,
}

/// The questions GetFireError asks other owners. Each is asked only where,
/// and as often as, the original asks it.
pub trait FireQuery {
    /// Target virtual+48 -> Map565730 at 0x006FC18E..0x006FC19C, after T10 and
    /// before T11. Retain the returned Cell identity for T17's sensor query.
    fn retain_target_center_cell(&mut self);
    /// GetWeapon (vt+0x3F8) of this index: its WeaponType, `None` for an
    /// empty slot.
    fn weapon(&mut self, index: i32) -> Option<WeaponFacts>;
    /// Installed Ares CanFire_Ammo100479B0, gamemd6FCA0D. Ordinary
    /// instruction fixtures retain the original one-round requirement.
    fn weapon_ammo_cost(&mut self, _index: i32) -> i32 {
        1
    }
    /// vt+0x3A8 InRange (T61).
    fn in_range(&mut self) -> bool;
    /// vt+0x2E8, the naval target selector; -1 refuses (T40).
    fn naval_selector(&mut self) -> i32;
    /// The target's vt+0x68 GetVisualState(1, firer's house) (T17).
    fn visual_state(&mut self) -> i32;
    /// The target's vt+0x54 IsHighFlying and vt+0x50 (below two levels).
    fn high_flying(&mut self) -> bool;
    fn low_flying(&mut self) -> bool;
    /// The firer's vt+0x54 (T58).
    fn firer_high_flying(&mut self) -> bool;
    /// The target's vt+0x78 InWhichLayer (T39; 2 is the ground).
    fn target_layer(&mut self) -> i32;
    /// The target's cell (vt+0x1BC) and the firer's.
    fn target_cell(&mut self) -> Option<CellFacts>;
    fn firer_cell(&mut self) -> FirerCell;
    /// CellClass `0x004870D0`: the firer's house has a sensor on the cell
    /// under the target (T17).
    fn sensor(&mut self) -> bool;
    /// HouseClass `0x004F9A50`: the target's house is allied with the
    /// firer's (T17).
    fn allied(&mut self) -> bool;
    /// `0x00703B10` IsOnBridge_ForFiring (T35).
    fn bridge_for_firing(&mut self) -> bool;
    /// `HouseClass::Available_Money` (`0x004F6990`) of the firer's house,
    /// asked by Kratos' `NoMoneyNoTalk` arm.
    fn available_money(&mut self) -> i32;
    /// ParasiteClass `0x0062A8E0` CanInfect (T50) and CaptureManager
    /// `0x00471C90` CanCapture (T53).
    fn can_infect(&mut self) -> bool;
    fn can_capture(&mut self) -> bool;
    /// CellClass `0x00487C10` on the Unit's own cell (U4).
    fn deploy_cell_ok(&mut self) -> bool;
    /// ILocomotion Is_Moving_Now of the firer and of the target.
    fn locomotor_moving(&mut self) -> bool;
    fn target_locomotor_moving(&mut self) -> bool;
    /// ILocomotion Can_Fire (U13, I10).
    fn locomotor_can_fire(&mut self) -> FireError;
    /// The firer's locomotor is the Jumpjet locomotor (I6's CLSID compare).
    fn jumpjet_locomotor(&mut self) -> bool;
    /// IFlyControl `+0x1C`: the aircraft is a fighter (A2).
    fn fighter(&mut self) -> bool;
    /// `0x005F3DB0` DirectionToTarget and Building vt+0x4E8.
    fn direction_to_target(&mut self) -> u16;
    fn turret_direction(&mut self) -> u16;
    /// Phobos `WeaponTypeExt::HasRequiredAttachedEffects` for this slot
    /// (`src/Ext/Techno/Hooks.Firing.cpp:355..383`). The default allows, for
    /// query owners that keep no AttachEffect state.
    fn attach_effect_gate(&mut self, _weapon_index: i32) -> bool {
        true
    }
    /// Phobos `EnumFunctions::CanTargetHouse(BerzerkTargeting, firer, target)`
    /// (`Ext/Techno/Hooks.Firing.cpp:370`). The default allows, for query
    /// owners with no House graph.
    fn can_target_berzerk_house(
        &mut self,
        _flags: crate::rules::phobos_shields::AffectedHouse,
    ) -> bool {
        true
    }
    /// Kratos `TechnoClass_CanFire` (`0x6FC339`): the target's folded
    /// `Immune` block refuses the weapon (`TechnoStatus::OnCanFire` for
    /// `AntiWarheads`/`AcceptWarheads`, `AttachEffect::OnCanFire` for
    /// Temporal/IsLocomotor). Defaults to allowing for query owners without
    /// Kratos AttachEffect state.
    fn kratos_target_refuses_fire(&mut self, _weapon_index: i32) -> bool {
        false
    }
    /// Building vt+0x408, the occupant count (B1).
    fn occupants(&mut self) -> i32;
    /// Building vt+0x350 Is_Operational_For_Output (B5).
    fn operational(&mut self) -> bool;
    /// Whether the firer's owner house is human (`T16`, only asked when target
    /// is Iron Curtained). Defaults to `fallback` for synthetic test queries.
    fn firer_owner_is_human(&mut self, fallback: bool) -> bool {
        fallback
    }
    /// Whether the firer has a live active wave link (`T37`/`T42`/`T46`, only
    /// asked for sonic weapons or active Magnetron beams).
    fn firer_wave_live(&mut self, fallback: bool) -> bool {
        fallback
    }
    /// Whether an Ares Prism supporter breaks support (`B6`, only asked when
    /// `facts.ares && firer.delayed_fire_counter > 0`).
    fn firer_prism_breaks_support(&mut self, fallback: bool) -> bool {
        fallback
    }
    /// Whether an Ares turreted non-Gattling unit's `SelectWeapon(NULL)` has a
    /// `Temporal=` warhead (`U10`, only asked when `facts.ares && firer.navcom`).
    fn firer_temporal_gunner_weapon(&mut self, fallback: bool) -> bool {
        fallback
    }
    /// `Damage + AmbientDamage` of `GetWeapon(index)` ([`weapon_value`]),
    /// letting the world read the damage fields directly without building full
    /// `WeaponFacts` (warhead/projectile/armor interaction) for slots only
    /// inspected by `GetWeaponDamageValue(-1)`.
    fn weapon_damage(&mut self, index: i32) -> Option<i32> {
        self.weapon(index)
            .map(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage))
    }
    /// Whether the target still reads as full health to a negative-damage
    /// weapon's heal check. World queries replace this with the shield health
    /// ratio while an unpenetrated shield has HP left (`HealthRatio_Wrapper`);
    /// synthetic queries keep the stock health answer.
    fn healing_target_full(&mut self, _weapon_index: i32, fallback_full: bool) -> bool {
        fallback_full
    }
    /// Whether the alternate weapon slot `index` still has a live continuous
    /// effect (fire/railgun/spark particle system or active sonic wave link).
    /// World queries short-circuit before looking up `index` when the firer
    /// has no live particle systems or active waves.
    fn other_weapon_effect_live(&mut self, index: i32, firer: &FirerFacts) -> bool {
        self.weapon(index)
            .is_some_and(|other| effect_live(&other, firer, self))
    }
    /// `|firer.z - target.z|` in leptons (`T59`, only asked for `Parasite=`
    /// warheads across different bridge levels).
    fn bridge_parasite_z_gap(&mut self, firer_z: i32, target_z: i32) -> i32 {
        firer_z.wrapping_sub(target_z).wrapping_abs()
    }
    /// Whether the target is tethered (`T18`, only asked when
    /// `target_type.balloon_hover`).
    fn target_tethered(&mut self, fallback: bool) -> bool {
        fallback
    }
    /// Whether the target is immune to psionics (`T26`/`T27`, only asked for
    /// `Psychedelic=` warheads).
    fn target_immune_to_psionics(&mut self, fallback: bool) -> bool {
        fallback
    }
    /// Whether the target carries an Ivan bomb (`I9`, `T56`, only asked for
    /// `IvanBomb=` or `BombDisarm=` warheads).
    fn target_bomb(&mut self, fallback: bool) -> bool {
        fallback
    }
    /// Whether an Ares `BombDisarm=` weapon faces an undetachable bomb (`T56`,
    /// only asked when `facts.ares && warhead.bomb_disarm`).
    fn target_bomb_fixed(&mut self, fallback: bool) -> bool {
        fallback
    }
}

/// GetFireError through the firer's class override.
pub fn get_fire_error(
    facts: &FireFacts,
    query: &mut impl FireQuery,
    check_range: bool,
) -> FireError {
    match facts.class {
        FirerClass::Unit => unit(facts, query, check_range),
        FirerClass::Infantry => infantry(facts, query, check_range),
        FirerClass::Aircraft => aircraft(facts, query, check_range),
        FirerClass::Building => building(facts, query, check_range),
    }
}

/// Phobos `Hooks.Misc.cpp` at `0x0074132B`: a stationary Vehicle's RANGE
/// answer is ILLEGAL, so it neither retargets nor chases out-of-range prey.
fn fixed_vehicle_range(firer_type: &FirerTypeFacts, error: FireError) -> FireError {
    if firer_type.fixed_vehicle && error == FireError::Range {
        FireError::Illegal
    } else {
        error
    }
}

/// `UnitClass::GetFireError @ 0x00740FD0`.
fn unit(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let firer = &facts.firer;
    let firer_type = &facts.firer_type;
    // U1 `0x00740FD9`: a dying Unit's death-frame counter is running.
    if firer.death_frame_counter >= 0 {
        return FireError::Cant;
    }
    // U2 `0x00740FF2`: a spawned missile is in flight.
    if firer
        .spawns
        .is_some_and(|spawns| spawns.launched_missiles != 0)
    {
        return FireError::Busy;
    }
    // U3 `0x00741014`.
    if firer.rocker_link {
        return FireError::Illegal;
    }
    let base = techno(facts, query, check_range);
    let tracking_rearm = base == FireError::Rearm
        && firer_type.no_turret_track_target
        && !firer_type.turret
        && !firer.warping_in;
    // `0x0074104B`: the base has no producer of Facing, so only 0 goes on.
    // A turretless Unit tracking during REARM is the Phobos arm below.
    if base != FireError::Ok && base != FireError::Facing && !tracking_rearm {
        return fixed_vehicle_range(firer_type, base);
    }
    // U4 `0x00741050..0x007410A8`: the cell is asked first, on every call that
    // reaches it. A tracking REARM jumps straight to `0x007410C3`; the native
    // hook never asks the cell for that arm.
    if !tracking_rearm {
        // vt+0x4E4 (`0x00736D50`) answers true at once for DeployToFire.
        let cell_ok = query.deploy_cell_ok();
        if firer_type.deploy_to_fire && !cell_ok {
            return FireError::MustDeploy;
        }
    }
    // U4 `0x007410BB`, Phobos `NoTurret.TrackTarget`: a turretless Unit that
    // is rearming skips this REARM return and continues into U5..U12, so U12
    // can answer FACING and `Fire_At_Target` turns the hull while the ROF
    // timer runs. The hook also skips a Unit warping in.
    if base != FireError::Ok && !tracking_rearm {
        return fixed_vehicle_range(firer_type, base);
    }
    // U5 `0x007410C3`: docked at a building.
    if firer.tethered && firer.radio_link == RadioLink::Building {
        return FireError::Cant;
    }
    // The base's T21 passed, so the weapon exists.
    let Some(weapon) = query.weapon(facts.weapon_index) else {
        return FireError::Cant;
    };
    // U6 `0x007410F9..0x00741138`: a healing weapon fires only at a damaged
    // vehicle, the vt+0x80 of a Techno target (AsTechno `0x0040DD20`).
    if weapon_value(facts, query) < 0 {
        let target = &facts.target;
        // Ares 3.0 UnitClass_CanFire_Heal (1004E540, hook 0x741113) replaces
        // the vt+0x80 call: any Techno below the threshold may be healed.
        let vehicle = target.kind.techno_class().is_some_and(|class| {
            facts.ares
                || super::combat_state::vehicle_like(
                    class,
                    facts.target_type.non_vehicle,
                    facts.target_type.is_1x1_with_undeploy,
                    || query.low_flying(),
                )
        });
        if !vehicle
            || query.healing_target_full(
                facts.weapon_index,
                target.health.is_full(facts.target_type.strength),
            )
        {
            return FireError::Illegal;
        }
    }
    // U7 `0x00741149`.
    if !firer_type.mobile_fire && firer.navcom {
        return FireError::Moving;
    }
    // U8 `0x00741172`: a balloon asks its locomotor, anything else its NavCom.
    if !weapon.fire_while_moving {
        if firer_type.balloon_hover {
            if query.locomotor_moving() {
                return FireError::Moving;
            }
        } else if firer.navcom {
            return FireError::Moving;
        }
    }
    // U9 `0x007411D9`.
    if (weapon.use_spark_particles || weapon.use_fire_particles) && firer.navcom {
        return FireError::Moving;
    }
    // U10 `0x00741206`. Ares 3.0 UnitClass_CanFire (1004BC80) asks instead
    // whether a turreted, non-Gattling type's SelectWeapon(NULL) weapon has
    // a `Temporal=` warhead (0x00741210), so an IFV moves and fires its other
    // gunner weapons.
    let warping = if facts.ares {
        firer.navcom && query.firer_temporal_gunner_weapon(firer.temporal_gunner_weapon)
    } else {
        firer.temporal.is_some()
    };
    if warping && firer.navcom {
        return FireError::Moving;
    }
    // U11 `0x00741229`: the turret is still finishing its arc.
    if !firer.firing_sequence && firer.turret_rotation_latch && weapon.projectile.rot == 0 {
        return FireError::Rotating;
    }
    // U12 `0x0074125C..0x007412EF`: `Turret=` picks the turret or the hull;
    // a homing projectile widens the tolerance.
    if !weapon.omni_fire && !firer_type.large_visceroid && !firer_type.small_visceroid {
        let current = if firer_type.turret {
            firer.secondary_facing
        } else {
            firer.primary_facing
        };
        let tolerance = if weapon.projectile.rot != 0 {
            0x1000
        } else {
            0x0800
        };
        if facing_off(current, query.direction_to_target(), tolerance) {
            return FireError::Facing;
        }
    }
    // U13 `0x00741300`.
    let result = query.locomotor_can_fire();
    if tracking_rearm && result == FireError::Ok {
        // U13's zero answer loads the saved error at `[esp+0x28]` again;
        // with `tracking_rearm` that is the earlier REARM, so an aligned
        // hull still waits for the ROF.
        FireError::Rearm
    } else {
        fixed_vehicle_range(firer_type, result)
    }
}

/// `InfantryClass::GetFireError @ 0x0051C8B0`.
fn infantry(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let firer = &facts.firer;
    let target = &facts.target;
    // I1 `0x0051C8B8`: Die1..5, WetDie1/2, AirDeathStart/Falling/Finish.
    if matches!(firer.sequence, 0xB..=0xF | 0x14 | 0x15 | 0x22..=0x24) {
        return FireError::Cant;
    }
    // I2 `0x0051C8FE`: a medic heals only damaged infantry. Ares 3.0
    // InfantryClass_CanFire_Heal (1004E270, hook 0x0051C913): any damaged
    // Techno (GetHealthPercentage below the threshold; 0/0 is not damaged).
    let raw_ratio = target.health.compare_ratio(facts.target_type.strength, 1.0);
    let raw_full = if facts.ares {
        raw_ratio != crate::util::native_x87::MaskedX87Ordering::Less
    } else {
        target.health.is_full(facts.target_type.strength)
    };
    // Phobos' `HealthRatio_Wrapper` replaces the ratio only when it is at
    // least 1.0; an unordered ratio keeps its native answer.
    let full = if facts.ares && raw_ratio == crate::util::native_x87::MaskedX87Ordering::Unordered {
        raw_full
    } else {
        query.healing_target_full(facts.weapon_index, raw_full)
    };
    let healable = if facts.ares {
        target.kind.techno_class().is_some() && !full
    } else {
        target.kind == FireTargetKind::Infantry && !full
    };
    if weapon_value(facts, query) < 0 && !healable {
        return FireError::Illegal;
    }
    // I3 `0x0051C947`: another object rocks the Unit.
    if target.kind == FireTargetKind::Unit && facts.firer_type.pushy && target.rocked_by_another {
        return FireError::Illegal;
    }
    let base = techno(facts, query, check_range);
    if base != FireError::Ok {
        return base;
    }
    // I4 `0x0051C9B8`.
    if firer.moving_faster_than_tenth {
        return FireError::Moving;
    }
    // I5 `0x0051C9CF`: moving in an action fire cannot interrupt.
    if firer.navcom
        && firer.sequence != -1
        && crate::rules::infantry_sequence::action_record(firer.sequence)
            .is_some_and(|record| !record.interruptible)
    {
        return FireError::Moving;
    }
    // I6 `0x0051C9F3`: a JumpJetTurn jumpjet turning in flight.
    if facts.firer_type.jumpjet
        && query.jumpjet_locomotor()
        && facts.firer_type.jumpjet_turn
        && query.locomotor_moving()
    {
        return FireError::Moving;
    }
    // `0x0051CAE4`: an empty slot skips to the locomotor.
    if let Some(weapon) = query.weapon(facts.weapon_index) {
        // I7 `0x0051CAD1`.
        if weapon.use_fire_particles && firer.navcom {
            return FireError::Moving;
        }
        // I8 `0x0051CB08`: AreaFire fires only at the infantry's own cell.
        if weapon.area_fire && query.firer_cell() != FirerCell::Target {
            return FireError::Illegal;
        }
        // I9 `0x0051CB2E`: any bombed object, not only a techno (T56).
        if weapon.warhead.is_some_and(|warhead| warhead.ivan_bomb)
            && target.kind.is_object()
            && query.target_bomb(target.bomb)
        {
            return FireError::Illegal;
        }
    }
    // I10 `0x0051CB61`.
    query.locomotor_can_fire()
}

/// `BuildingClass::GetFireError @ 0x00447F10`.
fn building(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let firer = &facts.firer;
    let firer_type = &facts.firer_type;
    // B1 `0x00447F15`.
    if firer_type.can_be_occupied && (!firer_type.can_occupy_fire || query.occupants() == 0) {
        return FireError::Illegal;
    }
    // B2 `0x00447F45`: a Floating Disc drains it.
    if firer.draining_me {
        return FireError::Illegal;
    }
    // B3 `0x00447F54`.
    if firer_type.emp_pulse_cannon {
        return FireError::Cant;
    }
    // B4 `0x00447F6F`: Selling, then Construction.
    if firer.effective_mission == 0x13 || firer.effective_mission == 0x12 {
        return FireError::Illegal;
    }
    // B5 `0x00447F95`.
    if !query.operational() {
        return FireError::Cant;
    }
    // B6 `0x00447FAE`: a delayed shot is counting down. Ares
    // BuildingClass_CanFire_PrismForward (10016360, hook 0x447FAE) tests the
    // countdown signed, and spares a charging BreakSupport supporter, which
    // may still turn master.
    let counting_down = if facts.ares {
        firer.delayed_fire_counter > 0
            && !query.firer_prism_breaks_support(firer.prism_breaks_support)
    } else {
        firer.delayed_fire_counter != 0
    };
    if counting_down {
        return FireError::Rearm;
    }
    let base = techno(facts, query, check_range);
    if base != FireError::Ok {
        return base;
    }
    // B7 `0x00447FDF..0x00448045`: HasTurret (`0x004527D0`); a voxel turret
    // must point exactly.
    if firer.building_has_turret {
        let direction = query.turret_direction();
        let tolerance = if firer_type.turret_anim_is_voxel {
            0
        } else {
            0x0800
        };
        if facing_off(firer.primary_facing, direction, tolerance) {
            return FireError::Facing;
        }
    }
    FireError::Ok
}

/// `AircraftClass::GetFireError @ 0x0041A9E0`.
fn aircraft(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    let base = techno(facts, query, check_range);
    if base != FireError::Ok {
        return base;
    }
    let firer = &facts.firer;
    // A1 `0x0041A9FF`: a payload plane with nothing left aboard.
    if firer.paradrop_payload && !firer.has_passenger {
        return FireError::Ammo;
    }
    // A2 `0x0041AA1E..0x0041AA6A`: a fighter fires at any heading.
    if !query.fighter() && facing_off(firer.secondary_facing, query.direction_to_target(), 0x0800) {
        return FireError::Facing;
    }
    FireError::Ok
}

/// `TechnoClass::GetFireError @ 0x006FC0B0`.
fn techno(facts: &FireFacts, query: &mut impl FireQuery, check_range: bool) -> FireError {
    use FireError::{Ammo, Cant, Cloaked, Illegal, Range, Rearm};
    let class = facts.class;
    let firer = &facts.firer;
    let firer_type = &facts.firer_type;
    let target = &facts.target;
    let target_type = &facts.target_type;
    let kind = target.kind;

    // T1..T11 `0x006FC0BA..0x006FC1B0`.
    if kind == FireTargetKind::None || firer.enslaved {
        return Illegal;
    }
    // Phobos `TechnoClass_GetFireError_DisableWeapons` (hook 0x6FC0C5) answers
    // Rearm for its effects' `DisableWeapons`; the world turns the active Phobos
    // stat into this fact beside the Wasm module modifier. The
    // `IsAttackedByLocomotor` exception has no producer in VERA, so it never
    // applies.
    if firer.module_weapons_disabled {
        return Rearm;
    }
    // Ares TechnoClass_CanFire_DisableWeapons (hook 0x6FC0D3, installed
    // 10049EA0): `DisableWeapons.Duration` answers Rearm (0x6FC0DF) ahead of
    // the warping test.
    if facts.ares && firer.weapons_disabled {
        return Rearm;
    }
    if firer.warping_in || firer.locomotor_target == Link::Target {
        return Rearm;
    }
    if firer.warped_out
        || firer.robot_offline
        || firer.sinking
        || firer.drain_target == Link::Target
        || firer.transporter == Transporter::Target
    {
        return Illegal;
    }
    // T10: my TemporalClass holds this target.
    if firer.temporal == Some(Link::Target) {
        return Rearm;
    }
    query.retain_target_center_cell();
    if class.is_foot() && firer.magnetron_lifted {
        return Illegal;
    }

    // T12..T18 `0x006FC1B6`: a techno target only.
    if kind.is_techno() {
        if target.in_limbo
            || target.untargetable
            // NPATCH (#2963): a crash-latched wreck stays IsAlive until its
            // impact, but it is no target for a new shot.
            || (facts.refuses_crashing && target.crashing)
            || (firer.berserk && target_type.berserk_friendly)
            || (firer_type.natural && target_type.unnatural)
            || target.chrono_warp_latch
            // T16: a computer house never fires at the Iron Curtain.
            || (target.iron_curtained && !query.firer_owner_is_human(firer.owner_is_human))
        {
            return Illegal;
        }
        // T17 `0x006FC24D..0x006FC29D`: a cloaked target this house cannot
        // sense takes only a harmless shot from an ally.
        // Phobos `TechnoClass_CanFire` berzerk arm (`Ext/Techno/Hooks.Firing.cpp:370`):
        // a berserk firer may target only the houses `[CombatDamage]
        // BerzerkTargeting=` admits.
        if facts.phobos && firer.berserk && !query.can_target_berzerk_house(facts.berzerk_targeting)
        {
            return Illegal;
        }
        if query.visual_state() == 5
            && !query.sensor()
            && (weapon_value(facts, query) > 0 || !query.allied())
        {
            return Cant;
        }
        // T18 `0x006FC2A3`: a tethered balloon.
        if target_type.balloon_hover
            && query.target_tethered(target.tethered)
            && !query.high_flying()
        {
            return Illegal;
        }
    }
    // T19 `0x006FC2D2`. NPATCH (#2963) also refuses while the crash latch is
    // still held; native tests `+0x8D` (falling) alone.
    if firer.falling || (facts.refuses_crashing && firer.crashing) {
        return Illegal;
    }
    // T20 `0x006FC2E0`: EMP (vt+0x37C; a Unit also while its death frames
    // run), except a visceroid. Firestorm 2.0's `TechnoClass::Can_Fire`
    // asks Is_Immobilized there (`0x0062F88B`), whose Infantry override
    // (`0x004D5B10`) adds the web.
    let emp = crate::sim::game_entity_state::GameEntity::under_emp(
        firer.emp_remaining,
        (class == FirerClass::Unit).then_some(firer.death_frame_counter),
    ) || firer.webbed;
    if emp
        && (class != FirerClass::Unit
            || !(firer_type.large_visceroid || firer_type.small_visceroid))
    {
        return Cant;
    }
    // T21 `0x006FC31C`.
    let Some(weapon) = query.weapon(facts.weapon_index) else {
        return Cant;
    };
    // Phobos `TechnoClass_CanFire` (`0x6FC339`): the weapon's AttachEffect
    // lists gate the shot against the target (or, with `CheckOnFirer`, the
    // firer) right after the weapon exists and before the per-target arms.
    if !query.attach_effect_gate(facts.weapon_index) {
        return Cant;
    }
    // Kratos `TechnoClass_CanFire` (`0x6FC339`, its refusal returns
    // `0x6FCB7E` = ILLEGAL): `TechnoStatus::CanFire_CheckBullet` stops an
    // `AAOnly` projectile when the target is not in the air. Kratos leaves a
    // firer whose LandTargeting is 1 (`Land_Not_OK`) to the stock land-target
    // refusals at T40 and T41 below.
    if facts.kratos
        && weapon.projectile.aa_only
        && weapon.projectile.aa
        && !query.high_flying()
        && firer_type.land_targeting != 1
    {
        return Illegal;
    }
    // Kratos `TechnoClass_CanFire` (`0x6FC339`) `CanFire_CheckWeapon`: the
    // shot waits until the firer's house can pay `NoMoneyNoTalk`; a negative
    // value refuses while the house holds more than its magnitude, and
    // `DontNeedMoney` skips the test. The world builder fills in a zero weapon
    // value from the firer's Kratos `NoMoneyNoTalk` AttachEffect.
    if facts.kratos && !weapon.dont_need_money && weapon.no_money_no_talk != 0 {
        let need = i64::from(weapon.no_money_no_talk);
        let money = i64::from(query.available_money());
        if if need > 0 {
            money < need
        } else {
            money > need.abs()
        } {
            return Illegal;
        }
    }
    // Kratos `TechnoClass_CanFire` (`0x6FC339`, its refusal returns
    // `0x6FCB7E` = ILLEGAL): the target's `Immune` block refuses a warhead
    // listed in `AntiWarheads` / absent from `AcceptWarheads`
    // (`TechnoStatus::OnCanFire`) and a Temporal / IsLocomotor warhead when
    // the matching immunity is folded (`AttachEffect::OnCanFire`).
    if facts.kratos && query.kratos_target_refuses_fire(facts.weapon_index) {
        return Illegal;
    }
    // T22 (IonSensitive) asks `0x0053A130`, which is `XOR AL,AL; RET`.
    let warhead = weapon.warhead.unwrap_or_default();
    // Ares 3.0 TechnoClass_CanFire_OpenToppedGunnerTemporal (1005D200, hook
    // 0x6FC339): a Temporal shot from inside a Gunner OpenTopped transport
    // needs the firer's own TemporalImUsing (the gunner takes it).
    if facts.ares
        && firer.transporter != Transporter::None
        && warhead.temporal
        && firer.transporter_gunner_open_topped
        && firer.temporal.is_none()
    {
        return Cant;
    }

    // T23 `0x006FC356`: one drainer per victim, and only a drainable one.
    if weapon.drain_weapon && kind.is_techno() && (target.draining_me || !target_type.drainable) {
        return Illegal;
    }
    // T24 `0x006FC393`: a bunkered tank needs a weapon of at least 1.5 cells.
    if kind == FireTargetKind::Unit && target.bunkered && weapon.range < 384 {
        return Illegal;
    }
    // T25 `0x006FC3C5`.
    if class == FirerClass::Unit && firer.deploying {
        return Illegal;
    }
    // T26/T27 `0x006FC3F4`: gas.
    if warhead.psychedelic
        && kind.is_techno()
        && (query.target_immune_to_psionics(target_type.immune_to_psionics) || target.bunkered)
    {
        return Illegal;
    }
    // T28..T31 `0x006FC44B..0x006FC577`: the Magnetron.
    if warhead.is_locomotor {
        if kind == FireTargetKind::Unit && target.deploying {
            return Illegal;
        }
        if kind.is_foot() && target_type.jumpjet && query.target_locomotor_moving() {
            return Illegal;
        }
        if kind == FireTargetKind::Unit && target_type.is_simple_deployer && target.mission == 0x10
        {
            return Illegal;
        }
        if kind.is_techno() && target_type.organic {
            return Illegal;
        }
    }
    // T32/T33 `0x006FC57D..0x006FC5CF`: firing out of an open-topped
    // transport.
    if firer.in_open_transport
        && (!weapon.fire_in_transport
            || matches!(
                firer.transporter,
                Transporter::WarpedOut | Transporter::Nested
            ))
    {
        return Illegal;
    }
    // Phobos `TechnoClass_CanFire_OpenTopped` (`Hooks.Firing.cpp:484-532`,
    // hook `0x6FC5C7`): the checks that replace the tail after T32/T33 and
    // before T34. The hook runs only for an open-topped passenger whose
    // transporter pointer is set.
    if facts.phobos && firer.in_open_transport && firer.transporter != Transporter::None {
        if firer.transporter_deactivated && !firer.transporter_allow_firing_if_deactivated {
            return Illegal;
        }
        if firer.transporter_weapons_disabled {
            return Range;
        }
        if firer.transporter_attacked_by_locomotor
            && !firer.transporter_allow_firing_if_attacked_by_locomotor
        {
            return Illegal;
        }
        if !firer.transporter_fire_while_moving
            || !firer.open_transport_fire_while_moving
            || !weapon.fire_while_moving
        {
            if !firer.transporter_fire_while_moving_based_on_destination {
                if firer.transporter_really_moving {
                    return Illegal;
                }
            } else if firer.transporter_balloon_hover {
                if firer.transporter_moving_now {
                    return Illegal;
                }
            } else if firer.transporter_has_destination {
                return Illegal;
            }
        }
    }
    // T34 `0x006FC5D5`: only Chrono shots join an erase.
    if kind.is_techno() && weapon.warhead.is_some() && target.warped_out && !warhead.temporal {
        return Illegal;
    }
    // T35 `0x006FC606`: a spawner launches from a stable cell, unparalysed,
    // with a spawn ready. A missing SpawnManager faults natively. Beside a
    // bridge Phobos answers RANGE (hook at `0x006FC617`), so the spawner keeps
    // its target and drives to another cell, and lets one in the air launch.
    if weapon.spawner {
        if query.bridge_for_firing() {
            if !facts.phobos {
                return Cant;
            }
            if !query.firer_high_flying() {
                return Range;
            }
        }
        if class.is_foot() && firer.paralyzed {
            return Cant;
        }
        if firer
            .spawns
            .is_none_or(|spawns| spawns.not_regenerating == 0)
        {
            return Rearm;
        }
    }
    // T36 `0x006FC64F`: a Chrono shot cannot erase spawned aircraft.
    if warhead.temporal && kind == FireTargetKind::Aircraft && target_type.spawned {
        return Illegal;
    }
    // T37 `0x006FC689`: the OTHER slot still has a live continuous effect.
    let other_index = if facts.weapon_index == 0 { 1 } else { 0 };
    if query.other_weapon_effect_live(other_index, firer) {
        return Cant;
    }
    // T38 `0x006FC705`. Its REARM arm needs `+0x2AC == target`, which T4
    // already answered, so it returns ILLEGAL.
    let high_flying = query.high_flying();
    // A bunker can retain an air shot during its firing animation. Check
    // the live target again if it lands or the order changes before release.
    if (high_flying && !weapon.projectile.aa)
        || (!high_flying && facts.weapon_index == super::BUNKER_AIR_WEAPON)
    {
        return Illegal;
    }
    // T39 `0x006FC73C`.
    if kind.is_foot() && query.target_layer() != 2 && !weapon.projectile.aa {
        return Illegal;
    }
    if kind.is_techno() {
        // T40 `0x006FC76A..0x006FC7E9`: water or beach under a ground
        // target asks the naval selector; a low target on land asks
        // LandTargeting. A NULL cell faults natively.
        let first = query.target_cell().unwrap_or_default();
        let mut water = first.land_type == LAND_WATER
            || query.target_cell().unwrap_or_default().land_type == LAND_BEACH;
        if query.high_flying() {
            water = false;
        }
        if target.on_bridge {
            water = false;
        } else if water && query.naval_selector() == -1 {
            return Illegal;
        }
        if query.low_flying() && !water && firer_type.land_targeting == 1 {
            return Illegal;
        }
    } else {
        // T41 `0x006FC7EB..0x006FC868`.
        if !query.high_flying() && !weapon.projectile.ag {
            return Illegal;
        }
        if kind == FireTargetKind::Cell
            && target.land_type != LAND_WATER
            && target.land_type != LAND_BEACH
            && firer_type.land_targeting == 1
        {
            return Illegal;
        }
        // NPATCH (#2985, NPExt changelog item 77): a terrain tree is an
        // Object target, so the Cell-only refusal never reached it and a
        // submerged LandTargeting=1 unit shelled shore trees. Native T41 reads
        // the cell's land type only for a Cell target.
        if facts.refuses_shore_trees
            && kind == FireTargetKind::Object
            && query
                .target_cell()
                .is_some_and(|cell| cell.land_type != LAND_WATER && cell.land_type != LAND_BEACH)
            && firer_type.land_targeting == 1
        {
            return Illegal;
        }
        // NPatch (NPExt bug-fix changelog item 72, issue #2961): a
        // NavalTargeting=6 firer (Type `+0x600`; SelectNavalTargetingWeapon
        // @ 0x006F3820 answers -1 for it against every Techno on water)
        // also refuses a water or beach cell. Native T41 reads only
        // LandTargeting (`+0x604`), so the force-attack was admitted. The
        // type is read, not the selector: the selector answers -1 for every
        // non-Techno target, whatever the firer.
        if facts.refuses_naval_targeting_cells
            && kind == FireTargetKind::Cell
            && (target.land_type == LAND_WATER || target.land_type == LAND_BEACH)
            && firer_type.naval_targeting == 6
        {
            return Illegal;
        }
    }
    // T42/T43 `0x006FC879..0x006FC8E6`: the Magnetron's beam is busy. T43
    // (`+0x2AC == target`) is dominated by T4.
    if weapon.is_mag_beam
        && kind != FireTargetKind::Building
        && (firer.locomotor_target == Link::Target
            || (firer.locomotor_target == Link::Other && query.firer_wave_live(firer.wave_live)))
    {
        return Rearm;
    }
    // T44 `0x006FC8F5..0x006FC940`: a primary shot waits for its
    // FiringSyncFrame and then skips the ROF test.
    let mut synced = false;
    if facts.weapon_index == 0 && class == FirerClass::Unit {
        // IDIV: Burst 0 faults natively; VERA reads no sync frame.
        if let Some(stage) = firer.burst_index.checked_rem(weapon.burst)
            && stage < 2
        {
            let sync = match stage {
                0 | 1 => firer_type.firing_sync_frame[stage as usize],
                // `+0xE40 - 4` is Facings.
                -1 => firer_type.facings,
                // Earlier fields; no VERA burst index is negative.
                _ => -1,
            };
            if sync != -1 && firer.firing_frame != -1 {
                if firer.firing_frame != sync {
                    return Rearm;
                }
                synced = true;
            }
        }
    }
    // T45 `0x006FC94F`: the ROF timer.
    if !synced && firer.rearming {
        return Rearm;
    }
    // T46 `0x006FC981`: this slot's own continuous effect.
    if effect_live(&weapon, firer, query) {
        return Rearm;
    }
    // T47 `0x006FCA0D`: -1 is unlimited.
    let lacks_ammo = if facts.ares {
        firer.ammo >= 0 && firer.ammo < query.weapon_ammo_cost(facts.weapon_index)
    } else {
        firer.ammo == 0
    };
    if lacks_ammo {
        return Ammo;
    }
    // T48 `0x006FCA26`: an aircraft surfaces only from a full cloak.
    // Ares 3.0 TechnoClass_GetWeaponState (1005D2B0, hook 0x6FCA30): a
    // transport that is not uncloaked answers CLOAKED first.
    // Phobos `0x6FCA26` replaces Ares' `0x6FCA30` transport-cloak hook. With
    // Phobos on, an open-topped passenger whose transport resolves
    // `OpenTopped.DecloakToFire=true` skips the whole cloak test (both its
    // own and Ares' transport check); otherwise it checks only its own cloak
    // state. With Phobos off, Ares' transport check remains.
    let transport_decloaks_to_fire = facts.phobos
        && firer.in_open_transport
        && firer.transporter != Transporter::None
        && firer.transporter_decloak_to_fire;
    if facts.ares
        && !facts.phobos
        && weapon.decloak_to_fire
        && firer.transporter != Transporter::None
        && firer.transporter_cloaked
    {
        return Cloaked;
    }
    if !transport_decloaks_to_fire
        && weapon.decloak_to_fire
        && firer.cloak_state != 0
        && (class != FirerClass::Aircraft || firer.cloak_state == 2)
    {
        return Cloaked;
    }
    // T49 `0x006FCA5E`.
    if firer_type.hunter_seeker {
        return Range;
    }
    // T50/T51 `0x006FCA81..0x006FCAEB`: the Parasite.
    if warhead.parasite {
        if class.is_foot() && !query.can_infect() {
            return Illegal;
        }
        if kind.is_foot() && facts.frame < target.parasite_lock_until {
            return Illegal;
        }
    }
    // T52..T59 `0x006FCAFA`: a techno target only.
    if kind.is_techno() {
        if (warhead.parasite && target.iron_curtained)
            || (warhead.mind_control && !query.can_capture())
            || warhead.armor_rejects_fire
            || (warhead.bomb_disarm && !query.target_bomb(target.bomb))
            || ares_bomb_fixed(facts.ares, warhead.bomb_disarm, &target, query)
            || (warhead.ivan_bomb && query.target_bomb(target.bomb))
            || target.sinking
        {
            return Illegal;
        }
        // Phobos `TechnoClass_CanFire` airstrike gate
        // (`src/Ext/Techno/Hooks.Firing.cpp`): an `Airstrike=` warhead may
        // fire only at a kind its `AirstrikeTargets` admits and a type its
        // `AllowAirstrike` permits. The weapon-choice arm at `0x6F3477` only
        // reaches this for a secondary airstrike weapon; a primary one is
        // gated here alone. Phobos off keeps vanilla.
        if facts.phobos && warhead.airstrike {
            let target_kind = match kind {
                FireTargetKind::Infantry => AirstrikeKind::Infantry,
                FireTargetKind::Unit => AirstrikeKind::Unit,
                FireTargetKind::Aircraft => AirstrikeKind::Aircraft,
                _ => AirstrikeKind::for_building(target_type.is_1x1_with_undeploy),
            };
            if !warhead.airstrike_targets.allows(target_kind)
                || !target_type.allows_airstrike(kind == FireTargetKind::Building)
            {
                return Illegal;
            }
        }
        // T58/T59 `0x006FCBE6..0x006FCCAE`: a bridge deck between them. Phobos
        // skips both for a target in the air (hook at `0x006FCBE6`).
        if firer.on_bridge != target.on_bridge && !(facts.phobos && high_flying) {
            if bridge_cells_between(query) {
                return Illegal;
            }
            if warhead.parasite
                && query.bridge_parasite_z_gap(firer.z, target.z)
                    > 2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
            {
                return Illegal;
            }
        }
    }
    // T60 `0x006FCCBD`.
    if firer_type.organic && class.is_foot() && firer.paralyzed {
        return Illegal;
    }
    // T61 `0x006FCCEE`: the only range test.
    if check_range && !query.in_range() {
        return Range;
    }
    FireError::Ok
}

/// T58's cell reads: each cell is fetched twice (a NULL test, then the
/// flags), and a high-flying firer is exempt.
fn bridge_cells_between(query: &mut impl FireQuery) -> bool {
    if query.firer_cell() == FirerCell::None {
        return false;
    }
    let FirerCell::Cell(own) = query.firer_cell() else {
        return false;
    };
    if own.flags & CELL_BRIDGE == 0 || query.firer_high_flying() {
        return false;
    }
    query.target_cell().is_some()
        && query
            .target_cell()
            .is_some_and(|cell| cell.flags & CELL_BRIDGE != 0)
}

/// A weapon's continuous effect is still alive on the firer (T37, T46).
fn effect_live(
    weapon: &WeaponFacts,
    firer: &FirerFacts,
    query: &mut (impl FireQuery + ?Sized),
) -> bool {
    (weapon.use_fire_particles && firer.fire_particles_live)
        || (weapon.is_railgun && firer.railgun_particles_live)
        || (weapon.use_spark_particles && firer.spark_particles_live)
        || (weapon.is_sonic && query.firer_wave_live(firer.wave_live))
}

/// `0x006F3970` with -1, through GetFireError's weapon query (a garrison
/// answers its occupant's weapon).
pub fn weapon_value(facts: &FireFacts, query: &mut impl FireQuery) -> i32 {
    weapon_damage_value(
        facts.phobos,
        facts.class == FirerClass::Unit,
        facts.firer.building_upgraded,
        facts.class == FirerClass::Building && facts.firer_type.can_occupy_fire,
        facts.firer_type.turret_count,
        facts.firer_type.is_gattling,
        facts.firer_type.multi_weapon,
        facts.firer_type.gunner,
        facts.firer_type.weapon_count,
        facts.firer.current_weapon,
        |slot| query.weapon_damage(slot),
    )
}

/// Default weapon damage. Retail adds Damage and AmbientDamage of the
/// current weapon for a non-gattling `TurretCount` type, else the truncated
/// average over the non-empty slots 0 and 1. With Phobos on, the hook returns
/// its type-level `CombatDamages` average unless the building can occupy fire
/// or the firer is a gunner/ordinary turreted Unit (those resume native); the
/// average spans `0..WeaponCount` for a non-gattling MultiWeapon type without
/// a gunner multi-turret, and 2 slots otherwise. `value` answers GetWeapon
/// (vt+0x3F8) of a slot as that weapon's Damage + AmbientDamage. Upgraded
/// buildings (`UpgradeLevel > 0`) and occupied-fire buildings stay on the
/// native path in Phobos through `is_building_upgraded` and
/// `is_building_occupied_fire`.
pub fn weapon_damage_value(
    phobos: bool,
    is_unit: bool,
    is_building_upgraded: bool,
    is_building_occupied_fire: bool,
    turret_count: i32,
    is_gattling: bool,
    multi_weapon: bool,
    gunner: bool,
    weapon_count: i32,
    current_weapon: i32,
    mut value: impl FnMut(i32) -> Option<i32>,
) -> i32 {
    let phobos_multi = phobos
        && !is_building_occupied_fire
        && !is_building_upgraded
        && !(is_unit && !is_gattling && turret_count > 0 && (gunner || !multi_weapon));
    if phobos_multi {
        let count = if multi_weapon && !is_gattling && (turret_count <= 0 || !gunner) {
            weapon_count.max(0)
        } else {
            2
        };
        let mut total = 0i32;
        let mut non_null = 0i32;
        for slot in 0..count {
            if let Some(slot_value) = value(slot) {
                total = total.wrapping_add(slot_value);
                non_null += 1;
            }
        }
        return if non_null == 0 { 0 } else { total / non_null };
    }
    if turret_count > 0 && !is_gattling {
        return value(current_weapon).unwrap_or(0);
    }
    let mut total = 0i32;
    let mut count = 0i32;
    for slot in 0..2 {
        if let Some(slot_value) = value(slot) {
            total = total.wrapping_add(slot_value);
            count += 1;
        }
    }
    if count == 0 { 0 } else { total / count }
}

/// U12, B7 and A2: the signed 16-bit difference against the desired
/// direction, compared by magnitude (`JGE` passes `|delta| == tolerance`).
fn facing_off(current: u16, desired: u16, tolerance: i32) -> bool {
    i32::from(current.wrapping_sub(desired) as i16).abs() > tolerance
}

#[cfg(all(test, tests_sim_combat_core))]
#[path = "fire_error_tests.rs"]
mod tests;
