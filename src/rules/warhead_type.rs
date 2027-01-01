//! Warhead type definitions parsed from rules.ini.
//!
//! Warheads define HOW damage is applied: effectiveness against each armor
//! type (Verses=), splash radius (CellSpread=), and damage falloff
//! (PercentAtMax=). Weapons reference warheads via `Warhead=`.
//!
//! ## rules.ini format
//! ```ini
//! [AP]
//! CellSpread=0
//! PercentAtMax=1
//! Verses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%
//! ```
//!
//! ## Verses armor order (11 types)
//! none, flak, plate, light, medium, heavy, wood, steel, concrete, special_1, special_2
//!
//! ## Dependency rules
//! - Part of rules/ — no dependencies on sim/, render/, ui/, etc.

use crate::rules::ares_armor::AresWarheadVerses;
use crate::rules::armor::{ArmorId, ArmorInteraction};
use crate::rules::ini_parser::IniSection;
use crate::rules::ini_value::{PERCENT_SCALE, crt_atoi, parse_leading_f64};
use crate::util::native_x87::X87Chop53;

/// A warhead definition parsed from a rules.ini section.
///
/// Warheads are the final link in the damage chain: weapon -> projectile -> warhead.
/// The Verses field determines damage effectiveness against each armor type.
#[derive(Debug, Clone)]
pub struct WarheadType {
    /// Section name in rules.ini (e.g., "AP", "HE", "SA").
    pub id: String,
    /// The resolved `Particle=` pointer at WarheadTypeClass+0x140. Constructor
    /// 0x0075CF4D starts null; ReadINI @0x0075D4BE retains it for an empty
    /// ReadString and stores ParticleSystemTypeClass::FindOrAllocate's answer
    /// @0x00644890 for a nonempty name (`none`/`<none>` resolve null).
    pub particle_system: Option<String>,
    /// Damage effectiveness per armor type, full f64 precision (gamemd stores
    /// Verses as a `double[11]` at warhead+0xA0 and keeps full precision through
    /// the damage kernel — the single float exception). Index order: 0=none,
    /// 1=flak, 2=plate, 3=light, 4=medium, 5=heavy, 6=wood, 7=steel,
    /// 8=concrete, 9=special_1, 10=special_2. Defaults to `[1.0; 11]` (100%)
    /// on each admitted rules layer without `Verses=`. The process registry
    /// retains the result when that layer has no section for this warhead.
    pub verses_f64: [f64; 11],
    /// Immutable view of the separately retained Ares WH extension.
    ares_verses: Option<AresWarheadVerses>,
    ares: Option<crate::rules::ares_warhead::AresWarheadRules>,
    /// Splash radius in cells (0 = direct hit only). Native `CellSpread=` is a
    /// **float** at `WarheadTypeClass+0x124` (ReadDouble `0x005283d0` called at
    /// `0x0075d3e6`, `FSTP float ptr` at `0x0075d3eb`, key string
    /// `0x00847ea0`), widened exactly to f64. Its splash scan reads are in
    /// `sim::combat::cell_spread`.
    pub cell_spread_f64: f64,
    /// Native binary32 `CellInset=` at `WarheadTypeClass+0x128`, read by
    /// `WarheadTypeClass::ReadINI @ 0x0075D3A0` after `CellSpread` and defaulted
    /// to the constructor's zero. Kept as f32 because the native field is a
    /// float and `TriggersCellInset @ 0x006F7660` subtracts it from CellSpread.
    pub cell_inset_f32: f32,
    /// Damage fraction at maximum spread distance. Native `PercentAtMax=` is
    /// a **float** at `WarheadTypeClass+0x12C` (ReadDouble at `0x0075d424`,
    /// `FSTP float ptr` at `0x0075d429`, key string `0x00847e84`), widened to
    /// f64 for the receiver damage kernel.
    pub percent_at_max_f64: f64,
    /// Building fatal hits may enter the PostMortem delayed-death branch.
    /// Native WarheadTypeClass `+0x130`; default false.
    pub causes_delay_kill: bool,
    /// Native signed PostMortem base duration (`+0x134`); default 5.
    pub delay_kill_frames: i32,
    /// Native binary32 `DelayKillAtMax` widened exactly to f64; default 1.0f.
    /// `WarheadTypeClass+0x138` (ReadDouble at `0x0075d477`, `FSTP float ptr`
    /// at `0x0075d47c`, key string `0x00847e54`).
    pub delay_kill_at_max_f64: f64,
    /// Whether this warhead can damage walls/bridges (Wall=yes).
    /// The field itself is `WarheadTypeClass+0x144` (ReadINI `0x0075d508`,
    /// key string `0x0081ac58`).
    pub wall: bool,
    /// Whether this warhead can damage terrain objects with Wood armor gate.
    /// TerrainClass::Take_Damage requires this before applying damage.
    /// `WarheadTypeClass+0x147` (ReadINI `0x0075d556`, key string
    /// `0x00847e00`).
    pub wood: bool,
    /// BuildingReceiveDamage442785 tests +14A for the per-foundation-cell
    /// OnFire loop after NowYellow/NowRed. WarheadCtor75CF77 starts false;
    /// ReadINI75D576..75D58A and Save75E2D1/Load75E0F0 retain the byte.
    /// The ordered Rules processor owns its current-default read. Ares 3.0's
    /// TerrainClass_ReceiveDamage_ForestFire (1004F4E0, hook 0x71B99E) also
    /// sets a flammable tree it hurts alight (`sim::terrain_fire`).
    pub sparky: bool,
    /// `Fire=` -> `WarheadTypeClass+0x14C` (ReadINI `0x0075d5f2`, key string
    /// `0x00836f04`) over the constructor's 0 (`0x0075cf83`). Techno
    /// What_Action on a Cell keeps a Fire warhead off a destroyable cliff
    /// (`0x00700908..0x00700924`).
    pub fire: bool,
    /// Whether this warhead reaches a target installed in a bunker. The active
    /// receiver has category-specific linked-building/occupant semantics.
    /// `WarheadTypeClass+0x146` (ReadINI `0x0075d53c`, key string
    /// `0x00847e08`).
    pub penetrates_bunker: bool,
    /// Whether this warhead can affect allied targets. Native default is true.
    /// `WarheadTypeClass+0x179` (ReadINI `0x0075d9f2`, key string
    /// `0x00847cc8`).
    pub affects_allies: bool,
    /// Phobos `AffectsOwner`; `None` falls back to [`Self::affects_allies`].
    pub affects_owner: Option<bool>,
    /// Phobos `AffectsEnemies`, default true.
    pub affects_enemies: bool,
    /// Phobos `AffectsNeutral`, default true.
    pub affects_neutral: bool,
    /// Psychic-damage immunity selector (distinct from Psychedelic).
    /// `WarheadTypeClass+0x178` (ReadINI `0x0075d9d2`, key string
    /// `0x00847cd8`).
    pub psychic_damage: bool,
    /// Explosion animation names indexed by damage magnitude (AnimList= in rules.ini).
    /// The original engine selects by `damage / 25`, clamped to list length.
    /// Example: ["XGRYSML1","EXPLOSML","EXPLOMED","EXPLOLRG","TWLT070"].
    pub anim_list: Vec<String>,
    /// `InfDeath=`: the arm of `InfantryClass::ReceiveDamage`'s death ladder
    /// (`0x00517FA0`, `world::infantry_death`) this warhead's kill takes. A
    /// signed dword at `WarheadTypeClass+0x120`: the constructor stores
    /// [`Self::DEFAULT_INF_DEATH`] (`0x0075CF14`), and ReadINI reads
    /// `INIClass::ReadInt @ 0x005276D0` over the current value with no clamp
    /// (`0x0075D75D..0x0075D771`, key string `0x00847D88`). The ladder's table
    /// (`0x00518D58`) takes 1..=10; any other value, the default 0 included,
    /// UnInits the infantryman inside the killing call with neither sequence
    /// nor anim (`0x005185C8` -> `0x00518B9A`). Retail `[CometWH]` (the
    /// Prism Tank's beam and fragments) and `[GrandCannonWH]` keep the 0.
    pub inf_death: i32,
    /// Retained native metadata: `Deform=` is a double at WarheadTypeClass+
    /// 0x98, read by ReadDouble @0x005283D0 from ReadINI @0x0075D78D over the
    /// constructor's 0.0 (`0x0075CED8`).
    pub deform_f64: f64,
    /// Exact native key spelling is `DeformThreshhold=`. ReadInt
    /// @0x005276D0 at ReadINI @0x0075D7A7 stores the signed value at +0x100;
    /// constructor default is 0 (`0x0075CEF8`) and there is no post-read clamp.
    pub deform_threshold: i32,
    /// VERA's `DeformDepth=`, which gamemd does not read: how many levels one
    /// dent sinks the middle of its crater, as deep as the open ground around
    /// it allows. A signed int, default 1 (Tiberian Sun's single level);
    /// terrain deformation reads it as `1..=16`.
    pub deform_depth: i32,
    /// VERA's `DeformRadius=`, which gamemd does not read: how many cells
    /// around the hit cell one dent sinks, deepest in the middle. A signed
    /// int, default 0 (Tiberian Sun's single cell); terrain deformation reads
    /// it as `0..=11`.
    pub deform_radius: i32,
    /// `Bullets=` at +0x17A, ReadBool @0x005295F0 called from ReadINI
    /// @0x0075DA01; constructor default false (`0x0075D04A`).
    pub bullets: bool,
    /// `Veinhole=` at +0x17B, ReadBool @0x005295F0 called from ReadINI
    /// @0x0075DA1B; constructor default false (`0x0075D050`).
    pub veinhole: bool,
    /// `ShakeXlo/ShakeXhi/ShakeYlo/ShakeYhi`, signed `ReadInt` fields at
    /// WarheadTypeClass+0x17C/+0x180/+0x184/+0x188. ReadINI @0x0075D3A0
    /// reads them in Xlo, Xhi, Ylo, Yhi order, each with the current field as
    /// default; the constructor @0x0075CED0 initializes all four to zero.
    /// BulletClass::DetonateAtCoord @0x004690B0 uses each nonzero pair to
    /// conditionally draw and write its axis before the special/damage chain.
    pub shake_x_lo: i32,
    pub shake_x_hi: i32,
    pub shake_y_lo: i32,
    pub shake_y_hi: i32,

    // --- Bool fields (verified offsets from WarheadTypeClass::ReadINI) ---
    /// Conventional warhead — no special effects. `WarheadTypeClass+0x14D`,
    /// written by `WarheadTypeClass::ReadINI` @ `0x0075d4ee` from the key
    /// string at `0x00847e34`. (`+0x14B` is `Sonic=`, not this.)
    pub conventional: bool,
    /// Area-damage rocker: `489B49..489E87` visits 49 cells (center ±3 per
    /// axis) after receivers. Shared `Techno70B280` owns the loaded-VXL
    /// candidate gate (`Rocker=` in `[Warhead]`). Default `no`.
    /// `WarheadTypeClass+0x14E`, written by `WarheadTypeClass::ReadINI`
    /// @ `0x0075d5be` from the key string at `0x00847de8`.
    pub rocker: bool,
    /// Direct-hit rocker: fires an impulse on the bullet's target if that
    /// target is a vehicle (`DirectRocker=` in `[Warhead]`). Default `no`.
    /// `WarheadTypeClass+0x14F`, written by `WarheadTypeClass::ReadINI`
    /// @ `0x0075d5d8` from the key string at `0x00847dd8`.
    ///
    /// This is the eighth arm of the detonation chain — tested at
    /// `BulletClass::DetonateAtCoord @ 0x0046978e`, the only arm there whose
    /// predicate also inspects the target. Dead in stock YR: `rulesmd.ini`
    /// has no live `DirectRocker=` line (its one textual occurrence sits
    /// inside a `;` comment at line 27314), so the arm never fires in stock
    /// play. Kept correct anyway.
    pub direct_rocker: bool,
    /// Spawns tiberium/ore on impact. `WarheadTypeClass+0x148`, written by
    /// `WarheadTypeClass::ReadINI` @ `0x0075d570` from the key string at
    /// `0x00817278`.
    pub tiberium: bool,
    /// Bright flash on detonation. `WarheadTypeClass+0x150`, written by
    /// `WarheadTypeClass::ReadINI` @ `0x0075d60c` from the key string at
    /// `0x00847dd0`.
    pub bright: bool,
    /// `CLDisableRed=` / `CLDisableGreen=` / `CLDisableBlue=`
    /// (`WarheadTypeClass+0x151..+0x153`, `ReadBool` at `0x0075D621`,
    /// `0x0075D63B`, `0x0075D655`; the constructor zeroes all three at
    /// `0x0075CFA1..0x0075CFAD`): a Bright detonation's light drops that
    /// channel (flags 2 / 4 / 8).
    pub cl_disable_red: bool,
    pub cl_disable_green: bool,
    pub cl_disable_blue: bool,
    /// Positive values override the damage-derived transient combat-light size.
    /// Parsed through native `ReadDouble`, so `40%` is the chopped double just
    /// below 0.4. `WarheadTypeClass+0x13C` is a float (ReadDouble at
    /// `0x0075d496`, `FSTP float ptr` at `0x0075d49b`, key string
    /// `0x00847e44`) that native narrows again, to `0x3ECCCCCC` for `40%`;
    /// VERA keeps the double. Retail `[IonWH]`'s light size is 25 either way;
    /// a modded size whose product with 63 lands on an integer could differ by
    /// one (presentation only).
    pub combat_light_size_f64: f64,
    /// `ProneDamage=` (`WarheadTypeClass+0xF8`, ReadDouble at `0x0075D999`,
    /// `FSTP qword` at `0x0075D9A4`; the constructor stores 1.0 at
    /// `0x0075CEE4..0x0075CEEB`): the double InfantryClass::ReceiveDamage
    /// scales a prone infantryman's raw damage by before the shared
    /// Foot/Techno/Object receiver. `50%` is 0.5; `70%` chops to 0.7's own
    /// double and `80%` to the one below 0.8, each one ulp under the
    /// nearest-rounded product.
    pub prone_damage_f64: f64,
    /// Instantly destroys any wall. `WarheadTypeClass+0x145`, written by
    /// `WarheadTypeClass::ReadINI` @ `0x0075d522` from the key string at
    /// `0x00847e1c`. (`+0x151` is `CLDisableRed=`, not this.)
    pub wall_absolute_destroyer: bool,
    /// Chrono legionnaire erase effect. `WarheadTypeClass+0x15A` (ReadINI
    /// `0x0075D871`, key string `0x00817168`), tested by the detonation chain
    /// at `BulletClass::DetonateAtCoord @ 0x00469423`.
    pub temporal: bool,
    /// Changes target's locomotor (magnetron). `WarheadTypeClass+0x15B`
    /// (ReadINI `0x0075D87C`), read by
    /// `TechnoClass::What_Weapon_Should_I_Use @ 0x006F352E` and by the
    /// detonation's locomotor arm (`BulletClass::DetonateAtCoord @
    /// 0x004694CB`, `sim::locomotor_lift`).
    pub is_locomotor: bool,
    /// `Locomotor=`: the class an `IsLocomotor=` hit installs on its victim.
    /// `WarheadTypeClass+0x15C`, read at `0x0075D88F` (key string
    /// `0x0084444C`) by `INIClass::ReadCLSID @ 0x00527920` (`char[128]`,
    /// trimmed), whose default is the field's constructor value: the Teleport
    /// GUID copied from `0x007E9A90` at `0x0075CFE8`. An absent or unparseable
    /// value keeps it ([`resolve_installed_kind`]). Stock `LocomotorBeam`
    /// names the Jumpjet.
    ///
    /// [`resolve_installed_kind`]: crate::rules::locomotor_type::resolve_installed_kind
    pub locomotor: crate::rules::locomotor_type::LocomotorKind,
    /// Whether a Phobos semantic alias selected [`Self::locomotor`]. The
    /// `RuleSet` clears it to the constructor seed when Phobos is off.
    pub locomotor_alias: bool,
    /// Terror drone / attack dog / squid attach. `WarheadTypeClass+0x159`
    /// (ReadINI `0x0075D84E`, key string `0x0081717C`), tested by the
    /// detonation chain at `BulletClass::DetonateAtCoord @ 0x004693d3`.
    pub parasite: bool,
    /// Psychedelic (berserk) effect. `WarheadTypeClass+0x16D` (ReadINI
    /// `0x0075D8FB`, key string `0x00847D30`). Not a detonation-chain arm.
    pub psychedelic: bool,
    /// Crazy ivan bomb attach. `WarheadTypeClass+0x157` (ReadINI
    /// `0x0075D823`, key string `0x0081BD60`), tested by the detonation chain
    /// at `BulletClass::DetonateAtCoord @ 0x00469343`.
    pub ivan_bomb: bool,
    /// Yuri mind control. `WarheadTypeClass+0x155` (ReadINI `0x0075D7E0`, key
    /// string `0x0081BBC8`), tested first in the detonation chain at
    /// `BulletClass::DetonateAtCoord @ 0x00469211`.
    pub mind_control: bool,
    /// Poison damage. `WarheadTypeClass+0x156` (ReadINI `0x0075D800`, key
    /// string `0x00847D58`).
    pub poison: bool,
    /// Calls in airstrike. `WarheadTypeClass+0x16C` (ReadINI `0x0075D8F0`),
    /// read by `TechnoClass::What_Weapon_Should_I_Use @ 0x006F3481`.
    pub airstrike: bool,
    /// Phobos `AirstrikeTargets=`: which target kinds an `Airstrike=` warhead
    /// may designate. Default `buildings`. The value is retained even when
    /// Phobos is off; `RuleSet::phobos()` decides whether it acts.
    pub airstrike_targets: crate::rules::airstrike_targets::AirstrikeTargets,
    /// Radiation contamination. `WarheadTypeClass+0x177`, written by
    /// `WarheadTypeClass::ReadINI` @ `0x0075d9c7` from the key string at
    /// `0x00839e80`. (`+0x179` is `AffectsAllies=`, not this.)
    pub radiation: bool,
    /// Squid finishing move — kills a weakened victim outright instead of
    /// dealing the parasite's per-cycle damage. `WarheadTypeClass+0x174`
    /// (ReadINI `0x0075D949`, key string `0x00847D10`); consumed by the
    /// ParasiteClass squid grapple `0x006297F0` (run from ParasiteClass AI
    /// `0x00629FD0`), not by the detonation chain.
    pub culling: bool,
    /// Frames a parasite hit paralyzes its victim. `WarheadTypeClass+0x170`
    /// (ReadInteger at `0x0075D92A`, key string `0x00847D18`); ParasiteClass
    /// AI restarts the victim's Foot+6A0 timer with it on every bite/grapple.
    pub paralyzes: i32,
    /// `Sonic=` (`WarheadTypeClass+0x14B`, ReadINI `0x0075D5A4`, key string
    /// `0x00847DF0`). FootClass ReceiveDamage `0x004D7330` ejects a parasite
    /// from a victim hit by a Sonic warhead.
    pub sonic: bool,
    /// Spy disguise warhead. `WarheadTypeClass+0x175` (ReadINI `0x0075D969`,
    /// key string `0x00847D00`), tested by the detonation chain at
    /// `BulletClass::DetonateAtCoord @ 0x00469a03`.
    pub makes_disguise: bool,
    /// Tesla Trooper charging a Tesla Coil. `WarheadTypeClass+0x158` (ReadINI
    /// `0x0075D82E`, key string `0x00847D48`), read by
    /// `TechnoClass::What_Weapon_Should_I_Use @ 0x006F361F` and tested by the
    /// detonation chain at `BulletClass::DetonateAtCoord @ 0x0046937a`.
    pub electric_assault: bool,
    /// Phobos `ElectricAssaultLevel=`, the charge layers this warhead adds
    /// when it refreshes an `Overpowerable` building's charger entry. Native
    /// Phobos reads it on every ElectricAssault warhead; the stock path uses
    /// one layer per retained charger. Default 1.
    pub electric_assault_level: i32,
    /// Engineer defuse kit. `WarheadTypeClass+0x16E` (ReadINI `0x0075D91B`,
    /// key string `0x00847D24`), tested by the detonation chain at
    /// `BulletClass::DetonateAtCoord @ 0x004699ca`.
    pub bomb_disarm: bool,
    /// Spawns the descending half of a nuke at the target cell.
    /// `WarheadTypeClass+0x176` (ReadINI `0x0075D983`, key string
    /// `0x00847CF4`), tested last in the detonation chain at
    /// `BulletClass::DetonateAtCoord @ 0x00469a2c`.
    pub nuke_maker: bool,
    /// `EMEffect=`, a bool at `WarheadTypeClass+0x154`: `ReadBool` at
    /// `0x0075D7C1` with the field as default, which the constructor zeroes
    /// (`0x0075CFB3`). The bullet's impact resolution skips its last snaps
    /// for it (`0x00468E9F`). The one stock `EMEffect=yes`, `[EMPuls]`, is
    /// mounted by no stock weapon.
    pub em_effect: bool,
    /// Tiberian Sun's `LimpetFactor=` (docs/en/ts-limpets.md): the speed a
    /// limpeted vehicle loses, in percent. Firestorm 2.0
    /// `WarheadTypeClass::Read_INI @ 0x0066EE30` reads it on every pass
    /// (`0x0066F15B..0x0066F19F`) through `INIClass::Get_Double @ 0x004DD970`
    /// (gamemd's ReadDouble: `35%` is 0.35), defaulted to the current int,
    /// and truncates it with `__ftol @ 0x006B2020` into WarheadType+0xCC; the
    /// constructor zeroes it (`0x0066EBA4`). Any nonzero value turns a shot
    /// into a limpet attach (`sim::limpet`), so `35%` truncates to 0 and
    /// fires as an ordinary bullet.
    pub limpet_factor: i32,
    /// Tiberian Sun Firestorm's web keys (`docs/en/ts-webs.md`), projected from
    /// the Rules passes. `None` is the constructor's: not `Webby=`.
    pub web: Option<WarheadWeb>,

