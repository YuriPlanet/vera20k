# Aircraft auto pitch and spawn-child taking-off/landing facing (AircraftAttitude)

KratosPP: `src/Ext/TechnoType/AircraftAttitudeData.h`, `AircraftAttitude.cpp`,
`AircraftAttitude.h`, `src/Ext/Helper/FLH.cpp`; hooks
`FlyLocomotionClass::Draw_Matrix @ 0x004CF80D`,
`TechnoClass::AI_Update @ 0x006F9E50` and `0x006FAF7A` / `0x006FAFFD`.

```ini
[AudioVisual]
; Global defaults; the same keys in [TechnoType] override them per type
DisableAircraftAutoPitch=no
SpawnTakingOffDir=0
SpawnLandingDir=0
```

```ini
[HORNET]
DisableAircraftAutoPitch=yes
SpawnTakingOffDir=4
SpawnLandingDir=10
```

- Only `AircraftType` sections read these keys (Kratos attaches
  `AircraftAttitude` only to Aircraft). The same keys in infantry, vehicle or
  building sections have no effect.
- `DisableAircraftAutoPitch=` defaults to `no`: it turns off automatic pitch
  while an aircraft climbs and descends, without changing the stock
  `PitchAngle` dive/nose-up drawing. The component runs only on a **Voxel**
  aircraft whose type declares the **Fly** locomotor (Kratos `IsFly`), and the
  active locomotor must also be Fly so a retained runtime during a swap cannot
  trigger it. It is enabled by default whenever Kratos plays, so ordinary
  vertical manoeuvres adjust pitch too.
- `SpawnTakingOffDir=` and `SpawnLandingDir=` are 16-point-circle offsets,
  default `0`. Kratos does not range-check them; VERA clamps them to `[0, 15]`
  so malformed INI values stay safe.
- Kratos reads `[AudioVisual]` first and then the aircraft section. During the
  section read, `SpawnLandingDir`'s default is the **just-resolved**
  `SpawnTakingOffDir`: a global `SpawnLandingDir` is therefore overwritten by
  the type's takeoff direction unless the type section sets its own
  `SpawnLandingDir=`.
- Relative facing follows the Kratos `GetRelativeDir` / `DirNormalized` /
  `GetRadian` / `Radians2Dir` source formula (`-360 / 16` truncates to `-22` in
  C++ integer division). The source computes `sourceRad - targetRad`, which
  turns opposite to the clockwise table in the manual; this port follows the
  source.
- On landing the child's primary and secondary faces use `SetDesired` toward
  the relative direction. On the ground with a move order, mission `Guard` or
  `AreaGuard`, and an owner with `RadialFireSegments <= 1`, taking off uses
  `SetCurrent` to snap both faces to the takeoff offset.
- Auto pitch moves toward its target by `(float)Math::atan2(20, 256)` per tick
  (retail `0x4CAE30` table value, about `0.07310952` radians); the target is
  about `asin(height difference / distance)`. Positive pitch lowers the nose
  (dive), negative pitch raises it (climb). Safety deviation: Kratos does not
  clamp the ratio and gets NaN at zero distance; VERA clamps
  `height difference / distance` to `[-1, 1]` and uses zero for zero or
  non-finite distance. The pitch feeds the draw matrix,
  `GetFLH` and firing origin, and is saved and hashed with `GameEntity`.
  `PitchAngle`/`_targetAngle` retain native binary32 bits; smoothing, squared
  distance and the `asin` ratio division use VERA's x87 PC53/chop numeric path.
  Residual: the distance `sqrt` uses host correctly rounded f64, differing from
  the native FPU PC53 chop square root by at most 1 ULP.
- Not ported (outside the three keys): airport docking direction
  (`TryGetAirportDir` / `AircraftDockingOffsetData`), airborne `Sleep` forcing
  `Attack`/`Enter`, and the `_smooth` / `_lockAngle` / `UnLock` controls used
  only by `AircraftDive`.
- Residual differences: aircraft shadow pitch composition, `cos` scaling and
  the cache-disable hint are not ported; with nonzero pitch VERA bypasses the
  voxel cache and draws directly instead of reproducing Kratos's cache-disable
  side effect.