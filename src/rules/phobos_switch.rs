//! Whether Phobos plays in a game: the one per-game switch the run-time
//! Phobos paths read, through
//! [`RuleSet::phobos`](crate::rules::ruleset::RuleSet::phobos).
//!
//! An engine extension is in every build and switches on from the game's data
//! (AGENTS.md, "Stability, extensions and online play"), as a modder expects
//! from Phobos.dll: adding Phobos keys to an INI is all it takes. Phobos plays
//! in a game when its Rules projection finds a key that a reader in
//! [`phobos_read`] asked for and no stock, Ares, Kratos or NPatch reader read in
//! that section, or when one of its Rules passes found such a key
//! ([`PhobosInputs`]). Only the readers of the Phobos pieces that run in every
//! build open that scope: the parallel AI queue limits
//! (`rules::phobos_parallel_ai_queues`), building type select
//! (`[General] BuildingTypeSelectable`), optional placement preview
//! (`[AudioVisual] PlacementPreview`, `PlacementPreview.Translucency`,
//! `PlacementGrid.Translucency`, `PlacementGrid.TranslucencyWithPreview` and a
//! BuildingType's `PlacementPreview*` keys), the last-legs sale, hunt and
//! regroup switches (`[General] AIFireSale`, `AIFireSaleDelay`, `AIAllToHunt`,
//! `GatherWhenMCVDeploy`), the unit power drain (`[General] UnitPowerDrain`
//! with the native TechnoType `Power` values), the AI's spare power (`[AI]
//! EnablePowerSurplus`, `PowerSurplus.ScaleToDrainAmount`), the target zone
//! scan (a TechnoType's `TargetZoneScanType`), the target scan/guard range (a
//! TechnoType's `AreaGuardRange` and `MaxGuardRange`), the team-member
//! considered-as list (a TechnoType's `TeamMember.ConsideredAs`), the fly
//! wobble switch
//! (`[AudioVisual] FlyNoWobbles` and an AircraftType's `FlyNoWobbles`), the
//! aircraft attack scatter switch (`[General] AircraftFiringForceScatter` and
//! an AircraftType's `FiringForceScatter`), an AircraftType's
//! `CurleyShuffle` or `IsALoaner`, the chrono teleport keys (`[General]
//! ChronoSparkleDisplayDelay`, `ChronoSparkleBuildingDisplayPositions` and
//! `ChronoSpherePreDelay`/`ChronoSphereDelay`, and a TechnoType's warp
//! animation lists with its `Chrono*` delay overrides), the
//! sinking rules (`[General] Sinkable`/`SinkSpeed`/`Sinkable.SquidGrab` and a
//! VehicleType's same keys), the image swap (`[General] ArtImageSwap`), the
//! airstrike flare colours
//! (`[AudioVisual] AirstrikeLineColor`, `AirstrikeLineZAdjust`, and a
//! TechnoType's `LaserTargetColor` and `AirstrikeLineColor`), and airstrike
//! target eligibility (a TechnoType's
//! `AllowAirstrike` and a WarheadType's `AirstrikeTargets`), the airburst,
//! splits and shrapnel projectile extensions (their `[CombatDamage]`/
//! `[AudioVisual]` globals and `[Projectiles]` keys), the weapon combat
//! keys (`[CombatDamage] ROF.RandomDelay` and a WeaponType's
//! `ROF.RandomDelay`, `DiskLaser.Radius`, `Bolt.Disable1`..`3`, `Bolt.Arcs`,
//! `AmbientDamage.Warhead` and `AmbientDamage.IgnoreTarget`, plus
//! `[General] AmbientDamage.IgnoreTarget`), and the
//! alternate fire FLH space/carrier gates and ports (`[General]` and a
//! TechnoType's `AlternateFLH.OnTurret`, `AlternateFLH.ApplyVehicle` and
//! ports from `AlternateFLH5` on), and the live
//! radar invisibility by house (a TechnoType's `RadarInvisibleToHouse` when
//! `RadarInvisible` is set), and the building-provided self-heal caps, sharing
//! switches, pip frames/offsets and a TechnoType's `SelfHealGainType`, and
//! DigitalDisplay (`[DigitalDisplayTypes]`, the `[AudioVisual]` default lists
//! and `DigitalDisplay.Health.FakeAtDisguise`, and a TechnoType's
//! `DigitalDisplayTypes`, `DigitalDisplay.Disable`,
//! `DigitalDisplay.Health.FakeAtDisguise`, `HealthBar.Permanent`,
//! `HealthBar.Hide`, `HealthBar.HidePips` and
//! `HealthBar.Permanent.PipScale`), and Phobos Shields (`[ShieldTypes]`, a
//! TechnoType's `ShieldType=`, the shield globals and the warhead shield
//! keys), and AttachEffects and critical hits (`[AttachEffectTypes]`, the
//! attach/remove lists and blocks on a TechnoType, WarheadType and WeaponType,
//! and a WarheadType's `Crit.*` block with `[CombatDamage]`'s crit globals),
//! and optional self-damage (`[General] AllowDamageOnSelf` and a WarheadType's
//! `AllowDamageOnSelf`, with the airborne `DamageSelf` fix), optional warhead
//! decloaking (`[General] DecloakDamagedTargets` and a WarheadType's
//! `DecloakDamagedTargets`), local-only screen shake (`[General]
//! ShakeIsLocal` and a WarheadType's `ShakeIsLocal`), warhead rocker amplitude
//! (`Rocker.AmplitudeMultiplier` and `Rocker.AmplitudeOverride`), the parasite
//! grapple, particle and culling overrides (`[AudioVisual]
//! Parasite.GrappleAnim`, `[CombatDamage] Parasite.DisableParticleSystem`, and
//! a WarheadType's `Parasite.ParticleSystem`, `Parasite.DisableParticleSystem`,
//! `Parasite.CullingTarget` and `Parasite.GrappleAnim`), the warhead Jumpjet
//! overrides (a WarheadType's `JumpjetTurnRate`, `JumpjetSpeed`, `JumpjetClimb`,
//! `JumpjetCrash`, `JumpjetHeight`, `JumpjetAccel`, `JumpjetWobbles`,
//! `JumpjetNoWobbles` and `JumpjetDeviation`), the armed
//! building guard retry (`[General]
//! BuildingGuardRetryDelay` and a BuildingType's `GuardRetryDelay`), the
//! building start direction (`[General]
//! BuildingStartFacing`/`BuildingStartFacing.Random` and a BuildingType's
//! `StartFacing`/`StartFacing.Random`), the aircraft pose direction split
//! (`[AudioVisual] PoseDir.Production`/`PoseDir.Field`), the target-selection
//! over-optimisation switch (`[General] DisableOveroptimizationInTargeting`), the repair step
//! cost precision (`[General] FixRepairStepCost`), the controlled MCV deploy
//! and radial ring visibility (`[General] AllowDeployControlledMCV`,
//! `[AudioVisual] RadialIndicatorVisibility`), the ready-to-next-mission
//! moving check (`[General] ReadyToNextMission.MovingCheck`), building
//! waypoints (`[General] BuildingWaypoints`), cloning power
//! (a BuildingType's `Cloning.Powered`), cloning initial health (a TechnoType's
//! `InitialStrength` and a BuildingType's `InitialStrength.Cloning`) and the
//! building burst charge
//! (a BuildingType ART's `IsAnimDelayedBurst`), the unit
//! destroy-animation pick (`[General] DestroyAnim.Random` and a TechnoType's
//! `DestroyAnim.Random`), the optional
//! superweapon sidebar (`[GlobalControls]` and `[AudioVisual]` sidebar keys and
//! a SuperWeaponType's sidebar keys), the timer blink colour (`[AudioVisual]
//! TimerBlinkColorScheme`), and custom insignia (`[InsigniaTypes]`,
//! the `[AudioVisual] DrawInsignia.*` and `[General]
//! DisguiseBlinkingVisibility` globals, a country/house type's
//! `DisguiseBlinkingVisibility`, and a TechnoType's `InsigniaFrames`,
//! `Insignia.WeaponN`/`InsigniaFrame.WeaponN`/`InsigniaFrames.WeaponN`,
//! `Insignia.PassengersN`/`InsigniaFrame.PassengersN`/`InsigniaFrames.PassengersN`
//! and `InsigniaType`/`InsigniaType.WeaponN`/`InsigniaType.PassengersN`; the
//! Ares-compatible base `Insignia`/`InsigniaFrame` keys and
//! `Insignia.ShowEnemy` turn neither switch on), the custom ore spawners (a
//! TerrainType's `SpawnsTiberium.*` keys), `IsAnimated` terrains that do not
//! spawn Tiberium and their `AnimationLength`/`HasDamagedFrames`, a
//! TerrainType's `DestroyAnim`/`DestroySound`, the terrain passability,
//! buildability and crumbling keys (a TerrainType's `IsPassable`,
//! `CanBeBuiltOn`, `HasCrumblingFrames`, `CrumblingSound` and `MinimapColor`, `[General]`
//! `Tibtree.*`/`Terrain.*` and `[AudioVisual] ConditionYellow.Terrain`), the custom harvester gather
//! animations (a VehicleType's `OreGathering.Anims`, `OreGathering.Tiberiums`
//! and `OreGathering.FramesPerDir`), the custom paradrop missions (`[General]`
//! `ParadropMission`/`AIParadropMission` and a TechnoType's nullable
//! overrides), the paradrop drop delays (`[General] ParadropDelay`/
//! `ParadropEndDelay` and an AircraftType's same nullable overrides), the Fly
//! landing animation (`[AudioVisual] DefaultLandingAnim`,
//! `DefaultLandingAnim.Dropship`, `DefaultLandingAnim.Carryall` and an
//! AircraftType's `LandingAnim`), the crash spin multiplier (a non-building
//! TechnoType's `CrashSpin.Multiplier`), the
//! ApproachTarget pursuit and in-range stop (`[General]
//! ApproachTarget.StopWhenInRange` and a TechnoType's
//! `ApproachTarget.PursuitTarget`/`ApproachTarget.StopWhenInRange`), the
//! keep-target-on-move latch (a VehicleType's `KeepTargetOnMove`,
//! `KeepTargetOnMove.Weapon`, `KeepTargetOnMove.NoMorePursuit` and
//! `KeepTargetOnMove.ExtraDistance`), the simple-deploy ammo change (a
//! VehicleType's `Ammo.AddOnDeploy`), the weapon recoil suppression (a
//! WeaponType's `TurretRecoil.Suppress`), the
//! per-projectile gravity (a
//! `[Projectiles]` entry's `Gravity=`), custom cluster scatter and Inviso
//! flak scatter bounds (a `[Projectiles]` entry's `ClusterScatter.Min`/
//! `ClusterScatter.Max` and `BallisticScatter.Min`/`BallisticScatter.Max`),
//! custom explosion behaviour (`[General]
//! Explodes.KillPassengers`/`Explodes.DuringBuildup` and a TechnoType's
//! `Explodes.KillPassengers` or BuildingType's `Explodes.DuringBuildup`), the
//! building considered-vehicle override (a BuildingType's `ConsideredVehicle`),
//! the custom sell buildup length (a BuildingType's `SellBuildupLength`),
//! the parasite water-exit override (`[General] Parasite.AllowWaterExit` and a
//! TechnoType's same key), the crush tilt and slowdown keys (`[General]
//! CrushSlowdownMultiplier`/`SkipCrushSlowdown` and a VehicleType's
//! `TiltsWhenCrushes.Vehicles`/`TiltsWhenCrushes.Overlays`,
//! `CrushForwardTiltPerFrame`, `CrushOverlayExtraForwardTilt`,
//! `CrushSlowdownMultiplier` and `SkipCrushSlowdown`), the per-mode IFV type
//! selection (`[General] TypeSelectUseIFVMode` and a VehicleType's
//! `WeaponGroupAsN`), custom landing directions (a BuildingType's
//! `AircraftDockingDir`/`AircraftDockingDirN`, an AircraftType's `LandingDir`,
//! and `[AudioVisual] AircraftDockingDir.DefaultToPoseDir`, with a BuildingType
//! ART override of that default), a BuildingType's `DisableDamageSound`, the
//! SHP building turret animation frame blocks (a BuildingType's
//! `TurretAnim.IdleFrames`, `LowPowerIdleFrames`, `FiringFrames`,
//! `LowPowerFiringFrames`, `IdleRate` and `FiringRate`), custom barracks exit
//! cells (a BuildingType's `BarracksExitCell`), building radio-link owner sync
//! (`[General] BuildingRadioLink.SyncOwner` and a BuildingType's same key), and
//! the power plant
//! enhancers (a BuildingType's `PowerPlantEnhancer.*` keys and
//! `PowerPlant.DamageFactor`,
//! and `[AudioVisual] ShowPowerPlantEnhancerRange`), and the grinder
//! permissions and extras (a BuildingType's `Grinding.AllowAllies`,
//! `Grinding.AllowOwner`, `Grinding.AllowTypes`, `Grinding.DisallowTypes`,
//! `Grinding.PlayDieSound`, `Grinding.Sound`, `Grinding.Weapon` and
//! `Grinding.Weapon.RequiredCredits`), and custom pip sizes and
//! frames (`[AudioVisual]` `Pips.Generic.*Size`, `Pips.Ammo.*Size`,
//! `Pips.Tiberiums.*`, and a TechnoType's `AmmoPip*`, `SpawnsPip*` and
//! `ShowSpawnsPips`), crate improvements (`[CrateRules]` `CrateOnlyOnLand`,
//! `UnitCrateVehicleCap`, `HealBaseNoScatter`, `FreeMCV.CreditsThreshold`, and
//! a VehicleType's `CrateGoodie.RerollChance`), custom water wakes
//! (`[General] Wake.Grapple`/`Wake.Sinking`, the four `[AudioVisual]`
//! `*LocomotorMakesWake` switches and a TechnoType's
//! `MakesWake`/`Wake`/`Wake.Grapple`/`Wake.Sinking`), the infantry auto-deploy
//! key (`[General] InfantryAutoDeploy` and an InfantryType's
//! `InfantryAutoDeploy`), the prone speed keys (`[General] ProneSpeed.Crawls`
//! and `ProneSpeed.NoCrawls`, and an InfantryType's `ProneSpeed`), the land-only
//! secondary-fire sequences (`[General] SecondaryFireSequenceLandOnly` and an
//! infantry Image section's key of the same name), and the warhead animation
//! enhancements (a
//! WarheadType's `AnimList.PickRandom`/`CreateAll`/`CreationInterval`/
//! `ScatterMin`/`ScatterMax`, `SplashList` and its `PickRandom`/`CreateAll`/
//! `CreationInterval`/`ScatterMin`/`ScatterMax`, `CreateAnimsOnZeroDamage`,
//! `Conventional.IgnoreUnits`, `PlayAnimAboveSurface`, `PlayAnimUnderground`
//! and `AnimZAdjust`, with the `[General]`
//! `CreateAnimsOnZeroDamage`/`Conventional.IgnoreUnits` and `[AudioVisual]`
//! `WarheadAnimZAdjust` fallbacks), the powered spawner blackout (a
//! BuildingType's `Powered.KillSpawns`) and the missile target cell
//! (`[CombatDamage] MissileSpawnAttackCell`), voxel debris and the
//! VoxelAnim water/trailer block (a TechnoType's `DebrisMinimums` and
//! `DebrisTypes.Limit`, a WarheadType's `DebrisAnims`,
//! `DebrisTypes.Limit` and `DebrisMinimums`, with `[General]`/WarheadType
//! `Debris.Conventional`, and a VoxelAnimType's `Trailer.SpawnDelay`,
//! `ExplodeOnWater`, `Warhead.Detonate`, `WakeAnim`, `SplashAnims`,
//! `SplashAnims.PickRandom` and `ExtraShadow`, plus an AnimType's
//! `Crater.DestroyTiberium` with `[General] AnimCraterDestroyTiberium` and
//! `DetachedReport`), the beacon placement options
//! (`[General] AllowBeaconHotKeyInSinglePlayer`/`AutoRemoveEarliestBeacon`),
//! and the custom overpower thresholds (a BuildingType's
//! `Overpower.KeepOnline`/`Overpower.ChargeWeapon` and a WarheadType's
//! `ElectricAssaultLevel`), the Iron Curtain / Force Shield organic
//! outcomes, extra tint and deploy carry (`[CombatDamage]` and `[AudioVisual]`
//! curtain keys and a TechnoType's `IronCurtain.*`/`ForceShield.*`
//! overrides), and the custom unit-repair buildings (a BuildingType's
//! `Units.RepairRate`/`Units.RepairStep`/`Units.RepairPercent`/
//! `Units.UseRepairCost`), and the per-side/per-type targeting delays with
//! `DistributeTargetingFrame` (`[General]` and a TechnoType's six
//! `...TargetingDelay` keys and its own switch), the custom electric-bolt
//! visuals (`[AudioVisual] EBoltZAdjust`/`EBoltZAdjust.ClampInitialDepthForBuilding`
//! and a WeaponType's `Bolt.Disable1`/`Bolt.Disable2`/`Bolt.Disable3`/
//! `Bolt.Arcs`/`Bolt.Duration`/`Bolt.FollowFLH`/`EBoltZAdjust`/
//! `EBoltZAdjust.ClampInitialDepthForBuilding`), and the particle keys (a
//! ParticleSystemType's `AdjustTargetCoordsOnRotation` and a ParticleType's
//! `Gas.MaxDriftSpeed`), the weapon firing-sequence, charge-turret and
//! passenger keys (a WeaponType's `FireOnce.ResetSequence`,
//! `ChargeTurret.Delays` and `KickOutPassengers`, plus `[General]`
//! `AircraftWeapon.KickOutPassengers`), the firing-anim update
//! (`[AudioVisual] FiringAnim.Update` and a WeaponType's `Anim.Update`),
//! the laser Z adjust (`[AudioVisual] LaserZAdjust` and a WeaponType's
//! `LaserZAdjust`), the build limit group keys (`[General]`
//! `BuildLimitGroup.ContentIfAnyMatch`/`BuildLimitGroup.NotBuildableIfQueueMatch`
//! and a TechnoType's `BuildLimitGroup.Types`, `Nums`, `Factor`,
//! `ContentIfAnyMatch`, `NotBuildableIfQueueMatch`, `ExtraLimit.Types`,
//! `ExtraLimit.Nums`, `ExtraLimit.MaxCount` and `ExtraLimit.MaxNum`), and the
//! warhead combat-light rules
//! (`[AudioVisual] CombatLightDetailLevel`/`CombatLightDetailLevel.CheckColored`
//! and a WarheadType's `CombatLightDetailLevel`,
//! `CombatLightDetailLevel.CheckColored`, `CombatLightChance` and `CLIsBlack`),
//! and the Temporal/Psychedelic options (`[CombatDamage] Temporal.ApplyVersus`,
//! `Temporal.ApplyMultiplier` and `Psychedelic.StackingMode`, and a
//! WarheadType's `Temporal.ApplyVersus`, `Temporal.ApplyMultiplier` and
//! `Psychedelic.StackingMode`), the extended Gattling rate-down keys (a
//! TechnoType's `RateDown.Delay`, `RateDown.Reset`, `RateDown.Cover.Value` and
//! `RateDown.Cover.AmmoBelow`), and the transport/passenger keys
//! (`PassengerDeletion.*` with its `[General]` defaults, a TechnoType's
//! `OpenTopped.*`/`ReloadInTransport`/`Passengers.SyncOwner*` with their
//! `[General]` defaults, `Ammo.Shared*`, and a TechnoType's `OpenTransport.*`
//! with its `[CombatDamage]` `OpenTransport.RangeBonus`/
//! `OpenTransport.DamageMultiplier` defaults, plus `[CombatDamage]`
//! `OpenToppedDamageMultiplier`/`OpenToppedRangeBonus`/
//! `OpenToppedWarpDistance`). Phobos also reads the
//! Ares-owned
//! `Damage.Deployed` through its own parser for Temporal helpers; that read is
//! kept out of the switch recorder so the Ares key still belongs to Ares.
//! Phobos also turns on from the mind-control threat delay (`[General]` and a
//! WarheadType's `MindControl.ThreatDelay`), mind-control sizing, range and
//! link visibility (`[General]` `MindControl.IgnoreSize`,
//! `MindControlLink.VisibleToHouse`, `MultiMindControl.ReleaseVictim`,
//! `Convert.ResetMindControl`, `[CombatDamage] Overload.ParticleSysCount`,
//! a TechnoType's `MindControlRangeLimit`, `MindControl.IgnoreSize`,
//! `MindControlSize`, `MindControlLink.VisibleToHouse`,
//! `MultiMindControl.ReleaseVictim`, `Convert.ResetMindControl` and
//! `Overload.Count`/`Damage`/`Frames`/`DeathSound`/`ParticleSys`/
//! `ParticleSysCount`, and a WarheadType's `MindControl.Anim`),
//! nonprovocative warheads
//! (`Nonprovocative`), allied berserk
//! (`[CombatDamage] AllowBerzerkOnAllies`), custom TechnoType tint
//! (`Tint.Color`, `Tint.Intensity` and `Tint.VisibleToHouses`), the
//! auto-target and revenge weapon keys (a TechnoType's
//! `AutoFire`/`AutoTargetOwnPosition` and `.TargetSelf`/`.Self` aliases and
//! `RevengeWeapon` with its `RevengeWeapon.AffectsHouse`/
//! `RevengeWeapon.AffectsHouses` aliases, plus a WarheadType's
//! `SuppressRevengeWeapons` and `.Types`), weapon selection and voices
//! (`MultiWeapon`, `VoiceWeaponNAttack`, `VoiceEliteWeaponNAttack` and
//! `VoiceIFVRepair`), warp weapons (`WarpInWeapon`, `WarpInMinRangeWeapon`,
//! `WarpInWeapon.UseDistanceAsDamage` and `WarpOutWeapon`) and the dropship
//! loadout's `[Basic] DropshipLoadout.*` keys
//! (`rules::phobos_dropship_loadout`), whereas `AllowParallelAIQueues`, which
//! Ares reads too, turns neither switch on.
//! A semantic `Locomotor=` alias is a Phobos input value rather than an INI
//! key: the shared locomotor resolver notes `[Locomotor] Alias` when it selects
//! one, and the resolver's owner clears the aliases again if the master switch
//! says no.
//! Retail data holds none of these keys, so a retail game plays as gamemd.
//!
//! The game's own `[General] Phobos=` is the data master switch: `yes` plays
//! every Phobos path with its default values whatever the keys say, `no` keeps
//! them off, and an absent key leaves the answer to them. A plain read, not a
//! `phobos_read`: the key selects the extension, so its presence alone must not
//! turn it on. The player's Phobos setting
//! (`util::phobos_launch::PhobosSetting`, `[VERA] Phobos=` and the Options
//! screen) is the stronger, outer answer for a whole launch, as the NPatch
//! setting is for its extension.
//!
//! The answer comes from the recorded reads that also decide Ares
//! (`ares_switch::record`) and from the pass reads that travel with the
//! processed rules, and the RuleSet stores it, so a save, a replay and every
//! peer reach it again from the same rules, mode and map. The log names the
//! deciding input, so a modder can see why.
//!
//! The pieces still behind the `phobos` build feature do not answer to this
//! switch yet: their code is compiled only by that feature and runs without
//! asking (AGENTS.md: the wrapped code stays as it is until its PR adds the
//! switch). A release build therefore reads no mod's Phobos keys into them.
//! The feature also stays the launch identity (`rules::PHOBOS_ENABLED`) for
//! those pieces and for the build the launcher is told about.

