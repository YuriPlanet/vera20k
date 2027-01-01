---
layout: default
title: "Phobos warhead removal, killing, parasite and area controls"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos warhead removal, killing, parasite and area controls

Every VERA20K build contains these Phobos warhead keys. Each key is read
through the Phobos switch: a rules, mode or map file that sets it turns Phobos
on for the match, or `[General] Phobos=yes` does. With the switch off the stock
gamemd behavior remains.

```ini
[SOMEWARHEAD]
RemoveDisguise=no              ; boolean, default no
RemoveMindControl=no           ; boolean, default no
RemoveMindControl.Silent=      ; nullable boolean, defaults to [AudioVisual]
CanKill=yes                    ; boolean, default yes
RemoveParasite=                ; nullable boolean, defaults to damage < 0
RemoveParasite.Allow=          ; list of TechnoTypes
RemoveParasite.Disallow=       ; list of TechnoTypes
CellSpread.Cylinder=no         ; boolean, default no

[AudioVisual]
RemoveMindControl.Silent=no              ; boolean, default no
MindControl.Permanent.ReplaceSilent=no   ; boolean, default no
```

- `RemoveDisguise=yes` clears a hit target's worn disguise, including the
  default look a `PermaDisguise` target starts with.
- `RemoveMindControl=yes` frees a target held by a normal mind-control link and
  restores its original house before later per-target effects run. Permanent
  mind control is left alone. `RemoveMindControl.Silent` suppresses the
  `MindClearedSound`; unset inherits `[AudioVisual] RemoveMindControl.Silent`.
  When Ares permanent mind control replaces a normal controller, the same
  silent value inherits `[AudioVisual] MindControl.Permanent.ReplaceSilent`.
- `CanKill=no` keeps a target alive at 1 health when the incoming packet would
  otherwise kill it, matching an AttachEffect `Unkillable` target. It applies
  after the shield and before defenses.
- `RemoveParasite` controls whether a hit releases the parasite eating the
  target. Unset means negative raw damage releases it (the stock rule);
  `no` keeps it and `yes` releases it for positive damage too. `Allow` limits
  removal to the listed parasite types; `Disallow` excludes the listed types.
- `CellSpread.Cylinder=yes` measures CellSpread distance on the horizontal
  plane only, so airborne and ground targets have the same footprint. Area
  damage, per-target warhead collection and terrain records use the horizontal
  distance.

## Ownership, buildings, escape prevention and more per-target effects

```ini
[SOMEWARHEAD]
ChangeOwner=no                         ; boolean, default no
ChangeOwner.SetAsMindControl=no        ; boolean, default no
ChangeOwner.MindControlAnim=            ; animation type
BuildingSell=no                        ; boolean, default no
BuildingSell.IgnoreUnsellable=no       ; boolean, default no
BuildingUndeploy=no                    ; boolean, default no
BuildingUndeploy.Leave=no              ; boolean, default no
PreventCrewEscape=no                   ; boolean, default no
PreventPassengerEscape=no              ; boolean, default no
PreventOccupantEscape=no               ; boolean, default no
PenetratesIronCurtain=                 ; nullable boolean, unset keeps vanilla
PenetratesForceShield=                 ; nullable boolean, inherits PenetratesIronCurtain
Taunt=no                               ; boolean, default no
ReverseEngineer=no                     ; boolean, default no
TransactMoney=0                        ; integer, default 0
TransactMoney.Display=no               ; boolean, default no
TransactMoney.Display.Houses=all       ; AffectedHouse
TransactMoney.Display.AtFirer=no       ; boolean, default no
TransactMoney.Display.Offset=0,0       ; two-integer offset
```

- `ChangeOwner=yes` transfers each target to the firing house;
  `SetAsMindControl=yes` also sets the unit-level mind-control flag and can
  play the `MindControlAnim` ring. An already controlled target, or a
  psi-immune one for the mind-control form, refuses the change.
