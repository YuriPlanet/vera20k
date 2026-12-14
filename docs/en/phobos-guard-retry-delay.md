# Armed building guard retry delay

Two optional keys replace the stock delay an armed building takes before it
checks again whether it can attack. `[General] BuildingGuardRetryDelay=` sets
the global delay and a `[BuildingType] GuardRetryDelay=` overrides it for one
type. Both are read in frames and accept either one integer or two
comma-separated integers for an inclusive range. They are in every build: a
rules, mode or map that holds either key turns Phobos on for that game
([the Phobos switch](phobos.md#the-phobos-switch)).

```ini
[General]
BuildingGuardRetryDelay=10,20  ; frames, default unset (stock AARate delay)
[BuildingType]
GuardRetryDelay=7              ; frames, default unset (inherits [General])
```

Without either key, armed buildings keep the stock delay from
`[Guard] AARate`: `AARate * 900` plus a Scenario `Random(0, 2)` draw. This
applies to ordinary armed buildings and to garrisoned buildings: the armed
branch runs when the building has a weapon, is not an EMP cannon, is not an
empty garrison, and its `Mission_Guard` has no target to hand to
`Mission_Attack`. A type key wins over the global key. A one-token value
answers the retry directly and draws no random number; a two-token range draws
one inclusive Scenario RNG value between the two frames. `<default>`, `none`,
or `<none>` clears the key back to its inherited value; a blank value or any
other spelling that does not parse keeps the previous value. The key is
BuildingType-only.

`Phobos=no` leaves both keys dormant: the stock armed branch keeps `AARate`
and its `Random(0, 2)` draw. With Phobos on and neither key set, the stock
path is unchanged as well.

Source: Phobos' `HandleArmedBuildingGuard` (`src/Ext/Building/Hooks.cpp:1278`)
answers the armed return before the stock body: the type's
`BuildingTypeExt::GuardRetryDelay` is a `Nullable<PartialVector2D<int>>`, the
global `RulesExt::Global()->BuildingGuardRetryDelay` is the fallback, and
`GeneralUtils::GetRangedRandomOrSingleValue` returns `X` directly for a single
value or draws `RandomRanged(X, Y)` for a range
(`src/Utilities/GeneralUtils.cpp:61`). Hook `0x4496FB`
(`BuildingClass_Mission_Guard_Armed`) skips the stock
`ftol(AARate * 900) + ScenarioClass::Instance->Random(0, 2)` body. The type
key is read at `src/Ext/BuildingType/Body.cpp:258`; the global at
`src/Ext/Rules/Body.cpp:579`.

## Where VERA20K owns it

- `rules/ini_value.rs` — `read_phobos_nullable_partial_int_pair`, the
  `Nullable<PartialVector2D<int>>` clear tokens and in-place two-integer scan.
- `rules/object_type.rs` — the per-type `guard_retry_delay` field and its
  `guard_retry_delay()` accessor, read only for BuildingType.
- `rules/object_type/reader.rs` — the BuildingType `GuardRetryDelay=` read
  inside the Phobos scope.
- `rules/phobos_globals.rs` — `[General] BuildingGuardRetryDelay=` and its
  unset constructor default.
- `rules/ruleset/config_hash.rs` — set values in their own digest block, so a
  game without either key keeps the old Phobos and stock digests.
- `sim/world/techno_ai/building_missions.rs` — the armed `mission_guard`
  return: type key, then global key, then the stock `AARate` path.

## Residuals

- Phobos' armed branch also tests `pThis->FirstActiveSWIdx() >= 0` before
  taking the delay. VERA20K's armed branch has the EMP, empty-garrison and
  target tests but no active-superweapon-index test; a building with an active
  superweapon index keeps VERA20K's existing decision. Trigger: an armed
  building with an active superweapon index; retail building data does not
  exercise it on this path.
