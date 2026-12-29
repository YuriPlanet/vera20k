---
layout: default
title: "Phobos Temporal damage and Psychedelic stacking"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos Temporal damage and Psychedelic stacking

Every VERA20K build contains these Phobos features. A key below, or
`[General] Phobos=yes`, turns the game's Phobos switch on. With the switch off,
Temporal keeps gamemd's raw chain damage and Psychedelic overwrites its timer.

```ini
[General]                                  ; rulesmd.ini
Phobos=yes                                 ; optional switch opener

[CombatDamage]                             ; global defaults
Temporal.ApplyVersus=no                    ; default no
Temporal.ApplyMultiplier=no                ; default no
Psychedelic.StackingMode=override          ; default override

[SOMEWARHEAD]                              ; a [Warheads] entry
Temporal.ApplyVersus=                      ; nullable bool; unset inherits global
Temporal.ApplyMultiplier=                  ; nullable bool; unset inherits global
Damage.Deployed=1.0                        ; Phobos Valueable<double>, default 1.0
Psychedelic=yes
Psychedelic.StackingMode=                  ; nullable enum; unset inherits global
```

## Temporal warhead damage

Native `TemporalClass::Update` (`0x0071A84E`) adds the head weapon's raw damage
and calls `SumChainDamage` (`0x0071AB10`) on the first helper link with depth 1.
Phobos replaces `0x0071AB10` with a loop (`LJMP` at that address) that handles
at most 50 helper links; the head's own raw weapon damage is unchanged. Every
helper link uses its own weapon and target:

- `Temporal.ApplyMultiplier`: scales the warp damage by the helper's current
  firepower multiplier, then divides it by the target's current armor
  multiplier (unit/country/AE/rank armor, including Phobos AttachEffect armor
  chance draws). The armor helper uses `realHit=false`, so no HitAnim or timer
  starts are added.
- `Temporal.ApplyVersus`: passes the warp damage through
  `MapClass::GetTotalDamage` (`0x00489180`) at distance 0 with the target
  armor's `Verses` entry. For infantry targets, deployed infantry additionally
  multiplies by Phobos's `Damage.Deployed` (the local `Valueable<double>` copy
  of the Ares-owned key, default 1.0), otherwise prone infantry multiplies by
  the stock `ProneDamage`.
- A per-warhead `Temporal.ApplyVersus` / `Temporal.ApplyMultiplier` overrides
  the global value; `<default>`, `none` and `<none>` clear it back to
  inheritance. `Temporal.ApplyVersus` feeds the firepower-scaled value through
  the kernel, then scales the kernel result by the armor reciprocal and the
  ProneDamage/Damage.Deployed factor in Phobos's order, with `ftol`
  truncation at each integer step.

## Open-topped Chrono Legionnaire beam distance

In a Battle Fortress, a Chrono Legionnaire's beam measures the distance to
its target with `ObjectClass::DistanceFrom` (`0x005F6440`) when Phobos is on.
Native `TemporalClass::Update` (`0x0071A79D..0x0071A846`) instead uses the
3D distance between the two `GetCoords` points and lets go beyond
`OpenToppedWarpDistance=` cells. Phobos `src/Misc/Hooks.BugFixes.cpp`
(`DEFINE_HOOK(0x71A7BC, TemporalClass_Update_DistCheck, 0x6)`, resuming at
`0x71A82C`) replaces that distance with `pThis->Owner->DistanceFrom(pTarget)`:
height does not count and a building target's foundation subtracts
`(width + height) * 64` leptons, clamped at 0. With Phobos off the stock
check stays; Chrono Legionnaires on foot never take this path.

## Psychedelic stacking

