# Phobos infantry and vehicle extensions

This page covers the Phobos InfantryType and VehicleType keys ported in this
batch. Keys read through `phobos_read` remain off when Phobos is not active.

## Infantry

- `Slaved.OwnerWhenMasterKilled=` (`suicide`, `master`, `killer`, `neutral`;
  default `killer`) chooses what happens to a freed slave. `suicide` kills it
  through the C4 warhead path with defenses ignored; `master` keeps its current
  house; `neutral` gives it to the neutral house when one exists; `killer`
  keeps the native killer/fallback owner.
- `SlavesFreeSound=` overrides the `[AudioVisual]` free sound for slaves of
  this type. `none` suppresses the cue.
- `NotHuman.RandomDeathSequence=` (nullable, default from
  `[General] NotHuman.RandomDeathSequence=`, whose default is `false`) makes a
  `NotHuman=yes` death draw Die1..Die5 through the scenario RNG.
- `OnlyUseLandSequences=` is an ART Image-section key. When true, or when
  `[General] OnlyUseLandSequences=true` and the image leaves it unset, water
  actions keep their land sequence and skip every water remap (including the
  `SecondaryFireSequenceLandOnly` remap).
- `PronePrimaryFireFLH=`, `ProneSecondaryFireFLH=`,
  `DeployedPrimaryFireFLH=`, and `DeployedSecondaryFireFLH=` override the
  muzzle coordinate while crawling (`Prone`) or deployed. `GetBurstFLH` picks
  the `Prone`/`Deployed` burst tables first; the state table replaces the
  regular `Burst.FLH` table even when it has no entry, and a missing entry
  falls through to the state simple FLH, then to the weapon FLH. Numbered
  infantry (`MultiWeapon` or `TurretCount > 0 && WeaponCount > 0`) use
  `ProneWeapon%dFLH.BurstN` / `DeployedWeapon%dFLH.BurstN`; other infantry
  use `PronePrimaryFireFLH.BurstN` / `ProneSecondaryFireFLH.BurstN` and the
  `Deployed` pair. `Elite...` prefixes keep their elite tables. Burst keys are
  read contiguously from `Burst0`; the first index with neither the base nor
  elite key ends that weapon's table, and an elite-only entry leaves its base
  slot at zero.
- `Convert.Deploy=` / `Convert.Undeploy=` convert a deployer after its
  Deploy/Undeploy sequence completes. A `Deployer=yes` infantry with
  `Convert.Deploy=` and an empty `Deploy` sequence converts immediately from
  Mission_Unload instead of waiting for a sequence that cannot play.

## Vehicles

- `AmphibiousEnter=` / `AmphibiousUnload=` (per type, fallback
  `[General]`, default `false`) let units enter or leave a transport on water.
  With `AmphibiousUnload` on, unloading checks the transport cell's ground cost
  for the first passenger's `SpeedType`; a passenger that cannot traverse the
  current cell makes the transport seek a passable cell using that passenger's
  `SpeedType` and `MovementZone`, and each remaining passenger is rechecked.
  A failed shore search takes the cannot-unload tail instead of assigning an
  empty cell.
- `Ammo.AutoDeployMinimumAmount=`, `Ammo.AutoDeployMaximumAmount=`,
  `Ammo.DeployUnlockMinimumAmount=`, and `Ammo.DeployUnlockMaximumAmount=`
  (default `-1`, disabled) gate automatic deployment and deployment admission
  by remaining ammo. The Unit AI queues/cancels `Unload` accordingly; cancelling
  an airborne simple deployer's Jumpjet landing restores `Ascending`.
- `Ammo.AddOnDeploy=` adds to the existing simple-deploy ammo adjustment.
- `Image.ConditionYellow=` / `Image.ConditionRed=` and
  `WaterImage.ConditionYellow=` / `WaterImage.ConditionRed=` name the type
  used for damaged and water-damaged SHP/VXL images. Only registered Vehicle
  types are accepted and the swap requires the local player to clearly see the
  real unit; an SHP target without a loaded image keeps the previous image.
- `JumpjetTilt=` and `JumpjetTilt.ForwardAccelFactor=`,
  `JumpjetTilt.ForwardSpeedFactor=`, `JumpjetTilt.SidewaysRotationFactor=`,
  `JumpjetTilt.SidewaysSpeedFactor=` default to
  `[AudioVisual]` (disabled; factors `1.0`). When enabled, a live airborne
  Jumpjet VXL that is not held by another locomotor (such as Magnetron lift or
  temporal warp) and whose native tilt angles are below `0.005` adds forward
  tilt from speed and acceleration and sideways tilt from the turn difference;
  the combined angles are quantized to seven-bit `DirStruct` faces and applied
  as X then Y rotations. A native tilt at or above the threshold keeps the
  native tilt matrix. The shadow follows Phobos' `Hooks.MatrixOp.cpp` shadow
  branch and uses the raw, unquantized computed angles: only when either angle
  reaches an absolute value of `0.005` does it rotate the shadow matrix around
  X then Y and rebuild the shadow stencil, including the body mask and HD
  coverage, for that angle. Below the threshold the untilted static shadow is
  kept.
