---
layout: default
title: "Optional Phobos ore-stage animation hiding"
lang: en
---

# Optional Phobos ore-stage animation hiding

This Phobos feature is in every build. A game with Phobos on — the Phobos
setting On, a Phobos key in its rules or map, or `[General] Phobos=yes` —
compares the anim's cell resource value against Phobos `AnimTypeExt`'s
`HideIfNoOre.Threshold=`; with Phobos off the original test stands and hides the
anim only when its cell holds no resource value at all.

In `artmd.ini`:

```ini
[TWNK1]                            ; AnimType
HideIfNoOre=true                   ; boolean, the stock gate
HideIfNoOre.Threshold=0            ; integer
```

`AnimTypeExt::LoadFromINI` reads the key as a `Valueable<int>` with constructor
default 0, so an absent or unparseable value keeps 0. Every build reads it; the
switch only decides whether the comparison uses it. ART reads do not turn the
switch on, so a mod whose only Phobos key is this one asks for Phobos with
`[General] Phobos=yes`.

`AnimClass::AI @ 0x00423AC0` rewrites the anim's hidden byte
(`+0x19D`) on every visit from its stored `Location` (`+0x9C`): the original
sets it as soon as `CellClass::Get_Tiberium_Value @ 0x00485020` is zero, and
Phobos' `AnimClass_AI_Early @ 0x423B95` replaces that equality with
`value <= abs(HideIfNoOre.Threshold)`. VERA compares only while the switch is
on; otherwise the stock equality decides. The absolute value is taken at the
use, not at the read, so `-60` and `60` behave alike; the native `abs` of
`INT_MIN` overflows, and VERA keeps the same two's-complement result. Only
drawing is suppressed — the animation's own AI, damage and trailer work
continues, exactly as under the stock gate.

Because `Get_Tiberium_Value` is `TiberiumClass::Value * (OverlayData + 1)`, the
threshold is a credit value, not a density: with retail `Riparius Value=25` a
threshold of `60` hides the anim over density 0 and 1 (25 and 50) and keeps it
drawing from density 2 (75) up. That is the "hide until the ore is far enough
along" use the tag exists for. A custom type with a negative `Value=` hides at
every density, since its cell value is then always at or below the threshold.

## Compatibility notes

This feature does not load Phobos DLLs or establish complete mod compatibility.
