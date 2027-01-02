---
layout: default
title: "AttachEffectTypes"
lang: en
support:
  - extension: Kratos
    state: implemented
    optional: true
---

# AttachEffectTypes

Kratos AttachEffectTypes has no standalone registry: any rules section with a non-zero
`Duration` and effect keys can be an AttachEffect definition. VERA reads the core fields in
`src/rules/kratos_attach_effect.rs` following `AttachEffectData.h`, `EffectData.h` and
`AttachEffectScript.cpp` (`Duration`, `HoldDuration`, `Delay`, `RandomDelay`, `InitialDelay`,
`InitialRandomDelay`, `Next`, `Group`, `Cumulative`, `MaxStack`, `ResetDurationOnReapply`,
`AttachWithOutTypes`, `AttachOnceInTechnoType`, `Inheritable`/`DiscardOnTransform`, and
more), and keeps each entity's instance list, delays, lifetime, groups and folded status cache
in `src/sim/kratos_attach_effect.rs`.

Attach sources:

- `[TechnoType]` `AttachEffectTypes=` and `AttachEffectTypeN` groups seed once on the object's
  first Kratos frame;
- warhead `AttachEffectTypes=`, `AttachToSource=`, `GetEffectTypes=`,
  `CellSpread.MaxAttachTechno=`, `AffectShooter=`, `AffectInAir=` and `AffectStand=` run at the
  `MapClass::DamageArea` hook (`0x489280`) in distance order; `AffectStand=no` skips stands and
  `CanDamageMe` gates on `AllowZeroDamage=`, `EffectsRequireVerses=` and `EffectsRequireDamage=`
  (MaxDamage preview and real damage at the target distance); Kratos float/percent lists follow
  `Parser<double>`'s single-precision `%` parsing (`50%` is 0.5);
- weapon `Feedback.AttachEffects=` / `Feedback.AttachChances=` /
  `Feedback.AttachToTransporter=` feed effects back to the firer or its transport on firing;
- `Status.RangeCell`/`RangeMultiplier` add to the `In_WeaponRange`/`In_Range` range math.