use std::collections::BTreeSet;

use crate::rules::ares_switch::KeyReads;
use crate::util::phobos_launch::PhobosSetting;

/// One Phobos read written inline (a struct field), marked as a Phobos
/// reader's, so its key turns Phobos on (see the module notes). The scope is
/// noted by the reader recorder both switches share
/// (`ares_switch::phobos_reads`).
pub fn phobos_read<T>(read: impl FnOnce() -> T) -> T {
    let _phobos = crate::rules::ares_switch::phobos_reads();
    read()
}

/// Read a Phobos-owned copy of a key another extension also owns without
/// recording the key: a shared Ares/Phobos input must not decide either
/// switch on its own. Used for `Damage.Deployed`, which Phobos's Temporal
/// hook reads independently of Ares.
pub(crate) fn phobos_shared_key_read<T>(read: impl FnOnce() -> T) -> T {
    crate::rules::ares_switch::record(read).0
}

/// Note that a `Locomotor=` value selected a Phobos semantic alias rather than
/// a CLSID. The synthetic key makes the alias one of the game's Phobos inputs;
/// `RuleSet::from_processed_rules` clears the alias-selected kinds again when
/// the master switch or the player's setting keeps Phobos off.
pub(crate) fn note_locomotor_alias() {
    crate::rules::ares_switch::note_phobos_key("Locomotor", "Alias");
}