    // --- List fields ---
    /// `[VoxelAnims]` type names thrown on detonation.
    ///
    /// gamemd-derived: `WarheadTypeClass::ReadINI` "DebrisTypes" @ `0x0075DAF5`
    /// -> warhead `+0x18C`, resolved through the `VoxelAnimTypeClass` name
    /// lookup at `0x0074B960`, which answers null for `none` and `<none>`.
    /// These are voxel-anim types, NOT AnimTypes. Only the ordered Rules
    /// processor reads the key; `RuleSet` publishes its list.
    ///
    /// Stock Smashing (Brute Smash/SmashE) and TRexWH author MinDebris1 /
    /// MaxDebris3, with no typed entries: Bullet469D06..469EBA uses the
    /// fallback General.MetallicDebris SHP path on each admitted hit. This
    /// differs from TechnoType debris, which belongs to the death receiver.
    ///
    /// `combat::world_receiver`'s `emit_warhead_debris` owns both arms after
    /// their one budget: a nonempty list throws its VoxelAnims through the
    /// typed selector Techno deaths share (`throw_typed_debris`,
    /// `0x00469D40..0x00469E18`), an empty one the MetallicDebris SHPs.
    /// General Airburst child emission (`0x00469EBA..0x0046A28A`) is a
    /// separate later mechanism.
    pub debris_types: Vec<String>,
    /// Derived: `debris_types` as the RuleSet that holds the warhead
    /// resolved it (`RuleSet::resolve_handles`).
    resolved_debris: crate::rules::ruleset::ResolvedDebris,
    /// Per-type debris count cap.
    ///
    /// gamemd-derived: `WarheadTypeClass::ReadINI` "DebrisMaximums" @
    /// `0x0075DCFC` -> warhead `+0x1A8`.
    pub debris_maximums: Vec<i32>,
    /// Lower bound on the debris count.
    ///
    /// gamemd-derived: `WarheadTypeClass::ReadINI` "MinDebris" @ `0x0075DAAB`
    /// -> warhead `+0x1C8`, clamped up to 0 at `0x0075DAC6`.
    pub min_debris: i32,
    /// Upper bound on the debris count.
    ///
    /// gamemd-derived: `WarheadTypeClass::ReadINI` "MaxDebris" @ `0x0075DA95`
    /// -> warhead `+0x1C4`. Native RAISES this to `min_debris` when it is
    /// lower (`0x0075DAE0`); it never lowers `min_debris` to meet it.
    pub max_debris: i32,
    /// Kratos `ShowMeTheMoney` (`WarheadTypeExt::TypeData`): the attacking
    /// house gains this many credits at every `MapClass::DamageArea` entry
    /// (`0x00489280`, hook `0x489280`). A negative value takes credits away.
    pub show_me_the_money: i32,
    /// Phobos `WarheadTypeExt::Nonprovocative` (`Valueable<bool>`, default
    /// false): suppress EVA/radar alerts, AI defense responses, whiner team
    /// reports and retaliation triggered by this warhead, without changing
    /// the damage dealt. Read through the Phobos switch and applied only while
    /// it is on.
    nonprovocative: bool,
    /// Phobos `WarheadTypeExt::MindControl_ThreatDelay`
    /// (`MindControl.ThreatDelay=`, `Nullable<int>`): overrides
    /// `[General] MindControl.ThreatDelay=` for a victim this warhead captures;
    /// `Some(0)` disables the delay even when the global is nonzero.
    mind_control_threat_delay: Option<i32>,
    /// Phobos `WarheadTypeExt::AllowDamageOnSelf` (`Nullable<bool>`): this
    /// warhead may deal damage and damage-adjacent effects to the object that
    /// fired it even when that object's type keeps `DamageSelf=no`.
    /// `Explosion_Damage_DamageSelf @ 0x004896EC` skips the area-list source
    /// exclusion, `BuildingClass_ReceiveDamage_DamageSelf @ 0x0044224F` skips
    /// the building wrapper's self return, and
    /// `MapClass_DamageArea_AirDamageSelfFix @ 0x00489416` applies the same
    /// rule to the airborne phase. `None` falls back to
    /// [`crate::rules::ruleset::RuleSet::allow_damage_on_self_for`]'s
    /// `[General] AllowDamageOnSelf` value. The key is read in every build
    /// and only applied while the Phobos switch is on.
    allow_damage_on_self: Option<bool>,
    /// Phobos `WarheadTypeExt::DecloakDamagedTargets` (`Nullable<bool>`): a
    /// surviving object this warhead damages calls native
    /// `StartUncloaking(0)` (`TechnoClass::ReceiveDamage @ 0x0070281D`) only
    /// when this is true. `None` falls back to
    /// [`crate::rules::ruleset::RuleSet::decloak_damaged_targets_for`]'s
    /// `[General] DecloakDamagedTargets` value. The key is read in every build
    /// and only applied while the Phobos switch is on.
    decloak_damaged_targets: Option<bool>,
    /// Phobos `WarheadTypeExt::ShakeIsLocal` (`Nullable<bool>`): when true,
    /// `BulletClass::DetonateAtCoord` skips its shake block (including both
    /// Main RNG draws) unless the detonation point is inside the local
    /// tactical view. `None` falls back to
    /// [`crate::rules::ruleset::RuleSet::shake_is_local_for`]'s
    /// `[General] ShakeIsLocal` value. The key is read in every build and only
    /// applied while the Phobos switch is on.
    shake_is_local: Option<bool>,
    /// Phobos `WarheadTypeExt::DebrisAnims` (`NullableVector<AnimTypeClass*>`):
    /// `Some` replaces `[General] MetallicDebris` for the warhead's SHP debris
    /// arm; `None` (absent, blank or `<default>`) inherits the global list.
    /// Names resolve when used: an unknown token is dropped, so a present list
    /// with no valid name throws nothing. Read in every build through the
    /// Phobos switch and applied only while it is on.
    debris_anims: Option<Vec<String>>,
    /// Phobos `WarheadTypeExt::Debris.Conventional` (`Nullable<bool>`): when
    /// true, a detonation on a water cell skips the whole debris block. `None`
    /// falls back to [`crate::rules::ruleset::RuleSet::debris_conventional_for`]'s
    /// `[General] Debris.Conventional` value.
    debris_conventional: Option<bool>,
    /// Phobos `WarheadTypeExt::DebrisTypes.Limit` (`Nullable<bool>`): `Some`
    /// ends the typed loop after one pass when true and restarts it when false;
    /// `None` inherits `typed_debris_count(...) > 1`.
    debris_types_limit: Option<bool>,
    /// Phobos `WarheadTypeExt::DebrisMinimums` (`ValueableVector<int>`): the
    /// per-entry floor of the typed debris loop, repeating its last entry past
    /// the end. Empty means zero.
    debris_minimums: Vec<i32>,
    /// Phobos `WarheadTypeExt::Rocker.AmplitudeMultiplier`
    /// (`Valueable<double>`, default 1.0): scales the damage/override-derived
    /// area rocker force before the native 4.0 cap. Read in every build and
    /// applied only while the Phobos switch is on.
    rocker_amplitude_multiplier: f64,
    /// Phobos `WarheadTypeExt::Rocker.AmplitudeOverride` (`Nullable<int>`):
    /// `Some` replaces the bullet damage passed to the area rocker force
    /// calculation; `None` keeps the damage. Read in every build and applied
    /// only while the Phobos switch is on.
    rocker_amplitude_override: Option<i32>,
    /// Phobos `WarheadTypeExt::Temporal.ApplyVersus` (`Nullable<bool>`):
    /// `Some` overrides `[CombatDamage] Temporal.ApplyVersus`; `None` inherits.
    temporal_apply_versus: Option<bool>,
    /// Phobos `WarheadTypeExt::Temporal.ApplyMultiplier` (`Nullable<bool>`):
    /// `Some` overrides `[CombatDamage] Temporal.ApplyMultiplier`; `None`
    /// inherits.
    temporal_apply_multiplier: Option<bool>,
    /// Phobos `WarheadTypeExt::Psychedelic.StackingMode`
    /// (`Nullable<PsychedelicStackingMode>`): `Some` overrides
    /// `[CombatDamage] Psychedelic.StackingMode`; `None` inherits.
    psychedelic_stacking_mode: Option<crate::rules::phobos_psychedelic::PsychedelicStackingMode>,
    /// Phobos `WarheadTypeExt::Damage.Deployed` (`Valueable<double>`, default
    /// 1.0): the multiplier for a deployed Infantry target in the Temporal
    /// chain hook. Phobos reads its own copy of this Ares-owned key.
    phobos_damage_deployed: f64,
    /// Phobos `WarheadTypeExt::Parasite.ParticleSystem`
    /// (`Nullable<ParticleSystemTypeClass*>`): `Some` names the registered
    /// ParticleSystem constructed by the non-culling parasite bite, replacing
    /// `[CombatDamage] DefaultSparkSystem`; `None` inherits the default.
    /// `<default>`, `none` and `<none>` clear the override; unknown names fail
    /// the read and retain the prior pass's value. Retained by the ordered
    /// Process state and projected onto the final RuleSet.
    parasite_particle_system: Option<String>,
    /// Phobos `WarheadTypeExt::Parasite.DisableParticleSystem`
    /// (`Nullable<bool>`): `Some` overrides
    /// `[CombatDamage] Parasite.DisableParticleSystem`; `None` inherits it.
    parasite_disable_particle_system: Option<bool>,
    /// Phobos `WarheadTypeExt::Parasite.CullingTarget`
    /// (`Valueable<AffectedTarget>`, default `infantry`): the victim classes
    /// that take the instant-kill culling arm instead of the ordinary bite.
    parasite_culling_target: crate::rules::phobos_crit::AffectedTarget,
    /// Phobos `WarheadTypeExt::Parasite.GrappleAnim`
    /// (`NullableIdx<AnimTypeClass>`): outer `None` inherits
    /// `[AudioVisual] Parasite.GrappleAnim`; `Some(None)` is an explicit
    /// `none` (suppresses the animation); `Some(Some(name))` names a registered
    /// animation. Unknown names fail the read and retain the prior pass's
    /// value. Retained by the ordered Process state and projected onto the
    /// final RuleSet.
    parasite_grapple_anim: Option<Option<String>>,
    /// Phobos `WarheadTypeExt::CombatLightDetailLevel` (`Nullable<int>`): the
    /// lowest game detail level at which this warhead's flash may be created;
    /// `None` inherits `[AudioVisual] CombatLightDetailLevel`.
    combat_light_detail_level: Option<i32>,
    /// Phobos `WarheadTypeExt::CombatLightDetailLevel_CheckColored`
    /// (`Nullable<bool>`): whether colored flashes of this warhead obey the
    /// detail threshold; `None` inherits
    /// `[AudioVisual] CombatLightDetailLevel.CheckColored`.
    combat_light_detail_level_check_colored: Option<bool>,
    /// Phobos `WarheadTypeExt::CombatLightChance` (`Valueable<double>`,
    /// default 1.0): fraction of this warhead's flashes that are created. The
    /// check draws `Randomizer::Global` once per warhead flash while the
    /// Phobos switch is on, even at the default 1.0.
    combat_light_chance: f64,
    /// Phobos `WarheadTypeExt::CLIsBlack` (`Valueable<bool>`, default
    /// **false**): the flash replaces all color-disable flags with
    /// `SpotlightFlags::NoColor` (1, the Iron Curtain flash).
    cl_is_black: bool,
    /// Phobos warhead shield overrides (`Shield.Penetrate`,
    /// `Shield.AffectTypes`, `Shield.Penetrate.Types`, absorb/pass and
    /// received-damage bounds). Phobos `WarheadTypeExt` reads them after the
    /// stock keys; a build without the capability carries only the defaults.
    pub shield: crate::rules::phobos_shields::ShieldWarheadRules,
    /// Phobos `WarheadTypeExt`'s `Crit.*` block, read in `LoadFromINI` order.
    pub crit: crate::rules::phobos_crit::CritRules,
    /// Phobos `WarheadTypeExt::Jumpjet*`: overrides for an `IsLocomotor=`
    /// warhead whose installed locomotor is Jumpjet.
    pub jumpjet_override: crate::rules::jumpjet_params::JumpjetOverride,
    /// Phobos `WarheadTypeExt::MindControl_Anim` (`MindControl.Anim=`): the
    /// ring animation this warhead gives a captured object; `None` uses
    /// `[CombatDamage] ControlledAnimationType`.
    pub mind_control_anim: Option<String>,
    /// Phobos AttachEffect attach/remove lists and the reflected-damage
    /// suppressor this warhead carries.
    pub attach_effect: WarheadAttachEffectRules,
    /// Phobos `WarheadTypeExt::AffectsGround`/`AffectsAir` (`Body.cpp:413..414`,
    /// `Valueable<bool>` default true): `CanAffectTarget`'s air/ground split.
    pub affects_ground: bool,
    pub affects_air: bool,
    /// Phobos `AffectsBelowPercent=`/`AffectsAbovePercent=`.
    pub affects_below_percent: f64,
    pub affects_above_percent: f64,
    /// Phobos `AffectsVeterancy=`.
    pub affects_veterancy: crate::rules::phobos_airburst::AffectedVeterancy,
    /// Phobos `AffectsInvokerOnly=` and its modifiers.
    pub affects_invoker_only: bool,
    pub affects_invoker_only_reverse: bool,
    pub affects_invoker_only_ignore_invoker_state: Option<bool>,
    /// Phobos `WarheadTypeExt::RemoveDisguise` (`Valueable<bool>`, default
    /// false): strips a target's disguise when the warhead hits it.
    pub remove_disguise: bool,
    /// Phobos `WarheadTypeExt::RemoveMindControl` (`Valueable<bool>`, default
    /// false): frees a normally mind-controlled target on hit.
    pub remove_mind_control: bool,
    /// Phobos `WarheadTypeExt::RemoveMindControl_Silent` (`Nullable<bool>`):
    /// `None` inherits `[AudioVisual] RemoveMindControl.Silent`.
    pub remove_mind_control_silent: Option<bool>,
    /// Phobos `WarheadTypeExt::CanKill` (`Valueable<bool>`, default true):
    /// when false a hit leaves the target at least 1 health, as does an
    /// AttachEffect `Unkillable` target.
    pub can_kill: bool,
    /// Phobos `RemoveParasite` (`Nullable<bool>`): `None` removes parasites
    /// only on negative raw damage; set to `no` keeps them, set to `yes`
    /// removes them for any hit.
    pub remove_parasite: Option<bool>,
    /// Phobos `RemoveParasite.Allow` / `.Disallow`: parasite type names that
    /// the removal admits or refuses.
    pub remove_parasite_allow: Vec<String>,
    pub remove_parasite_disallow: Vec<String>,
    /// Phobos `CellSpread.Cylinder=`: measure CellSpread horizontally, ignoring
    /// the target's height above the impact.
    pub cell_spread_cylinder: bool,
    /// Phobos `ChangeOwner=` group (`Detonate.cpp:498..532`).
    pub change_owner: bool,
    pub change_owner_set_as_mind_control: bool,
    pub change_owner_mind_control_anim: Option<String>,
    /// Phobos `BuildingSell=` / `BuildingUndeploy=` group.
    pub building_sell: bool,
    pub building_sell_ignore_unsellable: bool,
    pub building_undeploy: bool,
    pub building_undeploy_leave: bool,
    /// Phobos `PreventCrewEscape` / `PreventPassengerEscape` /
    /// `PreventOccupantEscape`.
    pub prevent_crew_escape: bool,
    pub prevent_passenger_escape: bool,
    pub prevent_occupant_escape: bool,
    /// Phobos `PenetratesIronCurtain` / `PenetratesForceShield`.
    pub penetrates_iron_curtain: Option<bool>,
    pub penetrates_force_shield: Option<bool>,
    pub taunt: bool,
    pub reverse_engineer: bool,
    /// Phobos `TransactMoney` and its display keys.
    pub transact_money: i32,
    pub transact_money_display: bool,
    pub transact_money_display_houses: crate::rules::phobos_shields::AffectedHouse,
    pub transact_money_display_at_firer: bool,
    pub transact_money_display_offset: [i32; 2],
    /// Phobos `NotHuman.DeathSequence` (`Valueable<int>`, default -1).
    pub not_human_death_sequence: i32,
    /// Phobos `LaunchSW` and its display/mode keys.
    pub launch_sw: Vec<i32>,
    pub launch_sw_real_launch: bool,
    pub launch_sw_ignore_inhibitors: bool,
    pub launch_sw_ignore_designators: bool,
    pub launch_sw_display_money: bool,
    pub launch_sw_display_money_houses: crate::rules::phobos_shields::AffectedHouse,
    pub launch_sw_display_money_offset: [i32; 2],
    /// Phobos `SpawnsCrate.Type` / `SpawnsCrate0.Type` lists; stored as the
    /// native `[Powerups]` slot indices and their paired weights.
    pub spawns_crate_types: Vec<u8>,
    pub spawns_crate_weights: Vec<i32>,
    /// Phobos `KillWeapon` group.
    pub kill_weapon: Option<String>,
    pub kill_weapon_on_firer: Option<String>,
    pub kill_weapon_affects_house: crate::rules::phobos_shields::AffectedHouse,
    pub kill_weapon_on_firer_affects_house: crate::rules::phobos_shields::AffectedHouse,
    pub kill_weapon_affects_target: crate::rules::phobos_crit::AffectedTarget,
    pub kill_weapon_on_firer_affects_target: crate::rules::phobos_crit::AffectedTarget,
    /// Phobos `AffectsUnderground`.
    pub affects_underground: bool,
    /// Phobos `Convert0.From` / `Convert0.To` / `Convert0.AffectsHouse` pairs.
    pub convert_pairs: Vec<ConvertPair>,
    /// Phobos `Reveal` (`Valueable<int>`, default 0).
    pub reveal: i32,
    /// Phobos `MergeBuildingDamage` (`Nullable<bool>`, default false).
    pub merge_building_damage: Option<bool>,
    /// Phobos `ReturnWarhead` group.
    pub return_warhead: Option<String>,
    pub return_warhead_damage: i32,
    pub return_warhead_chance: f64,
    pub return_warhead_full_detonation: bool,
    pub return_warhead_affects_target: crate::rules::phobos_crit::AffectedTarget,
    pub return_warhead_affects_house: crate::rules::phobos_shields::AffectedHouse,
    /// Phobos `DetonateOnAllMapObjects` group.
    pub detonate_on_all_map_objects: bool,
    pub detonate_on_all_map_objects_full: bool,
    pub detonate_on_all_map_objects_require_verses: bool,
    pub detonate_on_all_map_objects_affects_target: crate::rules::phobos_crit::AffectedTarget,
    pub detonate_on_all_map_objects_affects_house: crate::rules::phobos_shields::AffectedHouse,
    pub detonate_on_all_map_objects_affect_types: Vec<String>,
    pub detonate_on_all_map_objects_ignore_types: Vec<String>,
    /// Phobos `CreateGap` (`Body.cpp:180`, default 0).
    pub create_gap: i32,
    /// Phobos `UnlimboDetonate` group (`Body.cpp:448..451`).
    pub unlimbo_detonate: bool,
    pub unlimbo_detonate_force_location: bool,
    pub unlimbo_detonate_keep_target: bool,
    pub unlimbo_detonate_keep_selected: bool,
    /// Phobos `PenetratesTransport` group (`Body.cpp:465..470`).
    pub penetrates_transport_level: i32,
    pub penetrates_transport_pass_through: f64,
    pub penetrates_transport_fatal_rate: f64,
    pub penetrates_transport_damage_multiplier: f64,
    pub penetrates_transport_damage_all: bool,
    pub penetrates_transport_clean_sound: Option<String>,
    /// Phobos `EffectsRequireVerses` (`Body.cpp:522`, default true): the
    /// per-target pass skips a target whose armor this warhead's Verses zero.
    pub effects_require_verses: bool,
    /// Phobos `ApplyPerTargetEffectsOnDetonate` (`Body.cpp:442`,
    /// `Nullable<bool>`); `None` inherits `[CombatDamage]`.
    pub apply_per_target_effects_on_detonate: Option<bool>,
    /// Phobos `SuppressRevengeWeapons=` (`Valueable<bool>`, default false):
    /// a killing hit with this warhead fires no target RevengeWeapon.
    pub suppress_revenge_weapons: bool,
    /// Phobos `SuppressRevengeWeapons.Types=` (`ValueableVector<
    /// WeaponTypeClass*>`, default empty): revenge weapon names suppressed;
    /// empty suppresses every revenge weapon.
    pub suppress_revenge_weapon_types: Vec<String>,
    /// Phobos animation-list enhancement settings (`AnimList.*`,
    /// `SplashList.*`, `CreateAnimsOnZeroDamage`, `Conventional.IgnoreUnits`).
    /// Read in every build; applied only while the Phobos switch is on.
    pub phobos_anim: crate::rules::phobos_warhead_anim::PhobosWarheadAnimRules,
    /// Kratos `AttachEffectTypes`/`AttachEffectChances`/`AttachToSource`/
    /// `GetEffectTypes`/`GetEffectChances`/`AttachFullAirspace` and the
    /// warhead attachment flags (`WarheadTypeExt::TypeData`).
    pub kratos_attach_effect: crate::rules::kratos_attach_effect::KratosAeWarhead,
    /// Kratos `DamageText.*` resolved against the global `[AudioVisual]`
    /// settings and this warhead's `InfDeath=` group.
    pub kratos_damage_text: crate::rules::kratos_damage_text::DamageTextData,
}

