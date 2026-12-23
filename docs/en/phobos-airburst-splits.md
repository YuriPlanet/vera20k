# Airburst, splits and shrapnel

These Phobos projectile extensions replace the native airburst tail
(`0x00469EBA..0x0046A290`) and extend the shrapnel walk at
`BulletClass::SpawnShrapnel @ 0x0046A310`. They are compiled into every build
and play only when the game's Phobos switch is on (`rules.phobos()`); retail
data carries none of the keys.

## Splits and airburst

```ini
[SOMEPROJECTILE]
Splits=no                         ; Phobos split arm; Ares reads the same key
Splits.TargetingDistance=5.0      ; cells
Splits.TargetingDistance.Cylindrical=no
Splits.TargetCellRange=3          ; cells; negative disables cell targets
Splits.AllowRepeatTargets=no
Splits.UseWeaponTargeting=no
RetargetAccuracy=0.0              ; probability of keeping the original target
RetargetSelf=yes
RetargetSelf.Probability=0.5
AroundTarget=                     ; defaults to the Splits value

AirburstSpread=1.5                ; cells
Airburst.UseCluster=no
Airburst.RandomClusters=no
Airburst.TargetAsSource=no
Airburst.TargetAsSource.SkipHeight=no
AirburstWeapon.ApplyFirepowerMult=no
AirburstWeapon.SourceScatterMin=0.0
AirburstWeapon.SourceScatterMax=0.0
AirburstWeapon.UseFiringEffects=no
AirburstWeapon.HeadToTarget=no
AirburstWeapon.RadialFireSegments=0
```

`Airburst=` or `Splits=` takes the airburst arms of
`BulletClass::Explodes` and the Phobos emitter, so the native outer cluster
loop draws no coordinate. A Phobos `Splits=` wins over Ares' key when Phobos
plays; without Phobos the Ares split arm remains available.

`Airburst.RandomClusters=yes` draws each cluster as
`RandomRanged(0, Count)` inclusive of `Count`; the extra value is the
`ProjectileTarget::None` sentinel that skips that cluster, matching Phobos'
own out-of-range draw rather than a unique-random shuffle.

## Scatter

```ini
[SOMEPROJECTILE]
ClusterScatter.Min=1.0            ; cells; native RandomRanged(0x100,0x200) default
ClusterScatter.Max=2.0

BallisticScatter.Min=0.0          ; cells; FlakScatter= + Inviso= only
BallisticScatter.Max=              ; defaults to [CombatDamage] BallisticScatter
Gravity=6.5                       ; ballistic gravity; ignored only with Phobos=no
```

`ClusterScatter` replaces the native `RandomRanged(0x100, 0x200)` after each
cluster. `BallisticScatter` replaces the `0..[CombatDamage] BallisticScatter`
bounds of Fire's flak placement; the native `*2` conversion still applies to
both bounds.

`Gravity=` is a Phobos-only override of the projectile's ballistic gravity.
The key turns Phobos on; an explicit `[General] Phobos=no` keeps it off, and
then the native `[AudioVisual] Gravity=` path is used. The override applies
only while `rules.phobos()` is on. Phobos parses the value through binary32, so
`1e39` becomes infinity and is accepted. VERA keeps those authored bits for
configuration identity but treats a non-finite value as unset at run time,
because its deterministic x87 subset has no infinity; the stock
`[AudioVisual] Gravity=` then applies.

## Laser tracking

```ini
[AudioVisual]
LaserPositionUpdate.StopOnFirerConvert=no   ; global default

[SOMEWEAPON]
LaserPositionUpdate=none                    ; none | firer | target | all
LaserPositionUpdate.StopOnFirerConvert=     ; per-weapon nullable override
```