/// The Phobos-only keys the processing passes found and the launch's setting.
/// The image swap is read per pass, before the projection whose reads
/// [`PhobosInputs::decide`] also counts, so those keys come with the processed
/// rules: saved with them, a loaded game decides the same answer from the same
/// files.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PhobosInputs {
    /// `(section, key)` pairs only a Phobos reader of the passes found. A save
    /// made with this PR's master switches also carries
    /// [`Self::CURRENT_SAVE_KEY`], so a save from before them (whose missing
    /// field the migration fills with an empty set) is recognisable and does
    /// not start reading the new `[General]` master switches.
    keys: BTreeSet<(String, String)>,
    /// The player's setting this game's rules were processed under
    /// (`AssetManager::phobos_setting`).
    #[serde(default)]
    setting: PhobosSetting,
}

impl PhobosInputs {
    /// Not a Rules key: a section and key no INI reader accepts. It marks the
    /// processed layers as made after the Ares/Kratos/Phobos master switches
    /// were added; saves without it keep the pre-switch answer.
    const CURRENT_SAVE_KEY: (&'static str, &'static str) = ("\0VERA", "\0current");

    fn marker() -> (String, String) {
        (
            Self::CURRENT_SAVE_KEY.0.to_owned(),
            Self::CURRENT_SAVE_KEY.1.to_owned(),
        )
    }

