---
layout: default
title: "Weapon combat keys"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Weapon combat keys

These Phobos keys customise the weapon and its fire paths: the recharge jitter
range, the flying-saucer beam ring radius, the electric-bolt strands and
subdivision depth, and a separate warhead and target rule for `AmbientDamage=`.
Each key selects Phobos on its own; with `[General] Phobos=no` every one of
them stays at the original value.

## Weapon recharge jitter range

```ini
[CombatDamage]
ROF.RandomDelay=0,2             ; integer or low,high range of game frames, default 0,2
[Weapon]
ROF.RandomDelay=                ; same; unset inherits [CombatDamage]
```

| Key | Default | Effect |
| --- | --- | --- |
| `[CombatDamage] ROF.RandomDelay` | `0,2` | Frames of random delay added to a weapon's `ROF=` when it finishes rearming |
| `[Weapon] ROF.RandomDelay` | inherits | Same range for this weapon; `none` clears it |

The original `TechnoClass_RearmDelay` draws `RandomRanged(0, 2)` at `0x006FD0B0`
for the recharge jitter. Phobos' `TechnoClass_RearmDelay_ROF` hook at
`0x006FD0B5` keeps that draw and replaces its result with
`GetRangedRandomOrSingleValue(ROF.RandomDelay)`: a single value (or a range
whose low is not below its high) is used as is, while a `low,high` range draws
`RandomRanged(low, high)` once more — so the default `0,2` range spends two
draws. The mid-burst `RandomRanged(3, 5)` and the veteran, occupant and bunker
multipliers are untouched.

## Firing after planting C4

With the Phobos switch on, infantry with C4 as its secondary weapon, such as
Tanya and the Navy SEAL, can fire at once after planting a charge. The original
treats the plant as a shot inside a burst of that weapon and makes the planter
wait `RandomRanged(3, 5)` frames. Phobos' `TechnoClass_RearmDelay_BurstDelays`
hook at `0x006FD05E` gives a burst that has not started no delay and draws
nothing. A burst already under way and a planter without a secondary weapon,
such as the Psi Commando, are unaffected. No key controls this.

## Disk laser radius

```ini
[Weapon]
DiskLaser.Radius=240            ; float (leptons), default 240
```

| Key | Default | Effect |
| --- | --- | --- |
| `[Weapon] DiskLaser.Radius` | `240` | Radius of the ring the charging flying-saucer beam traces around the saucer |

The original `DiskLaserClass` walks a 16-entry `RING` table of radius 240.
Phobos' `DiskLaser_Circle` hook at `0x4A757B` instead multiplies the 16
`Cos16Sects`/`Sin16Sects` entries by the weapon's radius and truncates toward
zero; the stock `240.0` keeps the original `RING` table. The ring only feeds
the charging beam's line endpoints and sound positions; damage is unaffected.

## Electric bolt strands and arcs

```ini
[Weapon]
Bolt.Disable1=no                ; boolean, default no (outer strand 1)
Bolt.Disable2=no                ; boolean, default no (outer strand 2)
Bolt.Disable3=no                ; boolean, default no (centre strand)
Bolt.Arcs=8                     ; integer, default 8
```

| Key | Default | Effect |
| --- | --- | --- |
| `[Weapon] Bolt.Disable1` | `no` | Do not draw the first outer strand |
| `[Weapon] Bolt.Disable2` | `no` | Do not draw the second outer strand |
| `[Weapon] Bolt.Disable3` | `no` | Do not draw the centre strand |
| `[Weapon] Bolt.Arcs` | `8` | Subdivision depth of the strands |

`EBolt::Draw` draws the two outer strands and the centre strand from one random
walk, splitting a piece longer than 64 while the stack depth is below 8
(`0x4C20BC`). Phobos' `EBoltExt` copies `Bolt.Disable1..3` and `Bolt.Arcs` onto
each bolt when it is created (`Ext/EBolt/Body.cpp`), skips a disabled strand's
emit at `0x4C24C3`, `0x4C25D0` and `0x4C26D5` (outer 1, outer 2, centre) and
replaces the depth comparison at `0x4C20BC` with `Bolt.Arcs`. `Bolt.Arcs=0`
draws each strand as one straight piece and spends no subdivision draw. Colours
from `Bolt.Color*` still apply to whichever strands remain.