/// Tiberian Sun Firestorm's web keys of one warhead (`docs/en/ts-webs.md`).
/// gamemd reads none of them; Firestorm 2.0 `WarheadTypeClass::Read_INI`
/// `0x0066EE30` reads them through `INIClass::Get_Bool` `0x004DE0C0` and
/// `Get_Int` `0x004DD0C0`, the same readers as gamemd's `ReadBool` and
/// `ReadInt`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct WarheadWeb {
    /// `Webby=` (WarheadType `+0xD5`): a detonation webs infantry instead of
    /// doing area damage.
    pub webby: bool,
    /// `WebDuration=` (`+0xC0`), frames.
    pub duration: i32,
    /// `WebDurationVariation=` (`+0xC4`), frames either side of the duration.
    pub duration_variation: i32,
    /// `WebRadius=` (`+0xC8`), cells.
    pub radius: i32,
}

impl WarheadWeb {
    /// Constructor `0x0066EB10`: `Webby` false (`0x0066EBB6`), `WebDuration`
    /// 300 (`0x0066EB86`), `WebDurationVariation` 25 (`0x0066EB90`) and
    /// `WebRadius` 2 (`0x0066EB9A`).
    pub const CONSTRUCTED: Self = Self {
        webby: false,
        duration: 300,
        duration_variation: 25,
        radius: 2,
    };

    /// One Rules pass of `Read_INI` `0x0066F0FE..0x0066F15B`: `Webby` with its
    /// current value as default, then, only when the value it now holds is
    /// true (`0x0066F10B`), the three numbers with theirs. `None` stands for
    /// the constructor's values, so a game without webs keeps no state.
    pub fn read_pass(current: Option<Self>, section: &IniSection) -> Option<Self> {
        let mut web = current.unwrap_or(Self::CONSTRUCTED);
        web.webby = section.read_bool("Webby", web.webby);
        if web.webby {
            web.duration = section.read_int("WebDuration", web.duration);
            web.duration_variation =
                section.read_int("WebDurationVariation", web.duration_variation);
            web.radius = section.read_int("WebRadius", web.radius);
        }
        (web != Self::CONSTRUCTED).then_some(web)
    }
}

/// Phobos `TypeConvertGroup` entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConvertPair {
    pub from_types: Vec<String>,
    pub to_type: String,
    pub affects_house: crate::rules::phobos_shields::AffectedHouse,
}

fn read_convert_pair(
    section: &IniSection,
    prefix: &str,
    default_house: crate::rules::phobos_shields::AffectedHouse,
) -> Option<ConvertPair> {
    let to_type = section.read_name(&format!("{prefix}.To"), 0x100)?;
    if to_type.is_empty() {
        return None;
    }
    let from_types = section
        .read_list(&format!("{prefix}.From"), 2048)
        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
        .unwrap_or_default();
    let mut affects_house = default_house;
    for suffix in ["AffectedHouses", "AffectsHouse"] {
        if let Some(raw) = section.read_name(&format!("{prefix}.{suffix}"), 0x100)
            && let Some(parsed) = crate::rules::phobos_shields::AffectedHouse::parse(raw)
        {
            affects_house = parsed;
        }
    }
    Some(ConvertPair {
        from_types,
        to_type: to_type.to_owned(),
        affects_house,
    })
}

/// Phobos `WarheadTypeExt::Convert_Pairs`: numbered `Convert0.*` pairs until
/// the first one without `.To`, then legacy `Convert.From/To/AffectsHouse`
/// overriding the first pair or appending when the list is empty.
fn read_convert_pairs(section: &IniSection) -> Vec<ConvertPair> {
    let default_house = crate::rules::phobos_shields::AffectedHouse::ALL;
    let mut pairs = Vec::new();
    for index in 0usize.. {
        let prefix = format!("Convert{index}");
        let Some(pair) = read_convert_pair(section, &prefix, default_house) else {
            break;
        };
        pairs.push(pair);
    }
    if let Some(legacy) = read_convert_pair(section, "Convert", default_house) {
        if pairs.is_empty() {
            pairs.push(legacy);
        } else {
            pairs[0] = legacy;
        }
    }
    pairs
}

/// Phobos `Valueable<AffectedHouse>` read over deprecated-then-current keys;
/// a valid value replaces the previous one, invalid keeps it.
fn read_affected_house(
    section: &IniSection,
    keys: &[&str],
) -> crate::rules::phobos_shields::AffectedHouse {
    read_affected_house_with_default(
        section,
        keys,
        crate::rules::phobos_shields::AffectedHouse::ALL,
    )
}

fn read_affected_house_with_default(
    section: &IniSection,
    keys: &[&str],
    default: crate::rules::phobos_shields::AffectedHouse,
) -> crate::rules::phobos_shields::AffectedHouse {
    let mut value = default;
    for key in keys {
        if let Some(raw) = section.read_name(key, 0x100)
            && let Some(parsed) = crate::rules::phobos_shields::AffectedHouse::parse(raw)
        {
            value = parsed;
        }
    }
    value
}

/// Phobos `Valueable<AffectedTarget>` read over deprecated-then-current keys.
fn read_affected_target(
    section: &IniSection,
    keys: &[&str],
) -> crate::rules::phobos_crit::AffectedTarget {
    read_affected_target_with_default(
        section,
        keys,
        crate::rules::phobos_crit::AffectedTarget::ALL,
    )
}

fn read_affected_target_with_default(
    section: &IniSection,
    keys: &[&str],
    default: crate::rules::phobos_crit::AffectedTarget,
) -> crate::rules::phobos_crit::AffectedTarget {
    let mut value = default;
    for key in keys {
        if let Some(raw) = section.read_name(key, 0x100)
            && let Some(parsed) = crate::rules::phobos_crit::AffectedTarget::parse(raw)
        {
            value = parsed;
        }
    }
    value
}

/// Phobos `SpawnsCrate0.Type`/`SpawnsCrate.Type` paired with
/// `SpawnsCrate0.Weight`/`SpawnsCrate.Weight`, read until the first missing
/// type.
fn spawns_crate_lists(section: &IniSection) -> (Vec<u8>, Vec<i32>) {
    let mut types = Vec::new();
    let mut weights = Vec::new();
    for index in 0usize.. {
        let indexed_type = format!("SpawnsCrate{index}.Type");
        let mut raw_type = section.read_string(&indexed_type, "", 0x100);
        if index == 0 && raw_type.is_empty() {
            raw_type = section.read_string("SpawnsCrate.Type", "", 0x100);
        }
        if raw_type.is_empty() {
            break;
        }
        types.push(crate::rules::powerups::powerup_from_name(&raw_type) as u8);
        let indexed_weight = format!("SpawnsCrate{index}.Weight");
        let mut raw_weight = section.read_string(&indexed_weight, "", 0x100);
        if index == 0 && raw_weight.is_empty() {
            raw_weight = section.read_string("SpawnsCrate.Weight", "", 0x100);
        }
        let weight = if raw_weight.is_empty() {
            1
        } else {
            crt_atoi(&raw_weight)
        };
        weights.push(weight);
    }
    (types, weights)
}

impl WarheadType {
    /// Phobos `HealthCheck`, derived after each read.
    pub fn health_check(&self) -> bool {
        self.affects_above_percent > 0.0 || self.affects_below_percent < 1.0
    }

    /// Phobos `VeterancyCheck`, derived after each read.
    pub fn veterancy_check(&self) -> bool {
        self.affects_veterancy != crate::rules::phobos_airburst::AffectedVeterancy::ALL
    }

    /// The web keys of a `Webby=` warhead.
    pub fn webby(&self) -> Option<&WarheadWeb> {
        self.web.as_ref().filter(|web| web.webby)
    }
}

/// Phobos `AEAttachInfoTypeClass` as a warhead carries it: the AE lists a
/// detonation applies to every target it reaches, the attach parameters its
/// `Attach` call passes (`hasDelay = false`, so the delay lists never apply),
/// and the reflect suppressor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WarheadAttachEffectRules {
    /// The shared `AEAttachInfoTypeClass` keys; `Attach` passes
    /// `hasDelay = false`.
    pub info: crate::rules::attach_effect::AttachEffectAttachInfo,
    /// `SuppressReflectDamage`: the warhead turns reflection off. With
    /// `.Types`/`.Groups` listed it suppresses only those effects; alone it
    /// suppresses every effect's reflection.
    pub suppress_reflect_damage: bool,
    pub suppress_reflect_damage_types: Vec<String>,
    pub suppress_reflect_damage_groups: Vec<String>,
}

impl Default for WarheadAttachEffectRules {
    /// `AEAttachInfoTypeClass`'s constructor defaults.
    fn default() -> Self {
        Self {
            info: crate::rules::attach_effect::AttachEffectAttachInfo::default(),
            suppress_reflect_damage: false,
            suppress_reflect_damage_types: Vec::new(),
            suppress_reflect_damage_groups: Vec::new(),
        }
    }
}

impl WarheadAttachEffectRules {
    fn from_section(section: &IniSection) -> Self {
        // Every key below belongs to Phobos AttachEffect, so a warhead that
        // carries one turns the runtime switch on.
        let _phobos = crate::rules::ares_switch::phobos_reads();
        Self {
            info: crate::rules::attach_effect::AttachEffectAttachInfo::from_section(section),
            suppress_reflect_damage: section.read_bool("SuppressReflectDamage", false),
            suppress_reflect_damage_types: section
                .read_list("SuppressReflectDamage.Types", 0x800)
                .map(|tokens| tokens.into_iter().map(str::to_string).collect())
                .unwrap_or_default(),
            suppress_reflect_damage_groups: section
                .read_list("SuppressReflectDamage.Groups", 0x800)
                .map(|tokens| tokens.into_iter().map(str::to_string).collect())
                .unwrap_or_default(),
        }
    }

    /// The detonation applies nothing to its targets.
    pub fn is_empty(&self) -> bool {
        self.info.is_empty()
    }
}

impl WarheadType {
    /// `debris_types` as its RuleSet resolved it; reads go through
    /// `RuleSet::warhead_debris_types`, which checks the resolving set.
    pub(crate) fn resolved_debris(&self) -> &crate::rules::ruleset::ResolvedDebris {
        &self.resolved_debris
    }

    /// Store `debris_types` resolved against the current `[VoxelAnims]`.
    pub fn project_resolved_debris(&mut self, debris: crate::rules::ruleset::ResolvedDebris) {
        self.resolved_debris = debris;
    }

    pub fn ares_rules(&self) -> Option<&crate::rules::ares_warhead::AresWarheadRules> {
        self.ares.as_ref()
    }
    pub(crate) fn ares_rules_mut(
        &mut self,
    ) -> Option<&mut crate::rules::ares_warhead::AresWarheadRules> {
        self.ares.as_mut()
    }
    /// The Ares 3.0 damage-modifier group of this warhead's WarheadTypeExt.
    pub fn ares_combat(&self) -> Option<&crate::rules::ares_warhead::WarheadCombatRules> {
        self.ares.as_ref().map(|ares| ares.combat())
    }
    pub(crate) fn bind_ares_rules(
        &mut self,
        rules: Option<&crate::rules::ares_warhead::AresWarheadRules>,
    ) {
        self.ares = rules.cloned();
    }

    /// `InfDeath=`'s constructor value (`0x0075CF14`, the zeroed EBX of
    /// `0x0075CED0`): what a warhead whose sections name no `InfDeath=` keeps.
    pub const DEFAULT_INF_DEATH: i32 = 0;

    /// A warhead read the Ares way holds the retained Ares verses; a stock
    /// read leaves them `None` and uses the original WH+A0 array.
    #[inline]
    pub fn interaction(&self, armor: ArmorId) -> ArmorInteraction {
        match &self.ares_verses {
            Some(verses) => verses.interaction(armor),
            None => ArmorInteraction::retail(crate::util::native_x87::NativeF64Bits::from_bits(
                self.verses_f64[armor.index()].to_bits(),
            )),
        }
    }