- `TurretResponse=` controls whether a vehicle without a target returns its
  turret to the hull. When unset, Phobos' `FootExt::CannotMove` condition
  applies: `Speed=0`, a killed driver, or a `MovementRestrictedTo` mismatch
  keeps the turret where it points, while a `LocomotorSource` lift and a
  non-Jumpjet `Tunnel` cell allow the return and a bridge over Water or Beach
  compares as `Road`; `true` overrides that condition.
- `FireUp=` and `FireUp.ResetInRetarget=` (ART; default `-1`, `true`) control
  the firing animation of turretless SHP vehicles: the native firing frame
  counter runs before firing and the shot waits until the animation reaches the
  `FireUp` frame. A non-`OpportunityFire` unit cancels the animation while
  moving. For a non-null target, a retarget cancels the counter when
  `FireUp.ResetInRetarget` is true or the target is outside the selected
  weapon's reach; clearing the target alone does not cancel it. The reset
  applies to every turretless unit and does not require `FireUp=`.
- `Deploy.SkipPassengerUnload=`, `Deploy.NoPassenger=`, and
  `Deploy.NoTiberium=` allow deploy-capable carriers to skip passenger unload
  and run their deploy action; `Deploy.NoPassenger` skips only with an empty
  cargo and idle handler state. `Deploy.NoTiberium` keeps a loaded harvester
  from deploying: `Mission_Unload` keeps a harvester/weeder with a radio link,
  an active unload, or cargo with this key on the harvester arm instead of the
  deploy or passenger arms, while an empty one still deploys.
- `HoverDrownable=` (per type, fallback `[General]`, default `true`) decides
  whether a disabled hover unit drowns on water.
- `DefaultMirageDisguises=` replaces `[General] DefaultMirageDisguises=` for
  this vehicle's mirage disguise picks. Unknown terrain names are dropped before
  the Scenario draw; a pool with no valid terrain leaves the unit undisguised
  and consumes no RNG.
- `ExtraTurretCount=`, `ExtraTurretOffsetN=`, and `BurstPerTurret=` drive
  multi-turret firing geometry and presentation. Every extra turret and barrel
  slot has its own recoil component (`Ext/Unit/Body.cpp:423-460`): each shot
  picks the turret by `BurstPerTurret` and the barrel by the burst slot modulo
  `(ExtraBarrelCount+1)*(ExtraTurretCount+1)`, zeroing and re-arming the
  selected native or extra component. Extra recoil is presentation-only and
  stays out of the save wire; a save made mid-recoil resumes the extra
  components at rest. The standard VXL draw draws turret copies at their
  offsets (default `(0,0,0)`), sorted by height, projected screen Y, then
  screen X; barrels copy sideways with `BarrelOffset`/`ExtraBarrelOffsetN`,
  use the `BarrelOverTurret` order, and inherit their turret's recoil along
  with their own barrel recoil. `Model=` GLB units draw the same copies through
  `ModelUnitCopy`, including per-group offsets, recoil, and barrel order;
  the same copies are flattened into the model shadow mask, so every extra
  turret and barrel casts a shadow together with the base part. HD voxel
  pictures repeat the combined turret/barrel picture at each extra turret
  offset, so `ExtraTurretCount=` and `BurstPerTurret=` keep their HD look. When
  the pack also ships separate turret and barrel pictures, the
  `ExtraBarrelCount=`, `BarrelOffset=`, and `BarrelOverTurret=` layout, order,
  and independent recoil draw in HD as on the VXL path; with only the combined
  picture, those barrel-split keys fall back to the VXL or `Model=` draw.

## Weapons

- Weapon keys `Burst.Delays=` and `Burst.FireWithinSequence=` (Phobos only):
  `Burst.Delays` gives the per-shot burst delay (shot 0 has no delay, past the
  list repeats its last entry, missing entries use the native random 3..5
  frames, and indices above 0 clamp to at least one frame) for mid-burst
  `GetROF` and firing-frame accumulation. `Burst.FireWithinSequence` shifts a
  turretless SHP vehicle's `FireUp` firing frame by the cumulative burst delay;
  when the projected next shot goes past the firing animation's frames, the
  shot finishes with a full rearm and clears the burst index.
- The separate `<Image>tur.shp` turret file for `Turret=yes` SHP vehicles is
  loaded into the sprite atlas with up to 64 frames: the 32 facing frames at
  0..31 and, when present, 32 matching shadow frames at 32..63. The turret
  shadow is drawn only from a 64-frame file; a 32-frame file leaves the shadow
  to the body and never treats turret frames as shadows. A missing file falls
  back to the embedded turret block.
