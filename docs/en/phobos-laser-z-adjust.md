---
layout: default
title: "Optional Phobos laser Z adjust"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optional Phobos laser Z adjust

Lasers and other line-type weapon effects are drawn at a fixed depth relative
to the firer. Phobos adds a configurable Z offset for every laser weapon, global
or per weapon, to move the line in the depth buffer without changing where it
is drawn on screen.

```ini
[AudioVisual]                       ; rulesmd.ini
LaserZAdjust=40                     ; leptons, default for weapons with no key

[WeaponType]                        ; rulesmd.ini, or the map's own type data
LaserZAdjust=-20                    ; this weapon's own Z offset
```

| Key | Default | Effect |
| --- | --- | --- |
| `[AudioVisual] LaserZAdjust` | `0` | Z offset in leptons for every weapon whose own key is absent |
| `[WeaponType] LaserZAdjust` | the global value | Z offset in leptons for this weapon's laser |

A weapon's own value wins over the global; an absent key inherits the global.
`[General] Phobos=no` ignores both keys. The offset is visual only and does not
enter the multiplayer rules digest.

The prism tower's support beam (`support_beam`, the beam passed between linked
prism towers) never reads the key; only ordinary firing lasers and other
line-drawn weapon effects do. VERA adds the offset to the line's Z adjust and
keeps it out of the endpoint calculation, so even a very large or negative
value moves only the depth and never the laser's coordinates or endpoints
(the original Phobos draw path had a bug at `0x4BD096` where large values
also shifted the coordinates).

Phobos patches `0x6FD3FD`
(`Misc/Hooks.LaserDraw.cpp:56-62`) to add
`WeaponTypeExt::LaserZAdjust.Get(RulesExt::Global()->LaserZAdjust)` to
`SpawnLaser`'s ZAdjust. VERA reads the same type-then-global chain in
`rules::weapon_type::WeaponType::laser_z_adjust` and adds it in
`sim::combat::laser::create_with_options`.