---
layout: default
title: "Optional Phobos initial strength and cloned strength"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos initial strength and cloned strength

A TechnoType can start with less than its full `Strength`, and infantry exiting a
`Cloning=yes` building can start at a random percentage of their type `Strength`.
Both keys only act when the game runs Phobos (`rules.phobos()`).

```ini
[TechnoType]                           ; rulesmd.ini, or the map's own type data
InitialStrength=35                      ; default Strength; clamped to 1..Strength

[BuildingType]
InitialStrength.Cloning=0.5             ; one percentage, default 1.0
InitialStrength.Cloning=0.5, 1.0        ; or a range, drawn for each exiting infantry
```

| Key | Default | Effect |
| --- | --- | --- |
| `InitialStrength` | `Strength` | starting health of every object constructed from this TechnoType, clamped to `1..=Strength` after every reached rules pass |
| `InitialStrength.Cloning` | `1.0` | percentage (or two-value range) of the infantry type's `Strength` used as the starting health of infantry exiting a `Cloning=yes` building |

## Behaviour

`InitialStrength` replaces the constructor's starting health in all four Techno
class constructors, matching Phobos `Ext/Techno/Hooks.cpp:354-378`. After every
reached rules pass the read clamps it through `Math::clamp(value, 1, Strength)`
against the `Strength` current after that pass (`Body.cpp:807-809`). Because the
clamped value is retained, a later pass that raises `Strength` without naming
`InitialStrength` keeps the earlier clamped value, while a later pass that
lowers `Strength` clamps it again; a later map-authored health percentage still
overwrites it during map load. The object's estimated health starts at the same
value as its actual health.

`InitialStrength.Cloning` is read only for building sections (`Body.cpp:669`).
When a building with `Cloning=yes` exits an `InfantryClass` product at
`BuildingClass::ExitObject` (`0x443C81`), the hook computes the percentage:
a single value or a range whose low value is greater than or equal to the high
value uses the low value without drawing RNG; otherwise both percentages are
truncated to hundredths (`static_cast<int>(value * 100)`), one inclusive
integer is drawn, and the result is divided by `100.0`. The hook then computes
`clamp(static_cast<int>(Strength * percentage), 1, Strength)` and writes both
actual and estimated health (`Ext/Building/Hooks.cpp:87-104`,
`Utilities/GeneralUtils.cpp:66-72`). The hook applies to every `InfantryClass`
exiting a `Cloning=yes` building, including a primary product when the building
is itself an infantry factory; exiting vehicles and buildings keep their normal
health. The draw happens before the exit's later RNG users.

Phobos' `InitialStrength.Cloning` parser uses `PartialVector2D<double>`: up to
two comma-separated values, stopping at the first token that does not parse or
reaches 128 bytes, which `sscanf_s("%[^,]")`'s 0x80-byte buffer cannot hold.
A one-value read keeps the older high slot out of use (`values = 1`). Percent
tokens (for example `50%`) go through Phobos' `f32` percentage conversion, so
they can differ from the exact decimal by the same float rounding as Phobos.

## Where VERA20K owns it

- `rules/object_type.rs` and `rules/object_type/reader.rs`: the
  `TechnoTypeExt::InitialStrength` and `BuildingTypeExt::InitialStrength_Cloning`
  fields, read through `phobos_read`; the latter only for building sections.
- `rules/phobos_initial_strength.rs`, `rules/native_processing/pass_techno.rs`
  and `rules/native_processing/processed_type.rs`: the retained per-pass
  `Strength`/`InitialStrength` state and its clamp after each reached pass.
- `rules/ruleset/loading.rs`: projects the retained per-pass
  `InitialStrength` onto `ObjectType`.
- `rules/ini_value.rs`: `PartialDoublePair` and
  `read_phobos_partial_double_pair` reproduce Phobos' two-value parser and its
  `is_single` rule (`values < 2 || low >= high`).
- `sim/world/world_spawn/construction.rs` and `sim/world/world_spawn.rs`: the
  constructor health owner used by runtime and map-authored construction.
- `sim/production/production_queue.rs`:
  `apply_phobos_cloned_initial_strength` runs at the `0x443C81` point of
  `exit_produced_object`, before the exit accounting and later exit RNG draws.
- `rules/ruleset/config_hash.rs`: non-stock `InitialStrength` and
  `InitialStrength.Cloning` values enter the multiplayer simulation digest;
  values equal to stock keep the earlier digest.

## Compatibility notes

- Phobos uses a C++ `double` to `int` cast after the multiplication. VERA uses
  the same `f64` arithmetic and Rust's truncating, saturating cast: ordinary
  INI percentages are identical, while an out-of-range custom value clamps
  instead of invoking native undefined behaviour.
- Only the native `0x443C81` infantry exit path is hooked; vehicles exiting a
  `Cloning=yes` building are not rewritten, matching Phobos' `InfantryClass`
  cast.
- Phobos parses percentage tokens with the CRT `strtod`, which also accepts
  `nan`, `inf` and hexadecimal floats; VERA's decimal parser rejects those and
  keeps the previous value instead of feeding them into native's undefined
  `double`-to-`int` cast.