Wired effect/status modules: `Status.FirepowerMultiplier`, `ArmorMultiplier`,
`SpeedMultiplier`, `ROFMultiplier`, `RangeMultiplier`, `RangeCell`, `Cloakable`,
`ForceDecloak`; `Weapon.Disable`; `NoMoneyNoTalk` supply; `Freeze.Enable`; `DamageSelf`
(`Damage`, `ROF`, `Warhead`, `IgnoreArmor`, `FirepowerMultiplier`, `Peaceful`,
`TriggeredTimes`); `DestroySelf` (`Delay`, `Peaceful`, `InTransport`); `Immune`
(`AntiWarheads`, `AcceptWarheads`, `Radiation`, `Poison`, `PsionicWeapons`, `EMP` plus
`MindControl`/`Berserk`, `Psychic`, `Chrono`, `EMP` and parasite immunity predicates; a target's `AntiWarheads`/`AcceptWarheads` and `Temporal`/`IsLocomotor` immunities also refuse weapon targeting/fire in `CanFire` —
the "no effect on same side as firer" immunity particles remain unwired); the top-level
health-percentage activation band (`ActiveWhenHealthPercent`/`DeactiveWhenHealthPercent`
pauses/resumes the effect and skips status folding); `Transform` (`Transform.Type`
switches the unit type while active and restores the original type on end/death); `Counter` / `CountTrigger`
(`Mark`, `Num`/`Max`/`Min`, `ReactionMode`/`Reaction.*` shield and hit-point consumption in the
damage receiver, `RemoveWhenNums`); `Stack` (`Watch`, `WatchMission`, `Level`/`Condition`,
attach/source-get and remove actions); `Ammo` / `AmmoTrigger` (`Num`/`NumType`/`NumFromSource`,
`Action`, `ResetNum`, `RemoveWhenNums`, hit reaction); `Copy` (`From`, `Watch`, `AttachTo`,
`AttachFrom`, `Cut`, `Delay`, `TriggeredTimes`) and `Trace` (watch filtering, attach lists,
target/source/initial-source removal, `AttachTo`/`AttachFrom`, `Delay`, `TriggeredTimes`);
`Vampire` (attacker heal from real damage with chance/filter/`TriggeredTimes`),
`BodySpin` (`Speed`, `SweepPeriod` body-heading sweep), `DamageReaction`
(`Evasion`/`Reduce`/`Fortitude`/`Prevent` with chance, delay, `TriggeredTimes`,
triggered attach effects and `Anim`/`AnimFLH`/`AnimDelay` response animations) and
`DamageControl` (priority-ranked evasion add/mul and reduce/fortitude modifiers,
prevent with regroup, per-frame counters, triggered attach effects and
`Anim`/`AnimFLH`/`AnimDelay` response animations) before armor/verses; `Revenge` (`DamageSelfPercent`, `DamageEnemyPercent`, `DamageSourcePercent`,
`Realtime`/death end, `FromSource`/`ToSource`, `ActiveOnce`, chance/warhead filters,
triggered AE on the revenge target, and `WeaponIndex` / custom weapon list `Types`
firing at the revenge target through a follow-up at damage end) on real damage; `TurretSpin` (`Speed`/`SweepPeriod`
turret-heading sweep) and `Broadcast` (`Rate`-paced range scan attaching `Types`/`GetTypes`
with filters, distance ordering and `MaxAttachTechno`); `Teleport` (`MoveTo`/`Offset`
facing-relative FLH, `RangeMin`/`RangeMax`, `Distance`, `Delay`, `ClearTarget` and
`TriggeredTimes` relocate the host), `Scatter` (first converts `MoveToFLH` into a
destination cell, then pushes the scatter follow-up), `BlackHole` (per-frame
`Range`/elite `EliteRange`/filter/distance scan pulling non-host units toward the host with
`CaptureSpeed`, `FullAirspace`/`ClearTarget`), `GiftBox` (on host death or when health
falls to `OpenWhenHealthPercent`, after `Delay`/`RandomDelay`, spawns gifts from
`Types`/`RandomType`/weights, `Chances`, `Nums`, `Dynamic`/`DynamicFromSource`, with
`OnlyOpenWhenMarks`, elite `EliteTypes` switching with delay recomputation, `RandomRange` random-cell placement
and forced host cell when `RandomRange<=0`, `Remove`/`Explodes` cleanup,
`HealthNumber`/`InheritHealthNumber`/`IsTransform` health inheritance and transform-forced
inheritance, `InheritExp`/`InheritAmmo`/`InheritROF`/`InheritAE` (including `RemoveEffects` and surviving-AE transfer),
`ForceMission`, `InheritTarget` (inherits target and mission when attackable), `RealCoords` (releases at host coords, i.e. a building's foundation centre), `RandomToEmptyCell`/`EmptyCell` occupancy checks with fallback to the host cell when no candidate is clear, scatter when no destination exists, and selection synchronization from the host); `Host` (shares the spawn path and
forces `Remove=no`, `Destroy=no`, `EmptyCell=yes`, default `RandomRange=1`, and disables
passenger/ROF/ammo/AE inheritance per `HostData`), `DestroyAnim` (plays
the configured `Types`/`Random` animation on host death) and `AttackBeacon`
(`Rate`/`TriggeredTimes`-paced scan of idle/guard units in range, recruiting them by
base or `EliteData` `Types`/`Nums`/`Rate`/`RangeMin`/`RangeMax`/`Force`/`Count`/`TargetToCell`
and total `Count` to attack the host or its cell; marks recruited units with
`AttackBeaconRecruited` and clears their forced target after their next shot; defaults to the
host's own house and deactivates on civilian hosts; uses 3D lepton distance with
0.5x scaling for airborne aircraft, and filters candidates with `SelectWeapon` +
warhead-armor versus + `GetFireError` `CanAttack`), and `Animation` (plays
`ActiveAnim` at start, keeps `IdleAnim` alongside the host and retires it synchronously
on end, then plays `DoneAnim`; the slot `Offset` rotates with the host's body
facing, `IsOnWorld` fixes it to the world axes, and `IsOnTurret` adds the art
`TurretOffset` and rotates with the turret facing; `Anim.Idle.RemoveInCloak` (default on) kills the idle animation while the host is
cloaked or transitioning and recreates it when visible; `Anim.Idle.TranslucentInCloak`
(with `RemoveInCloak=no`) fades the idle animation to translucent while cloaked and
restores it on uncloak; and `Anim.Idle.Visibility` filters the idle animation against
the local viewer by `OWNER`/`ALLIES`/`ENEMIES`/`NONE` relation),
`DamageSelf.WarheadAnim` (plays the warhead's impact animation on each trigger) and
`DamageSelf.Decloak` (without it a cloaked host takes direct health loss instead of
`ReceiveDamage` unless the hit is lethal; with it damage uses the normal receiver),
`DamageSelf`/`BlackHole` `Powered`/`DeactiveWhenCivilian` gates (`BlackHole` advances its
cooldown before the civilian check, as upstream does), base `Dynamic`/`DynamicFromSource`
filling both base and elite gift lists for `GiftBox`/`Host` (overriding `EliteTypes`),
`Feedback` `DeactiveWhenCivilian` filtering of Civilian-side shooters, and `FireSuper` (after a successful shot triggers configured SuperWeapons with base or elite
`WeaponIndex`, `Reload`, `ToTarget`, elite `EliteTypes`/`EliteChances`/`EliteRealLaunch`,
`Chances`, `RealLaunch`, `TriggeredTimes` and civilian gating; a
non-`RealLaunch` charge is forced charged before the stock `Launch` consumes it),
`AutoWeapon` (when `WeaponIndex` is set uses the shooter's own weapon slot, otherwise selects from `Types` / elite `EliteTypes` with `RandomTypesNum`/`RandomWeights`, and fires through `AttachFire::FireCustomWeapon`; `FireToTarget=yes` uses the host's current target, while default `FireToTarget=no` fires at a fake point target at the exact world coordinate derived from `TargetFLH` (not the cell centre; overridden by `FireFLH + MoveTo` when `MoveTo` is non-zero), and range, aiming and impact all use that standalone point target; `FireFLH` (elite `EliteFireFLH`) replaces the custom launch point through Kratos `AttachFire`'s FLH coordinate resolution — buildings rotate by `PrimaryFacing` only, other units compose the locomotor matrix, ART `TurretOffset` and turret-minus-body angle; `IsOnTarget=yes` rotates that FLH around the target coordinate by the shooter-to-target direction (elite `EliteTargetFLH`/`EliteMoveTo` override the target FLH); `LaunchFromProjectile=yes` on an AE attached by a warhead with a non-empty detonation coordinate launches the custom weapon from that warhead location and skips the FLH resolution (the instance records `FromWarhead`/`WarheadLocation`); `IsAttackerMark=yes` switches the shooter between host-attacks-source and source-attacks-host by `ReceiverAttack` and ends the AE if the source dies; `ReceiverOwnBullet=no` credits the shot to the AE source's house instead of the shooter's, and `AttackFromSpawnOwner=yes` replaces that attacker house with a live spawn owner when the attacking object has one; keeps a per-AE per-weapon-ID ROF timer and ends on `FireOnce` after launch), `ExtraFire` (on each successful host shot fires the configured extra weapons from `ExtraFire.Primary`/`Secondary` or the `ExtraFire.WeaponN` slot map when `WeaponCount>0`, including elite `ElitePrimary`/`EliteSecondary`/`EliteWeaponN`; keeps a per-instance per-weapon ROF timer governed by the weapon's `AttachFire.UseROF`/`CheckROF`, and honours `AttachFire.CheckRange`, `AttachFire.OnlyFireInTransport`, `AttachFire.UseAlternateFLH` and `AttachFire.Feedback` (firing at the host itself); custom fire applies the `AttachFireData` target gates before firing (`CheckAA`/`CheckAAOnly`/`CheckAG`/`CheckVersus`, `OnlyFireWhenHP`/`OnlyFireWhenTargetHP`, `AffectTerrain`/`AffectCell`, `AffectTypes`/`NotAffectTypes`, category/house/mark filters), and `CheckRange` adds the shooter's `AirRangeBonus` against air targets; custom shots go through `AttachFire::FireCustomWeapon` and skip `TechnoClass::Fire`, so they do not re-enter `ExtraFire`; `ExtraFire.PrimaryFLH`/`SecondaryFLH`/`WeaponNFLH` replace the custom launch point using the same slot rules, and `PrimaryOnTarget`/`SecondaryOnTarget`/`WeaponNOnTarget` rotate that FLH around the target by the shooter-to-target direction, `PrimaryOnBody`/`SecondaryOnBody`/`WeaponNOnBody` keep it on the body heading and skip `TurretOffset` and the turret turn (`GetFLHAbsoluteCoords(..., isOnTurret = !isOnBody)`), with `WeaponCount>0` using only a configured `WeaponNFLH`; FLH data follows upstream: an enabled base FLH initializes both base and elite (elite then overrides elite), and a disabled rules FLH falls back to the ART `ExtraFire.*FLH` keys of `WhoIsShooter(pTechno)`, the outermost transport; with `UseAlternateFLH=yes` an embarked host substitutes the transport type's ART `AlternateFLH0..4` for its 1-based `Passengers.IndexOf` cargo position 1–5, while `OnTarget` keeps the originally selected FLH mode; `AttachFire.RadialFire`/`RadialAngle`/`RadialZ` fan every custom-weapon `Burst` shot around the firing facing via `RadialFire::GetBulletVelocity` (`RadialZ` adds the vertical tilt), and without `SimulateBurst` all `Burst` shots launch in the same frame; with `SimulateBurst` a `Burst>1` custom weapon is queued and released one step at a time on `AttachFire.SimulateBurstDelay`, with `SimulateBurstMode` 0/1/2/3 FLH Y mirroring (mode 3 fires mirrored pairs each step) and shooter/target/range/AA rechecks before every release), `OverrideWeapon` (replaces the fired weapon on the host's real Fire and `Fire_Death_Weapon` paths using the last active AE's `Types`, picking among multiple candidates with `Weights` and the inclusive `MakeTargetPad`/`Hit` semantics; honours `Index` slot filtering, `Chance`, elite `EliteTypes`/`EliteWeights`/`EliteIndex`/`EliteChance` overrides and the `UseToDeathWeapon` death-weapon-only gate; `AttachFire::FireCustomWeapon` custom weapons bypass `TechnoClass::Fire` and are not replaced), `Broadcast` (uses base/elite data by host
veterancy with power-off/civilian gating), and `Deselect` (deselects the host and rejects
selection admission while active), and `Paintball` (folds the active
state's `Color`/`IsHouseColor`/`ChangeColor`/`ChangeBright`/`BrightMultiplier`
and source house; SHP and VXL body draws use it to override the RGB565 colour
word and scale brightness via `GetBright` while not berserk or
iron-curtained/invulnerable, resolving `IsHouseColor` from the source house's
laser colour first and falling back to the host owner);
attach preconditions implement `PenetratesIronCurtain` (rejects attachment to a host
under an active curtain/invulnerability unless set) and `AttachNeedMoney`/`ReceiverNeedMoney`
(both read the source house's available money: positive requires at least the threshold,
negative rejects money above its absolute value); `Stand` (spawns the stand unit in the AE
source house from `Stand.Type`, placed at the `Stand.Offset` FLH offset rotated by
`Stand.Direction` in 16ths, follows the host's live position and facing each frame with
`LockDirection`/`FreeDirection`, syncs the owner via `SameHouse` when `ReceiverOwn` or
`IsVirtualTurret`, supports `SameAmmo` and `PromoteFromMaster`/`PromoteFromSpawnOwner`,
syncs `ForceAttackMaster`, `AttackSource`, `SameTarget`/`SameLoseTarget`, `Targeting` LAND/AIR
gates and `MobileFire` stop/guard missions, splits incoming damage or repair by
`DamageFromMaster`/`DamageToMaster` (`AllowShareRepair`), zeroes incoming damage on
an `Immune` stand, and reads warhead `IgnoreStandShareDamage` to skip sharing, debits one round from the master and restarts its reload clock on a `UseMasterAmmo` stand shot, refuses selection of a `VirtualUnit` stand, redirects selection to the master with `SelectToMaster`, redirects a stand kill's experience to the trainable master by `ExperienceToMaster` (skipping the stand's own native award), and redirects that award and the death weapon's bullet ownership to the living spawn owner under `ExperienceToSpawnOwner` when the master is spawned; the `Guard` and `Stop` keys pressed for a master also order its living, unselected, same-owner stands and theirs in turn (`Guard` issues AreaGuard on the stand's own current cell, `Stop` issues IDLE); attaches `AttachEffects`/`AttachEffectsFromMaster`/
`AttachEffectsFromSource`/`AttachEffectsFromSpawnOwner`, removes the stand on effect end or
pause, explodes or disappears on host death per `ExplodesWithMaster`, and on a
`MissileSpawn=yes` rocket's detonation immediately removes the Stand (exploding
when `ExplodesWithMaster=no` and `Explodes`/`ExplodesWithRocket` is on, otherwise
disappearing peacefully); `Stand.SameTilter`
copies the host's tilt rotated by the facing difference and clears the stand's own angular
rates, `Stand.StickOnFloor` snaps a non-jumpjet stand to its own cell floor while its host
is grounded, `Stand.RemoveAtSinking` removes the stand when the host sinks, and a sinking or
crashing host clears the stand's target and puts it into Sleep; `SameMoving` (also the
branch `IsTrain` takes) aligns a non-train stand's body facing to the moving host's current
facing when its anchor location changed, advances its body animation counter every
`WalkRate` frames, sets `StandIsMoving` and the Walk `IsReallyMoving`/Mech `IsMoving`
byte, and clears those flags when the host stops; SHP Unit drawing reads `StandIsMoving`
to bypass the moving gate; building and non-building stands run
`UpdatePlacement(Remove)` on spawn and every sync to leave cell occupancy lists (Structures
use the building Mark(REMOVE) transaction to release every multi-cell foundation cell; no
cell occupation, blocking, or cell-based targeting/splash), while `Stand.SamePassengers` remains a
no-op matching upstream's commented-out block; `Stand.Offset` shares
the `IsOnWorld`/`IsOnTurret` rotation rules; `Stand.ZOffset` replaces the
Ground YSort key with the master's render coords plus `2 * ZOffset` (plus the master building's
max `YSort` + 16 when `ZOffset >= 0`), orders negative-offset Air Stands before their master and
non-negative ones after it, and makes non-`IsTrain` Drive/Walk/Mech/Hover/Ship Stands follow
their master's current display layer (resubmitting on layer changes while `IsTrain` keeps its own
layer and ordinary keys); the `FootClass::GetZAdjustment` hook returns the master's ZAdjustment
for a non-`IsTrain` Stand, adding 3 for a building master when `ZOffset < 0`, otherwise
`-AdjustForZ(stand Z)`, the minimum building-animation `ZAdjust` (including turret slot 9) and -14;
`IsTrain` train cabins are supported: the host uses its own `StandTrainCabinLength` (default 512,
non-positive treated as 512) as the cabin spacing, records a trail mark of its current coordinate and
facing at the front whenever it moves more than `min(16, spacing)` leptons, and drops the oldest
mark without advancing total mileage when the mark count exceeds `(AE instance count + 1) * spacing`;
train Stands keep a shared increasing mark cursor in child order, pick the mark at least one cabin
spacing along the trail (falling back to `Stand.Offset` when no mark exists), and take that mark's
coordinate and facing; attaching a train AE orders children per `CabinHead`/`CabinGroup`
(`CabinHead=no` inserts at the front by default, `CabinHead=yes` appends, and with `CabinGroup>=0`
a non-head child goes before the first same-group child while a head child goes before the last
same-group child), so successive cabins occupy successive trail marks).

