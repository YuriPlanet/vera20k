# Optional Phobos compatibility

Every VERA20K build includes the extensions under [Supported extensions](#supported-extensions).
VERA20K implements them in Rust without loading `Phobos.dll`. Each page lists the keys it
supports and any limitations.

## The Phobos switch

Choose **Options → Game Options → Extensions → Phobos** (`[VERA] Phobos=` in VERA.INI).
**On** enables the features controlled by this switch, including their defaults and the Phobos
engine bugfixes listed in [Fix Original Gameplay Bugs](original-bug-fixes.md).
**Off** disables those features. Other settings work independently, including
`CenterPauseMenuBackground` and `BuildingProductionQueue`.

A mod can also declare `[Extensions] Phobos=yes` in its `mod.ini`. That makes the launch play
Phobos when the player's setting is **Auto**; with the player's setting **Off**, VERA20K refuses
the mod and explains how to turn Phobos back on without changing saved options. A `-SPAWN`
launch file's `[Settings] Phobos=Auto|On|Off` replaces the launch setting for that launch, and
`vera20k --probe --phobos <setting>` reports the digest such a launch checks against.

**Auto** is the default. It checks the game data in this order.

1. In `[General]`, `Phobos=yes` turns the switch on and `Phobos=no` turns it off.
2. Otherwise, VERA20K looks for Phobos-specific keys or values it recognizes in the rules,
   art, mode or map. For example, `Locomotor=Drive` uses a Phobos alias and enables the switch.
   `AllowParallelAIQueues`, also read by Ares, cannot enable Phobos on its own.

For example, the log can report `Phobos plays in this game: [GlobalControls] ForbidParallelAIQueues.Building is a Phobos key`.
With unmodified retail data and the default settings, Phobos stays off.

The processed rules retain the choice for saves and replays.
Online players agree on it through `settings.phobos` and the agreed INI
([Networking](Networking.md)). Phobos can run independently or alongside
[Ares](ares.md) and [NPatch](npatch.md#cross-extension-compatibility).

### Examples of extensions detected in Auto mode

- [Parallel AI queue limits](phobos-parallel-ai-queues.md)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md)
- [AI spare power](phobos-power-surplus.md)
- [Unit power](phobos-unit-power.md)
- [Target zone scan](phobos-target-zone.md)
- [Target scan and guard ranges](phobos-guard-range.md)
- [Armed building guard retry delay](phobos-guard-retry-delay.md) (`[General] BuildingGuardRetryDelay` and a BuildingType's `GuardRetryDelay`)
- [Team-member considered-as types](phobos-team-member-considered-as.md)
- [Build limit groups](phobos-build-limit-group.md) (`BuildLimitGroup.Types`, `Nums`, `Factor`, `ContentIfAnyMatch`, `NotBuildableIfQueueMatch` and `ExtraLimit.*`)
- [Harvester controls](phobos-harvester.md) (`Harvester.CanGuardArea`, `HarvesterDumpAmount`, `HarvesterDumpRate`, `HarvesterLoadRate` and `HarvesterScanAfterUnload`)
- [Stored tiberium type](phobos-harvester.md#stored-tiberium-type) (`Storage.TiberiumIndex`)
- [Global default values](phobos-global-defaults.md) (`[CombatDamage] Warhead.PreventScatter`, `[AudioVisual] LeptonMindControlOffset` and `MindControlRingOffset`)
- [Subterranean travel height and speed](phobos-subterranean.md) (`[General]` and per-type `SubterraneanHeight` / `SubterraneanSpeed`)
- [Power plant enhancers](phobos-power-plant-enhancer.md)
- [Building damage sound gate](phobos-disable-damage-sound.md) (`DisableDamageSound` on a BuildingType mutes its own and the global struck cue)
- [Wall chain damage](phobos-adjacent-wall-damage.md) (`[CombatDamage] AdjacentWallDamage=` replaces the native 200 a wall passes to its linked neighbours)
- [Airstrike flare](phobos-airstrike-flare.md)
- [Airstrike target eligibility](phobos-airstrike-targets.md)
- [Alternate fire FLH](phobos-alternate-flh.md)
- [Building-provided self-heal](phobos-self-heal.md)
- [Warhead self-damage](phobos-allow-damage-on-self.md)
- [Type select for buildings](phobos-building-type-selectable.md)
- [Infantry auto deploy](phobos-infantry-auto-deploy.md)
- [Initial strength and cloned strength](phobos-initial-strength.md) (`InitialStrength` on TechnoTypes and `InitialStrength.Cloning` on BuildingTypes)
- [Ammo on a simple deployer's deploy and undeploy](phobos-ammo-add-on-deploy.md)
- [Per-type drop pods](phobos-drop-pod.md)
- [Spawner blackout and missile destination](phobos-spawner-controls.md) (`Powered.KillSpawns` and `MissileSpawnAttackCell`)
- [Turret and barrel recoil suppression](phobos-turret-recoil.md) (`TurretRecoil.Suppress` on a weapon)
- [Weapon combat keys](phobos-weapon-keys.md) (`ROF.RandomDelay`, `DiskLaser.Radius`, `Bolt.Disable1..3`, `Bolt.Arcs` and `AmbientDamage.Warhead`/`AmbientDamage.IgnoreTarget`)
- [Warhead flash rules and combat lights](phobos-warhead-combat-light.md) (`[AudioVisual] CombatLightDetailLevel`/`CombatLightDetailLevel.CheckColored` and per-warhead `CombatLightDetailLevel`, `CombatLightDetailLevel.CheckColored`, `CombatLightChance` and `CLIsBlack`)
- [Dropship loadout](phobos-dropship-loadout.md) (`[Basic] DropshipLoadout.*`, action 901)
- [Automatic fire on own position and revenge weapons](phobos-autofire-revenge.md) (`AutoTargetOwnPosition`/`.Self`, `RevengeWeapon`, `SuppressRevengeWeapons`)

## Supported extensions

- [AI base building keys](phobos-ai-base-building.md)
- [The image swap](phobos-art-image-swap.md) (`[General] ArtImageSwap`)
- [Damaged speed](phobos-damaged-speed.md) (`[General]`/`[TechnoType] DamagedSpeed`)
- [Custom pip sizes and frames](phobos-pip-scale.md)
- [Extended aircraft missions](phobos-extended-aircraft-missions.md) (waypoints, water destinations, Guard/AreaGuard/Attack Move, loop patrol, FastScramble and the `ExtendedAircraftMissions.*` keys)
- [Per-aircraft CurleyShuffle](phobos-aircraft-curley-shuffle.md) (an AircraftType's nullable `CurleyShuffle` overrides the global attack-pass shuffle)
- [Beacon placement](phobos-beacon-placement.md)
- A unit that leaves the map alive, such as a ship a Giant Squid grabs or a plane that lands on its carrier, is only out of sight (hook `0x5F530B`): units of its own house, and units whose house has sensors there, keep it as their target
- [Custom water wakes](phobos-custom-wake.md)
- Ramp tilt: vehicles lie flatter on the four straight ramps (21 degrees instead of 29), as they already do on the ordinary corner ramps. Their muzzles, and gas, debris and shells bouncing off such a ramp, follow the same angle
- [Voxel debris limits and VoxelAnim water behaviour](phobos-voxel-debris.md)
- [Ground units scattering under air attack](phobos-firing-force-scatter.md)
- Infantry in a building weigh their targets by `OccupyWeaponRange=` alone, not by the range of their gun, so they prefer a nearer target (hook `0x70CF6F`). How far they can fire stays the same
- [Firing animation updates](phobos-firing-anim-update.md) (`[AudioVisual] FiringAnim.Update`, `[WeaponType] Anim.Update`)
- [Laser Z adjust](phobos-laser-z-adjust.md) (`[AudioVisual] LaserZAdjust`, `[WeaponType] LaserZAdjust`)
- Shipyard aim: shots and attack lines at a building go to the point its `TargetCoordOffset=` names (the three Shipyards in the retail rules) instead of its centre
- [Laser trails](phobos-laser-trail.md) (`[LaserTrailTypes]`, `LaserTrailN.*`, `LaserTrail.Types`)
- [Landing animations and crash spin](phobos-fly-landing-and-crash-spin.md)
- [Jumpjet climb and turning](phobos-jumpjet-climb.md)
- Jumpjet tilt: a landed Jumpjet vehicle leans with the slope it stands on and rocks when a blast shakes it. The points its shots start from follow. A shot-down one still rolls and pitches only with `TiltCrashJumpjet=yes`
- [Warhead Jumpjet overrides](phobos-jumpjet-overrides.md)
- [Keeping targets while moving](phobos-keep-target-on-move.md)
- [Warhead animations](phobos-warhead-animation.md)
- [Warhead trigger conditions](phobos-warhead-trigger-conditions.md) (health thresholds, veterancy, neutral targets and `EffectsRequireVerses`)
- [Custom radiation types](phobos-custom-radiation.md)
- A unit that is already falling or sinking keeps doing so in the frame a direct radiation hit takes its last Health (hook `0x4D7431`)
- [Shields](phobos-shields.md) (damage absorption, shield bar, shield tint, break, respawn and self-healing)
- [Custom TechnoType tint](phobos-techno-tint.md) (`Tint.Color`, `Tint.Intensity` and `Tint.VisibleToHouses` on a TechnoType)
- [Custom ore spawners](phobos-ore-spawners.md)
- [Animated terrain and destruction effects](phobos-terrain-animation.md) (`IsAnimated` for non-spawners, `AnimationLength`, `DestroyAnim` and `DestroySound`)
- [Terrain damaged frames, crumbling and passability](phobos-terrain-objects.md)
- [Terrain radar color and art palette](phobos-terrain-radar-palette.md) (`MinimapColor` and an ART `Palette`)
- [Custom gather animations](phobos-harvester-gather-animations.md)
- [Custom paradrop missions](phobos-paradrop-missions.md) (`ParadropMission` and `AIParadropMission` for Infantry and Units)
- [Paradrop drop delays](phobos-paradrop-delays.md) (`ParadropDelay` and `ParadropEndDelay` between a paradrop plane's drops)
- [Ore-stage animation hiding](phobos-hide-if-no-ore-threshold.md)
- [Refinery active animations](phobos-refinery-active-anims.md) (`Refinery.UseNormalActiveAnim` fills the ordinary building slots)
- [Grinder extras](phobos-grinder-extras.md) (admission, sound, the accumulated-refund weapon, and the refund display removed in Build #36)
- [ZShapePointMove during buildup](phobos-zshape-point-move-buildup.md) (`ZShapePointMove.OnBuildup` keeps the z-shape offset while a building is built or sold)
- [Building DeployFire](phobos-building-deploy-fire.md) (`DeployFire`, `DeployFireWeapon` and `DeployFireDelay` fire a building's weapon at its own cell from `Unload`)
- [No AlphaImage during buildup](phobos-building-no-alpha-image-on-buildup.md) (global and per-building `NoAlphaImageOnBuildup` hide the AlphaImage while the buildup plays)
- [Custom sell buildup length](phobos-sell-buildup-length.md) (`SellBuildupLength` changes how many buildup frames a sold `UndeploysInto=` building plays)
- [Extended Gattling rate-down](phobos-rate-down.md) (`RateDown.Delay`, `RateDown.Reset` and `RateDown.Cover.*` customize Gattling decay)
- [Factory restrictions and MultipleFactory](phobos-factory-plant-restrictions.md) (`ExcludeFromMultipleFactoryBonus` and `FactoryPlant.AllowTypes`/`DisallowTypes`/`MaxCount`)
- [Veinholes and weeds](phobos-veins-weeds.md) (`Weeder=` harvesting and storage, the sidebar weed total, `UseWeeds` Supers, and TS veinhole growth, shrink, mouth states, gas puffs and attack animations)
- [RevealToAll radius](phobos-reveal-to-all-radius.md) (`RevealToAll.Radius` sets the radius its reveal shows)
- [Carryall pickup voice](phobos-voice-pickup.md) (`VoicePickup` replaces VoiceMove when a carryall lifts a vehicle)
- [Digital display](phobos-digital-display.md) (numeric health/ammo/cargo/timer values near the health bar)
- [Placement preview](phobos-placement-preview.md) (building artwork and grid translucency while placing)
- [Custom insignia](phobos-custom-insignia.md) (`[InsigniaTypes]`, per-type shapes and frames, turret/passenger variants and draw offsets)
- [Falling damage](phobos-falling-damage.md) (`FallingDownDamage` for bridge falls, with land/water and EMP variants)
- Blasts around bridges: area damage and the rocking it causes reach units on and under a high bridge alike, within the blast radius. The original only reaches the side the shot exploded on
- Blasts and low flyers: a unit that is taking off or landing is hurt once by a blast above the ground. The original can hurt it twice, as an aircraft and as a unit in its cell
- Torpedoes at the shore: a `Level=yes` shot that leaves the water bursts one step later than in the original, slightly further onto the land (hook `0x468C86`)
- [Infantry auto deploy](phobos-infantry-auto-deploy.md) (`InfantryAutoDeploy` for AI GI-like infantry)
- [Ammo on a simple deployer's deploy and undeploy](phobos-ammo-add-on-deploy.md)
- [Per-type drop pods](phobos-drop-pod.md) (`Ammo.AddOnDeploy` changes a VehicleType's ammo when a simple deploy or undeploy completes)
- [Permanently stationary vehicles](phobos-fixed-vehicles.md) (`Speed=0` makes a Vehicle type refuse movement and hull rotation)
- [Turretless vehicles tracking while rearming](phobos-no-turret-track-target.md) (`NoTurret.TrackTarget` turns a turretless hull during the weapon cooldown)
- [Fly wobble switch](phobos-fly-no-wobbles.md) (`FlyNoWobbles` for `Locomotor=Fly`, per type and globally)
- [Reinforcement aircraft spawn settings](phobos-reinforcement-aircraft-spawn.md) (`SpawnFromEdge`, `RetreatToEdge`, `SpawnDistanceFromTarget` and `SpawnHeight` for spy planes, paradrops and airstrikes)
- [Sinking rules](phobos-sinking.md) (`Sinkable`, `SinkSpeed` and `Sinkable.SquidGrab` for dying surface vehicles)
- [DestroyAnim pick](phobos-destroy-anim-random.md) (`DestroyAnim.Random` chooses a destroyed vehicle's death animation by facing or by one Scenario draw)
- [Repair step cost](phobos-fix-repair-step-cost.md) (`FixRepairStepCost` shares a repair step's cost over the fractional `Strength / RepairStep` count)
- [Ready-to-next-mission moving check](phobos-ready-to-next-mission-moving-check.md) (`ReadyToNextMission.MovingCheck` lets a moving unit take its next mission)
- [Stop order](phobos-stop-order.md) (Stop ends an attack-move, a guarded post and a deploy weapon's fire, and aircraft and Jumpjets no longer hesitate)
- [Building burst, waypoints and cloning power](phobos-building-firing-waypoints.md) (`IsAnimDelayedBurst`, `BuildingWaypoints` and `Cloning.Powered`)
- [Centred pause-menu background](phobos-center-pause-menu.md) (`uimd.ini [Sidebar] CenterPauseMenuBackground`)
- [Building production queue](phobos-building-queue.md) (queue buildings and start the next after placement)
- [Skirmish AI dehardcoding](phobos-ai-dehardcode.md) (last-legs sale/hunt switches and MCV deploy regroup)
- [Parallel AI queue limits](phobos-parallel-ai-queues.md) (per-category and per-type AI clone forbids)
- [AI spare power](phobos-power-surplus.md) (`[AI] EnablePowerSurplus` keeps `PowerSurplus` power spare in AI base planning)
- [Unit power](phobos-unit-power.md) (`UnitPowerDrain` lets present infantry, vehicles and aircraft contribute their `Power=` to house power)
- [Target zone scan](phobos-target-zone.md) (`TargetZoneScanType` lets hunting units and Phobos' attack script actions pick targets outside their movement zone)
- [Target scan and guard ranges](phobos-guard-range.md) (`AreaGuardRange` replaces `GuardRange` on Area Guard, and `MaxGuardRange` caps the doubled scan range)
- [Targeting delays and first-scan distribution](phobos-targeting-delay.md) (`[General]` and per-type `...TargetingDelay` by side, and `DistributeTargetingFrame` spreading a spawn's first scans)
- [Fire particle aim and gas drift](phobos-particle-rotation-gas.md) (`AdjustTargetCoordsOnRotation` on a particle system, and `Gas.MaxDriftSpeed` on the gas ParticleType)
- [Armed building guard retry delay](phobos-guard-retry-delay.md) (`BuildingGuardRetryDelay` globally and `GuardRetryDelay` per building type replace the armed `Mission_Guard` AARate wait)
- [Team-member considered-as types](phobos-team-member-considered-as.md) (`TeamMember.ConsideredAs` lets an existing unit fill a listed type's TaskForce slot in AI and `Create Team` recruitment)
- [Harvester controls](phobos-harvester.md) (`Harvester.CanGuardArea`, `HarvesterDumpAmount`, `HarvesterDumpRate`, `HarvesterLoadRate` and `HarvesterScanAfterUnload` for harvesters)
- [Stored tiberium type](phobos-harvester.md#stored-tiberium-type) (`Storage.TiberiumIndex` fills a chosen slot at a `Refinery.UseStorage` building)
- [Deploy direction and animation](phobos-deploy-direction.md) (`DeployDir`, `DeployingAnims`, `DeployingAnim.*` and `IsSimpleDeployer.*` for vehicles)
- [Custom landing direction](phobos-landing-direction.md) (`LandingDir` per aircraft, `AircraftDockingDirN` per dock, and `AircraftDockingDir.DefaultToPoseDir` for the building-facing fallback)
- [Chronosphere teleport and movement](phobos-chrono-teleport.md) (`ChronoSparkleDisplayDelay`, building sparkle positions, pre/post delays, per-type warp animation lists and Teleport delay keys)
- [Custom barracks exit cell](phobos-barracks-exit-cell.md) (a BuildingType's `BarracksExitCell` replaces the stock preferred-cell offsets and applies `ExitCoord` to the selected dock)
- [Building radio-link owner sync](phobos-building-radio-link-sync-owner.md) (`BuildingRadioLink.SyncOwner` globally and per BuildingType controls whether a building takes its docked and linked units when it changes owner)
- [No-queue enter and unload](phobos-no-queue-enter-unload.md) (`NoQueueUpToEnter`/`NoQueueUpToUnload` let passengers board and leave transports or absorber buildings without the stock queue)
- [Orders of a captive](phobos-captive-orders.md) (a mind-controlled unit goes on with its attack-move)
- [Customize whether an aircraft is a cargo plane](phobos-is-a-loaner.md) (an AircraftType's `IsALoaner` replaces the stock UnLimbo determination)
- [Spawner blackout and missile destination](phobos-spawner-controls.md) (`Powered.KillSpawns` clears and kills a blacked-out spawner's children; `MissileSpawnAttackCell` aims a launched missile at the target's cell)
- V3 Rocket Launchers, Dreadnoughts, Boomers and Aircraft Carriers beside a high bridge: ordered to attack from there, they move to a cell clear of the bridge and fire. The original leaves them standing
- [Global default values for some vanilla/Ares keys](phobos-global-defaults.md) (`[CombatDamage] Warhead.PreventScatter=` and `[AudioVisual] LeptonMindControlOffset=` / `MindControlRingOffset=` back up the per-type keys)
- [Subterranean travel height and speed](phobos-subterranean.md) (`SubterraneanHeight` and `SubterraneanSpeed` globally and per TechnoType)
- [Turret and barrel recoil suppression](phobos-turret-recoil.md) (`TurretRecoil.Suppress` keeps a fired weapon out of the native recoil arm; the recoil keys themselves are native)
- [Iron Curtain and Force Shield organics, tint and deploy carry](phobos-invulnerability.md) (`IronCurtain.*` and `ForceShield.*` on `[CombatDamage]`, `[AudioVisual]` and TechnoTypes)
- [Superweapon sidebar](phobos-superweapon-sidebar.md) (left-edge superweapon cameos, toggle and positional hotkeys)
- Trigger action 506: a map trigger launches a superweapon at a waypoint, for a house that need not have been given it. Its parameters are the superweapon's number, the house (`-1` a random player, `-2` the neutral house, `-3` a random human player) and the waypoint
- [Prone movement speed](phobos-prone-speed.md) (`ProneSpeed` for crawling and non-crawling prone infantry)
- [Land-only secondary-fire sequences](phobos-wet-secondary-fire.md) (`SecondaryFireSequenceLandOnly` keeps `SecondaryFire`/`SecondaryProne` off the water)
- [Type select for buildings](phobos-building-type-selectable.md) (`BuildingTypeSelectable` for every building type)
- [Per-mode IFV type selection](phobos-ifv-type-select.md) (`TypeSelectUseIFVMode` globally and in the client, and `WeaponGroupAsN` per vehicle)
- [Timer blink colour](phobos-timer-blink-color.md) (`[AudioVisual] TimerBlinkColorScheme=` names a `[Colors]` entry)
- [Missing cameo](phobos-missing-cameo.md) (`[AudioVisual] MissingCameo=` for types with no cameo art)
- [Power plant enhancers](phobos-power-plant-enhancer.md) (`PowerPlantEnhancer.*` output boosts, `PowerPlant.DamageFactor` and placement range rings)
- [Building damage sound gate](phobos-disable-damage-sound.md) (a BuildingType's `DisableDamageSound` mutes its own and the global struck cue)
- [Customize overpower logic](phobos-custom-overpower.md) (`Overpower.KeepOnline`, `Overpower.ChargeWeapon` and `ElectricAssaultLevel` set Tesla-coil charge thresholds)
- [Tank bunker improvements](phobos-tank-bunker-improvements.md) (odd foundations use the foundation centre, `BunkerStateUpdateDelay` sets the install cadence, and `BunkerableAnyway` waives the static admission checks)
- [Customize repair buildings](phobos-custom-unit-repair.md) (`Units.RepairRate`, `Units.RepairStep`, `Units.RepairPercent` and `Units.UseRepairCost` tune depot, hospital, reload and armory service)
- [Warhead self-damage](phobos-allow-damage-on-self.md) (`AllowDamageOnSelf` per warhead and globally, and the airborne `DamageSelf` fix)
- [Projectile gravity](phobos-projectile-gravity.md) (`Gravity=` in a `[Projectiles]` entry)
- [Custom explosion behaviour](phobos-explodes-customization.md) (`Explodes.KillPassengers` and `Explodes.DuringBuildup`, globally and per type)
- [Buildings considered vehicles](phobos-considered-vehicle.md) (a BuildingType's `ConsideredVehicle` replaces the stock `IsVehicle` answer used for selection, unit counts and attack/capture EVA)
- [Parasite water exit](phobos-parasite-water-exit.md) (`Parasite.AllowWaterExit` globally and per TechnoType)
- [Crush tilt and slowdown](phobos-crush-tilt.md) (`TiltsWhenCrushes.*`, `CrushForwardTiltPerFrame`, `CrushOverlayExtraForwardTilt`, `CrushSlowdownMultiplier` and `SkipCrushSlowdown`)
- [Airburst, splits and shrapnel](phobos-airburst-splits.md) (`Splits.*`, `Airburst.*`, `ClusterScatter.*`, `BallisticScatter.*` and `Shrapnel.*`)
- [Warhead decloaking](phobos-decloak-damaged-targets.md) (`DecloakDamagedTargets` per warhead and globally)
- [Cloaking while rearming and in range](phobos-recloak-reload.md) (submarines, Dolphins and Giant Squids dive again while they attack: a weapon with `DecloakToFire=no` neither keeps its firer in sight while it reloads nor while its target is in range. The Boomer does so with its torpedoes. A shell in flight still counts for a firer that cloaks meanwhile)
- [Local-only screen shake](phobos-local-screen-shake.md) (`ShakeIsLocal` per warhead and globally)
- [Warhead debris animations and limits](phobos-warhead-debris-anims.md) (`DebrisAnims`, `Debris.Conventional`, `DebrisTypes.Limit` and `DebrisMinimums` per warhead, with the global `Debris.Conventional`)
- [Rocker amplitude](phobos-rocker-amplitude.md) (`Rocker.AmplitudeMultiplier` and `Rocker.AmplitudeOverride` per warhead)
- [Warhead Jumpjet overrides](phobos-jumpjet-overrides.md) (nine nullable `Jumpjet*` keys per warhead, applied by Magnetron-style Jumpjet lifts)
- A vehicle a Magnetron lifts stops unloading, and is off its cell and its bridge from the moment of the lift until the first frame of its flight (hook `0x710352`). That frame puts it back on the cell, below the bridge if it stood on one, and it leaves the cell as it rises, as without Phobos
- An infantryman refused at the door of a transport or a `Tunnel=` building walks away from his next frame on (hook `0x51D45B`). In the original he starts at once, which can leave him standing at the door and the cell he was sent to marked as occupied. A soldier with a Jumpjet or a teleporter stays at the door either way
- [Parasite grapple and particle overrides](phobos-parasite-grapple.md) (`Parasite.GrappleAnim`, `Parasite.ParticleSystem`, `Parasite.DisableParticleSystem` and `Parasite.CullingTarget`, globally and per warhead)
- [Temporal damage and Psychedelic stacking](phobos-temporal-psychedelic.md) (`Temporal.ApplyVersus`, `Temporal.ApplyMultiplier`, `Damage.Deployed` and `Psychedelic.StackingMode`, globally and per warhead)
- [Chrono Legionnaires in a Battle Fortress](phobos-temporal-psychedelic.md) (`OpenToppedWarpDistance=` runs to the edge of a building instead of its centre and ignores height)
- [Airstrike flare](phobos-airstrike-flare.md) (`LaserTargetColor` and `AirstrikeLineColor` per TechnoType, and the line depth fix)
- [AttachEffect](phobos-attach-effect.md) (`[AttachEffectTypes]` catalog, warhead and TechnoType attach lists, stat multipliers, tint, discard conditions, expire/revenge/reflect weapons and the weapon-side gates)
- [Critical hits](phobos-critical-hit.md) (per-warhead `Crit.*` chance, extra damage, second warhead and animations, `ImmuneToCrit`, rank abilities)
- [Semantic locomotor aliases](phobos-locomotor-aliases.md) (`Locomotor=Drive` and friends beside the braced CLSIDs)
- [Airstrike target eligibility](phobos-airstrike-targets.md) (`AllowAirstrike` per TechnoType, `AirstrikeTargets` per warhead, and object targets for non-buildings)
- [Alternate fire FLH](phobos-alternate-flh.md) (Phobos' port list with `AlternateFLH5` and up, `AlternateFLH.OnTurret`/`ApplyVehicle`, Unit `ExtraTurretCount`/`ExtraTurretOffsetN`/`BurstPerTurret`, and nested open-topped passengers)
- [Infantry prone/deployed firing FLH](phobos-infantry-flh.md) (prone/deployed simple FLH keys and per-burst rows, with `GetSimpleFLH` and `LaserRT` rules)
- [Building-provided self-heal](phobos-self-heal.md) (caps, player-control/ally sharing, `SelfHealGainType` and custom `Pips.SelfHeal.*` frames/offsets)
- [Radar invisibility by house](phobos-radar-invisible-to-house.md) (`RadarInvisibleToHouse` limits stock `RadarInvisible`'s hidden pixels to chosen house buckets)
- [Building start facing](phobos-building-start-facing.md) (`BuildingStartFacing`/`BuildingStartFacing.Random` globally and `StartFacing`/`StartFacing.Random` per building type)
- [Aircraft production and field-landing facing](phobos-pose-dir-split.md) (`[AudioVisual] PoseDir.Production` and `PoseDir.Field` split the produced-aircraft and field-landing defaults)
- [Crate improvements](phobos-crate-improvements.md) (`CrateOnlyOnLand`, `UnitCrateVehicleCap`, `FreeMCV.CreditsThreshold` and a vehicle type's `CrateGoodie.RerollChance`)
- [Controlled MCV deploy and radial indicator visibility](phobos-controlled-mcv-radial-visibility.md) (`[General] AllowDeployControlledMCV`, `[AudioVisual] RadialIndicatorVisibility`)
- [Targeting over-optimization switch](phobos-disable-targeting-overoptimization.md) (`DisableOveroptimizationInTargeting` makes a ring scan visit every ring instead of stopping at `radius/4` or `radius/2`)
- [Pursuing the target during ApproachTarget](phobos-approach-target-pursuit.md) (`ApproachTarget.PursuitTarget` makes the Target itself the destination and `ApproachTarget.StopWhenInRange` stops in range, with their legacy aliases)
- [Wall chain damage](phobos-adjacent-wall-damage.md) (`[CombatDamage] AdjacentWallDamage=` sets the damage a wall in its penultimate stage passes to its four linked neighbours)
- [Weapon combat keys](phobos-weapon-keys.md) (`ROF.RandomDelay` range, `DiskLaser.Radius`, `Bolt.Disable1..3`/`Bolt.Arcs` and `AmbientDamage.Warhead`/`AmbientDamage.IgnoreTarget`)
- [MultiWeapon, weapon voices and warp weapons](phobos-multiweapon.md) (`MultiWeapon`, `MultiWeapon.SelectCount`, `MultiWeapon.IsSecondary`, `VoiceWeaponNAttack`/`VoiceEliteWeaponNAttack`, `WarpInWeapon`, `WarpInMinRangeWeapon`, `WarpInWeapon.UseDistanceAsDamage` and `WarpOutWeapon`)
- [Warhead flash rules and combat lights](phobos-warhead-combat-light.md) (`[AudioVisual]` and per-warhead `CombatLightDetailLevel`/`CombatLightDetailLevel.CheckColored`, plus `CombatLightChance` and `CLIsBlack`)
- [Custom electric bolts](phobos-electric-bolt.md) (`Bolt.Disable1/2/3`, `Bolt.Arcs`, `Bolt.Duration`, `Bolt.FollowFLH`, and `EBoltZAdjust`/`EBoltZAdjust.ClampInitialDepthForBuilding` globally and per weapon)
- [FireOnce reset, charge turret delays and aircraft passenger kick-out](phobos-fireonce-charge-kick.md) (`FireOnce.ResetSequence`, `ChargeTurret.Delays` and `KickOutPassengers` with `[General] AircraftWeapon.KickOutPassengers`)
- [Delayed automatic attacks on mind-controlled units](phobos-mind-control-threat-delay.md) (`[General]` and per-warhead `MindControl.ThreatDelay`)
- [Mind control enhancements, custom overload and conversion reset](phobos-mind-control.md) (`MindControlRangeLimit`, `MindControlSize`, `MindControl.IgnoreSize`, `MindControlLink.VisibleToHouse`, `MultiMindControl.ReleaseVictim`, warhead `MindControl.Anim`, `Overload.*` and `Convert.ResetMindControl`)
- [Warhead removal, killing, parasite and area controls](phobos-warhead-removal.md) (`RemoveDisguise`, `RemoveMindControl`, its silent globals, `CanKill`, `RemoveParasite` with Allow/Disallow, and `CellSpread.Cylinder`)
- [Nonprovocative warheads](phobos-nonprovocative-warheads.md) (`[Warhead] Nonprovocative`)
- Anti-air fire on bridges: a unit on a high bridge can shoot at aircraft over the same bridge. The original refuses the shot
- [Berserk on allies](phobos-allow-berzerk-on-allies.md) (`[CombatDamage] AllowBerzerkOnAllies`)
- [Fire child animations and debris water impact](phobos-anim-fire-and-water.md) (`Scorch=`/`Flamer=` `SmallFire*`/`LargeFire*` keys, `FireAnimDisallowedLandTypes`, `ConstrainFireAnimsToCellSpots`, `AttachFireAnimsToParent`, plus `ExplodeOnWater`, `Warhead.Detonate`, `WakeAnim`, `SplashAnims*` and `ExtraShadow`)
- [Animation weapons, damage and attachment](phobos-animation-weapon-attach.md) (`Animation.Weapon=`, Phobos `Damage.*` keys, `AttachedAnimPosition=` and `Layer.UseObjectLayer=`)
- [Crater ore destruction and detached anim report](phobos-anim-crater-sound.md) (`[General] AnimCraterDestroyTiberium`, per-animation `Crater.DestroyTiberium` and `DetachedReport`)
- [Animation palettes and lighting](phobos-anim-palette.md) (`AltPalette` owner/default scheme, `NO_REMAP` and fog layer, cell-drawer precedence, `AltPalette.ApplyLighting=`, `[AudioVisual] AnimRemapDefaultColorScheme=`/`AnimRemapUseInvokerFallback=`, building slots and `TheaterPalette=`)
- [Tiled animation spacing and alignment](phobos-tiled-anim.md) (`Tiled.Interval=`, `Tiled.AlignToCenter=` and the Tiled `CustomPalette=` palette hook)
- [Cloaked attachment translucency and keyframes](phobos-cloaked-translucency.md) (`Translucency.Cloaked=`, `Translucency`/`Translucency.Cloaked` keyframes, deferred `Absolute=` resolution, building-slot frames and interpolation)
- [Automatic fire on own position and revenge weapons](phobos-autofire-revenge.md) (`AutoTargetOwnPosition=`, `AutoTargetOwnPosition.Self=`, `RevengeWeapon=`, `RevengeWeapon.AffectsHouse=` and `SuppressRevengeWeapons*=`)
- [Transport passengers, open-topped fire and shared ammo](phobos-transport-passengers.md) (`PassengerDeletion.*`, `OpenTopped.*`/`OpenTransport.*` overrides, `Ammo.Shared*`, `Passengers.SyncOwner*` and `ReloadInTransport`)
- [An Ivan in a transport keeps his bombs](ares-ivan-bomb-abductor.md) (a planter who boards one still gets the credit; no key)
- [Berzerk targeting](phobos-berzerk-targeting.md) (`[CombatDamage] BerzerkTargeting`)
- [IgnoreForBaseCenter](phobos-ignore-for-base-center.md) (`[TechnoType] IgnoreForBaseCenter`)
- [Auto-targeting non-threatening buildings](phobos-no-threat-buildings.md) (`[General] AutoTarget(.AI).NoThreatBuildings`, `[Weapon] AttackNoThreatBuildings`)
- [Reload speed on promotion](phobos-veteran-reload.md) (`[General]`/`[TechnoType]` `VeteranReload`, `VeteranEmptyReload`)
- [Low deploy priority](phobos-low-deploy-priority.md) (`[Phobos] PriorityDeployFiltering`, `[TechnoType] LowDeployPriority`)
- [Berserk mission](phobos-berzerk-mission.md) (`[CombatDamage] BerzerkMission`)
- [Recount burst](phobos-recount-burst.md) (`[General]`/`[TechnoType]` `RecountBurst`)
- [No rearm and no reload holds](phobos-no-rearm.md) (`[General]`/`[TechnoType]` `NoRearm.*`, `NoReload.*`)
- [Promotion animations and promoted spawns](phobos-promote.md) (`[General]`/`[AudioVisual]`/`[TechnoType]` `Promote.*`)
- [Driver-killed passenger handling](phobos-driver-killed.md) (`[CombatDamage]`/`[TechnoType]` `DriverKilled.*`)
- [Health and ammo auto-conversion](phobos-convert-auto.md) (`[TechnoType]` `Convert.Health.*`, `Ammo.AutoConvert*`)
- [Owner-change conversion](phobos-convert-owner.md) (`[TechnoType]` `Convert.HumanToComputer`, `Convert.ComputerToHuman`)
- [Tiberium eater](phobos-tiberium-eater.md) (`[TechnoType]` `TiberiumEater.*`)
- [Sold EVA cue](phobos-eva-sold.md) (`[TechnoType]` `EVA.Sold`)
- [Sound on unit creation](phobos-voice-created.md) (`[TechnoType]` `VoiceCreated`, `[AudioVisual] IsVoiceCreatedGlobal`)
- [Drop a crate on death](phobos-drop-crate.md) (`[TechnoType]` `DropCrate`)

## Reference only

These pages describe Phobos features that the VERA20K runtime switch cannot enable.

- [Superweapon techno gates](phobos-superweapon-technos.md)
- [Sidebar positions](phobos-sidebar-gdi.md) (per-side GDI/NOD sidebar coordinates)
- [Selection flash](phobos-selection-flash.md) (`[AudioVisual] SelectionFlashDuration` behind `[Phobos] ShowFlashOnSelecting`)

## Original project and authors

VERA20K implements the behavior in Rust. It does not load `Phobos.dll`, import
Phobos C++ source or redistribute Phobos binaries; the native identities cited
by these pages are the Phobos sources named in each page.

This product includes software developed by the Phobos Developers.

Phobos was founded by **Belonit** (Gluk-v48) and **Kerbiter** (Metadorius) in
2020 and is developed by the
[Phobos Developers](https://github.com/Phobos-developers/Phobos#credits):

- Maintainers: **Kerbiter** (lead), **Starkku** (co-lead), **CrimRecya**,
  **ZivDero**, **Ollerus**, **NetsuNegi**, **TaranDahl** and **Noble_Fish**
  (also documentation and triage).
- Triage: **FlyStar** and **Fryone**.
- Inactive maintainers: **Belonit** (past lead), **Uranusian** (also Chinese
  community ambassador), **secsome**, **Otamaa**, **FS-21**, **Morton** and
  **Trsdy**.

The features ported here originate with:

- Custom radiation types - **Otamaa**, who ported and fixed the **Ares
  developers**' unfinished RadTypes code.
- Shields - **Uranusian**, **secsome**, **Belonit**; shield warhead
  modifications **Starkku**; absorption/passthrough **Morton**; respawn
  animation and weapon **Ollerus**.
- Custom ore spawners - **Kerbiter**.
- Animated TerrainTypes (`IsAnimated` for non-spawners and `AnimationLength`) -
  **Starkku**.
- Terrain `DestroyAnim` and `DestroySound` - **Otamaa**.
- Custom gather animations - **secsome**, **Uranusian**.
- Ore-stage animation hiding (`HideIfNoOre` threshold) - **Otamaa**.
- Superweapon techno gates (`SW.AuxTechnos`, `SW.NegTechnos`,
  `SW.TechLevel`) - **NetsuNegi**; their building-upgrade counts -
  **NetsuNegi**, **Ollerus**.
- Digital display - **ststl**, **FlyStar**, **NaotoYuuki**, **Saigyouji**,
  **JunJacobYoung**, **CrimRecya**.
- Placement preview - **Otamaa**, **Belonit**.
- Sidebar GDI/NOD positions - **Belonit**.
- Infantry auto deploy - **TaranDahl**.
- Infantry prone/deployed firing FLH (`Ext/InfantryType/Body.cpp` and `Ext/Infantry/Body.cpp`) - **Phobos Developers**.
- Fly wobble switch (`FlyNoWobbles`) - **Noble_Fish**.
- Dropship loadout (unmerged PR 2270) - **FS-21**.
- Centred pause-menu background - **Starkku**.
- Unhardcoded timer blinking colour scheme - **Starkku**.
- Semantic locomotor aliases (`Locomotor=Drive` and the like) - **Belonit**.
- Missing cameo - **Uranusian**.
- Power plant enhancers - **secsome**, **NetsuNegi** (range), **Ollerus**
  (`MaxCount`), **Trsdy** (EMP).
- Power plant damage factor - **Otamaa**, **Ollerus**.
- Disable damage sound for buildings - **Otamaa**.
- Building production queue - **CrimRecya**.
- INI `$Include` / `$Inherits` - **Morton**.
- Skirmish AI dehardcoding (last-legs sale/hunt, MCV deploy regroup) -
  **TaranDahl**.
- Parallel AI queue forbids - **Trsdy**, **NetsuNegi** (by category),
  **Starkku** (by TechnoType).
- Target evaluation map zone check (`TargetZoneScanType`) - **Starkku**.
- Target scan and guard range customization (`AreaGuardRange`, `MaxGuardRange`) -
  **Starkku**.
- Team-member considered-as types (`TeamMember.ConsideredAs`) - **NetsuNegi**.
- Harvester controls (`Harvester.CanGuardArea`, `HarvesterDumpAmount`,
  `HarvesterDumpRate`, `HarvesterLoadRate`, `HarvesterScanAfterUnload`) -
  **Noble Fish**.
- Custom storage tiberium type (`Storage.TiberiumIndex`) - **FS-21**.
- Global default values for `PreventScatter`, `LeptonMindControlOffset` and
  `MindControlRingOffset` - **Noble_Fish**.
- Superweapon sidebar - **NetsuNegi**, **CrimRecya**.
- Prone speed customization - **TaranDahl**.
- Land-only secondary-fire sequences - **TaranDahl**.
- Type select for buildings - **TaranDahl** (code), **Ollerus** (doc).
- Flashing Technos on selecting - **Fryone**.
- Warhead self-damaging toggle (`AllowDamageOnSelf`) - **Starkku**; its and
  `DamageSelf`'s airborne fix - **NetsuNegi**.
- Custom gravity for projectiles - **secsome**.
- Warhead decloaking toggle (`DecloakDamagedTargets`) - **Starkku**.
- Airstrike flare visual customizations and fixes - **Starkku**.
- AttachEffect - **Starkku**, with target filtering **Flactine** and
  attach-event 606 **FS-21**.
- Critical hits - **Starkku** (logic), **AutoGavy** (warhead crit), and
  **Trsdy** (shield `ImmuneToCrit`).
- Alternate FLH gating (`AlternateFLH.OnTurret`) - **Starkku**;
  `AlternateFLH.ApplyVehicle` - **Trsdy**, **NetsuNegi**.
- Building-provided self-heal customization - **Starkku**; sharing with
  allied or `PlayerControl` houses - **Ollerus**.
- Targeting over-optimization switch (`DisableOveroptimizationInTargeting`) -
  **TaranDahl**.

## VERA20K porting credits

The Rust ports are individual VERA20K contributions; GitHub usernames name
the merged pull requests that carried each chain:

- **1372704087** — the Phobos chains named here: shields, custom
  radiation types, the three ore chains, superweapon techno gates, digital
  display, placement preview, sidebar GDI/NOD positions, infantry auto
  deploy, `FlyNoWobbles`, the centred pause-menu background, building
  production queue, skirmish AI dehardcoding, parallel AI queue forbids,
  the superweapon sidebar, prone speed, type
  select for buildings, timer blink colour, missing cameo, power plant
  enhancers, semantic locomotor aliases, selection flash,
  `AllowDamageOnSelf`, `DecloakDamagedTargets`, projectile gravity, custom
  explosion behaviour, the airstrike flare colours, AttachEffect with the
  critical-hit chain, the building-provided self-heal chain, the team-member
  considered-as chain, the global default-value chain, the target
  scan/guard range chain, the `DisableOveroptimizationInTargeting` switch, the
  `$Include`/`$Inherits` native hooks, and terrain animation with
  `DestroyAnim`/`DestroySound`.
- **Krisztiaan** — the shield damage/recovery hook-ordering fix.

The project's full contributor list is in
[Phobos CREDITS.md](https://github.com/Phobos-developers/Phobos/blob/develop/CREDITS.md).
VERA's include and inheritance traversal also adapts ra2-mono's `IniFile`;
see [INI directives](ini-directives.md#source-mapping).

简体中文：[扩展支持与原作者](../zh-CN/credits.md)。
