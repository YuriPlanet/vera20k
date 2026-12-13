---
layout: default
title: "Optional Phobos art image swap"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
differences:
  - VERA20K reads `ArtImageSwap` from every reached rules layer, so a later layer can change the visual where Phobos keeps its earlier answer.
---

# Optional Phobos art image swap

VERA20K ports Phobos's `[General] ArtImageSwap=`. Every build contains it, and
the runtime Phobos switch decides whether it plays. Setting the key selects
Phobos, unless `[General] Phobos=no` or the launcher's Phobos setting is Off.
When it plays, a TechnoType's own ART `Image=` names its visual SHP or VXL files
for every TechnoType, not only for animations and buildings.

```ini
[General]                     ; rulesmd.ini
ArtImageSwap=false            ; boolean, default false
```

With the key off, gamemd's stock reads remain: art `Image=` is used by
animations and buildings, and an Infantry, Unit or Aircraft keeps the image its
rules `Image=` or type ID selects. With the key on, the type's own ART section
provides the visual file name:

| Type | Visual file |
| --- | --- |
| Infantry | the art `Image=` name with `.SHP` |
| Vehicle, `Voxel=no` | the art `Image=` name with `.SHP` |
| Vehicle, `Voxel=yes` | the art `Image=` name with `.VXL` |
| Aircraft, `Voxel=yes` | the art `Image=` name with `.VXL` |
| Aircraft, `Voxel=no` | unchanged; `ReplaceImageAircraft` swaps only voxel aircraft |
| Building | the stock art `Image=` read; this feature adds no second building path |

`Image=` holds a file name without the `.SHP` or `.VXL` extension. It replaces
only the visual name. The own section's other tags still decide the type's
flags, palette, cameo and turrets; if the name is also an ART section, no tag is
read from that section. Phobos reads the value into a `char[25]` buffer, so
VERA20K keeps at most 24 characters.

## Native hooks

Phobos hooks both the `ReadINI` and `Load` sides of every affected type class:

| Type | `ReadINI` | `Load` |
| --- | --- | --- |
| Infantry | `0x524734` | `0x524B53` |
| Unit | `0x747B49` | `0x74809E` |
| Aircraft | `0x41CD54` | `0x41CE7E` |

`ReplaceImageInfantry` always creates a `name.SHP` reference. `ReplaceImageUnit`
creates `name.SHP` when `Voxel=no`, and temporarily replaces `ImageFile` with
`name` and calls `LoadVoxel` when `Voxel=yes`. `ReplaceImageAircraft` does the
voxel replacement only when `Voxel=yes`. Phobos reads the key once from
`RULESMD.INI` (`Phobos.INI.cpp:275`) into `Phobos::Config::ArtImageSwap`, whose
constructor default is false (`Phobos.INI.cpp:49`).

## Retail art warnings

Remove or rewrite these retail placeholders before turning the key on:

```ini
[CAML]
Image=JOSH

[BFRT]
Image=SREF
```

Both are non-building techno sections that reuse another type's picture through
art `Image=`. With the feature on, the placeholder becomes a real replacement
name, so the type loads `JOSH.SHP` or `SREF.SHP` instead of its intended art.

`[CLNT]` has no image of its own. Retail art once held `Image=ARND` as a
placeholder, but without this feature it did nothing. Its rules section now
carries `Image=CIVC`, so the visual name no longer comes from the old
`[CLNT]` art placeholder. `[UTNK]` and similar sections also moved image
selection to `rulesmd.ini` (`[UTNK] Image=HTNK`). `ArtImageSwap=true` does not
make those sections conflict by itself, but an old art `Image=` placeholder
must be removed or rewritten before it starts naming a file.

## Where VERA20K owns it

- `rules/native_processing/pass_processor.rs`: each reached rules layer reads
  `ArtImageSwap` through `phobos_read`, so the key alone marks the game as
  Phobos. A later layer that omits the key keeps the earlier value. This happens
  before the type registries, as the scalar Rules read does.
- `rules/ruleset/general.rs`: `GeneralRules::art_image_swap`, default false,
  published from the retained scalar and included in the rules digest.
- `rules/native_processing/pass_techno.rs`: after `ObjectTypeClass::ReadINI`
  reads the type's own ART section, `apply_phobos_art_image_swap` runs while the
  key and the Phobos switch are on. Infantry and Units always qualify; Aircraft
  qualify only with `Voxel=yes`; Buildings keep their stock art `Image=` read.
- `rules/object_image.rs`: `ObjectImageState::image_swap` is the separate
  visual name. `apply_phobos_art_image_swap` reads only `Image=` from the own
  ART section, `visual_image` feeds the SHP request (`load_plain_shp`) and the
  voxel load (`load_voxel`), and the own section's `Voxel=`, `Turret=`,
  `Cameo=` and palette reads stay untouched. `read_input` clears a swap when a
  later rules pass changes the rules `Image=`.
- `rules/voxel_frame_catalog.rs`: `voxel_image_id` and
  `object_voxel_image_id` follow the swap only while
  `rules.phobos() && rules.general.art_image_swap`, so the draw and model plan
  use the same VXL name that `load_voxel` loaded.
- `rules/ruleset/config_hash.rs`: the setting is part of the configuration
  hash, so a multiplayer room cannot mix games with different answers.
- `sim/snapshot/migration.rs`: saves from before the swap keep their old
  `ObjectImageState` through the `image_swap` fill; a save that already has the
  field restores it normally.
- Tests: `rules_in_core/native_processing_tests.rs` covers Infantry SHP, Unit
  SHP, voxel Aircraft and non-voxel Aircraft; `rules/object_image.rs` covers the
  visual-only rename; `render/unit_atlas_tests.rs` covers the vehicle VXL name;
  `rules/extension_switch_tests.rs` covers the Phobos switch and the off case.

## Difference from Phobos

Phobos reads `ArtImageSwap` once from `RULESMD.INI`. VERA20K reads every
reached rules layer, then the mode and map layers, so a key that only a later
layer sets can change the visual where Phobos would keep the earlier answer.
This is a deliberate consequence of VERA20K's layered rules model.

## Implementation and scope

VERA20K keeps the rules `Image=` and the visual swap in separate fields
instead of temporarily overwriting `ImageFile` around `LoadVoxel`. The
resulting picture, flags and save identity match; code that reads the retained
rules image still sees the type's own image.

A non-voxel Aircraft keeps its rules image, matching
`ReplaceImageAircraft`. This is intentional even though an Infantry or Unit
may use an SHP swap.

Values longer than 24 characters are truncated, as the native `char[25]`
read is.
