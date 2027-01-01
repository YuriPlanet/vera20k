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

Phobos keeps `TintTypeClass` on the TechnoType and calls `LoadFromINIFile` on
every reached Rules pass. Each `Valueable` read keeps the current value on
absent, empty or rejected text, so a later layer's invalid entry preserves the
value an earlier layer set while a valid entry replaces only its own field.

The three keys belong to Phobos: any one of them selects Phobos when
`[General] Phobos=` is absent, while `Phobos=no` or the launcher's Phobos
setting keeps retail behaviour even though the values stay parsed. No
per-object state is stored; the type's values are read at draw time, so a
change to the type data follows the same lifetime as every other TechnoType
property.

The tint reaches every Techno draw that reads Phobos's custom tint
(`GetTintColor` ORs `GetCustomTintColor`, and `ApplyCustomTintValues` adds the
intensity), including building, infantry, vehicle and aircraft bodies. Through Phobos
`AnimClass_Draw_TintColor` (`0x00423420`), a building's slot animation and a
Unit's deployment animation (`DeployAnim`) inherit the owner's custom tint;
other animations, including AttachEffect and parachute animations, do not
inherit the owner's custom tint in Phobos.

Phobos reads them in `TintTypeClass::LoadFromINIFile`
(`src/New/Type/Affiliated/TintTypeClass.cpp`) and applies the type's colour
first in `TechnoExt::UpdateTintValues` (`TechnoType/Body.cpp`,
`Techno/Body.Update.cpp`). VERA stores them in
`rules::object_type::PhobosTechnoTint`, reads them in
`rules::object_type::reader` through `IniSection`'s recorded pass history (each
reached layer's value is applied in order, so invalid later text keeps the
earlier layer's value), and folds them through
`app::presentation::lighting::techno_type_tint` and `custom_tint`.