`LaserPositionUpdate=` re-reads a live laser's endpoints every frame. `firer`
follows the firing object's world FLH plus the offset saved at creation,
`target` follows the target object, and `all` follows both. A building whose
type has `MaxNumberOccupants > 0` never tracks its firer, matching Phobos'
occupant arm. `LaserPositionUpdate.StopOnFirerConvert=yes` clears the firer
endpoint when its type changes after the shot; the per-weapon key overrides the
`[AudioVisual]` default. A removed object clears its endpoint but keeps the last
drawn coordinate. Shrapnel lasers and airburst/split child lasers pass
`IgnoreShooter=true` and therefore track only their target. `DiskLaser`'s
activated main beam uses the same tracking data; its rotating segment beams keep
fixed endpoints.

## Shrapnel

```ini
[CombatDamage]
Shrapnel.AffectsGround=no
Shrapnel.AffectsBuildings=no
Shrapnel.IgnoreHitBuildings=no
Shrapnel.UseWeaponTargeting=no
Shrapnel.ObeyWarheadTriggerConditions=yes
IgnoreInvokerState=yes

[SOMEPROJECTILE]
Shrapnel.AffectsGround=
Shrapnel.AffectsBuildings=
Shrapnel.IgnoreHitBuildings=
Shrapnel.UseWeaponTargeting=
Shrapnel.ObeyWarheadTriggerConditions=
```

The per-projectile nullable keys override the `[CombatDamage]` values.
`AffectsGround` admits an impact cell with no ground object;
`AffectsBuildings` admits a building head and makes it the emission's initial
building, which later ring fragments skip. `IgnoreHitBuildings` stops later
fragments from targeting a multi-cell building already hit by this emission.
`UseWeaponTargeting` replaces the stock ally test with the shrapnel weapon's
own `LegalTarget`, `Verses`, `CanTargetHouses`, `CanTarget` health/veterancy and
AttachEffect gates. `IsStrange` buildings (`ConsideredVehicle=yes` or a
1x1 `UndeploysInto` building) use the `units` bit, while ordinary buildings use
`buildings`. Phobos derives `SkipWeaponPicking` for a weapon whose
`CanTarget`, `CanTargetHouses`, health range, `CanTargetVeterancy`,
`CanTarget.DriverKilled` and AttachEffect lists all hold their defaults; such a
weapon keeps `LegalTarget` and `Verses` but skips the rest, including cell
eligibility. `CanTarget.DriverKilled` defaults to yes, so only an explicit `no`
disables the fast path; the shrapnel and splits hooks do not test driver-killed
state themselves. (Phobos' `CanFire`/`PickWeaponIndex` hooks do reject such a
target, but those weapon-selection hooks are outside this chain.) Terrain is
walked through the same arm: it has no Techno, so the house, category, health,
veterancy, driver-killed and AttachEffect gates never apply. `ObeyWarheadTriggerConditions`
applies the warhead's
`AffectsAbovePercent`/`AffectsBelowPercent`, `AffectsVeterancy`, neutral and
`AffectsInvokerOnly` conditions to a Techno impact before the shake draws and
the warhead body; failing them jumps to the impact extras (`0x469AA4`).

## Behavior and numeric policy

- The random-cell phase picks a cell, not an object, so a building occupying
  that cell can still take the impact even with
  `Shrapnel.IgnoreHitBuildings=yes`. Phobos' fallback has no object filter
  either, so this is native/Phobos behavior; VERA keeps it.
- `SplitsProjectileCheck` runs before `IsAllowedSplitsTarget`, as in Phobos;
  the shrapnel arm reads only the child weapon. Both are pure `&&` gates.
- A `Gravity=` whose binary32 cast is infinite (for example `1e39`) is accepted
  and hashed as authored data. VERA clamps it to `i32::MAX`
  (`2147483647`, binary64 `0x41df_ffff_ffc0_0000`) for the finite x87 paths
  instead of falling back to `[AudioVisual] Gravity=`. Phobos would carry the
  infinity into its launch arithmetic; the clamp keeps the authored extreme
  finite and deterministic.
