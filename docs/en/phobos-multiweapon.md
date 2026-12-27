---
layout: default
title: "MultiWeapon and per-weapon attack voices"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# MultiWeapon and per-weapon attack voices

These TechnoType keys let a unit use more than two weapons and pick an attack
voice for the selected weapon slot. They belong to the Phobos extension: with
`[General] Phobos=` unset (automatic mode), their presence in the rules turns
Phobos on by itself; with an explicit `[General] Phobos=no` or the launcher
setting Off, the stock reader stays in charge and the keys are not read.

```ini
[TechnoType]
MultiWeapon=yes                  ; boolean, default no
MultiWeapon.SelectCount=3        ; integer, default 2; read only with MultiWeapon=yes
MultiWeapon.IsSecondary=1,2      ; zero-based weapon index list, default empty; read only with MultiWeapon=yes and WeaponCount > 0
VoiceWeaponNAttack=              ; sound entry, N starts at 1
VoiceEliteWeaponNAttack=         ; absent: inherit VoiceWeaponNAttack when the slot is created
VoiceIFVRepair=                  ; sound entry: repairing-weapon attack voice for any TechnoType
```

`MultiWeapon.SelectCount` and `MultiWeapon.IsSecondary` depend on
`MultiWeapon=yes`. `MultiWeapon=no` clears the secondary index list but keeps the
previous `MultiWeapon.SelectCount` value. `MultiWeapon.IsSecondary` is read only
with `WeaponCount > 0`; a non-empty list merges its valid slot indices into the
existing secondary indices and trims them to the current `WeaponCount`. The
numbered voice keys are read when the type reads numbered weapons (`TurretCount > 0`
or `MultiWeapon=yes`) and `WeaponCount > 0`. Their state follows Phobos' per-pass
`ParseVoiceWeaponAttacks`: it clears when numbered reading is off, trims to
`WeaponCount`, an absent later-layer key keeps the slot's previous value, and only
a newly created slot inherits the current normal voice into the elite slot.
Explicit `none` or `<none>` records no cue and suppresses inheritance from the
normal numbered cue; selection then continues to the primary/secondary override
and the `VoiceAttack` list.

## MultiWeapon system

`MultiWeapon=yes` makes the type read `Weapon1..WeaponCount` (and matching
`EliteWeaponN`) instead of `Primary`/`Secondary`, with no turret required. The
Phobos hook at `0x7128B2` also sends `TurretCount > 0` types through the numbered
path, so a turreted unit without `Gunner=yes` can use the extra slots.

Selection follows `SelectMultiWeapon` (`0x6F3428`): the candidate count is
`min(WeaponCount, MultiWeapon.SelectCount)`. Fewer than 2 candidates returns
slot 0 directly; exactly 2 falls back to the stock selection ladder; 3 or more
enters multi-weapon selection: it first checks secondary candidates (listed by
`MultiWeapon.IsSecondary`, otherwise slots from 1), giving anti-air, anti-naval,
drain and electric-assault weapons priority, then scans the remaining slots from
0 for the first weapon that can fire. Weapons outside `SelectCount` remain
reachable through explicit weapon-index paths (`ForceWeapon`, `DeployFireWeapon`);
guard range (`GetMultiWeaponRange`) and threat bits cover the active selectable
slots.

`MultiWeapon.IsSecondary` is a zero-based weapon index list. Without it, the
Phobos source rule `IsSecondary(index) = index != 0` applies (slot 0 primary,
slot 1 and up secondary); Gattling types treat odd non-zero slots as secondary.
Gattling types and `TurretCount > 0 && Gunner=yes` keep stock selection.

## Per-weapon attack voices

With numbered weapons active and `WeaponCount > 0`, the type reads
`VoiceWeaponNAttack` and `VoiceEliteWeaponNAttack` for each slot. Hook `0x7090A0`
(Phobos `GetVoiceAttack`) handles repairing weapons (`Damage < 0`) first: any
TechnoType's `VoiceIFVRepair=` wins; when absent or `none`/`<none>`, only a
case-sensitive `FV` type falls back to the global `[AudioVisual] VoiceIFVRepair=`.
It then tries the selected slot's numbered voice, then the primary/secondary
override chosen through `IsSecondary` (an unset elite override falls back to its
normal override), and finally the random `VoiceAttack` list. A missing or unknown
elite voice inherits the normal voice when the slot is created; explicit `none`
or `<none>` suppresses the elite numbered cue without inheriting the normal one,
then falls through to the primary/secondary override and the `VoiceAttack` list.
Because the state is retained per rules pass, `VoiceIFVRepair=` keeps its prior
layer value for absent, empty or unknown names and clears on `none`/`<none>`;
each numbered voice slot likewise keeps the value from an earlier layer when a
later map or mode omits the key. With Ares also enabled, Ares's type `VoiceRepair=`
keeps top priority, followed by Phobos `VoiceIFVRepair=`; a missing Ares
`VoiceRepair=` continues through the ladder above.

## Where VERA20K owns it

- `rules/native_processing/pass_techno.rs` — `ReadMultiWeapon` and per-pass
  `ParseVoiceWeaponAttacks` slot state.
- `rules/object_type`, `rules/ruleset/loading.rs` — installed numbered voices,
  `IsSecondary` classification, primary/secondary overrides and sound-name table.
- `sim/combat/combat_weapon.rs` and `sim/combat/threat_range.rs` — multiweapon
  selection, damage average, threat bits and guard range.
- `sim/world/selection_voice.rs` — numbered voice, override fallback and
  `VoiceAttack` list priority.