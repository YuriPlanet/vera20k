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
  `BuildingUndeploy.Leave` replaces that target with the Phobos
  threat-weighted retreat cell: it sums armed non-allied unit costs within 20
  cells into 16 directions, picks the highest weighted direction (or a random
  direction when none), offsets 14 cells and snaps to a passable
  `width + 2` by `height + 2` footprint for the undeployed unit.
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

## Conversion, weapons, retreat, vision and more prefixes

```ini
[SOMEWARHEAD]
Convert0.From=E1,INIT             ; TechnoType list, optional
Convert0.To=ENGINEER             ; target type, required; first matching pair wins
Convert0.AffectsHouse=all        ; legacy alias .AffectedHouses
Convert.From= / Convert.To=      ; legacy form overrides pair 0 or appends
NotHuman.DeathSequence=-1        ; integer; positive 1..5 clamps to Die1..Die5
LaunchSW=                        ; [SuperWeaponTypes] index list
LaunchSW.RealLaunch=no           ; boolean
LaunchSW.IgnoreInhibitors=no     ; boolean
LaunchSW.IgnoreDesignators=no    ; boolean
LaunchSW.DisplayMoney=no         ; boolean
LaunchSW.DisplayMoney.Houses=all ; AffectedHouse
LaunchSW.DisplayMoney.Offset=0,0 ; two-integer offset
SpawnsCrate0.Type=               ; [Powerups] name; i=0 also SpawnsCrate.Type
SpawnsCrate0.Weight=1            ; weight; i=0 also SpawnsCrate.Weight
KillWeapon=                      ; WeaponType, fires without a source
KillWeapon.OnFirer=              ; WeaponType, needs a source
KillWeapon.AffectsHouse=all       ; legacy alias .AffectsHouses
KillWeapon.AffectsTarget=all      ; legacy alias .Affects
KillWeapon.OnFirer.AffectsHouse=all
KillWeapon.OnFirer.AffectsTarget=all
AffectsUnderground=no            ; boolean
Reveal=0                         ; integer; positive area reveal, negative whole-map
MergeBuildingDamage=             ; nullable boolean, unset inherits [CombatDamage]

[CombatDamage]
MergeBuildingDamage=no           ; boolean
```

- `ConvertN` walks numbered pairs in order, matching `From` (omitted means
  any convertible infantry/unit/aircraft) and converting in place to `To`;
  `AffectsHouse` filters the firing house, and the legacy unnumbered keys
  override pair 0.
- `NotHuman.DeathSequence` selects the death sequence for `NotHuman=yes`
  infantry: a positive value clamps to 1..5 for `Die1..Die5`; unset or
  non-positive keeps the stock `Die1`.
- `LaunchSW` launches superweapons by `[SuperWeaponTypes]` index on
  detonation, checking funds, inhibitors and designators (Ignore* bypass them);
  non-`RealLaunch` saves and restores the charge timer, while `RealLaunch`
  requires an active, ready, non-suspended superweapon.
- `SpawnsCrate0.Type/Weight` picks a `[Powerups]` name by the Phobos
  floating-point weighted roll and places that crate at the impact cell,
  drawing one scenario random value per detonation.
- `KillWeapon` detonates a weapon in place on the hit target;
  `KillWeapon.OnFirer` detonates it on the attacker. A victim type suppresses
  all with `SuppressKillWeapons=yes`, or filters by weapon type through
  `SuppressKillWeapons.Types`.
- `AffectsUnderground` makes area damage also hit live, non-invulnerable
  underground-layer units within the spread.
- `Reveal` with a positive value reveals the area for the current player (when
  it controls or allies the firing house); a negative value reveals the whole
  map for the firing house.
- `MergeBuildingDamage` merges a building's multiple cell records into one
  distance-0 hit scaled by the CellSpread distance multipliers.

## Return warheads and map-wide detonation

```ini
[SOMEWARHEAD]
ReturnWarhead=                         ; WarheadType, optional
ReturnWarhead.Damage=0                 ; integer
ReturnWarhead.Chance=1.0               ; double
ReturnWarhead.FullDetonation=yes       ; boolean, default yes
ReturnWarhead.AffectsTarget=all        ; AffectedTarget
ReturnWarhead.AffectsHouse=all         ; AffectedHouse

[CombatDamage]
ReturnWarhead.ApplyChancePerTarget=no  ; boolean, default no
DetonateOnAllMapObjects=no             ; boolean, default no
DetonateOnAllMapObjects.Full=yes       ; boolean, default yes
DetonateOnAllMapObjects.RequireVerses=no ; boolean, default no
DetonateOnAllMapObjects.AffectsTarget=; legacy alias .AffectTargets
DetonateOnAllMapObjects.AffectsHouse=  ; legacy alias .AffectHouses
DetonateOnAllMapObjects.AffectTypes=   ; TechnoType list
DetonateOnAllMapObjects.IgnoreTypes=   ; TechnoType list
```

- `ReturnWarhead` detonates the named warhead on the original firer after a
  successful hit, rolling `Chance` per target when
  `[CombatDamage] ReturnWarhead.ApplyChancePerTarget=yes` and otherwise using
  one shared per-detonation draw; `FullDetonation=yes` runs a full detonation,
  `no` applies an area damage event. `AffectsTarget` and `AffectsHouse` filter
  the victim side.