    fn is_marker(section: &str, key: &str) -> bool {
        (section, key) == Self::CURRENT_SAVE_KEY
    }

    pub fn from_passes(reads: &KeyReads, setting: PhobosSetting) -> Self {
        let mut keys: BTreeSet<(String, String)> = reads
            .phobos_only()
            .map(|(section, key)| (section.to_owned(), key.to_owned()))
            .collect();
        keys.insert(Self::marker());
        Self { keys, setting }
    }

    /// [`Self::from_passes`] plus the Phobos keys in the fixed ART file.
    /// `ArtRegistry` is bound after the Rules projection, so its `phobos_read`
    /// calls are not in the projection's [`KeyReads`]. Scan the ART file here
    /// so a type's ART key alone still selects Phobos.
    pub fn from_passes_with_art(
        reads: &KeyReads,
        setting: PhobosSetting,
        art: &crate::rules::ini_parser::IniFile,
    ) -> Self {
        let mut inputs = Self::from_passes(reads, setting);
        if let Some(key) = art_phobos_input(art) {
            inputs.keys.insert(key);
        }
        inputs
    }

    /// Whether these layers were processed after the master switches existed.
    /// A save from before them has no marker and keeps its old answer.
    pub(crate) fn saved_with_switches(&self) -> bool {
        self.keys.contains(&Self::marker())
    }

