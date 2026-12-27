---
layout: default
title: "Custom TechnoType tint"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Custom TechnoType tint

A TechnoType can wear its own colour tint and lighting adjustment from the
moment it exists, without waiting for a shield, Iron Curtain, Force Shield or
AttachEffect to colour it.

```ini
[TechnoType]                         ; rulesmd.ini, or the map's own type data
Tint.Color=255,128,64                ; R,G,B; 0..255 per channel, default 0,0,0
Tint.Intensity=0.5                   ; 0.0 is ordinary lighting, default 0.0
Tint.VisibleToHouses=owner,team      ; default all
```

| Key | Default | Effect |
| --- | --- | --- |
| `Tint.Color` | `0,0,0` | RGB colour ORed into the custom tint word; absent, empty or invalid text keeps the current colour |
| `Tint.Intensity` | `0.0` | lighting intensity adjustment added in thousandths; absent or invalid text keeps the current value |
| `Tint.VisibleToHouses` | `all` | viewers that receive the tint: `none`, `owner`/`self`, `allies`/`ally`, `team`, `enemies`/`enemy` or `all`; absent or unknown text keeps the current mask |

A non-black colour or a nonzero intensity enables the tint; `Tint.Color=0,0,0`
with `Tint.Intensity=0.0` leaves the unit untinted. The type tint is folded
first into the same custom tint lane as AttachEffect and shield tints: colour
words are ORed and intensities are added. `team` covers the owner and its
allies; `self` is an alias for `owner` and `ally` for `allies`.

The three keys belong to Phobos: any one of them selects Phobos when
`[General] Phobos=` is absent, while `Phobos=no` or the launcher's Phobos
setting keeps retail behaviour even though the values stay parsed. No
per-object state is stored; the type's values are read at draw time, so a
change to the type data follows the same lifetime as every other TechnoType
property.

Phobos reads them in `TintTypeClass::LoadFromINIFile` and applies the type's
colour first in `TechnoExt::UpdateTintValues` (`TechnoType/Body.cpp`,
`Techno/Body.Update.cpp`). VERA stores them in
`rules::object_type::PhobosTechnoTint`, reads them in
`rules::object_type::reader`, and folds them through
`app::presentation::lighting::techno_type_tint` and `custom_tint`.