Residual: the remaining effect/status modules are parsed into `KratosAeType` but their
runtime consumers are not wired (`ECM`, `Info`, `Pump`,
`AntiBullet`, `Vector`, the "same side as firer" immunity particles, bullet-target
attachment and `EffectData` dynamic activation gates such as `AffectWho` and
`Powered`/`DeactiveWhenCivilian` on modules still waiting to be wired); `AttachFire.SimulateBurst` is wired, but Kratos `TrajectoryData.ReverseVelocity` (which sets the initial `FlipY` sign) is not parsed yet, so the initial mirror is always `+1`; `GiftBox` `InheritPassenger` (upstream v0.2.4 only parses/serializes it and uses it as a Host default, with no runtime consumer); `DamageReaction`/`DamageControl` DamageText UI is not wired (their `Anim`/`AnimFLH`/`AnimDelay` response animations now play). Reflected damage uses the
direct-damage follow-up path with the C4 warhead and `ignore_defenses` rather than gamemd's
no-warhead `TakeDamage(amount, crewed)` call. Most of their keys are already parsed into the
data model but not consumed yet.

Sources:
[AttachEffectData.h](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectData.h),
[AttachEffectScript.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/AttachEffectScript.cpp),
[AttachEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/ObjectType/AttachEffect.cpp),
[Finder.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Finder.cpp),
[Weapon.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/Helper/Weapon.cpp),
[ImmuneEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/ImmuneEffect.cpp),
[DamageSelfEffect.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/EffectType/Effect/DamageSelfEffect.cpp)
and
[DestroySelfState.cpp](https://github.com/ra2diy/KratosPP/blob/v0.2.4/src/Ext/StateType/State/DestroySelfState.cpp).
