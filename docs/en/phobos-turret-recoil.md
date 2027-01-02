# Optional Phobos turret and barrel recoil

Original Yuri's Revenge already carries the recoil configuration and state that
Phobos documents; VERA20K reads those keys in every build. A Phobos game reads
one extra weapon key, `TurretRecoil.Suppress=`, and replaces a ground Unit's
native arm with `UnitExt::RecordRecoilData`; VERA20K reads the key and models
that Unit arm.

```ini
[VEHICLETYPE]                  ; any TechnoType section
TurretRecoil=                  ; boolean, default false
TurretTravel=                  ; integer pixels, default 2
TurretCompressFrames=          ; game frames, default 1
TurretHoldFrames=              ; game frames, default 1
TurretRecoverFrames=           ; game frames, default 1
BarrelTravel=                  ; integer pixels, default: the turret value
BarrelCompressFrames=          ; game frames, default: the turret value
BarrelHoldFrames=              ; game frames, default: the turret value
BarrelRecoverFrames=           ; game frames, default: the turret value

[WEAPON]                       ; Phobos only
TurretRecoil.Suppress=         ; boolean, default false
```

The reader copies the whole turret configuration into the barrel configuration
and then reads the four barrel keys with those copies as their defaults, so a
later rules layer that has the section but omits a barrel key resets that part
to the current turret value. A missing section never reaches the reader. Frame
counts are clamped to at least 1; travel keeps its signed value. The four
`Barrel*` keys inherit unless written, and the weapon switch is read only while
Phobos plays.

## Native site

`TechnoTypeClass::Constructor` (`0x711412..0x711454`) starts with
`TurretRecoil=false` and `[travel=2, compress=1, recover=1, hold=1]` for both
parts; the retained reader `0x715269..0x7153DA` reads the keys above in that
order. `TechnoClass`'s constructor (`0x6F2F61..0x6F2FA9`) and `InitManagers`
(`0x6F4277..0x6F42E3`) copy the four integers into each runtime part and start
with zero displacement.

The successful `FireAt` tail (`0x6FF0B7..0x6FF15B`) requires virtual `HasTurret`
and the type's `TurretRecoil`, then arms turret and barrel independently (the
standalone body `0x70ECE0` does the same; `Mission_Missile` calls it). A zero
travel part is left unchanged. Otherwise the part enters compression with
countdown `max(compress, 1)` and velocity `travel / countdown`; an existing
displacement is **not** zeroed, so a refire during compression, hold or recovery
continues from where it is. `Techno AI` (`0x6FA4D1..0x6FA4FB`) advances turret
then barrel with `0x70ED10`: every active visit adds velocity and decrements the
countdown before the boundary; compression hands over to hold (zero velocity),
a one-frame hold goes straight on, hold hands over to recovery with velocity
`-travel / max(recover, 1)`, and recovery clears the state and sets travel to
exactly zero. These are visit countdowns, not Scenario clock timers.

Retail `GTGCAN` and `CAEAST02` both read `TurretRecoil=yes`, turret travel 0 and
barrel `[8, 3, 3, 40]`: `0x6FA4D1` finishes compression on visit 3, hold on 6 and
recovery on 46. The original `FPCW=0x0E7F` truncates each stored float, so stock
`8/3` yields velocity `0x402AAAAA` and a peak of `0x40FFFFFF` just below 8.

Phobos's `TechnoClass_FireAt_TurretRecoil` hook (`0x6FF0DD`,
`src/Ext/Techno/Hooks.Firing.cpp:820-833`) returns to `0x6FF15B` on every
shot, so the native arm never runs in a Phobos game. When the fired weapon does
not suppress, the hook calls `UnitExt::RecordRecoilData`
(`src/Ext/Unit/Body.cpp:423-460`) for a `UnitClass`: that zeroes both parts'
`TravelSoFar` and then arms them. Only a `UnitClass` records; a building or
infantry reaches no arm. VERA20K reproduces the zero-and-arm for
`EntityCategory::Unit`. Non-Units keep the native arm because the extension
documents `VehicleType` only and the hook's non-Unit skip would remove stock
building recoil; that is a deliberate deviation. The EMP cannon's direct arm
(`building_missile.rs`, `0x0044D48C..0x0044D4BB`) is not a FireAt tail the hook
covers; VERA20K applies `TurretRecoil.Suppress` there too, which is the key's
per-weapon meaning.

## Where VERA20K owns it

- `rules/recoil.rs` — `RecoilConfig`, the retained reader with the turret-to-barrel
  copy, its clamps and the four parameter order.
- `rules/weapon_type.rs` — `phobos_turret_recoil_suppress`, read with the Phobos
  reader so the weapon key opens the switch; `turret_recoil_suppressed` also
  asks whether Phobos plays.
- `sim/entity_store/voxel_recoil.rs` and `sim/game_entity/voxel_recoil_state.rs` — the two parts, native `fire`, Phobos's
  zero-then-arm record, the visit transitions and the immutable drawing outputs.
- `sim/world/world_spawn/construction.rs` — `InitManagers`'s copy at spawn.
- `sim/combat/world_fire.rs` — the arm after a successful launch, the Unit
  zero-and-arm, and the suppressed-weapon gate.
- `sim/world/techno_ai/building_missile.rs` — the EMP cannon's direct arm with
  the same suppress gate.
- `sim/world/techno_ai/common_body.rs` — `Techno AI`'s update before
  `ChargeTurret`.
- `app/presentation/instances/shp.rs` and `model_art.rs` — the turret and barrel
  translations, and the voxel-cache bypass while either part is in motion.

Recoil changes drawing only: it draws no RNG, writes no clock timer, detaches
nothing and is excluded from the simulation hash, like the neighbouring turret
animation frame. It is saved for visual continuity.

## Compatibility notes

- Rust stores velocity and travel as `f32` (round to nearest) where the original
  truncated through x87; over sixty stock visits the two agree on every state and
  countdown and differ by at most 0.00002 model units in the pinned histories.
  Both finish at exactly zero.
- The Phobos page calls its own implementation a simulation rather than a
  reverse-engineering result; VERA20K follows the original instructions above.
- Phobos's hook also skips the native FireAt arm for non-Units. VERA20K keeps
  the native arm there, because the extension documents `VehicleType` only and
  stock building recoil must not disappear with the switch; this is a deliberate
  deviation from Phobos, not from gamemd.
- The EMP cannon's direct arm is outside the FireAt hook, so Phobos does not
  suppress it. VERA20K applies the weapon key there as well, matching the
  documented per-weapon meaning rather than the hook's reach.
- `TurretRecoil.Suppress` is presentation only and does not affect the shot,
  damage, rearm, RNG or the simulation hash.
