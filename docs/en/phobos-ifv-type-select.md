---
layout: default
title: "Per-mode IFV type selection"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Per-mode IFV type selection

This Phobos feature is in every build and switches on with the Phobos switch.
It extends Ares `GroupAs` with a second group for a `Gunner=yes` vehicle's
current IFV weapon mode, so pressing `T` can keep IFVs of different modes
apart instead of selecting every mode of the same type.

```ini
[General]
TypeSelectUseIFVMode=false       ; boolean, default false

[VEHICLETYPE]
WeaponGroupAsN=                  ; string, N is the 1-based weapon mode
                                 ; default N when both switches are on, else 0

[Phobos]
TypeSelectUseIFVMode=yes         ; boolean, default yes (RA2MD.INI client half)
```

`TypeSelectUseIFVMode` has two halves. The `[General]` key is the rules half
and defaults to no. The `[Phobos]` key is the player's client half and defaults
to yes. Only when both are on does a mode without an authored label use its
mode number as its group; when either is off, every unlabelled mode uses group
`0`. An authored `WeaponGroupAsN` wins in either case, so explicit labels
always separate modes. The client switch is a local input and does not enter
the multiplayer rules digest.

`WeaponGroupAsN` is read only for a `Gunner=yes` type, after its `WeaponCount`.
`N` is one-based: `WeaponGroupAs1` belongs to mode 0, `WeaponGroupAs2` to mode
1, and so on. A missing or blank label falls back to the default above. Labels
are truncated at 31 bytes like Phobos' fixed string.

At selection time the selected or banded Gunners contribute their current
mode groups. A candidate `Gunner` must match one of those groups, in addition
to matching the Ares `GroupAs` key. The group set belongs to the whole
selection, not to one base `GroupAs` family: a candidate from another family
is admitted when its mode group is in that set, as Phobos' `IFVGroups` does.
A non-Gunner candidate is not filtered by the mode layer. The same comparison
drives the `T` tap, the click and band paths, and VERA's right-click
double-click type select.

The feature needs Ares: with `RuleSet::ares()` off, type select keeps the
retail exact-type key and `WeaponGroupAsN` does not separate anything. With the
Phobos switch off, those keys have no effect and stock type selection applies.

## Native sites

Phobos jumps `TechnoClass_IDMatches` at `0x00732C30`
(`src/Misc/Selection.cpp`, `DEFINE_FUNCTION_JUMP(LJMP, 0x732C30, ...)`), so the
candidate check first compares Ares' `GetSelectionGroupID` and then, for a
Gunner candidate with a non-empty `IFVGroups`, compares
`TechnoTypeExt::GetGunnerID(CurrentWeaponNumber)`. The same function replaces
`Tactical_MakeFilteredSelection` at `0x004ABCEB` and `0x006D9FF0`.

`TechnoTypeExt::GetGunnerID` returns an authored `WeaponGroupAs[idx]` when it is
non-blank; otherwise it returns `idx + 1` while both switches are on and `0`
while either is off. `TechnoTypeExt::LoadFromINIFile` resizes the vector to
`WeaponCount` only for a Gunner type and reads `WeaponGroupAs1..N` in order.
VERA keeps the same values in `GunnerTurrets`, rebuilt from the saved merged
rules body so the snapshot wire layout does not change.
