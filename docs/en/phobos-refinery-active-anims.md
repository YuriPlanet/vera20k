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
four `ActiveAnim` slots at once (`0x446183`).

With the key, both Phobos hooks jump past the refinery block — `0x445FE4` to
`0x446183` and `0x450DAA` to `0x450F9E` — so a refinery opens like any other
building and its storage changes no longer touch the anim slots.

The key is read from ART when the rules load and plays in a game where Phobos is
on. VERA's switch reads the rules, mode and map, so add `[General] Phobos=yes`
(or any Phobos rules key); the ART key alone does not turn Phobos on
([the switch](phobos.md#the-phobos-switch)).

## Where VERA20K owns it

- `rules/art_data.rs` — the BuildingType ART read, default false.
- `rules/object_type` — the per-type flag projected from the installed ART.
- `sim/building_art.rs` — the opening fill: the refinery takes the ordinary
  `IdleAnim`/`ActiveAnim` slots.
- `sim/building_art_storage.rs` — storage updates skip the tier swap.
- `rules/ruleset/config_hash.rs` — the flag joins the building slot config.

## Residuals

- The ART key does not itself turn Phobos on; a game needs the rules master
  switch or a Phobos rules key.
- A save made with the key and reopened without Phobos keeps its saved anim
  slots; the next storage update resumes the native tier swap.