    /// WH+149 controls an Infantry passive-target class shortcut. The
    /// installed Ares75DDCC hook skips its native derivation and clears it;
    /// effective extension entries must never reintroduce that shortcut, so
    /// a warhead read the Ares way (it holds Ares verses) never uses it.
    #[inline]
    pub fn uses_medium_wood_target_mask(&self) -> bool {
        self.ares_verses.is_none() && self.verses_f64[4] == 0.0 && self.verses_f64[6] == 0.0
    }

    pub(crate) fn install_ares_verses(&mut self, state: Option<&AresWarheadVerses>) {
        self.ares_verses = state.cloned();
    }

    pub(crate) fn ares_verses_hash_state(&self) -> Option<&AresWarheadVerses> {
        self.ares_verses.as_ref()
    }

    /// Phobos `Nonprovocative`: true suppresses alerts, AI defense responses and
    /// retaliation triggered by this warhead (`Ext/WarheadType/Hooks.cpp`).
    pub fn nonprovocative(&self) -> bool {
        self.nonprovocative
    }

    /// Phobos `MindControl.ThreatDelay=`: the per-warhead override; `None`
    /// falls back to `[General] MindControl.ThreatDelay=`.
    pub fn mind_control_threat_delay(&self) -> Option<i32> {
        self.mind_control_threat_delay
    }

    /// Test-only override for fixtures built from retail rules.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nonprovocative_for_test(&mut self, value: bool) {
        self.nonprovocative = value;
    }

    /// Test-only override for fixtures built from retail rules.
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_mind_control_threat_delay_for_test(&mut self, value: Option<i32>) {
        self.mind_control_threat_delay = value;
    }

    /// Phobos `AllowDamageOnSelf`: `Some` is the authored per-warhead value;
    /// `None` falls back to the `[General]` global.
    pub fn allow_damage_on_self(&self) -> Option<bool> {
        self.allow_damage_on_self
    }

    /// Phobos `DecloakDamagedTargets`: `Some` is the authored per-warhead
    /// value; `None` falls back to the `[General]` global.
    pub fn decloak_damaged_targets(&self) -> Option<bool> {
        self.decloak_damaged_targets
    }

    /// Phobos `ShakeIsLocal`: `Some` is the authored per-warhead value; `None`
    /// falls back to the `[General]` global.
    pub fn shake_is_local(&self) -> Option<bool> {
        self.shake_is_local
    }

    /// Phobos `DebrisAnims`: `Some` is the authored raw animation-name list
    /// (possibly resolving to no existing type); `None` inherits
    /// `[General] MetallicDebris`.
    pub fn debris_anims(&self) -> Option<&[String]> {
        self.debris_anims.as_deref()
    }

    /// Phobos `Debris.Conventional`: `Some` is the authored per-warhead value;
    /// `None` falls back to the `[General]` global.
    pub fn debris_conventional(&self) -> Option<bool> {
        self.debris_conventional
    }

    /// Phobos `DebrisTypes.Limit`: `Some` is the authored per-warhead value;
    /// `None` inherits whether `typed_debris_count(...) > 1`.
    pub fn debris_types_limit(&self) -> Option<bool> {
        self.debris_types_limit
    }

    /// Phobos `DebrisMinimums`: the authored floor list, empty when unset.
    pub fn debris_minimums(&self) -> &[i32] {
        &self.debris_minimums
    }

    /// Phobos `Rocker.AmplitudeMultiplier=`.
    pub fn rocker_amplitude_multiplier(&self) -> f64 {
        self.rocker_amplitude_multiplier
    }

    /// Phobos `Rocker.AmplitudeOverride=`: `None` keeps the bullet damage.
    pub fn rocker_amplitude_override(&self) -> Option<i32> {
        self.rocker_amplitude_override
    }

    /// Phobos `Temporal.ApplyVersus=`: `None` inherits the global value.
    pub fn temporal_apply_versus(&self) -> Option<bool> {
        self.temporal_apply_versus
    }

    /// Phobos `Temporal.ApplyMultiplier=`: `None` inherits the global value.
    pub fn temporal_apply_multiplier(&self) -> Option<bool> {
        self.temporal_apply_multiplier
    }

    /// Phobos `Psychedelic.StackingMode=`: `None` inherits the global value.
    pub fn psychedelic_stacking_mode(
        &self,
    ) -> Option<crate::rules::phobos_psychedelic::PsychedelicStackingMode> {
        self.psychedelic_stacking_mode
    }

    /// Phobos's `Damage.Deployed=` copy used by the Temporal chain hook.
    pub fn phobos_damage_deployed(&self) -> f64 {
        self.phobos_damage_deployed
    }

    /// Phobos `Parasite.ParticleSystem`: a registered particle-system name
    /// overriding `[CombatDamage] DefaultSparkSystem`, or `None` to inherit.
    pub fn parasite_particle_system(&self) -> Option<&str> {
        self.parasite_particle_system.as_deref()
    }

    /// Phobos `Parasite.DisableParticleSystem`: `Some` is the authored
    /// per-warhead value; `None` inherits the `[CombatDamage]` global.
    pub fn parasite_disable_particle_system(&self) -> Option<bool> {
        self.parasite_disable_particle_system
    }

    /// Phobos `Parasite.CullingTarget`: victim classes taking the instant-kill
    /// culling branch. Defaults to `infantry` (the stock infantry check).
    pub fn parasite_culling_target(&self) -> crate::rules::phobos_crit::AffectedTarget {
        self.parasite_culling_target
    }

    /// Phobos `Parasite.GrappleAnim`: `Some(None)` is an explicit `none`,
    /// `Some(Some(name))` a registered animation, and `None` inherits
    /// `[AudioVisual] Parasite.GrappleAnim`.
    pub fn parasite_grapple_anim(&self) -> Option<Option<&str>> {
        self.parasite_grapple_anim
            .as_ref()
            .map(|name| name.as_deref())
    }

    /// Project the ordered Process state's retained parasite values onto this
    /// RuleSet warhead.
    pub(crate) fn project_parasite_state(
        &mut self,
        particle_system: Option<String>,
        disable_particle_system: Option<bool>,
        culling_target: crate::rules::phobos_crit::AffectedTarget,
        grapple_anim: Option<Option<String>>,
    ) {
        self.parasite_particle_system = particle_system;
        self.parasite_disable_particle_system = disable_particle_system;
        self.parasite_culling_target = culling_target;
        self.parasite_grapple_anim = grapple_anim;
    }

    /// Phobos `CombatLightDetailLevel`: `None` inherits the global value.
    pub fn combat_light_detail_level(&self, global: i32) -> i32 {
        self.combat_light_detail_level.unwrap_or(global)
    }

    /// Phobos `CombatLightDetailLevel.CheckColored`: `None` inherits the
    /// global value.
    pub fn combat_light_detail_level_check_colored(&self, global: bool) -> bool {
        self.combat_light_detail_level_check_colored
            .unwrap_or(global)
    }

    /// Phobos `CombatLightChance=`.
    pub fn combat_light_chance(&self) -> f64 {
        self.combat_light_chance
    }

    /// Phobos `CLIsBlack=`.
    pub fn cl_is_black(&self) -> bool {
        self.cl_is_black
    }

    /// Parse a WarheadType from a rules.ini section.
    pub fn from_ini_section(id: &str, section: &IniSection) -> Self {
        Self::from_ini_section_with_kratos_damage_text(
            id,
            section,
            &crate::rules::kratos_damage_text::KratosDamageTextGlobals::default(),
            None,
        )
    }

    pub fn from_ini_section_with_kratos_damage_text(
        id: &str,
        section: &IniSection,
        kratos_damage_text_globals: &crate::rules::kratos_damage_text::KratosDamageTextGlobals,
        audio_visual: Option<&IniSection>,
    ) -> Self {
        let (locomotor, locomotor_alias) =
            crate::rules::locomotor_type::resolve_installed_kind_with_alias(
                section.read_name("Locomotor", 0x80),
            );
        let verses_f64 = read_verses(section, [1.0; 11]);

        // Float fields (`FSTP dword` at `0x0075D3E6`, `0x0075D424`, `0x0075D477`).
        let cell_spread_f64 = f64::from(section.read_float("CellSpread", 0.0));
        let cell_inset_f32 = section.read_float("CellInset", 0.0);
        let percent_at_max_native = section.read_float("PercentAtMax", 1.0);
        let percent_at_max_f64 = f64::from(percent_at_max_native);
        let delay_kill_at_max_f64 = f64::from(section.read_float("DelayKillAtMax", 1.0));

        // The IntVector reader (`0x0075DD22` -> `0x00475D70`). Ares 3.0
        // WarheadTypeClass_LoadFromINI_ListLength (1005C080, hook 0x75D660)
        // reads it through ParseList<int> (1005B030) instead when the Rules
        // are read the Ares way.
        let debris_maximums = if crate::rules::ares_switch::ares_way() {
            crate::rules::ares_switch::not_ares_read(|| {
                section.read_ares_int_list("DebrisMaximums")
            })
        } else {
            section.read_int_list("DebrisMaximums")
        };
        let debris_maximums: Vec<i32> = debris_maximums.unwrap_or_default();

        // `WarheadTypeClass::ReadINI @ 0x0075DA95..0x0075DAE6`: MaxDebris is
        // read first (`0x0075DA95 PUSH 0x84439C` -> `0x0075DAB1` +0x1C4),
        // MinDebris second (`0x0075DAAB PUSH 0x844390` -> `0x0075DABE` +0x1C8),
        // MinDebris is clamped up to zero (`0x0075DAC4 JGE`), and only then is
        // MaxDebris raised to meet MinDebris (`0x0075DAE0`). The order is
        // load-bearing — a negative MinDebris must not drag MaxDebris below
        // zero.
        //
        // Both keys are read case-exactly, the same as their TechnoType
        // siblings: `CCINIClass::ReadInt @ 0x005276D0` CRCs the raw key bytes
        // and folds no case, and the pushed literals are `MaxDebris`
        // (`0x0084439C`) and `MinDebris` (`0x00844390`). No stock `[Warheads]`
        // section mis-spells either — only `Smashing` and `TRexWH` author them
        // at all — so this changes nothing in retail and is right in principle.
        let max_debris = section
            .read_int("MaxDebris", 0)
            .min(crate::rules::object_type::DEBRIS_LIMIT);
        let min_debris = section
            .read_int("MinDebris", 0)
            .clamp(0, crate::rules::object_type::DEBRIS_LIMIT);
        let max_debris = max_debris.max(min_debris);

        Self {
            id: id.to_string(),
            particle_system: None,
            verses_f64,
            ares_verses: crate::rules::ares_switch::ares_way().then(AresWarheadVerses::default),
            ares: None,
            cell_spread_f64,
            cell_inset_f32,
            percent_at_max_f64,
            causes_delay_kill: section.read_bool("CausesDelayKill", false),
            delay_kill_frames: section.read_int("DelayKillFrames", 5),
            delay_kill_at_max_f64,
            wall: section.read_bool("Wall", false),
            wood: section.read_bool("Wood", false),
            sparky: false,
            fire: section.read_bool("Fire", false),
            penetrates_bunker: section.read_bool("PenetratesBunker", false),
            affects_allies: section.read_bool("AffectsAllies", true),
            affects_owner: section
                .is_present("AffectsOwner")
                .then(|| section.read_bool("AffectsOwner", false)),
            affects_enemies: section.read_bool("AffectsEnemies", true),
            affects_neutral: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("AffectsNeutral", true)
            }),
            psychic_damage: section.read_bool("PsychicDamage", false),
            // Conventional, Sparky, AnimList and EMEffect keep constructor
            // defaults here: the ordered Rules processor owns those reads
            // and RuleSet publishes its result.
            anim_list: Vec::new(),
            inf_death: section.read_int("InfDeath", Self::DEFAULT_INF_DEATH),
            deform_f64: section.read_double("Deform", 0.0),
            deform_threshold: section.read_int("DeformThreshhold", 0),
            deform_depth: section.read_int("DeformDepth", 1),
            deform_radius: section.read_int("DeformRadius", 0),
            bullets: section.read_bool("Bullets", false),
            veinhole: section.read_bool("Veinhole", false),
            // ReadInt current defaults fold each projected Rules pass; there
            // is no post-read clamp in WarheadTypeClass::ReadINI @0x0075D3A0.
            shake_x_lo: section.read_int("ShakeXlo", 0),
            shake_x_hi: section.read_int("ShakeXhi", 0),
            shake_y_lo: section.read_int("ShakeYlo", 0),
            shake_y_hi: section.read_int("ShakeYhi", 0),

            // Bool fields — all default false
            conventional: false,
            rocker: section.read_bool("Rocker", false),
            direct_rocker: section.read_bool("DirectRocker", false),
            tiberium: section.read_bool("Tiberium", false),
            bright: section.read_bool("Bright", false),
            cl_disable_red: section.read_bool("CLDisableRed", false),
            cl_disable_green: section.read_bool("CLDisableGreen", false),
            cl_disable_blue: section.read_bool("CLDisableBlue", false),
            combat_light_size_f64: section.read_double("CombatLightSize", 0.0),
            prone_damage_f64: section.read_double("ProneDamage", 1.0),
            wall_absolute_destroyer: section.read_bool("WallAbsoluteDestroyer", false),
            temporal: section.read_bool("Temporal", false),
            is_locomotor: section.read_bool("IsLocomotor", false),
            locomotor,
            locomotor_alias,
            parasite: section.read_bool("Parasite", false),
            psychedelic: section.read_bool("Psychedelic", false),
            ivan_bomb: section.read_bool("IvanBomb", false),
            mind_control: section.read_bool("MindControl", false),
            poison: section.read_bool("Poison", false),
            airstrike: section.read_bool("Airstrike", false),
            airstrike_targets: crate::rules::phobos_switch::phobos_read(|| {
                let raw = section.read_string("AirstrikeTargets", "", 0x100);
                crate::rules::airstrike_targets::AirstrikeTargets::parse(&raw)
                    .unwrap_or(crate::rules::airstrike_targets::AirstrikeTargets::DEFAULT)
            }),
            radiation: section.read_bool("Radiation", false),
            culling: section.read_bool("Culling", false),
            paralyzes: section.read_int("Paralyzes", 0),
            sonic: section.read_bool("Sonic", false),
            makes_disguise: section.read_bool("MakesDisguise", false),
            electric_assault: section.read_bool("ElectricAssault", false),
            electric_assault_level: crate::rules::phobos_switch::phobos_read(|| {
                section.read_int("ElectricAssaultLevel", 1)
            }),
            bomb_disarm: section.read_bool("BombDisarm", false),
            nuke_maker: section.read_bool("NukeMaker", false),
            em_effect: false,
            limpet_factor: X87Chop53::ftol_f64_low_masked(section.read_double("LimpetFactor", 0.0)),
            web: None,

            // List fields
            debris_types: Vec::new(),
            resolved_debris: Default::default(),
            debris_maximums,
            min_debris,
            max_debris,
            show_me_the_money: crate::rules::kratos_switch::kratos_read(|| {
                section.read_int("ShowMeTheMoney", 0)
            }),
            nonprovocative: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_bool("Nonprovocative", false)
            }),
            mind_control_threat_delay: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("MindControl.ThreatDelay", None)
            }),
            allow_damage_on_self: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("AllowDamageOnSelf", None)
            }),
            decloak_damaged_targets: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("DecloakDamagedTargets", None)
            }),
            shake_is_local: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("ShakeIsLocal", None)
            }),
            debris_anims: crate::rules::phobos_switch::phobos_read(|| {
                // Phobos `NullableVector<AnimTypeClass*>`: ReadString returns 0
                // for an absent or blank value (retain), `<default>` restores
                // the global fallback, and unknown names stay in the raw list
                // until the consumer drops them like `AnimTypeClass::Find`.
                crate::rules::native_processing::read_nullable_type_vector(
                    section,
                    "DebrisAnims",
                    None,
                    |name| Some(name.to_owned()),
                )
            }),
            debris_conventional: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Debris.Conventional", None)
            }),
            debris_types_limit: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("DebrisTypes.Limit", None)
            }),
            debris_minimums: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_phobos_int_list("DebrisMinimums")
                    .unwrap_or_default()
            }),
            rocker_amplitude_multiplier: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("Rocker.AmplitudeMultiplier", 1.0)
            }),
            rocker_amplitude_override: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("Rocker.AmplitudeOverride", None)
            }),
            temporal_apply_versus: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Temporal.ApplyVersus", None)
            }),
            temporal_apply_multiplier: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("Temporal.ApplyMultiplier", None)
            }),
            psychedelic_stacking_mode: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_psychedelic::read_nullable_stacking_mode(
                    section,
                    "Psychedelic.StackingMode",
                    None,
                )
            }),
            phobos_damage_deployed: crate::rules::phobos_switch::phobos_shared_key_read(|| {
                section.read_phobos_double("Damage.Deployed", 1.0)
            }),
            parasite_particle_system: None,
            parasite_disable_particle_system: None,
            parasite_culling_target: crate::rules::phobos_crit::AffectedTarget::INFANTRY,
            parasite_grapple_anim: None,
            combat_light_detail_level: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_int("CombatLightDetailLevel", None)
            }),
            combat_light_detail_level_check_colored: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_bool("CombatLightDetailLevel.CheckColored", None),
            ),
            combat_light_chance: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("CombatLightChance", 1.0)
            }),
            cl_is_black: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_bool("CLIsBlack", false)
            }),
            shield: crate::rules::phobos_shields::ShieldWarheadRules::from_section(section),
            crit: crate::rules::phobos_crit::CritRules::from_section(section),
            attach_effect: WarheadAttachEffectRules::from_section(section),
            kratos_attach_effect: crate::rules::kratos_switch::kratos_read(|| {
                crate::rules::kratos_attach_effect::KratosAeWarhead::read(
                    section,
                    &crate::rules::kratos_attach_effect::KratosAeWarhead::default(),
                )
            }),
            affects_ground: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("AffectsGround", true)
            }),
            affects_air: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("AffectsAir", true)
            }),
            affects_below_percent: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("AffectsBelowPercent", 1.0)
            }),
            affects_above_percent: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("AffectsAbovePercent", 0.0)
            }),
            affects_veterancy: crate::rules::phobos_switch::phobos_read(|| {
                crate::rules::phobos_airburst::read_affected_veterancy("AffectsVeterancy", section)
            }),
            affects_invoker_only: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("AffectsInvokerOnly", false)
            }),
            affects_invoker_only_reverse: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("AffectsInvokerOnly.Reverse", false)
            }),
            affects_invoker_only_ignore_invoker_state: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_nullable_bool("AffectsInvokerOnly.IgnoreInvokerState", None),
            ),
            remove_disguise: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("RemoveDisguise", false)
            }),
            remove_mind_control: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("RemoveMindControl", false)
            }),
            remove_mind_control_silent: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("RemoveMindControl.Silent", None)
            }),
            can_kill: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("CanKill", true)
            }),
            remove_parasite: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("RemoveParasite", None)
            }),
            remove_parasite_allow: crate::rules::phobos_switch::phobos_read(|| {
                warhead_type_name_list(section, "RemoveParasite.Allow")
            }),
            remove_parasite_disallow: crate::rules::phobos_switch::phobos_read(|| {
                warhead_type_name_list(section, "RemoveParasite.Disallow")
            }),
            cell_spread_cylinder: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("CellSpread.Cylinder", false)
            }),
            change_owner: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("ChangeOwner", false)
            }),
            change_owner_set_as_mind_control: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("ChangeOwner.SetAsMindControl", false)
            }),
            change_owner_mind_control_anim: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_with("ChangeOwner.MindControlAnim", None, |raw| {
                    Some(raw.to_owned())
                })
            }),
            building_sell: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("BuildingSell", false)
            }),
            building_sell_ignore_unsellable: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("BuildingSell.IgnoreUnsellable", false)
            }),
            building_undeploy: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("BuildingUndeploy", false)
            }),
            building_undeploy_leave: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("BuildingUndeploy.Leave", false)
            }),
            prevent_crew_escape: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("PreventCrewEscape", false)
            }),
            prevent_passenger_escape: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("PreventPassengerEscape", false)
            }),
            prevent_occupant_escape: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("PreventOccupantEscape", false)
            }),
            penetrates_iron_curtain: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("PenetratesIronCurtain", None)
            }),
            penetrates_force_shield: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("PenetratesForceShield", None)
            }),
            taunt: crate::rules::phobos_switch::phobos_read(|| section.read_bool("Taunt", false)),
            reverse_engineer: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("ReverseEngineer", false)
            }),
            transact_money: crate::rules::phobos_switch::phobos_read(|| {
                section.read_int("TransactMoney", 0)
            }),
            transact_money_display: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("TransactMoney.Display", false)
            }),
            transact_money_display_houses: crate::rules::phobos_switch::phobos_read(|| {
                section.read_string_with(
                    "TransactMoney.Display.Houses",
                    0x100,
                    crate::rules::phobos_shields::AffectedHouse::ALL,
                    |current, raw| {
                        crate::rules::phobos_shields::AffectedHouse::parse(raw).unwrap_or(current)
                    },
                )
            }),
            transact_money_display_at_firer: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("TransactMoney.Display.AtFirer", false)
            }),
            transact_money_display_offset: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_int_pair("TransactMoney.Display.Offset", [0, 0])
            }),
            not_human_death_sequence: crate::rules::phobos_switch::phobos_read(|| {
                section.read_int("NotHuman.DeathSequence", -1)
            }),
            launch_sw: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_int_list("LaunchSW").unwrap_or_default()
            }),
            launch_sw_real_launch: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("LaunchSW.RealLaunch", false)
            }),
            launch_sw_ignore_inhibitors: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("LaunchSW.IgnoreInhibitors", false)
            }),
            launch_sw_ignore_designators: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("LaunchSW.IgnoreDesignators", false)
            }),
            launch_sw_display_money: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("LaunchSW.DisplayMoney", false)
            }),
            launch_sw_display_money_houses: crate::rules::phobos_switch::phobos_read(|| {
                section.read_string_with(
                    "LaunchSW.DisplayMoney.Houses",
                    0x100,
                    crate::rules::phobos_shields::AffectedHouse::ALL,
                    |current, raw| {
                        crate::rules::phobos_shields::AffectedHouse::parse(raw).unwrap_or(current)
                    },
                )
            }),
            launch_sw_display_money_offset: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_int_pair("LaunchSW.DisplayMoney.Offset", [0, 0])
            }),
            spawns_crate_types: crate::rules::phobos_switch::phobos_read(|| {
                spawns_crate_lists(section).0
            }),
            spawns_crate_weights: crate::rules::phobos_switch::phobos_read(|| {
                spawns_crate_lists(section).1
            }),
            kill_weapon: crate::rules::phobos_switch::phobos_read(|| {
                section.read_name("KillWeapon", 0x100).map(str::to_owned)
            }),
            kill_weapon_on_firer: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_name("KillWeapon.OnFirer", 0x100)
                    .map(str::to_owned)
            }),
            kill_weapon_affects_house: crate::rules::phobos_switch::phobos_read(|| {
                read_affected_house(
                    section,
                    &["KillWeapon.AffectsHouses", "KillWeapon.AffectsHouse"],
                )
            }),
            kill_weapon_on_firer_affects_house: crate::rules::phobos_switch::phobos_read(|| {
                read_affected_house(
                    section,
                    &[
                        "KillWeapon.OnFirer.AffectsHouses",
                        "KillWeapon.OnFirer.AffectsHouse",
                    ],
                )
            }),
            kill_weapon_affects_target: crate::rules::phobos_switch::phobos_read(|| {
                read_affected_target(section, &["KillWeapon.Affects", "KillWeapon.AffectsTarget"])
            }),
            kill_weapon_on_firer_affects_target: crate::rules::phobos_switch::phobos_read(|| {
                read_affected_target(
                    section,
                    &[
                        "KillWeapon.OnFirer.Affects",
                        "KillWeapon.OnFirer.AffectsTarget",
                    ],
                )
            }),
            affects_underground: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("AffectsUnderground", false)
            }),
            convert_pairs: crate::rules::phobos_switch::phobos_read(|| read_convert_pairs(section)),
            reveal: crate::rules::phobos_switch::phobos_read(|| section.read_int("Reveal", 0)),
            merge_building_damage: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("MergeBuildingDamage", None)
            }),
            return_warhead: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_name("ReturnWarhead", 0x100)
                    .filter(|name| !name.eq_ignore_ascii_case("none"))
                    .map(str::to_owned)
            }),
            return_warhead_damage: crate::rules::phobos_switch::phobos_read(|| {
                section.read_int("ReturnWarhead.Damage", 0)
            }),
            return_warhead_chance: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("ReturnWarhead.Chance", 1.0)
            }),
            return_warhead_full_detonation: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("ReturnWarhead.FullDetonation", true)
            }),
            return_warhead_affects_target: crate::rules::phobos_switch::phobos_read(|| {
                read_affected_target(section, &["ReturnWarhead.AffectsTarget"])
            }),
            return_warhead_affects_house: crate::rules::phobos_switch::phobos_read(|| {
                read_affected_house(section, &["ReturnWarhead.AffectsHouse"])
            }),
            detonate_on_all_map_objects: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("DetonateOnAllMapObjects", false)
            }),
            detonate_on_all_map_objects_full: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("DetonateOnAllMapObjects.Full", true)
            }),
            detonate_on_all_map_objects_require_verses: crate::rules::phobos_switch::phobos_read(
                || section.read_bool("DetonateOnAllMapObjects.RequireVerses", false),
            ),
            detonate_on_all_map_objects_affects_target: crate::rules::phobos_switch::phobos_read(
                || {
                    read_affected_target_with_default(
                        section,
                        &[
                            "DetonateOnAllMapObjects.AffectTargets",
                            "DetonateOnAllMapObjects.AffectsTarget",
                        ],
                        crate::rules::phobos_crit::AffectedTarget::NONE,
                    )
                },
            ),
            detonate_on_all_map_objects_affects_house: crate::rules::phobos_switch::phobos_read(
                || {
                    read_affected_house_with_default(
                        section,
                        &[
                            "DetonateOnAllMapObjects.AffectHouses",
                            "DetonateOnAllMapObjects.AffectsHouse",
                        ],
                        crate::rules::phobos_shields::AffectedHouse::NONE,
                    )
                },
            ),
            detonate_on_all_map_objects_affect_types: crate::rules::phobos_switch::phobos_read(
                || {
                    section
                        .read_list("DetonateOnAllMapObjects.AffectTypes", 2048)
                        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                        .unwrap_or_default()
                },
            ),
            detonate_on_all_map_objects_ignore_types: crate::rules::phobos_switch::phobos_read(
                || {
                    section
                        .read_list("DetonateOnAllMapObjects.IgnoreTypes", 2048)
                        .map(|tokens| tokens.into_iter().map(str::to_owned).collect())
                        .unwrap_or_default()
                },
            ),
            create_gap: crate::rules::phobos_switch::phobos_read(|| {
                section.read_int("CreateGap", 0)
            }),
            unlimbo_detonate: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("UnlimboDetonate", false)
            }),
            unlimbo_detonate_force_location: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("UnlimboDetonate.ForceLocation", false)
            }),
            unlimbo_detonate_keep_target: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("UnlimboDetonate.KeepTarget", true)
            }),
            unlimbo_detonate_keep_selected: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("UnlimboDetonate.KeepSelected", true)
            }),
            penetrates_transport_level: crate::rules::phobos_switch::phobos_read(|| {
                section.read_int("PenetratesTransport.Level", 0)
            }),
            penetrates_transport_pass_through: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("PenetratesTransport.PassThrough", 1.0)
            }),
            penetrates_transport_fatal_rate: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_double("PenetratesTransport.FatalRate", 0.0)
            }),
            penetrates_transport_damage_multiplier: crate::rules::phobos_switch::phobos_read(
                || section.read_phobos_double("PenetratesTransport.DamageMultiplier", 1.0),
            ),
            penetrates_transport_damage_all: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("PenetratesTransport.DamageAll", false)
            }),
            penetrates_transport_clean_sound: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_name("PenetratesTransport.CleanSound", 2048)
                    .map(str::to_owned)
            }),
            effects_require_verses: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("EffectsRequireVerses", true)
            }),
            apply_per_target_effects_on_detonate: crate::rules::phobos_switch::phobos_read(|| {
                section.read_phobos_nullable_bool("ApplyPerTargetEffectsOnDetonate", None)
            }),
            suppress_revenge_weapons: crate::rules::phobos_switch::phobos_read(|| {
                section.read_bool("SuppressRevengeWeapons", false)
            }),
            suppress_revenge_weapon_types: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_list("SuppressRevengeWeapons.Types", 0x800)
                    .map(|tokens| {
                        tokens
                            .into_iter()
                            .filter(|token| {
                                !token.eq_ignore_ascii_case("none")
                                    && !token.eq_ignore_ascii_case("<none>")
                            })
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default()
            }),
            phobos_anim: crate::rules::phobos_warhead_anim::PhobosWarheadAnimRules::from_section(
                section,
            ),
            jumpjet_override: crate::rules::jumpjet_params::JumpjetOverride::from_section(section),
            // The name resolves at the capture site; an unknown later-layer
            // name replaces an earlier valid one, where Phobos keeps it.
            mind_control_anim: crate::rules::phobos_switch::phobos_read(|| {
                section
                    .read_phobos_nullable_with("MindControl.Anim", None, |raw| Some(raw.to_owned()))
            }),
            kratos_damage_text: kratos_damage_text_globals.for_warhead(audio_visual, section),
        }
    }

    /// Phobos `SuppressRevengeWeapons` / `.Types`: whether this warhead's kill
    /// suppresses `weapon`.
    pub fn suppresses_revenge_weapon(&self, weapon: &str) -> bool {
        self.suppress_revenge_weapons
            && (self.suppress_revenge_weapon_types.is_empty()
                || self
                    .suppress_revenge_weapon_types
                    .iter()
                    .any(|listed| listed.eq_ignore_ascii_case(weapon)))
    }

    /// The resolved Kratos `DamageText` configuration of this warhead.
    pub fn kratos_damage_text(&self) -> &crate::rules::kratos_damage_text::DamageTextData {
        &self.kratos_damage_text
    }
}