- `DetonateOnAllMapObjects=yes` makes a real bullet detonate its warhead on
  every eligible object on the map instead of its ordinary cluster body. It
  requires non-`None` `AffectsTarget` and `AffectsHouse`; `AffectTypes` walks
  the listed types (category-gated in native Aircraft, Building, Infantry,
  Unit order), while `IgnoreTypes` and `RequireVerses` filter targets.
  `Full=yes` runs a nested receiver detonation on each target; `Full=no`
  applies `DamageAreaWithTarget` area damage at each target's coordinates
  with the bullet's scaled damage. Nested detonations are marked so they
  never recurse into this path.

## Transport penetration, gaps, unlimbo and receiver-side effects

```ini
[SOMEWARHEAD]
CreateGap=0                         ; integer, default 0
UnlimboDetonate=no                  ; boolean, default no
UnlimboDetonate.ForceLocation=no    ; boolean, default no
UnlimboDetonate.KeepTarget=yes      ; boolean, default yes
UnlimboDetonate.KeepSelected=yes    ; boolean, default yes
PenetratesTransport.Level=0         ; integer, default 0
PenetratesTransport.PassThrough=1.0 ; double, default 1.0
PenetratesTransport.FatalRate=0.0   ; double, default 0.0
PenetratesTransport.DamageMultiplier=1.0 ; double, default 1.0
PenetratesTransport.DamageAll=no    ; boolean, default no
PenetratesTransport.CleanSound=     ; sound name, default none
ApplyPerTargetEffectsOnDetonate=    ; nullable boolean, inherits [CombatDamage]

[TRNS]
PenetratesTransport.Level=          ; nullable integer, inherits global
PenetratesTransport.PassThroughMultiplier=1.0 ; double
PenetratesTransport.FatalRateMultiplier=1.0   ; double
PenetratesTransport.DamageMultiplier=1.0      ; double

[CombatDamage]
PenetratesTransport.Level=10        ; integer, default 10
ApplyPerTargetEffectsOnDetonate=yes ; boolean, default yes
```

- `PenetratesTransport` damages passengers of a transport target when the
  warhead level exceeds the transport's own level (or the global default).
  `PassThrough` and `FatalRate` are rolled once per target with their
  transport-type multipliers; `DamageAll=yes` walks every eligible passenger
  in cargo order, otherwise one passenger is chosen uniformly. A fatal hit
  uses the passenger's Strength with defenses ignored; a non-fatal hit uses
  `ceil(damage * warhead multiplier * transport multiplier)`. Killing the
  head gunner of a `Gunner=yes` foot transport hands the gunner slot to the
  remaining head passenger, and an emptied hold plays `CleanSound`.
- `CreateGap > 0` clears the current player's revealed and ground-clear bits
  and writes shroud counter 1 / gap counter 0 within `CreateGap + 0.5` cells
  when the firing house is hostile to the current player and the player has
  no active SpySat. A negative value reshrouds every non-allied, non-defeated
  house without SpySat.
- `UnlimboDetonate=yes` lets a `LimboLaunch` weapon attach its limboed firer
  back to the bullet. On detonation the owner is unlimboed at the impact or
  at a nearby passable 1x1 cell unless `ForceLocation=yes`; `KeepTarget`
  keeps the original bullet target, an airborne target makes the unit fall
  with the Phobos parachute marker, and a refused placement moves the owner to
  the target coordinate and applies C4 self-damage. With `KeepSelected=yes`, a
  selected limbo launcher keeps a hidden selection memo while in flight and is
  reselected on a successful unlimbo; `UnselectAll` clears that memo.
- `ApplyPerTargetEffectsOnDetonate=no` skips the detonation-time per-target
  pass after the detonation prefix and runs it from the damage receiver for
  each target that receives non-zero damage, with fresh crit and return
  chance draws.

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
- `sim/superweapon/phobos_launch.rs`: `LaunchSW` launches and display.
- `sim/crates.rs`: `SpawnsCrate` placement.
- `sim/world/infantry_death.rs`: `NotHuman.DeathSequence`.
- `sim/world/shroud_refresh.rs`: `Reveal` area and whole-map reveal.
- `sim/combat/world_receiver.rs`, `sim/combat/combat_aoe.rs`: `KillWeapon`,
  `AffectsUnderground` and `MergeBuildingDamage`; `sim/game_entity/type_conversion.rs`:
  `ConvertN` reuses type conversion.
- `sim/combat/crit.rs`: `BuildingUndeploy.Leave` retreat search,
  `ReturnWarhead`, `PenetratesTransport` and the receiver-hook
  `ApplyPerTargetEffectsOnDetonate=no` path.
- `sim/combat/world_receiver.rs`: `DetonateOnAllMapObjects` map-wide
  detonation and `UnlimboDetonate`.
- `sim/world/shroud_refresh.rs`, `sim/vision/mod.rs`:
  `CreateGap` positive/negative shroud writes.
- `sim/combat/world_fire.rs` and `sim/combat/parasite.rs`: the limbo-launch
  owner attach for `UnlimboDetonate`.