    #[cfg(test)]
    pub(crate) fn clear_saved_with_switches_for_test(&mut self) {
        self.keys.remove(&Self::marker());
    }

    /// Whether Phobos plays in the game whose passes and projection made these
    /// reads: the launch's setting when it says, else `[General] Phobos=`, else
    /// a key only Phobos readers found in either. The deciding input goes to
    /// the log, so a modder can see why.
    pub fn decide(&self, global: Option<bool>, projection: &KeyReads) -> bool {
        let key = || {
            self.keys
                .iter()
                .filter(|(section, key)| !Self::is_marker(section, key))
                .map(|(section, key)| (section.as_str(), key.as_str()))
                .chain(projection.phobos_only())
                .min()
        };
        match self.setting {
            PhobosSetting::On => {
                log::info!("Phobos plays in this game: the Phobos setting is On");
                true
            }
            PhobosSetting::Off => {
                if let Some((section, key)) = key() {
                    log::info!(
                        "Phobos stays off in this game, as the Phobos setting Off says: \
                         [{section}] {key} is a Phobos key"
                    );
                }
                false
            }
            PhobosSetting::Auto => match global {
                Some(true) => {
                    log::info!("Phobos plays in this game: [General] Phobos=yes");
                    true
                }
                Some(false) => {
                    if let Some((section, key)) = key() {
                        log::info!(
                            "Phobos stays off in this game, as [General] Phobos=no says: \
                             [{section}] {key} is a Phobos key"
                        );
                    }
                    false
                }
                None => match key() {
                    Some((section, key)) => {
                        log::info!("Phobos plays in this game: [{section}] {key} is a Phobos key");
                        true
                    }
                    None => false,
                },
            },
        }
    }
}