/// Original WarheadType ReadINI75DDCC..75DE5A, called once for each admitted
/// rules-layer section. The missing-key default is a literal all-100% string,
/// not the current table. A present empty cached string instead makes
/// ReadString528A10 return zero and skips the parse, retaining `current`.
/// Physical INI loading omits empty values, so those use the missing-key default.
/// Native controls: tools/rules_oracle/bridge_landing_inputs.{py,json,meta.json}.
pub(crate) fn read_verses(section: &IniSection, current: [f64; 11]) -> [f64; 11] {
    if !section.is_present("Verses") {
        return [1.0; 11];
    }
    section
        .read_list("Verses", 0x80)
        .map_or(current, |tokens| verses_from_tokens(&tokens))
}

/// `ValueableVector<TechnoTypeClass*>` names for warhead keys such as
/// `RemoveParasite.Allow`: trim each comma token, drop empty and native none
/// names, and upper-case for case-insensitive type matching.
fn warhead_type_name_list(section: &IniSection, key: &str) -> Vec<String> {
    section
        .read_list(key, 0x800)
        .map(|tokens| {
            tokens
                .into_iter()
                .map(str::trim)
                .filter(|token| {
                    !token.is_empty() && !crate::rules::ini_parser::is_native_none_type_name(token)
                })
                .map(str::to_ascii_uppercase)
                .collect()
        })
        .unwrap_or_default()
}

/// Original WarheadType ReadINI75DDCC..75DE5A, over the `strtok(",")`
/// tokens of the `char[128]` ReadString. Each token containing `%` takes
/// signed32 atoi, FILD and PC53/chop multiplication by the original binary64
/// 0.01 constant; other tokens use CRT atof's binary64 numeric prefix.
/// Original-reader and damage goldens: rules_oracle/bridge_landing_inputs.
///
/// Rust retains safe trailing 1.0 entries for malformed short lists. Native
/// unconditionally performs eleven strchr calls and faults on a null strtok
/// result; this recovery is deliberately not described as native equivalence.
fn verses_from_tokens(tokens: &[&str]) -> [f64; 11] {
    let mut out = [1.0_f64; 11];
    for (i, token) in tokens.iter().take(11).enumerate() {
        out[i] = verses_value(token);
    }
    out
}