Phobos's `0x701D6B` hook replaces the native
`BerzerkDurationLeft = damage` write. The mode combines the old timer and the
new damage value (in the kernel's integer units):

| `Psychedelic.StackingMode` | Result |
|---|---|
| `override` | new value (default; stock behavior) |
| `setifzero` | new value only when the old timer is 0 |
| `min` | shorter of old and new, clamped at 0 |
| `max` | longer of old and new |
| `add` | old + new (saturating) |
| `subtract` | old - new, clamped at 0 (saturating) |
| `multiply` | old * new, clamped to 0..i32::MAX |
| `divide` | old / new; a zero new value leaves the old timer unchanged |

The per-warhead key overrides the global value and only affects warheads with
`Psychedelic=yes`. As in Phobos, a result of 0 or less writes the timer but
skips the activation tail (`0x701D71..0x701DBA`): no team removal, target clear
or Hunt queue. An already active berserk keeps its active flag when the new
timer is non-positive, matching the native branch that returns when the active
flag is set.

## Native sites

- gamemd `TemporalClass::Update` `0x0071A84E..0x0071A88A` and
  `TemporalClass::SumChainDamage` `0x0071AB10..0x0071AC30` (recursion guarded
  at depth 50). Phobos `src/Ext/Techno/Hooks.cpp:2298-2379` replaces
  `0x71AB10` through `DEFINE_FUNCTION_JUMP(LJMP, 0x71AB10, ...)`; helper armor
  and firepower come from `src/Ext/Techno/Body.cpp`; the global Temporal keys
  are read at `src/Ext/Rules/Body.cpp:591-592`, the per-warhead ones at
  `src/Ext/WarheadType/Body.cpp:212-213` and `Damage.Deployed` at
  `src/Ext/WarheadType/Body.cpp:525`.
- gamemd `TemporalClass::Update` `0x0071A79D..0x0071A846` checks the
  open-topped warp distance with the 3D `GetCoords` distance. Phobos
  `src/Misc/Hooks.BugFixes.cpp` (`DEFINE_HOOK(0x71A7BC,
  TemporalClass_Update_DistCheck, 0x6)`, resuming at `0x71A82C`) replaces it
  with `pThis->Owner->DistanceFrom(pTarget)` (`0x005F6440`).
- gamemd Psychedelic arm `0x00701D64..0x00701DBA`: `0x701D64` calls
  `MapClass::GetTotalDamage` (`0x489180`), `0x701D69` stores the damage,
  `0x701D6B` writes `BerzerkDurationLeft`, and `0x701D71` checks the active
  flag. Phobos `src/Ext/WarheadType/Hooks.cpp:692-711`
  (`DEFINE_HOOK(0x701D6B, TechnoClass_ReceiveDamage_Psychedelic, 0x6)`) owns
  the stacking calculation.
- `src/Utilities/EnumFunctions.cpp:119-158` and `src/Utilities/Enum.h:265`
  define the stacking mode enum and arithmetic; Phobos reads
  `Psychedelic.StackingMode` at `src/Ext/WarheadType/Body.cpp:474` and
  `src/Ext/Rules/Body.cpp:559`.

## Where VERA20K owns it

- `rules/phobos_psychedelic.rs`: stacking mode parser and arithmetic.
- `rules/combat_damage.rs`, `rules/warhead_type.rs`,
  `rules/phobos_switch.rs`: new keys, global defaults, nullable warhead reads,
  and the isolated shared `Damage.Deployed` read.
- `rules/ruleset/config_hash.rs`: Phobos-only digest block for non-default
  Temporal/Psychedelic settings; stock and Phobos-off games keep their old
  digest.
- `sim/temporal.rs`: Phobos helper chain hook, open-topped beam distance
  behind `rules.phobos()` (reusing `sim/combat/attack_target.rs`'s
  `object_distance_to`), helper firepower/armor and
  Verses/ProneDamage/Damage.Deployed application; the stock branch stays as it
  was. `sim/attach_effect/combat.rs` adds the `realHit` flag and
  `sim/combat/receiver_call.rs` shares `current_armor_multiplier`.
- `sim/combat/state.rs`, `sim/combat/receiver_health.rs` and
  `sim/combat/world_receiver.rs`: stacking transition, timer write, and gated
  berserk activation/target/Hunt tail.