/// The Phobos keys this repository reads from the fixed ART file, in the order
/// the switch prefers naming one in the log. Each is read by the image
/// registry rather than the Rules passes, so this scan is the only place a
/// mod's ART-only setting can turn Phobos on.
const ART_PHOBOS_KEYS: &[&str] = &[
    // A BuildingType's burst charge.
    "IsAnimDelayedBurst",
    // The VXL shadow and light overrides a TechnoType's ART carries.
    "TurretShadow",
    "ShadowIndices",
    "ShadowIndex.Frame",
    "ShadowIndices.Frame",
    "ShadowSizeCharacteristicHeight",
    // A BuildingType ART override of the pose-direction landing default.
    "AircraftDockingDir.DefaultToPoseDir",
    // AnimTypeExt fire spawning and water-impact keys.
    "ConstrainFireAnimsToCellSpots",
    "FireAnimDisallowedLandTypes",
    "AttachFireAnimsToParent",
    "SmallFireCount",
    "SmallFireAnims",
    "SmallFireChances",
    "SmallFireDistances",
    "LargeFireCount",
    "LargeFireAnims",
    "LargeFireChances",
    "LargeFireDistances",
    "ExplodeOnWater",
    "Warhead.Detonate",
    "WakeAnim",
    "SplashAnims",
    "SplashAnims.PickRandom",
    "ExtraShadow",
    // AnimTypeExt layer/position and Phobos-only damage options. `Weapon=` and
    // `Damage.Delay=` are shared with Ares/Kratos and deliberately excluded.
    "Layer.UseObjectLayer",
    "AttachedAnimPosition",
    "Damage.DealtByInvoker",
    "Damage.ApplyOncePerLoop",
    "Damage.ApplyFirepowerMult",
    // AnimTypeExt crater tiberium destruction and detached start cue.
    "Crater.DestroyTiberium",
    "DetachedReport",
    // AnimTypeExt appearance keys: palette, tiled geometry, cloaked
    // translucency. The Translucency keyframe family is matched by prefix in
    // `art_phobos_input`; the stock `Translucency=` key alone selects nothing.
    "AltPalette.ApplyLighting",
    "AltPalette.UseInvokerFallback",
    "TheaterPalette",
    "Tiled.Interval",
    "Tiled.AlignToCenter",
    "Translucency.Cloaked",
    "Translucency.Interpolation",
    // AnimTypeExt unit spawning, attached particle system and per-house
    // visibility keys.
    "CreateUnit",
    "CreateUnit.Owner",
    "CreateUnit.RequireOwner",
    "CreateUnit.RemapAnim",
    "CreateUnit.Mission",
    "CreateUnit.AIMission",
    "CreateUnit.Facing",
    "CreateUnit.RandomFacing",
    "CreateUnit.InheritFacings",
    "CreateUnit.InheritTurretFacings",
    "CreateUnit.AlwaysSpawnOnGround",
    "CreateUnit.SpawnParachutedInAir",
    "CreateUnit.ConsiderPathfinding",
    "CreateUnit.SpawnAnim",
    "CreateUnit.SpawnHeight",
    "AttachedSystem",
    "VisibleTo",
    "VisibleTo.ConsiderInvokerAsOwner",
    "RestrictVisibilityIfCloaked",
    "DetachOnCloak",
];