/// Numeric token read shared by native Verses75DDCC and Ares100523E0.
/// A percentage uses signed32 atoi and PC53/chop multiplication, not a
/// nearest-rounded host product; nonpercent input uses the CRT prefix reader.
pub(crate) fn verses_value(token: &str) -> f64 {
    if token.contains('%') {
        let scale = X87Chop53::load_f64(PERCENT_SCALE).expect("finite original constant");
        let scaled = X87Chop53::mul(X87Chop53::load_i32(crt_atoi(token)), scale);
        f64::from_bits(
            X87Chop53::store_f64(scaled)
                .expect("signed32 percentage is finite")
                .bits(),
        )
    } else {
        parse_leading_f64(token)
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn native_bridge_landing_verses_reader_bits() {
        let native: serde_json::Value = serde_json::from_str(crate::test_fixture::text(
            "tools/rules_oracle/bridge_landing_inputs.json",
        ))
        .unwrap();
        let mut completed = 0;
        let mut native_faults = 0;
        for row in native["verses_cases"].as_array().unwrap() {
            if row["status"] == "null_strtok_token_fault" {
                native_faults += 1;
                continue; // Native crashes here; Rust's safe recovery is not a parity claim.
            }
            let raw = row["raw"].as_str();
            let mut text = "[HE]\nFixtureOnly=1\n".to_string();
            if let Some(raw) = raw {
                text.push_str(&format!("Verses={raw}\n"));
            }
            let ini = IniFile::from_str(&text);
            let actual = WarheadType::from_ini_section("HE", ini.section("HE").unwrap());
            for (index, value) in actual.verses_f64.iter().enumerate() {
                assert_eq!(
                    format!("{:016x}", value.to_bits()),
                    row["verses_bits"][index],
                    "raw={raw:?}, armor{index}"
                );
            }
            completed += 1;
        }
        assert_eq!(completed, 13);
        assert_eq!(native_faults, 4);
    }

    /// Phobos `AEAttachInfoTypeClass` and `SuppressReflectDamage` on a
    /// warhead, through the production Rules reader, plus the `ReflectDamage`
    /// warhead the AttachEffect catalog alone names.
    #[test]
    fn attach_effect_lists_and_reflect_suppressor_read_through_rules() {
        use crate::rules::ruleset::RuleSet;

        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=UNIT\n[UNIT]\nPrimary=W\n\
             [Warheads]\n0=PLAIN\n1=HIT\n\
             [W]\nDamage=1\nWarhead=HIT\n\
             [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             AttachEffect.AttachTypes=AE1,AE2\nAttachEffect.RemoveTypes=AE3\n\
             AttachEffect.RemoveGroups=tag\n\
             AttachEffect.DurationOverrides=40,60\n\
             AttachEffect.InitialDelays=7,8\n\
             AttachEffect.CumulativeSourceMaxCount=2\n\
             AttachEffect.CumulativeRefreshAll=yes\n\
             AttachEffect.CumulativeRefreshAll.OnAttach=yes\n\
             AttachEffect.CumulativeRefreshSameSourceOnly=no\n\
             AttachEffect.ReplaceLongerDuration=yes\n\
             AttachEffect.CumulativeRemoveMinCounts=2\n\
             AttachEffect.CumulativeRemoveMaxCounts=3,4\n\
             SuppressReflectDamage=yes\nSuppressReflectDamage.Types=AE1\n\
             SuppressReflectDamage.Groups=tag\n\
             [AttachEffectTypes]\n0=AE1\n1=AE2\n2=AE3\n\
             [AE1]\nReflectDamage.Warhead=SPIKE\n[AE2]\n[AE3]\n\
             [SPIKE]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        ))
        .expect("rules");
        let warhead = rules.warhead("HIT").expect("warhead");
        assert_eq!(warhead.attach_effect.info.attach_types, vec!["AE1", "AE2"]);
        assert_eq!(warhead.attach_effect.info.duration_overrides, vec![40, 60]);
        assert_eq!(warhead.attach_effect.info.initial_delays, vec![7, 8]);
        assert_eq!(warhead.attach_effect.info.cumulative_source_max_count, 2);
        assert!(warhead.attach_effect.info.cumulative_refresh_all);
        assert!(warhead.attach_effect.info.cumulative_refresh_all_on_attach);
        assert!(
            !warhead
                .attach_effect
                .info
                .cumulative_refresh_same_source_only
        );
        assert_eq!(
            warhead.attach_effect.info.replace_longer_duration,
            Some(true)
        );
        assert_eq!(warhead.attach_effect.info.remove_types, vec!["AE3"]);
        assert_eq!(warhead.attach_effect.info.remove_groups, vec!["tag"]);
        assert_eq!(
            warhead.attach_effect.info.cumulative_remove_min_counts,
            vec![2]
        );
        assert_eq!(
            warhead.attach_effect.info.cumulative_remove_max_counts,
            vec![3, 4]
        );
        assert!(warhead.attach_effect.suppress_reflect_damage);
        assert_eq!(
            warhead.attach_effect.suppress_reflect_damage_types,
            vec!["AE1"]
        );
        assert_eq!(
            warhead.attach_effect.suppress_reflect_damage_groups,
            vec!["tag"]
        );
        assert!(!warhead.attach_effect.is_empty());

        let plain = rules.warhead("PLAIN").expect("plain warhead");
        assert!(plain.attach_effect.is_empty());
        // `AEAttachInfoTypeClass`'s constructor defaults.
        assert_eq!(plain.attach_effect.info.cumulative_source_max_count, -1);
        assert!(!plain.attach_effect.info.cumulative_refresh_all);
        assert!(!plain.attach_effect.info.cumulative_refresh_all_on_attach);
        assert!(plain.attach_effect.info.cumulative_refresh_same_source_only);
        assert_eq!(plain.attach_effect.info.replace_longer_duration, None);
        assert!(plain.attach_effect.info.duration_overrides.is_empty());
        assert!(plain.attach_effect.info.initial_delays.is_empty());
        assert!(!plain.attach_effect.suppress_reflect_damage);
        assert!(plain.attach_effect.suppress_reflect_damage_types.is_empty());
        assert!(
            rules.warhead("SPIKE").is_some(),
            "the AttachEffect catalog keeps the warhead it alone names"
        );
    }

    /// Phobos `AllowDamageOnSelf` is read in every build: the key opens the
    /// Phobos switch, the global falls back to the warhead, and the master
    /// switch still wins over both.
    #[test]
    fn allow_damage_on_self_reads_through_phobos_switch() {
        use crate::rules::ruleset::RuleSet;

        fn rules(general: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n[Warheads]\n0=W\n[W]\n{warhead}\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("self-damage fixture")
        }

        let stock = rules("FixtureOnly=1", "");
        assert!(!stock.phobos());
        assert!(!stock.allow_damage_on_self_for(stock.warhead("W").unwrap()));

        let mut global = rules("AllowDamageOnSelf=yes", "");
        assert!(global.phobos(), "the global key opens the switch");
        assert!(global.allow_damage_on_self_for(global.warhead("W").unwrap()));

        let mut global_off = rules("AllowDamageOnSelf=no", "");
        assert!(global_off.phobos());
        // `source_ini_hash` already distinguishes the two fixtures by their
        // text. Equalize it so this assertion covers the feature's own digest
        // entries, not just the source-file hash.
        global.source_ini_hash = 0;
        global_off.source_ini_hash = 0;
        assert_ne!(
            global.simulation_config_hash(),
            global_off.simulation_config_hash(),
            "the global value is part of the rules digest"
        );

        let warhead = rules("FixtureOnly=1", "AllowDamageOnSelf=yes");
        assert!(warhead.phobos(), "the warhead key opens the switch");
        assert!(warhead.allow_damage_on_self_for(warhead.warhead("W").unwrap()));

        let mut override_no = rules("AllowDamageOnSelf=yes", "AllowDamageOnSelf=no");
        assert!(override_no.phobos());
        assert!(
            !override_no.allow_damage_on_self_for(override_no.warhead("W").unwrap()),
            "the warhead's no overrides the global yes"
        );
        override_no.source_ini_hash = 0;
        assert_ne!(
            global.simulation_config_hash(),
            override_no.simulation_config_hash(),
            "a per-warhead override is part of the rules digest"
        );

        let master_off = rules("Phobos=no\nAllowDamageOnSelf=yes", "AllowDamageOnSelf=yes");
        assert!(!master_off.phobos(), "[General] Phobos=no keeps it off");
        assert!(
            !master_off.allow_damage_on_self_for(master_off.warhead("W").unwrap()),
            "the master switch overrides the self-damage keys"
        );
    }

    /// Phobos `ShakeIsLocal` is a nullable per-warhead key over a `[General]`
    /// fallback; either key turns the Phobos switch on, and `Phobos=no` keeps
    /// the feature off.
    #[test]
    fn shake_is_local_reads_through_phobos_switch() {
        use crate::rules::ruleset::RuleSet;

        fn rules(general: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n[Warheads]\n0=W\n[W]\n{warhead}\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("local-shake fixture")
        }

        let stock = rules("FixtureOnly=1", "");
        assert!(!stock.phobos());
        let stock_warhead = stock.warhead("W").unwrap();
        assert_eq!(stock_warhead.shake_is_local(), None);
        assert!(!stock.shake_is_local_for(stock_warhead));

        let global = rules("ShakeIsLocal=yes", "");
        assert!(global.phobos(), "the global key opens the switch");
        let inherited = global.warhead("W").unwrap();
        assert_eq!(inherited.shake_is_local(), None);
        assert!(global.shake_is_local_for(inherited));

        let warhead = rules("FixtureOnly=1", "ShakeIsLocal=yes");
        assert!(warhead.phobos(), "the warhead key opens the switch");
        let own = warhead.warhead("W").unwrap();
        assert_eq!(own.shake_is_local(), Some(true));
        assert!(warhead.shake_is_local_for(own));

        let override_no = rules("ShakeIsLocal=yes", "ShakeIsLocal=no");
        assert!(override_no.phobos());
        let overridden = override_no.warhead("W").unwrap();
        assert_eq!(overridden.shake_is_local(), Some(false));
        assert!(
            !override_no.shake_is_local_for(overridden),
            "the warhead's no overrides the global yes"
        );

        let master_off = rules("Phobos=no\nShakeIsLocal=yes", "ShakeIsLocal=yes");
        assert!(!master_off.phobos(), "[General] Phobos=no keeps it off");
        let disabled = master_off.warhead("W").unwrap();
        assert!(
            !master_off.shake_is_local_for(disabled),
            "the master switch overrides the local-shake keys"
        );
    }

    /// Phobos `DebrisAnims`, `Debris.Conventional` (global and warhead),
    /// `DebrisTypes.Limit` and `DebrisMinimums` are read through the Phobos
    /// switch, with `NullableVector` `<default>`/blank handling and digest
    /// coverage.
    #[test]
    fn warhead_debris_enhancements_read_through_phobos_switch() {
        use crate::rules::ruleset::RuleSet;

        fn rules(general: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n[Warheads]\n0=W\n[W]\n{warhead}\n\
                 [Animations]\n0=A\n1=B\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("warhead debris fixture")
        }

        let plain = rules("FixtureOnly=1", "");
        assert!(!plain.phobos());
        let stock = plain.warhead("W").unwrap();
        assert_eq!(stock.debris_anims(), None);
        assert_eq!(stock.debris_conventional(), None);
        assert_eq!(stock.debris_types_limit(), None);
        assert!(stock.debris_minimums().is_empty());
        assert!(!plain.general.debris_conventional);
        assert!(!plain.debris_conventional_for(stock));

        let global = rules("Debris.Conventional=yes", "");
        assert!(global.phobos(), "the global key opens the switch");
        assert!(global.general.debris_conventional);
        let inherited = global.warhead("W").unwrap();
        assert_eq!(inherited.debris_conventional(), None);
        assert!(global.debris_conventional_for(inherited));

        let override_no = rules("Debris.Conventional=yes", "Debris.Conventional=no");
        assert!(override_no.phobos());
        let overridden = override_no.warhead("W").unwrap();
        assert_eq!(overridden.debris_conventional(), Some(false));
        assert!(!override_no.debris_conventional_for(overridden));

        let all = rules(
            "FixtureOnly=1",
            "DebrisAnims=A,Missing,B\nDebris.Conventional=yes\n\
             DebrisTypes.Limit=no\nDebrisMinimums=2,3",
        );
        assert!(all.phobos(), "a warhead debris key opens the switch");
        let warhead = all.warhead("W").unwrap();
        assert_eq!(
            warhead.debris_anims(),
            Some(&["A".to_owned(), "Missing".to_owned(), "B".to_owned()][..])
        );
        assert_eq!(warhead.debris_conventional(), Some(true));
        assert_eq!(warhead.debris_types_limit(), Some(false));
        assert_eq!(warhead.debris_minimums(), &[2, 3]);
        assert!(all.has_anim_type("A"));
        assert!(!all.has_anim_type("Missing"));

        let defaulted = rules("FixtureOnly=1", "DebrisAnims=<default>\nDebrisMinimums=1");
        assert_eq!(defaulted.warhead("W").unwrap().debris_anims(), None);
        let blank = rules("FixtureOnly=1", "DebrisAnims=\nDebrisMinimums=");
        assert_eq!(blank.warhead("W").unwrap().debris_anims(), None);
        assert!(blank.warhead("W").unwrap().debris_minimums().is_empty());

        let master_off = rules(
            "Phobos=no\nDebris.Conventional=yes",
            "Debris.Conventional=yes\nDebrisAnims=A\nDebrisMinimums=1",
        );
        assert!(!master_off.phobos(), "[General] Phobos=no keeps it off");
        assert!(!master_off.debris_conventional_for(master_off.warhead("W").unwrap()));

        fn digest(rules: &mut RuleSet) -> u64 {
            rules.source_ini_hash = 0;
            rules.simulation_config_hash()
        }
        let mut base = rules(
            "Debris.Conventional=no",
            "DebrisAnims=A\nDebris.Conventional=no\n\
             DebrisTypes.Limit=no\nDebrisMinimums=1,2\n",
        );
        let base_hash = digest(&mut base);
        for (name, general, warhead) in [
            (
                "DebrisAnims",
                "Debris.Conventional=no",
                "DebrisAnims=B\nDebris.Conventional=no\n\
                 DebrisTypes.Limit=no\nDebrisMinimums=1,2\n",
            ),
            (
                "DebrisMinimums",
                "Debris.Conventional=no",
                "DebrisAnims=A\nDebris.Conventional=no\n\
                 DebrisTypes.Limit=no\nDebrisMinimums=1,3\n",
            ),
            (
                "DebrisTypes.Limit",
                "Debris.Conventional=no",
                "DebrisAnims=A\nDebris.Conventional=no\n\
                 DebrisTypes.Limit=yes\nDebrisMinimums=1,2\n",
            ),
            (
                "global Debris.Conventional",
                "Debris.Conventional=yes",
                "DebrisAnims=A\nDebris.Conventional=no\n\
                 DebrisTypes.Limit=no\nDebrisMinimums=1,2\n",
            ),
        ] {
            let mut other = rules(general, warhead);
            assert_ne!(
                base_hash,
                digest(&mut other),
                "{name} is part of the rules digest"
            );
        }
        let mut off_base = rules("Phobos=no", "");
        let mut off_changed = rules("Phobos=no", "DebrisAnims=A\nDebris.Conventional=yes");
        assert_eq!(
            digest(&mut off_base),
            digest(&mut off_changed),
            "with Phobos=no the debris keys stay out of the stock digest"
        );
    }

    /// Phobos `Rocker.AmplitudeMultiplier` (`Valueable<double>`) and
    /// `Rocker.AmplitudeOverride` (`Nullable<int>`) read through the Phobos
    /// switch, including `<default>`/none reset, `%` and binary32 rounding.
    #[test]
    fn warhead_rocker_amplitude_keys_read_through_phobos_switch() {
        use crate::rules::ruleset::RuleSet;

        fn rules(general: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n[Warheads]\n0=W\n[W]\nRocker=yes\n{warhead}\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("warhead rocker fixture")
        }

        let plain = rules("FixtureOnly=1", "");
        assert!(!plain.phobos());
        let stock = plain.warhead("W").unwrap();
        assert_eq!(stock.rocker_amplitude_multiplier(), 1.0);
        assert_eq!(stock.rocker_amplitude_override(), None);

        let authored = rules(
            "FixtureOnly=1",
            "Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=250",
        );
        assert!(authored.phobos(), "a rocker amplitude key opens Phobos");
        let warhead = authored.warhead("W").unwrap();
        assert_eq!(warhead.rocker_amplitude_multiplier(), 1.5);
        assert_eq!(warhead.rocker_amplitude_override(), Some(250));

        let percent = rules("FixtureOnly=1", "Rocker.AmplitudeMultiplier=50%");
        assert_eq!(
            percent.warhead("W").unwrap().rocker_amplitude_multiplier(),
            0.5
        );
        let rounded = rules("FixtureOnly=1", "Rocker.AmplitudeMultiplier=0.333333333");
        assert_eq!(
            rounded
                .warhead("W")
                .unwrap()
                .rocker_amplitude_multiplier()
                .to_bits(),
            f64::from(0.333_333_333_f32).to_bits(),
            "Phobos Parser<double> narrows the authored value through binary32"
        );
        for reset in ["<default>", "none", "<none>", ""] {
            let cleared = rules(
                "FixtureOnly=1",
                &format!("Rocker.AmplitudeOverride={reset}"),
            );
            assert_eq!(
                cleared.warhead("W").unwrap().rocker_amplitude_override(),
                None,
                "{reset:?} leaves the nullable override unset"
            );
        }

        let master_off = rules(
            "Phobos=no",
            "Rocker.AmplitudeMultiplier=2\nRocker.AmplitudeOverride=100",
        );
        assert!(!master_off.phobos(), "[General] Phobos=no keeps it off");

        fn digest(rules: &mut RuleSet) -> u64 {
            rules.source_ini_hash = 0;
            rules.simulation_config_hash()
        }
        let mut base = rules(
            "FixtureOnly=1",
            "Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=100",
        );
        let base_hash = digest(&mut base);
        let mut changed_multiplier = rules(
            "FixtureOnly=1",
            "Rocker.AmplitudeMultiplier=2\nRocker.AmplitudeOverride=100",
        );
        assert_ne!(
            base_hash,
            digest(&mut changed_multiplier),
            "Rocker.AmplitudeMultiplier is part of the Phobos digest"
        );
        let mut changed_override = rules(
            "FixtureOnly=1",
            "Rocker.AmplitudeMultiplier=1.5\nRocker.AmplitudeOverride=101",
        );
        assert_ne!(
            base_hash,
            digest(&mut changed_override),
            "Rocker.AmplitudeOverride is part of the Phobos digest"
        );
        let mut off_base = rules("Phobos=no", "");
        let mut off_changed = rules(
            "Phobos=no",
            "Rocker.AmplitudeMultiplier=2\nRocker.AmplitudeOverride=100",
        );
        assert_eq!(
            digest(&mut off_base),
            digest(&mut off_changed),
            "with Phobos=no the rocker keys stay out of the stock digest"
        );
    }

    /// Phobos Temporal and Psychedelic keys: global defaults, nullable
    /// warhead overrides, the shared Ares `Damage.Deployed` copy, and their
    /// Phobos-only digest block.
    #[test]
    fn warhead_temporal_and_psychedelic_keys_read_through_phobos_switch() {
        use crate::rules::phobos_psychedelic::PsychedelicStackingMode;
        use crate::rules::ruleset::RuleSet;

        fn rules(general: &str, global: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n[CombatDamage]\n{global}\n[Warheads]\n0=W\n[W]\n\
                 {warhead}\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("warhead temporal/psychedelic fixture")
        }

        let plain = rules("FixtureOnly=1", "", "");
        assert!(!plain.phobos());
        assert!(!plain.combat_damage.temporal_apply_versus);
        assert!(!plain.combat_damage.temporal_apply_multiplier);
        assert_eq!(
            plain.combat_damage.psychedelic_stacking_mode,
            PsychedelicStackingMode::Override
        );
        let stock = plain.warhead("W").unwrap();
        assert_eq!(stock.temporal_apply_versus(), None);
        assert_eq!(stock.temporal_apply_multiplier(), None);
        assert_eq!(stock.psychedelic_stacking_mode(), None);
        assert_eq!(stock.phobos_damage_deployed(), 1.0);

        let authored = rules(
            "FixtureOnly=1",
            "Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\n\
             Psychedelic.StackingMode=add",
            "Psychedelic=yes\nTemporal.ApplyVersus=no\nTemporal.ApplyMultiplier=yes\n\
             Psychedelic.StackingMode=max\nDamage.Deployed=2.5",
        );
        assert!(authored.phobos(), "new keys open the Phobos switch");
        assert!(authored.combat_damage.temporal_apply_versus);
        assert!(authored.combat_damage.temporal_apply_multiplier);
        assert_eq!(
            authored.combat_damage.psychedelic_stacking_mode,
            PsychedelicStackingMode::Add
        );
        let warhead = authored.warhead("W").unwrap();
        assert_eq!(warhead.temporal_apply_versus(), Some(false));
        assert_eq!(warhead.temporal_apply_multiplier(), Some(true));
        assert_eq!(
            warhead.psychedelic_stacking_mode(),
            Some(PsychedelicStackingMode::Max)
        );
        assert_eq!(warhead.phobos_damage_deployed(), 2.5);

        let percent = rules("FixtureOnly=1", "", "Damage.Deployed=200%");
        assert_eq!(percent.warhead("W").unwrap().phobos_damage_deployed(), 2.0);
        assert!(
            !percent.phobos(),
            "Ares-owned Damage.Deployed alone does not open Phobos"
        );

        for warhead_reset in [
            "Temporal.ApplyVersus=<default>\nTemporal.ApplyMultiplier=none\n\
             Psychedelic.StackingMode=<none>",
            "Temporal.ApplyVersus=\nTemporal.ApplyMultiplier=\nPsychedelic.StackingMode=bogus",
        ] {
            let reset = rules("FixtureOnly=1", "", warhead_reset);
            let warhead = reset.warhead("W").unwrap();
            assert_eq!(warhead.temporal_apply_versus(), None);
            assert_eq!(warhead.temporal_apply_multiplier(), None);
            assert_eq!(warhead.psychedelic_stacking_mode(), None);
        }
        let invalid_global = rules("FixtureOnly=1", "Psychedelic.StackingMode=bogus", "");
        assert_eq!(
            invalid_global.combat_damage.psychedelic_stacking_mode,
            PsychedelicStackingMode::Override
        );
        let master_off = rules(
            "Phobos=no",
            "Temporal.ApplyVersus=yes\nPsychedelic.StackingMode=add",
            "Temporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=max",
        );
        assert!(!master_off.phobos(), "[General] Phobos=no keeps it off");

        fn digest(rules: &mut RuleSet) -> u64 {
            rules.source_ini_hash = 0;
            rules.simulation_config_hash()
        }
        let base_general = "Phobos=yes";
        let base_global = "Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\n\
                           Psychedelic.StackingMode=add";
        let base_warhead = "Psychedelic=yes\nTemporal.ApplyVersus=no\nTemporal.ApplyMultiplier=no\n\
                            Psychedelic.StackingMode=max\nDamage.Deployed=2.5";
        let mut base = rules(base_general, base_global, base_warhead);
        let base_hash = digest(&mut base);
        for (name, global, warhead) in [
            (
                "global Temporal.ApplyVersus",
                "Temporal.ApplyVersus=no\nTemporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=add",
                base_warhead,
            ),
            (
                "global Temporal.ApplyMultiplier",
                "Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=no\nPsychedelic.StackingMode=add",
                base_warhead,
            ),
            (
                "global Psychedelic.StackingMode",
                "Temporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\nPsychedelic.StackingMode=multiply",
                base_warhead,
            ),
            (
                "warhead Temporal.ApplyVersus",
                base_global,
                "Psychedelic=yes\nTemporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=no\n\
                 Psychedelic.StackingMode=max\nDamage.Deployed=2.5",
            ),
            (
                "warhead Temporal.ApplyMultiplier",
                base_global,
                "Psychedelic=yes\nTemporal.ApplyVersus=no\nTemporal.ApplyMultiplier=yes\n\
                 Psychedelic.StackingMode=max\nDamage.Deployed=2.5",
            ),
            (
                "warhead Psychedelic.StackingMode",
                base_global,
                "Psychedelic=yes\nTemporal.ApplyVersus=no\nTemporal.ApplyMultiplier=no\n\
                 Psychedelic.StackingMode=min\nDamage.Deployed=2.5",
            ),
            (
                "warhead Damage.Deployed",
                base_global,
                "Psychedelic=yes\nTemporal.ApplyVersus=no\nTemporal.ApplyMultiplier=no\n\
                 Psychedelic.StackingMode=max\nDamage.Deployed=3",
            ),
        ] {
            let mut changed = rules(base_general, global, warhead);
            assert_ne!(
                base_hash,
                digest(&mut changed),
                "{name} is part of the Phobos digest"
            );
        }
        let mut off_base = rules("Phobos=no", "", "");
        let mut off_changed = rules(
            "Phobos=no",
            base_global,
            "Psychedelic=yes\nTemporal.ApplyVersus=yes\nTemporal.ApplyMultiplier=yes\n\
             Psychedelic.StackingMode=max\nDamage.Deployed=2.5",
        );
        assert_eq!(
            digest(&mut off_base),
            digest(&mut off_changed),
            "with Phobos=no the keys stay out of the stock digest"
        );
    }

    /// Phobos `CombatLightDetailLevel`, `CheckColored`, `CombatLightChance`
    /// and `CLIsBlack`: inherited defaults, per-warhead overrides, the
    /// `%` chance form and the master switch.
    #[test]
    fn combat_light_keys_read_through_phobos_switch() {
        use crate::rules::ruleset::RuleSet;

        fn rules(global: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "{global}[Warheads]\n0=W\n[W]\n{warhead}\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("combat light fixture")
        }

        let plain = rules("[AudioVisual]\n", "");
        assert_eq!(plain.phobos_visuals.combat_light_detail_level, 0);
        assert!(!plain.phobos_visuals.combat_light_detail_level_check_colored);
        let default = plain.warhead("W").unwrap();
        assert_eq!(default.combat_light_detail_level(0), 0);
        assert!(!default.combat_light_detail_level_check_colored(false));
        assert_eq!(default.combat_light_chance(), 1.0);
        assert!(!default.cl_is_black());

        let global = rules(
            "[AudioVisual]\nCombatLightDetailLevel=2\n\
             CombatLightDetailLevel.CheckColored=yes\n",
            "",
        );
        assert!(global.phobos(), "the global keys open the Phobos switch");
        assert_eq!(global.phobos_visuals.combat_light_detail_level, 2);
        assert!(
            global
                .phobos_visuals
                .combat_light_detail_level_check_colored
        );
        let inherited = global.warhead("W").unwrap();
        assert_eq!(
            inherited.combat_light_detail_level(global.phobos_visuals.combat_light_detail_level),
            2
        );
        assert!(
            inherited.combat_light_detail_level_check_colored(
                global
                    .phobos_visuals
                    .combat_light_detail_level_check_colored
            )
        );

        let overridden = rules(
            "[AudioVisual]\nCombatLightDetailLevel=2\n\
             CombatLightDetailLevel.CheckColored=yes\n",
            "CombatLightDetailLevel=1\nCombatLightDetailLevel.CheckColored=no\n\
             CombatLightChance=50%\nCLIsBlack=yes\n",
        );
        assert!(
            overridden.phobos(),
            "the warhead keys open the Phobos switch"
        );
        let w = overridden.warhead("W").unwrap();
        assert_eq!(
            w.combat_light_detail_level(overridden.phobos_visuals.combat_light_detail_level),
            1
        );
        assert!(
            !w.combat_light_detail_level_check_colored(
                overridden
                    .phobos_visuals
                    .combat_light_detail_level_check_colored
            )
        );
        assert_eq!(w.combat_light_chance(), 0.5);
        assert!(w.cl_is_black());

        let master_off = rules(
            "[General]\nPhobos=no\n[AudioVisual]\nCombatLightDetailLevel=2\n",
            "CombatLightChance=0.25\nCLIsBlack=yes\n",
        );
        assert!(!master_off.phobos(), "[General] Phobos=no keeps it off");
    }

    #[test]
    fn combat_light_keys_enter_the_rules_digest() {
        use crate::rules::ruleset::RuleSet;

        fn digest(global: &str, warhead: &str, general: &str) -> u64 {
            let mut rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n{global}[Warheads]\n0=W\n[W]\n{warhead}\n\
                 Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
            )))
            .expect("combat light digest fixture");
            rules.source_ini_hash = 0;
            rules.simulation_config_hash()
        }

        let plain = digest("[AudioVisual]\n", "", "FixtureOnly=1");
        for (label, global, warhead) in [
            ("global detail", "CombatLightDetailLevel=2\n", ""),
            (
                "global colored",
                "CombatLightDetailLevel.CheckColored=yes\n",
                "",
            ),
            ("warhead detail", "", "CombatLightDetailLevel=1\n"),
            (
                "warhead colored",
                "",
                "CombatLightDetailLevel.CheckColored=yes\n",
            ),
            ("warhead chance", "", "CombatLightChance=50%\n"),
            ("warhead black", "", "CLIsBlack=yes\n"),
        ] {
            let changed = digest(
                &format!("[AudioVisual]\n{global}"),
                warhead,
                "FixtureOnly=1",
            );
            assert_ne!(changed, plain, "{label} changes the digest");
        }
        assert_eq!(
            digest(
                "[AudioVisual]\nCombatLightDetailLevel=2\n",
                "CombatLightChance=50%\nCLIsBlack=yes\n",
                "Phobos=no",
            ),
            plain,
            "Phobos=no keeps the stock digest"
        );
    }

    #[test]
    fn test_parse_warhead() {
        let ini: IniFile = IniFile::from_str(
            "[AP]\nCellSpread=0.5\nPercentAtMax=0.25\nWall=yes\n\
             Verses=100%,100%,90%,75%,75%,75%,60%,30%,20%,0%,0%\n",
        );
        let section: &IniSection = ini.section("AP").unwrap();
        let wh: WarheadType = WarheadType::from_ini_section("AP", section);

        assert_eq!(wh.id, "AP");
        assert_eq!(wh.cell_spread_f64, 0.5);
        assert_eq!(wh.percent_at_max_f64, f64::from(0.25f32));
        assert!(wh.wall);
        assert!((wh.verses_f64[0] - 1.00).abs() < 1e-9); // none: 100%
        assert!((wh.verses_f64[2] - 0.90).abs() < 1e-9); // plate: 90%
        assert!((wh.verses_f64[6] - 0.60).abs() < 1e-9); // wood: 60%
        assert!((wh.verses_f64[10] - 0.0).abs() < 1e-9); // special_2: 0%
    }

    #[test]
    fn fractional_verses_preserved() {
        // % branch: integer atoi BEFORE x0.01 => "50.5%" -> 50*0.01 = 0.5 (NOT
        // 0.505). Bare branch: "0.505" -> 0.505 full precision.
        let pct = verses_from_tokens(&["50.5%", "1.5%", "0.5%"]);
        let bare = verses_from_tokens(&["0.505", "0.015", "0.005"]);
        assert!((pct[0] - 0.5).abs() < 1e-9); // 50.5% -> atoi(50)*0.01
        assert!((pct[1] - 0.01).abs() < 1e-9); // 1.5%  -> atoi(1)*0.01
        assert!((pct[2] - 0.0).abs() < 1e-9); // 0.5%   -> atoi(0)*0.01
        assert!((bare[0] - 0.505).abs() < 1e-9);
        assert!((bare[2] - 0.005).abs() < 1e-9);
        // Rust-only safe recovery: native faults on missing strtok tokens.
        assert!((pct[3] - 1.0).abs() < 1e-9);
    }

    #[test]
    fn test_warhead_defaults() {
        let ini: IniFile = IniFile::from_str("[Empty]\nFixtureOnly=1\n");
        let section: &IniSection = ini.section("Empty").unwrap();
        let wh: WarheadType = WarheadType::from_ini_section("Empty", section);

        assert_eq!(wh.verses_f64, [1.0; 11]);
        assert_eq!(wh.cell_spread_f64, 0.0);
        assert_eq!(wh.percent_at_max_f64, 1.0);
        assert!(!wh.causes_delay_kill);
        assert_eq!(wh.delay_kill_frames, 5);
        assert_eq!(wh.delay_kill_at_max_f64, 1.0);
        assert_eq!(wh.prone_damage_f64, 1.0);
        assert!(!wh.wall);
    }

    #[test]
    fn phobos_trigger_conditions_read_and_derive_checks() {
        let ini = IniFile::from_str(
            "[Threshold]\nAffectsAbovePercent=0.25\nAffectsBelowPercent=0.75\n\
             AffectsVeterancy=Veteran,Elite\nAffectsInvokerOnly=yes\n\
             AffectsInvokerOnly.Reverse=yes\nAffectsInvokerOnly.IgnoreInvokerState=no\n\
             [Stock]\nFixtureOnly=1\n",
        );
        let threshold =
            WarheadType::from_ini_section("Threshold", ini.section("Threshold").unwrap());
        assert_eq!(threshold.affects_above_percent, 0.25);
        assert_eq!(threshold.affects_below_percent, 0.75);
        assert!(threshold.health_check());
        assert!(threshold.veterancy_check());
        assert!(threshold.affects_invoker_only);
        assert!(threshold.affects_invoker_only_reverse);
        assert_eq!(
            threshold.affects_invoker_only_ignore_invoker_state,
            Some(false)
        );
        assert!(
            threshold
                .affects_veterancy
                .contains(crate::rules::phobos_airburst::AffectedVeterancy::VETERAN)
        );

        let stock = WarheadType::from_ini_section("Stock", ini.section("Stock").unwrap());
        assert!(!stock.health_check());
        assert!(!stock.veterancy_check());
        assert!(!stock.affects_invoker_only);
        assert_eq!(stock.affects_invoker_only_ignore_invoker_state, None);
    }

    /// `InfDeath=` (`+0x120`): the constructor's 0 (`0x0075CF14`) when no
    /// layer names it, else ReadInt's value with no clamp
    /// (`0x0075D75D..0x0075D771`).
    #[test]
    fn inf_death_reads_unclamped_over_the_constructor_zero() {
        let ini = IniFile::from_str(
            "[Unset]\nFixtureOnly=1\n[Brute]\nInfDeath=10\n[High]\nInfDeath=11\n\
             [Negative]\nInfDeath=-2\n",
        );
        let read = |id| WarheadType::from_ini_section(id, ini.section(id).unwrap()).inf_death;
        assert_eq!(read("Unset"), 0);
        assert_eq!(read("Brute"), 10);
        assert_eq!(read("High"), 11);
        assert_eq!(read("Negative"), -2);
    }

    #[test]
    fn postmortem_fields_preserve_signed_and_f32_inputs() {
        let ini = IniFile::from_str(
            "[OilExplosionWH]\nCellSpread=4\nCausesDelayKill=yes\n\
             DelayKillFrames=-7\nDelayKillAtMax=7.1\n",
        );
        let wh =
            WarheadType::from_ini_section("OilExplosionWH", ini.section("OilExplosionWH").unwrap());
        assert!(wh.causes_delay_kill);
        assert_eq!(wh.delay_kill_frames, -7);
        assert_eq!(
            wh.delay_kill_at_max_f64.to_bits(),
            f64::from(7.1_f32).to_bits()
        );
    }

    fn parasite_override_rules(
        general: &str,
        combat_damage: &str,
        audio_visual: &str,
        warhead: &str,
    ) -> crate::rules::ruleset::RuleSet {
        crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\n{general}\n\
             [CombatDamage]\n{combat_damage}\n\
             [AudioVisual]\n{audio_visual}\n\
             [ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n\
             [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n\
             [Warheads]\n0=W\n[W]\nParasite=yes\n{warhead}\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        )))
        .expect("parasite override fixture")
    }

    /// Phobos parasite keys: the warhead's nullable particle, disable, culling
    /// and grapple values override `[CombatDamage]` / `[AudioVisual]`, while
    /// `[General] Phobos=no` restores every stock arm.
    #[test]
    fn parasite_overrides_read_through_phobos_switch() {
        use crate::rules::phobos_crit::AffectedTarget;

        let rules = parasite_override_rules(
            "Phobos=yes",
            "DefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes",
            "Parasite.GrappleAnim=GLOBAL_G",
            "Parasite.ParticleSystem=CUSTOM\nParasite.DisableParticleSystem=no\n\
             Parasite.CullingTarget=units,infantry\nParasite.GrappleAnim=WH_G",
        );
        assert!(rules.phobos());
        assert_eq!(
            rules.general.parasite_grapple_anim,
            Some(Some("GLOBAL_G".to_string()))
        );
        let warhead = rules.warhead("W").unwrap();
        assert_eq!(warhead.parasite_particle_system(), Some("CUSTOM"));
        assert_eq!(warhead.parasite_disable_particle_system(), Some(false));
        assert_eq!(
            warhead.parasite_culling_target().bits(),
            AffectedTarget::UNIT.bits() | AffectedTarget::INFANTRY.bits()
        );
        assert_eq!(warhead.parasite_grapple_anim(), Some(Some("WH_G")));
        assert_eq!(rules.parasite_particle_system_for(warhead), Some("CUSTOM"));
        assert!(!rules.parasite_disable_particle_system_for(warhead));
        assert_eq!(
            rules.parasite_culling_target_for(warhead).bits(),
            AffectedTarget::UNIT.bits() | AffectedTarget::INFANTRY.bits()
        );
        assert_eq!(rules.parasite_grapple_anim_for(warhead), Some("WH_G"));

        let inherited = parasite_override_rules(
            "Phobos=yes",
            "DefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes",
            "Parasite.GrappleAnim=GLOBAL_G",
            "",
        );
        let warhead = inherited.warhead("W").unwrap();
        assert_eq!(warhead.parasite_particle_system(), None);
        assert_eq!(
            inherited.parasite_particle_system_for(warhead),
            Some("SPARKS")
        );
        assert!(inherited.parasite_disable_particle_system_for(warhead));
        assert_eq!(
            inherited.parasite_culling_target_for(warhead),
            AffectedTarget::INFANTRY
        );
        assert_eq!(
            inherited.parasite_grapple_anim_for(warhead),
            Some("GLOBAL_G")
        );

        let cleared = parasite_override_rules(
            "Phobos=yes",
            "DefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes",
            "Parasite.GrappleAnim=GLOBAL_G",
            "Parasite.DisableParticleSystem=<default>\nParasite.GrappleAnim=none",
        );
        let warhead = cleared.warhead("W").unwrap();
        assert_eq!(warhead.parasite_disable_particle_system(), None);
        assert!(cleared.parasite_disable_particle_system_for(warhead));
        assert_eq!(warhead.parasite_grapple_anim(), Some(None));
        assert_eq!(cleared.parasite_grapple_anim_for(warhead), None);

        let off = parasite_override_rules(
            "Phobos=no",
            "DefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes",
            "Parasite.GrappleAnim=GLOBAL_G",
            "Parasite.ParticleSystem=CUSTOM\nParasite.DisableParticleSystem=no\n\
             Parasite.CullingTarget=units\nParasite.GrappleAnim=none",
        );
        assert!(!off.phobos());
        let warhead = off.warhead("W").unwrap();
        assert_eq!(
            off.parasite_culling_target_for(warhead),
            AffectedTarget::INFANTRY
        );
        assert!(!off.parasite_disable_particle_system_for(warhead));
        assert_eq!(off.parasite_particle_system_for(warhead), Some("SPARKS"));
        assert_eq!(off.parasite_grapple_anim_for(warhead), Some("SQDG"));
    }

    /// Unknown type references fail their read, `<default>` clears a nullable
    /// particle system, and `none` suppresses the grapple animation; every
    /// parasite key opens the Phobos switch on its own.
    #[test]
    fn parasite_reference_parsing_and_switch_openers() {
        use crate::rules::phobos_crit::AffectedTarget;

        let unknown = parasite_override_rules(
            "Phobos=yes",
            "DefaultSparkSystem=SPARKS",
            "Parasite.GrappleAnim=MISSING",
            "Parasite.ParticleSystem=MISSING\nParasite.GrappleAnim=MISSING\n\
             Parasite.CullingTarget=units,bogus",
        );
        let warhead = unknown.warhead("W").unwrap();
        assert_eq!(warhead.parasite_particle_system(), None);
        assert_eq!(
            unknown.parasite_particle_system_for(warhead),
            Some("SPARKS")
        );
        assert_eq!(warhead.parasite_grapple_anim(), None);
        assert_eq!(unknown.general.parasite_grapple_anim, None);
        assert_eq!(unknown.parasite_grapple_anim_for(warhead), Some("SQDG"));
        assert_eq!(
            warhead.parasite_culling_target(),
            AffectedTarget::INFANTRY,
            "a list with an unrecognised token fails as a whole"
        );

        let cleared = parasite_override_rules(
            "Phobos=yes",
            "DefaultSparkSystem=SPARKS",
            "Parasite.GrappleAnim=none",
            "Parasite.ParticleSystem=<default>\nParasite.GrappleAnim=<default>",
        );
        let warhead = cleared.warhead("W").unwrap();
        assert_eq!(warhead.parasite_particle_system(), None);
        assert_eq!(
            cleared.parasite_particle_system_for(warhead),
            Some("SPARKS")
        );
        assert_eq!(warhead.parasite_grapple_anim(), None);
        assert_eq!(cleared.general.parasite_grapple_anim, Some(None));
        assert_eq!(cleared.parasite_grapple_anim_for(warhead), None);

        for (combat_damage, audio_visual, warhead) in [
            ("Parasite.DisableParticleSystem=yes", "", ""),
            ("", "Parasite.GrappleAnim=GLOBAL_G", ""),
            ("", "", "Parasite.DisableParticleSystem=yes"),
            ("", "", "Parasite.ParticleSystem=CUSTOM"),
            ("", "", "Parasite.CullingTarget=units"),
            ("", "", "Parasite.GrappleAnim=WH_G"),
        ] {
            let rules =
                parasite_override_rules("FixtureOnly=1", combat_damage, audio_visual, warhead);
            assert!(
                rules.phobos(),
                "each parasite key must open the Phobos switch: {combat_damage} {audio_visual} {warhead}"
            );
        }
    }

    /// The ordered rules passes keep each live parasite value when a later
    /// layer supplies a token the Phobos reader rejects (or an ignored
    /// `<default>` for the nullable index).
    #[test]
    fn parasite_layers_keep_earlier_values_on_rejected_later_reads() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::phobos_crit::AffectedTarget;
        use crate::rules::ruleset::RuleSet;

        let base = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n\
             [CombatDamage]\nDefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes\n\
             [ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n\
             [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n\
             [Warheads]\n0=W\n[W]\nParasite=yes\n\
             Parasite.ParticleSystem=CUSTOM\nParasite.DisableParticleSystem=no\n\
             Parasite.CullingTarget=units\nParasite.GrappleAnim=WH_G\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut layers = RulesLayerStack::new(base);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[AudioVisual]\nParasite.GrappleAnim=MISSING\n\
                 [CombatDamage]\nParasite.DisableParticleSystem=bogus\n\
                 [W]\nParasite.ParticleSystem=MISSING\n\
                 Parasite.DisableParticleSystem=bogus\n\
                 Parasite.CullingTarget=units,bogus\nParasite.GrappleAnim=MISSING\n",
            ),
        );
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[AudioVisual]\nParasite.GrappleAnim=<default>\n\
                 [CombatDamage]\nParasite.DisableParticleSystem=bogus\n\
                 [W]\nParasite.ParticleSystem=MISSING\n\
                 Parasite.DisableParticleSystem=bogus\n\
                 Parasite.CullingTarget=<default>\nParasite.GrappleAnim=<default>\n",
            ),
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("layered parasite rules");
        assert!(rules.phobos());
        assert_eq!(
            rules.general.parasite_grapple_anim,
            Some(Some("GLOBAL_G".to_owned()))
        );
        assert!(rules.combat_damage.parasite_disable_particle_system);
        let warhead = rules.warhead("W").unwrap();
        assert_eq!(warhead.parasite_particle_system(), Some("CUSTOM"));
        assert_eq!(warhead.parasite_disable_particle_system(), Some(false));
        assert_eq!(
            warhead.parasite_culling_target().bits(),
            AffectedTarget::UNIT.bits()
        );
        assert_eq!(warhead.parasite_grapple_anim(), Some(Some("WH_G")));
    }

    /// A later layer's `none`/`<default>` clears only the nullable fields that
    /// Phobos clears, while an ignored `<default>` on a `NullableIdx` keeps the
    /// earlier animation.
    #[test]
    fn parasite_layers_clear_nullables_and_explicit_none_through_phobos_reads() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::phobos_crit::AffectedTarget;
        use crate::rules::ruleset::RuleSet;

        let base = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n\
             [CombatDamage]\nDefaultSparkSystem=SPARKS\nParasite.DisableParticleSystem=yes\n\
             [ParticleSystems]\n0=SPARKS\n1=CUSTOM\n[SPARKS]\n[CUSTOM]\n\
             [Animations]\n0=SQDG\n1=GLOBAL_G\n2=WH_G\n\
             [Warheads]\n0=W\n[W]\nParasite=yes\n\
             Parasite.ParticleSystem=CUSTOM\nParasite.DisableParticleSystem=no\n\
             Parasite.CullingTarget=units\nParasite.GrappleAnim=WH_G\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut layers = RulesLayerStack::new(base);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[AudioVisual]\nParasite.GrappleAnim=<default>\n\
                 [CombatDamage]\nParasite.DisableParticleSystem=no\n\
                 [W]\nParasite.ParticleSystem=none\n\
                 Parasite.DisableParticleSystem=<default>\n\
                 Parasite.CullingTarget=none\nParasite.GrappleAnim=none\n",
            ),
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("layered parasite clears");
        assert!(rules.phobos());
        assert_eq!(
            rules.general.parasite_grapple_anim,
            Some(Some("GLOBAL_G".to_owned()))
        );
        assert!(!rules.combat_damage.parasite_disable_particle_system);
        let warhead = rules.warhead("W").unwrap();
        assert_eq!(warhead.parasite_particle_system(), None);
        assert_eq!(rules.parasite_particle_system_for(warhead), Some("SPARKS"));
        assert_eq!(warhead.parasite_disable_particle_system(), None);
        assert!(!rules.parasite_disable_particle_system_for(warhead));
        assert_eq!(
            warhead.parasite_culling_target().bits(),
            AffectedTarget::NONE.bits()
        );
        assert_eq!(
            rules.parasite_culling_target_for(warhead).bits(),
            AffectedTarget::NONE.bits()
        );
        assert_eq!(warhead.parasite_grapple_anim(), Some(None));
        assert_eq!(rules.parasite_grapple_anim_for(warhead), None);

        let mut global_layers = RulesLayerStack::new(IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [AudioVisual]\nParasite.GrappleAnim=GLOBAL_G\n\
             [Animations]\n0=SQDG\n1=GLOBAL_G\n\
             [Warheads]\n0=W\n[W]\n",
        ));
        global_layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[AudioVisual]\nParasite.GrappleAnim=none\n"),
        );
        let global =
            RuleSet::from_rules_layers(&global_layers).expect("layered global grapple clear");
        assert_eq!(global.general.parasite_grapple_anim, Some(None));
        assert_eq!(
            global.parasite_grapple_anim_for(global.warhead("W").unwrap()),
            None
        );
    }

    use crate::rules::ruleset::RuleSet;

    fn jumpjet_override_rules(general: &str, extra: &str) -> RuleSet {
        let ini = IniFile::from_str(&format!(
            "[General]\n{general}\n\
             [Warheads]\n0=W\n[W]\nIsLocomotor=yes\nLocomotor=Jumpjet\n\
             JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
             JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
             JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n\
             {extra}\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        RuleSet::from_ini(&ini).unwrap()
    }

    #[test]
    fn jumpjet_overrides_read_through_phobos_switch() {
        let rules = jumpjet_override_rules("Phobos=yes", "");
        assert!(rules.phobos());
        let overrides = rules.warhead("W").unwrap().jumpjet_override;
        assert_eq!(overrides.turn_rate, Some(9));
        assert_eq!(overrides.speed, Some(33));
        assert_eq!(overrides.climb, Some(7.5));
        assert_eq!(overrides.crash, Some(11.0));
        assert_eq!(overrides.height, Some(900));
        assert_eq!(overrides.accel, Some(3.5));
        assert_eq!(overrides.wobbles, Some(0.5));
        assert_eq!(overrides.no_wobbles, Some(true));
        assert_eq!(overrides.deviation, Some(77));

        let auto = RuleSet::from_ini(&IniFile::from_str(
            "[Warheads]\n0=W\n[W]\nJumpjetSpeed=31\n",
        ))
        .unwrap();
        assert!(
            auto.phobos(),
            "a Jumpjet override key opens the Phobos switch"
        );
        assert_eq!(auto.warhead("W").unwrap().jumpjet_override.speed, Some(31));

        let off = jumpjet_override_rules("Phobos=no", "");
        assert!(!off.phobos());
        assert_eq!(
            off.warhead("W").unwrap().jumpjet_override,
            crate::rules::jumpjet_params::JumpjetOverride::default(),
            "with Phobos off the target type's own Jumpjet block stands"
        );
    }

    #[test]
    fn jumpjet_override_layers_retain_rejected_values_and_clear_defaults() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

        let base = IniFile::from_str(
            "[General]\nPhobos=yes\n\
             [Warheads]\n0=W\n[W]\nIsLocomotor=yes\nLocomotor=Jumpjet\n\
             JumpjetTurnRate=9\nJumpjetSpeed=33\nJumpjetClimb=7.5\n\
             JumpjetCrash=11\nJumpjetHeight=900\nJumpjetAccel=3.5\n\
             JumpjetWobbles=.5\nJumpjetNoWobbles=yes\nJumpjetDeviation=77\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut layers = RulesLayerStack::new(base);
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[W]\nJumpjetTurnRate=bad\nJumpjetSpeed=bad\nJumpjetClimb=bad\n\
                 JumpjetCrash=bad\nJumpjetHeight=bad\nJumpjetAccel=bad\n\
                 JumpjetWobbles=bad\nJumpjetNoWobbles=bad\nJumpjetDeviation=bad\n",
            ),
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("layered jumpjet rejects");
        let retained = rules.warhead("W").unwrap().jumpjet_override;
        assert_eq!(retained.turn_rate, Some(9));
        assert_eq!(retained.speed, Some(33));
        assert_eq!(retained.climb, Some(7.5));
        assert_eq!(retained.crash, Some(11.0));
        assert_eq!(retained.height, Some(900));
        assert_eq!(retained.accel, Some(3.5));
        assert_eq!(retained.wobbles, Some(0.5));
        assert_eq!(retained.no_wobbles, Some(true));
        assert_eq!(retained.deviation, Some(77));

        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[W]\nJumpjetSpeed=<default>\nJumpjetHeight=<default>\n\
                 JumpjetNoWobbles=<default>\nJumpjetDeviation=<default>\n",
            ),
        );
        let cleared = RuleSet::from_rules_layers(&layers).expect("layered jumpjet clears");
        let overrides = cleared.warhead("W").unwrap().jumpjet_override;
        assert_eq!(overrides.turn_rate, Some(9));
        assert_eq!(overrides.speed, None);
        assert_eq!(overrides.height, None);
        assert_eq!(overrides.no_wobbles, None);
        assert_eq!(overrides.deviation, None);
        assert_eq!(overrides.climb, Some(7.5));
        assert_eq!(overrides.crash, Some(11.0));
        assert_eq!(overrides.accel, Some(3.5));
        assert_eq!(overrides.wobbles, Some(0.5));
    }

    /// The parasite settings add a Phobos-only digest block: changing a value
    /// changes the hash while the switch is on, and keys ignored under
    /// `[General] Phobos=no` leave the stock digest untouched.
    #[test]
    fn parasite_settings_enter_the_digest_only_while_phobos_is_on() {
        let mut custom = parasite_override_rules(
            "Phobos=yes",
            "",
            "",
            "Parasite.ParticleSystem=CUSTOM\nParasite.CullingTarget=units\n\
             Parasite.GrappleAnim=WH_G",
        );
        let mut plain = parasite_override_rules("Phobos=yes", "", "", "");
        custom.source_ini_hash = 0;
        plain.source_ini_hash = 0;
        assert_ne!(
            custom.simulation_config_hash(),
            plain.simulation_config_hash()
        );

        let mut off_custom = parasite_override_rules(
            "Phobos=no",
            "",
            "",
            "Parasite.ParticleSystem=CUSTOM\nParasite.CullingTarget=units\n\
             Parasite.GrappleAnim=WH_G",
        );
        let mut off_plain = parasite_override_rules("Phobos=no", "", "", "");
        off_custom.source_ini_hash = 0;
        off_plain.source_ini_hash = 0;
        assert_eq!(
            off_custom.simulation_config_hash(),
            off_plain.simulation_config_hash()
        );
    }

    /// Phobos `WarheadTypeExt::LoadFromINIFile` defaults (`Body.h:506..526`)
    /// and `Valueable<AffectedVeterancy>` whole-token failure.
    #[test]
    fn phobos_trigger_keys_read_defaults_and_reject_unknown_veterancy() {
        let ini = IniFile::from_str(
            "[Default]\nFixtureOnly=1\n\
             [Set]\nAffectsNeutral=no\nAffectsBelowPercent=0.5\n\
             AffectsAbovePercent=0.25\nAffectsVeterancy=elite,rookie\n\
             EffectsRequireVerses=no\n\
             [BadRank]\nAffectsVeterancy=rookie,typo\n",
        );
        let default = WarheadType::from_ini_section("Default", ini.section("Default").unwrap());
        assert!(default.affects_neutral);
        assert!(default.effects_require_verses);
        assert_eq!(default.affects_below_percent, 1.0);
        assert_eq!(default.affects_above_percent, 0.0);
        assert_eq!(
            default.affects_veterancy,
            crate::rules::phobos_airburst::AffectedVeterancy::ALL
        );
        assert!(!default.health_check());
        assert!(!default.veterancy_check());

        let set = WarheadType::from_ini_section("Set", ini.section("Set").unwrap());
        assert!(!set.affects_neutral);
        assert!(!set.effects_require_verses);
        assert_eq!(set.affects_below_percent, 0.5);
        assert_eq!(set.affects_above_percent, 0.25);
        assert!(set.health_check());
        assert!(set.veterancy_check());
        assert_eq!(
            set.affects_veterancy.bits(),
            crate::rules::phobos_airburst::AffectedVeterancy::ELITE.bits()
                | crate::rules::phobos_airburst::AffectedVeterancy::ROOKIE.bits()
        );

        let bad = WarheadType::from_ini_section("BadRank", ini.section("BadRank").unwrap());
        assert_eq!(
            bad.affects_veterancy,
            crate::rules::phobos_airburst::AffectedVeterancy::ALL,
            "one unknown token abandons the whole value"
        );
    }

    #[test]
    fn phobos_trigger_singular_affect_keys_are_ignored() {
        let ini =
            IniFile::from_str("[Singular]\nAffectBelowPercent=0.5\nAffectAbovePercent=0.25\n");
        let wh = WarheadType::from_ini_section("Singular", ini.section("Singular").unwrap());
        assert_eq!(wh.affects_below_percent, 1.0);
        assert_eq!(wh.affects_above_percent, 0.0);
        assert!(!wh.health_check());
    }

    #[test]
    fn phobos_trigger_percent_values_parse_with_percent_scale() {
        let ini =
            IniFile::from_str("[Percent]\nAffectsBelowPercent=50%\nAffectsAbovePercent=25%\n");
        let wh = WarheadType::from_ini_section("Percent", ini.section("Percent").unwrap());
        assert_eq!(wh.affects_below_percent, 0.5);
        assert_eq!(wh.affects_above_percent, 0.25);
        assert!(wh.health_check());
    }

    #[test]
    fn phobos_trigger_keys_retain_previous_layer_values() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
        use crate::rules::ruleset::RuleSet;

        let mut layers = RulesLayerStack::new(IniFile::from_str(
            "[Warheads]\n0=W\n[W]\n\
             AffectsBelowPercent=0.5\nAffectsAbovePercent=0.25\n\
             AffectsVeterancy=veteran\nAffectsNeutral=no\nEffectsRequireVerses=no\n",
        ));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str(
                "[W]\nAffectsBelowPercent=junk\nAffectsAbovePercent=junk\n\
                 AffectsVeterancy=veteran,typo\nAffectsNeutral=junk\n\
                 EffectsRequireVerses=junk\n",
            ),
        );
        let rules = RuleSet::from_rules_layers(&layers).expect("layered trigger fixture");
        let wh = rules.warhead("W").expect("warhead");
        assert_eq!(wh.affects_below_percent, 0.5);
        assert_eq!(wh.affects_above_percent, 0.25);
        assert_eq!(
            wh.affects_veterancy,
            crate::rules::phobos_airburst::AffectedVeterancy::VETERAN
        );
        assert!(!wh.affects_neutral);
        assert!(!wh.effects_require_verses);
    }

    /// Each trigger-condition key is a Phobos key: Auto mode selects the
    /// extension from any one alone, and a master `Phobos=no` still keeps it off.
    #[test]
    fn trigger_conditions_are_phobos_switch_inputs() {
        use crate::rules::ruleset::RuleSet;

        fn rules(general: &str, warhead: &str) -> RuleSet {
            RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\n{general}\n[Warheads]\n0=W\n[W]\n{warhead}\n"
            )))
            .expect("trigger warhead fixture")
        }

        for warhead in [
            "AffectsBelowPercent=0.5\n",
            "AffectsAbovePercent=0.1\n",
            "AffectsVeterancy=rookie\n",
            "AffectsNeutral=no\n",
            "EffectsRequireVerses=no\n",
        ] {
            let neutral = rules("FixtureOnly=1", warhead);
            assert!(neutral.phobos(), "{warhead} selects Phobos in Auto");
            let off = rules("Phobos=no", warhead);
            assert!(!off.phobos(), "{warhead} respects Phobos=no");
        }
        let neutral = rules("FixtureOnly=1", "AffectsNeutral=no\n");
        assert!(!neutral.warhead("W").unwrap().affects_neutral);
    }

    /// The Kratos warhead reader also reads Ares' `AllowZeroDamage` and
    /// `EffectsRequireDamage`; its copies must leave those shared keys to Ares
    /// and not select Kratos by themselves.
    #[test]
    fn shared_ares_warhead_keys_still_select_ares_with_kratos_reader() {
        use crate::rules::ruleset::RuleSet;

        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for warhead in ["AllowZeroDamage=yes\n", "EffectsRequireDamage=yes\n"] {
            let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                "[General]\nFixtureOnly=1\n[Warheads]\n0=W\n[W]\n{warhead}"
            )))
            .expect("shared warhead fixture");
            assert!(rules.ares(), "{warhead} selects Ares in Auto");
            assert!(!rules.kratos(), "{warhead} must not select Kratos");
        }
    }
}
