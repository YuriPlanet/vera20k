---
layout: default
title: "Extended Gattling rate-down"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Extended Gattling rate-down

An `IsGattling=yes` type normally lowers its Gattling value by `RateDown` whenever
it decays, with no delay, no target-change reset, and no low-ammo override.
These four TechnoType keys customize that decay.

```ini
[SOMETYPE]                         ; TechnoType, rulesmd.ini
RateDown.Delay=0                   ; integer game frames, default 0
RateDown.Reset=no                  ; boolean, default no
RateDown.Cover.Value=0             ; integer RateDown value, default 0
RateDown.Cover.AmmoBelow=-2        ; integer ammo threshold, default -2
```

- `RateDown.Delay` holds the Gattling value back for this many game frames
  after firing stops. Each decay call accumulates its tick count; the first
  decay after a charge waits for the delay, and later decays advance
  immediately. A negative value skips the value write in both decay hooks,
  while the native stage-threshold test still runs every call.
- `RateDown.Reset=yes` resets the Gattling value, stage and delay accumulator
  when a target is assigned, changed or lost. Reassigning the same target does
  not reset. When the old stage was non-zero, the reset runs the native
  `GattlingRateDown(0)` path, which releases the report loop and applies the
  hook's delay bookkeeping.
- `RateDown.Cover.Value` replaces `RateDown` while the type's current ammo is
  at or below `RateDown.Cover.AmmoBelow` (`Ammo <= threshold`). A cover value
  of 0 zeroes the Gattling value. Unlimited ammo is `-1`, so the default
  `-2` keeps the stock rate for unarmed/ammo-less types.
- Charging a Gattling type clears the delay accumulator and first-decay flag,
  as the native charge hook does. The last reset target id is kept.

The keys are TechnoType Rules keys. Any one of them selects Phobos when the
game's extension switch is on Auto; `[General] Phobos=no` keeps the stock
rate-down path and ignores the runtime values. Non-default values enter the
multiplayer rules digest.

## Native sites

- `TechnoTypeExt` reads the four keys with defaults `0`, `false`, `0`, `-2`
  (`src/Ext/TechnoType/Body.cpp`). `TechnoExt` initializes
  `AccumulatedGattlingValue = 0`, `ShouldUpdateGattlingValue = false` and
  `LastTargetID = 0xFFFFFFFF` (`src/Ext/Techno/Body.h`).
- `TechnoClass_GattlingValueRateDown_GattlingRateDownDelay` (`0x70DE40`,
  `src/Ext/Techno/Hooks.Misc.cpp`) hooks the building idle `DecreaseValue`
  body: it adds one tick, waits out `RateDown.Delay` until the first decay
  completed, clears the accumulator when the delay passes, selects
  `Cover.Value` at low ammo and subtracts `rateDown * remaining`.
- `TechnoClass_GattlingRateDown_GattlingRateDownDelay` (`0x70E01E`) hooks
  `UpdateGattlingStage`: it accumulates the call's tick count, zeroes the
  value for `ticks == 0` or a zero decay amount, and otherwise applies the
  same delay and cover formula. The native stage test remains after the hook.
- `TechnoClass_GattlingRateUp_GattlingRateDownReset` (`0x70DE70`) clears the
  delay accumulator and first-decay flag on every charge.
- `TechnoExt::UpdateGattlingRateDownReset`
  (`src/Ext/Techno/Body.Update.cpp:633-654`) runs from `SetTarget`
  (`0x6FCF3E`) and the bare attack-move target writes (`0x4DF3D3`,
  `0x4DF46A`, `0x4DF4A5`) in `src/Ext/Techno/Hooks.cpp`. It resets on a
  missing or changed target id and calls `GattlingRateDown(0)` when the old
  stage was non-zero.
- VERA reads the keys in `src/rules/phobos_rate_down.rs` through
  `rules/object_type/reader.rs` into `ObjectType::phobos_rate_down`.
  `GattlingState` stores the saved accumulator, flag and last target id;
  `src/sim/combat/gattling.rs` and
  `src/sim/world/techno_ai/building_missions.rs` dispatch to the Phobos
  update paths only while `RuleSet::phobos()` is true. Target resets run from
  the represented target setter (including its bare-storage callers:
  paradrop, temporal, parasite, detach, drainer and superweapon target writes)
  and the attack-move bare target writes (`0x4DF3D3`, `0x4DF46A`, `0x4DF4A5`).
  `rules/ruleset/config_hash/later_parts.rs` folds non-default values into the
  multiplayer digest, and snapshot history migrates older saves with zeroed
  accumulator/flag and `0xFFFFFFFF` last target id. Ground `Cell` targets have
  no AbstractClass `UniqueID` in VERA, so their key is a bit-31-tagged cell
  identity (a real cell's resolved index, or one shared dummy-cell key); the
  same cell therefore does not reset again, while another cell or loss of
  target does.

## Compatibility notes

- The save stores the last reset target id as VERA's stable native unique id
  for objects (or the tagged cell key for ground `Cell` targets); old saves
  start with `0xFFFFFFFF`, so the first post-load `RateDown.Reset` assignment
  resets as with a fresh native object.