## Ambient damage warhead and target

```ini
[General]
AmbientDamage.IgnoreTarget=false ; boolean, default false
[Weapon]
AmbientDamage.Warhead=           ; WarheadType; unset inherits Warhead=
AmbientDamage.IgnoreTarget=      ; boolean; unset inherits [General]
```

| Key | Default | Effect |
| --- | --- | --- |
| `[General] AmbientDamage.IgnoreTarget` | `false` | Whether a weapon's `AmbientDamage=` skips the weapon's own target |
| `[Weapon] AmbientDamage.Warhead` | inherits `Warhead=` | Warhead used for the weapon's ambient damage; `none` clears it |
| `[Weapon] AmbientDamage.IgnoreTarget` | inherits `[General]` | Per-weapon override |

Ambient damage is the railgun line's secondary hit (`TechnoClass::FireAt`'s
`IsRailgun` arm, `0x0070C690`) and the sonic wave's cell-receiver walk
(`WaveClass::DamageArea`, `0x0075F330`). Phobos' `AmbientDamage_Warhead` hook
replaces the `Warhead=` loaded at `0x70CBDA` (railgun) and
`WaveClass_DamageArea_AmbientDamageWarhead` replaces the load at `0x75F39D`
(wave, where the same value also checks walls). Its `Nullable<WarheadTypeClass*>::Read` uses `Find`, not `FindOrAllocate`, so a name with no loaded warhead fails the read, leaves the nullable unset, and keeps the weapon's own `Warhead=`.

With `AmbientDamage.IgnoreTarget=yes`, the railgun hook
`TechnoClass_Railgun_AmbientDamageIgnoreTarget1` at `0x70C862` skips a receiver
equal to the weapon's target before its distance check and before adding it to
the struck list, and `...IgnoreTarget2` at `0x70CA8B` skips the fallback hit on
a target the line never met; `WaveClass_DamageArea_AmbientDamageIgnoreTarget` at
`0x75F415` skips the target's `ReceiveDamage`. The ordinary bullet damage of the
weapon is not affected.

## Where VERA20K owns it

- `rules/weapon_type.rs`, `rules/ruleset/general.rs` and
  `rules/phobos_globals.rs`: the keys, read with the Phobos readers so any one
  of them selects Phobos; the accessors return the original values while
  `RuleSet::phobos()` is off.
- `sim/combat/rof.rs`: `get_rof` spends the stock draw, then uses the single
  value or one `RandomRanged(low, high)` draw; `sim/combat/world_fire.rs`
  passes the resolved range only while Phobos plays.
- `sim/world/disk_laser.rs`: `disk_laser_ring` and `tick_disk_lasers`.
- `sim/combat/electric_bolt.rs`, `app/presentation/electric_bolts.rs` and
  `render/electric_bolt.rs`: the birth carries the strand mask and arc limit.
- `sim/combat/railgun.rs` and `sim/world/sim_combat_commit.rs` (wave receiver):
  the ambient warhead and the target skip.
- `rules/ruleset/config_hash.rs`: `phobos-rof-random-delay-v1`,
  `phobos-weapon-combat-settings-v1` and
  `phobos-ambient-damage-ignore-target-v1` enter the multiplayer rules digest
  only while Phobos plays and the value differs from its constructor default.

## Compatibility notes

- Phobos caches the last disk laser radius and its 16 `DrawCoords` in class
  statics and rebuilds the ring only when the radius changes, so returning to
  `240.0` after a custom radius keeps index 15 at -53 instead of the original
  -54 (one pixel). VERA20K builds the ring per shot and only reaches the
  original table at exactly `240.0`; the one-pixel difference is the endpoint
  of one ring segment.
- Phobos writes `Bolt.Arcs` straight into the depth comparison while the
  pending-piece stack holds 8 entries; values above 8 overrun the stack in the
  original. VERA20K caps the subdivision depth at 8.
- Phobos decides from the value seen while reading each INI layer; VERA20K reads the merged INI, so if an earlier layer names a valid warhead and a later layer overrides it with a missing name, VERA20K falls back to `Warhead=` while Phobos keeps the previously resolved pointer.