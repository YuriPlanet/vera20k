---
layout: default
title: "Optional Phobos refinery active animations"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos refinery active animations

A refinery normally shows one storage-tier `ActiveAnim`; this key lets it use
the ordinary building set instead. It is BuildingType art, read from
`artmd.ini`:

```ini
[REFN]                              ; artmd.ini, BuildingType
Refinery.UseNormalActiveAnim=false  ; boolean
```

The original picks the refinery's animation from its stored ore: at `0x445FE4`
(inside `BuildingClass::OnConstructionComplete @ 0x00445F80`) it divides the
storage total by `Storage=` and opens `ActiveAnim`..`ActiveAnimFour` for that
tier, and `0x450DAA` (`BuildingClass::UpdateAnimations @ 0x00450CBD`) swaps the
slot whenever the tier changes. Other buildings instead fill `IdleAnim` and all
four `ActiveAnim` slots at once (`0x446183`). A refinery the map places also
starts with all of them (`0x4477DB..0x447A5E`), and a tier change still replaces
only that tier's slot.

With the key, both Phobos hooks jump past the refinery block — `0x445FE4` to
`0x446183` and `0x450DAA` to `0x450F9E` — so a refinery opens like any other
building and its storage changes no longer touch the anim slots.

The key is read from BuildingType art when the rules load. It is this
feature's own switch: a game reaches the ordinary slots whenever the key is
present, whether or not another Phobos key or `[General] Phobos=yes` is
present. Other Phobos features still follow the Phobos switch.

## Where VERA20K owns it

- `rules/art_data.rs` — the BuildingType ART read, default false.
- `rules/object_type` — the per-type flag projected from the installed ART.
- `sim/building_art.rs` — the opening fill: the refinery takes the ordinary
  `IdleAnim`/`ActiveAnim` slots.
- `sim/building_art_storage.rs` — storage updates skip the tier swap.
- `rules/ruleset/config_hash.rs` — the per-type flags join the building slot
  config.

## Compatibility notes

- A save made with the key and reopened with art that omits it keeps its saved
  anim slots; the next storage update resumes the native tier swap.