- `BuildingSell=yes` starts the computer sell order, and
  `IgnoreUnsellable=yes` skips the sellability test. `BuildingUndeploy=yes`
  requires `UndeploysInto` and, after the stock unpack conditions, sets the
  archive target to the building cell (offset by one for foundations wider or
  taller than 2) and sells with the computer order.
  `BuildingUndeploy.Leave` is read, but its exact threat-weighted retreat
  search is not ported yet; the building cell remains the target.
- `PreventCrewEscape=yes` stops a killing hit from releasing crew;
  `PreventPassengerEscape=yes` kills passengers instead of releasing them when
  the transport dies; `PreventOccupantEscape=yes` kills a building's garrison
  before destruction.
- `PenetratesIronCurtain` lets damage through an Iron Curtain, and
  `PenetratesForceShield` does the same for a Force Shield, inheriting
  `PenetratesIronCurtain` when unset. For negative damage an explicit `no`
  forces invulnerability; unset keys keep stock behavior.
- `Taunt=yes` overrides a surviving, non-driver-killed target's mission to
  Attack its attacker.
- `ReverseEngineer=yes` records the hit target's Ares reverse-engineering type
  with the firing house, skipping `MultiplayPassive` houses.
- `TransactMoney` moves credits into or out of the firing house once per
  detonation; `Display=yes` shows the floating amount, filtered by `Houses`,
  anchored at the firer with `AtFirer` and shifted by `Offset` pixels.

## Native sites

- Phobos `WarheadTypeExt::DetonateOnOneUnit` (`Ext/WarheadType/Detonate.cpp`)
  runs `RemoveMindControl` and `RemoveDisguise` before the shield,
  AttachEffect and Crit blocks.
- Phobos `CaptureManagerExt::FreeUnit` (`Ext/CaptureManager/Body.cpp`) and
  `Misc/Hooks.Ares.cpp` carry the two silent flags.
- Phobos `TechnoClass_ReceiveDamage_Shield` (`0x701900`,
  `Ext/Techno/Hooks.ReceiveDamage.cpp`) contains the `CanKill`/`Unkillable`
  clamp.
- Phobos `FootClass_ReceiveDamage_RemoveParasite` (hook `0x4D73DE`,
  `Ext/WarheadType/Hooks.cpp`) replaces the negative-damage parasite release.
- Phobos `MapClass_DamageArea` hooks `0x489430`, `0x4894C1`, `0x48979C`,
  `0x4897C3`, `0x48985A` and `0x4898BF` replace the Z input of distance
  calculations; `getCellSpreadItemsExt` uses the same cylinder rule.

## Where VERA20K owns it

- `rules/warhead_type.rs`, `rules/mind_control_rules.rs`: the keys and defaults.
- `sim/combat/crit.rs`: per-target remove-disguise and remove-mind-control
  effects and the cylinder target collection.
- `sim/capture_manager.rs`: silent `free_unit_with_silent` and the Ares
  permanent mind-control replace path.
- `sim/attach_effect/combat.rs`: the shared `Unkillable`/`CanKill` clamp.
- `sim/combat/parasite.rs`: the `FootClass` parasite release prefix.
- `sim/combat/combat_aoe.rs`: cylinder distance for area damage and terrain.
- `sim/combat/crit.rs`: detonation-level `TransactMoney` and per-target
  `ChangeOwner`, building sell/undeploy, `Taunt` and `ReverseEngineer`.
- `sim/capture_manager.rs`, `sim/capture_manager_state.rs`: the unit-level
  mind-control flag and ring for `ChangeOwner.SetAsMindControl`.
- `sim/combat/receiver_death.rs`: the three `Prevent*Escape` switches.
- `sim/combat/receiver_call.rs`: Iron Curtain / Force Shield penetration.
- `sim/reverse_engineering.rs`: warhead-triggered Ares reverse engineering.
