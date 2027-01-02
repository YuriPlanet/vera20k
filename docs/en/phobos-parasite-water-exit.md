---
layout: default
title: "Parasite water exit"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Parasite water exit

This Phobos feature is in every build and switches on with the Phobos switch.
It decides whether a parasite may come out where its victim died over water.

```ini
[General]
Parasite.AllowWaterExit=          ; boolean, unset keeps the original Naval= rule

[SOMETECHNO]                      ; TechnoType
Parasite.AllowWaterExit=          ; boolean, defaults to [General]
```

The original release at the victim's cell refuses Water, Beach and Rock land
unless the victim's cell has a bridge flag (`+0x140 & 0x100`) or a bridge
overlay (`0x4A..0x63` or `0xCD..0xE6`). A `Naval=yes` owner skips that test; a
`Naval=no` Unit owner is refused earlier when the cell holds a terrain object
(`0x47C550`, `AbstractType::Terrain`). An answer that gets that far then needs
the cell to hold no Building (`CellClass::GetBuilding 0x47C520`).

The keys replace only the `Naval=` answer: the type's own value wins, then
`[General]`, then the type's `Naval=`. `yes` skips the terrain-object test and
the land and bridge tests but keeps the Building test; `no` refuses the
release on both release paths. `[General] Phobos=no` and the player's Phobos
setting keep the original rule, and a game without the keys plays it.

## Native sites

Phobos `ParasiteClass_CanExistOnVictimCell_AllowWaterExit` at `0x0062AB69`
(`src/Ext/Techno/Hooks.cpp`, hook length 6) reads the owner's TechnoType into
`EAX` and chooses:

- the type's nullable value, else `[General]`'s;
- `yes` jumps to `SkipChecks` `0x0062AC0F`;
- `no` jumps to `ForceFail` `0x0062AB4B` (`xor al, al; ret`);
- unset continues at `0x0062AB77` for `Naval=no` and jumps to `0x0062AC0F`
  for `Naval=yes` (`mov cl, byte ptr [eax+0xCCE]` at `0x0062AB69`).

`SkipChecks` skips two blocks: `0x0062AB77..0x0062ABA4`, the non-naval Unit's
`0x47C550` terrain-object test, and `0x0062ABA5..0x0062AC04`, the
Water/Beach/Rock LandType test plus the bridge flag and overlay tests.
`0x0062AC0F` then runs `CellClass::GetBuilding 0x47C520` and admits the cell
only when it holds no building, for every answer.

Both release paths call this function: `ParasiteClass::ExitUnit` at
`0x0062A6E4` (a refusal reaches the failure tail at `0x0062A851`) and
`ParasiteClass::GetReleaseCoords` at `0x0062AC53`, reached from
`PointerExpired` `0x0062A2F3` when the victim dies.

The type value is `TechnoTypeExt::Parasite_AllowWaterExit` and the global is
`RulesExt::Parasite_AllowWaterExit` (`Nullable<bool>`, read in
`src/Ext/TechnoType/Body.cpp` and `src/Ext/Rules/Body.cpp`).

## Where VERA20K owns it

- `rules/ruleset/general.rs` — the `[General]` nullable value.
- `rules/object_type.rs`, `rules/object_type/reader.rs` — the per-type
  nullable value.
- `rules/object_type/queries.rs` — the ladder: the type's value, else the
  global, and `None` while Phobos is off.
- `sim/combat/parasite.rs`, `parasite_can_place_at_victim` — the hook's three
  answers. `yes` skips the terrain-object and land/bridge tests; the final
  `first_building_on_layer` test stays for every answer.
- `sim/combat/parasite.rs`, `parasite_release_coords` — the `no` refusal on
  the adjacent fallback (see the residual below).
- `rules/ruleset/config_hash.rs` — the global and per-type values enter the
  simulation configuration hash when a game sets them, so an unused game
  keeps its old hash.

## Compatibility notes

- Phobos' hook sits only in `CanExistOnVictimCell`. Its adjacent fallback in
  `GetReleaseCoords` reads `Naval=` again at `0x0062AD5A`, before that hook,
  so under Phobos a `Naval=yes` owner with `no` can still come out beside the
  victim. VERA applies the documented `no` answer to the adjacent fallback
  too, so `no` refuses the release on either path.
- `yes` does not skip the Building test: a building in the victim's cell
  still refuses the victim-cell release, and the adjacent fallback then
  follows its own `Naval=` and land rules.
- The terrain-object test (`0x47C550`) differs from the Building test
  (`0x47C520`); only the former is part of the skipped block.