fn art_phobos_key_prefix(key: &str) -> bool {
    const PREFIXES: &[&str] = &[
        "Translucency.Keyframe",
        "Translucency.Cloaked.Keyframe",
        // TechnoType `LaserTrailN.Type/FLH/IsOnTurret` and projectile or
        // VoxelAnim `LaserTrail.Types`.
        "LaserTrail",
    ];
    PREFIXES.iter().any(|prefix| {
        key.as_bytes()
            .get(..prefix.len())
            .is_some_and(|bytes| bytes.eq_ignore_ascii_case(prefix.as_bytes()))
    })
}

/// The first `(section, key)` in `art` whose key a Phobos ART reader owns.
fn art_phobos_input(art: &crate::rules::ini_parser::IniFile) -> Option<(String, String)> {
    // `[LaserTrailTypes]` is a Phobos-defined registry section; its presence
    // is itself a Phobos input even if no attachment key is authored yet.
    if let Some(name) = art
        .section_names()
        .into_iter()
        .find(|name| name.eq_ignore_ascii_case("LaserTrailTypes"))
        && let Some(section) = art.section(name)
    {
        let key = section
            .keys()
            .next()
            .map(str::to_owned)
            .unwrap_or_else(|| "<section>".to_owned());
        return Some((name.to_string(), key));
    }
    if let Some(found) = ART_PHOBOS_KEYS.iter().find_map(|wanted| {
        art.section_names().into_iter().find_map(|name| {
            art.section(&name)
                .and_then(|section| section.keys().find(|key| key.eq_ignore_ascii_case(wanted)))
                .map(|key| (name.to_string(), key.to_owned()))
        })
    }) {
        return Some(found);
    }
    art.section_names().into_iter().find_map(|name| {
        art.section(&name).and_then(|section| {
            section
                .keys()
                .find(|key| art_phobos_key_prefix(key))
                .map(|key| (name.to_string(), key.to_owned()))
        })
    })
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    /// A mod that writes only a TechnoType's Phobos ART keys still selects the
    /// extension: `ArtRegistry` is bound after the Rules passes, so the ART
    /// scan is the only reader that can see them. Stock's own `ShadowIndex=`
    /// selects nothing.
    #[test]
    fn art_only_phobos_keys_select_the_extension() {
        let art = IniFile::from_str(
            "[MTNK]\nShadowIndices=1,2\nShadowIndices.Frame=3,-1\nTurretShadow=yes\n",
        );
        assert_eq!(
            art_phobos_input(&art),
            Some(("MTNK".to_owned(), "TurretShadow".to_owned()))
        );
        let inputs =
            PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Auto, &art);
        assert!(inputs.decide(None, &KeyReads::default()));

        let bare = IniFile::from_str("[MTNK]\nShadowIndex=3\n");
        assert_eq!(art_phobos_input(&bare), None);
        assert!(
            !PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Auto, &bare)
                .decide(None, &KeyReads::default())
        );

        // The player's Off setting wins over a mod's ART key.
        assert!(
            !PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Off, &art)
                .decide(None, &KeyReads::default())
        );
    }

    #[test]
    fn multibyte_art_key_prefix_does_not_slice_inside_a_character() {
        // 21 UTF-8 bytes: an old byte slice at the 20-byte prefix length
        // would land inside a three-byte character and panic.
        let key = "译".repeat(7);
        assert_eq!(key.len(), 21);
        assert!(!art_phobos_key_prefix(&key));
    }

    #[test]
    fn phobos_anim_appearance_keys_select_phobos_but_stock_translucency_does_not() {
        for key in [
            "AltPalette.ApplyLighting",
            "AltPalette.UseInvokerFallback",
            "TheaterPalette",
            "Tiled.Interval",
            "Tiled.AlignToCenter",
            "Translucency.Cloaked",
            "Translucency.Interpolation",
            "Translucency.Keyframe0.Percentage",
            "Translucency.Cloaked.Keyframe0.Value",
        ] {
            let art = IniFile::from_str(&format!("[ANIM]\n{key}=1\n"));
            assert!(
                art_phobos_input(&art).is_some(),
                "{key} is a Phobos AnimTypeExt key"
            );
            assert!(
                PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Auto, &art)
                    .decide(None, &KeyReads::default()),
                "{key} must turn Phobos on"
            );
        }
        let stock = IniFile::from_str("[ANIM]\nTranslucency=50\n");
        assert_eq!(art_phobos_input(&stock), None);
        assert!(
            !PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Auto, &stock)
                .decide(None, &KeyReads::default())
        );
    }

    #[test]
    fn phobos_create_unit_and_visibility_art_keys_select_phobos() {
        for key in [
            "CreateUnit",
            "CreateUnit.Owner",
            "CreateUnit.RequireOwner",
            "CreateUnit.RemapAnim",
            "CreateUnit.Mission",
            "CreateUnit.AIMission",
            "CreateUnit.Facing",
            "CreateUnit.RandomFacing",
            "CreateUnit.InheritFacings",
            "CreateUnit.InheritTurretFacings",
            "CreateUnit.AlwaysSpawnOnGround",
            "CreateUnit.SpawnParachutedInAir",
            "CreateUnit.ConsiderPathfinding",
            "CreateUnit.SpawnAnim",
            "CreateUnit.SpawnHeight",
            "AttachedSystem",
            "VisibleTo",
            "VisibleTo.ConsiderInvokerAsOwner",
            "RestrictVisibilityIfCloaked",
            "DetachOnCloak",
        ] {
            let art = IniFile::from_str(&format!("[ANIM]\n{key}=1\n"));
            assert!(
                art_phobos_input(&art).is_some(),
                "{key} is a Phobos AnimTypeExt key"
            );
            assert!(
                PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Auto, &art)
                    .decide(None, &KeyReads::default()),
                "{key} must turn Phobos on"
            );
        }
    }

    #[test]
    fn laser_trail_art_keys_and_registry_section_select_phobos() {
        for art in [
            IniFile::from_str("[LaserTrailTypes]\n0=TRAIL\n"),
            IniFile::from_str("[MTNK]\nLaserTrail0.Type=TRAIL\n"),
            IniFile::from_str("[V3ROCKET]\nLaserTrail.Types=TRAIL\n"),
        ] {
            assert!(
                PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Auto, &art)
                    .decide(None, &KeyReads::default()),
                "LaserTrail ART data must turn Phobos on"
            );
        }
        // The player's Off setting still wins.
        let art = IniFile::from_str("[LaserTrailTypes]\n0=TRAIL\n");
        assert!(
            !PhobosInputs::from_passes_with_art(&KeyReads::default(), PhobosSetting::Off, &art)
                .decide(None, &KeyReads::default())
        );
    }
}
