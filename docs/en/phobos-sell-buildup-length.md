---
layout: default
title: "Custom sell buildup length"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom sell buildup length

A building with `UndeploysInto=` normally plays only the last 23 frames of
its buildup sequence, in reverse, when it is sold instead of being undeployed.
`SellBuildupLength` changes the buildup stage at which that sale becomes ready.

```ini
[SOMEBUILDING]                 ; BuildingType, rulesmd.ini
SellBuildupLength=23           ; integer, default 23
```

The key applies to an ordinary sale: the building is in the Selling mission,
has an `UndeploysInto=` type and no ArchiveTarget. Selling through the
undeploy/redeploy route, or a sale with an ArchiveTarget, keeps its normal
pack-up sequence and ignores the key. The value is the exact animation stage at
which the sale becomes ready, not a lower bound. The stock value is 23; absent,
invalid or a game with Phobos off keeps that value.

`SellBuildupLength` is a Rules key, not an ART key. Its presence selects Phobos
when the game leaves the switch on Auto; `[General] Phobos=no` keeps it off and
the stock 23 plays. The key changes when the pack-up becomes ready, not the
buildup control's start, count or rate.

## Native sites

- `BuildingClass::UpdateAnimation @ 0x004509D0`, archive-less sale block
  `0x00451186..0x004511DF`, reads the animation value at
  `0x004511D6`: `cmp dword ptr [esi+0xF8], 0x17`. `0x004511DD` jumps to Skip
  `0x004511E6` when the value is not 23; Continue `0x004511DF` writes the ready
  latch at `+0x6DD` and later completes the stage.
- Phobos' `BuildingClass_AnimationAI_SellBuildup` at `0x4511D6`
  (`src/Ext/Building/Hooks.cpp:381-388`) replaces that seven-byte compare and
  branch. It returns Continue `0x4511DF` when
  `BuildingTypeExt::SellBuildupLength == Animation.Value`, else Skip
  `0x4511E6`.
- `BuildingTypeExt::SellBuildupLength` is a `Valueable<int>` with constructor
  default 23 (`src/Ext/BuildingType/Body.h:65,197`), read from `exINI` (the
  Rules section) at `Body.cpp:220`, so the key belongs in `rulesmd.ini`.
- VERA reads it into `ObjectType::phobos_sell_buildup_length`
  (`src/rules/object_type.rs`) through `rules/object_type/reader.rs`;
  `ObjectType::sell_buildup_length` returns 23 while Phobos is off.
  `archive_less_sale_length` (`src/sim/production/production_sell.rs`) applies
  the key only to the archive-less Selling route, and `BuildingBody::update`
  (`src/sim/building_construction.rs`) compares the stage value for equality.
- `rules/ruleset/config_hash.rs` folds a non-default length into the
  multiplayer rules digest while Phobos plays; an explicit 23 keeps the old
  digest.

## Compatibility notes

- Only the archive-less sale is changed. A sale with an ArchiveTarget or an
  explicit undeploy order uses the ordinary end-of-sequence readiness.
- The value is compared exactly, as in the native hook. A length the buildup
  sequence never reaches does not complete the sale at an earlier frame.
- The key does not alter the buildup SHP's frame mapping, rate or reverse
  playback; it moves the frame at which the sale proceeds to its next stage.
