---
layout: default
title: "Phobos global defaults for some vanilla/Ares keys"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos global defaults for some vanilla/Ares keys

Five keys that normally have to be written on every object get a global
default, so a mod can set the value once:

```ini
[General]
DefaultToGuardArea=false      ; boolean

[CombatDamage]
Warhead.PreventScatter=false  ; boolean

[AudioVisual]
Anim.ShouldUseCellDrawer=true ; boolean
LeptonMindControlOffset=70    ; integer, in leptons
MindControlRingOffset=140     ; integer, in leptons
```

Each global is the constructor value a type starts from. A type (or warhead)
that writes its own key keeps that value; only a type that writes none takes
the global. Text a key's own reader cannot use is that reader's answer:
`ReadInt` makes an empty or non-numeric offset zero, while Ares' boolean keeps
the global. The defaults are 70 and 140 leptons and `false`, the values the
original engine and Ares already start from, so a mod that sets none of the
keys plays exactly as before.

`[CombatDamage] Warhead.PreventScatter=` backs up Ares'
`[Warhead] PreventScatter=`: a warhead without its own key no longer makes the
object it hit scatter. Like Ares' key, it only matters while Ares plays, since
Phobos replaces Ares' scatter call.

`[AudioVisual] LeptonMindControlOffset=` backs up Ares' per-type
`LeptonMindControlOffset=`: the height, in leptons, added to a captured
victim's Z for the start of the mind-control line. A type's own key wins.

`[AudioVisual] MindControlRingOffset=` backs up the original per-type
`MindControlRingOffset=`: the height of the mind-control ring drawn at the
victim's position. The per-type key is a gamemd read, so it wins whether or
not Ares plays.

`[General] DefaultToGuardArea=` seeds every TechnoType's
`DefaultToGuardArea=` constructor value; a type that writes the key keeps its
own value. `[AudioVisual] Anim.ShouldUseCellDrawer=` seeds every AnimType's
ART `ShouldUseCellDrawer=` constructor value; an ART section whose key gives a
valid boolean keeps that value, while an absent, empty or invalid key keeps
the seeded default (native `ReadBool` returns its default argument). Both
defaults are the values the original engine already starts from (`false` and
`true`).

All five keys are Phobos keys: a mod that sets only one of them plays Phobos
([the Phobos switch](phobos.md#the-phobos-switch)). With Phobos off, or with
the launch setting **Off**, every type keeps its own value or the original
constructor value (70, 140, `false`, `false` and `true`), while an Ares
per-type `PreventScatter=` and the original `MindControlRingOffset=` still
apply.

Source: Phobos declares the three values as `RulesExt` fields in
`src/Ext/Rules/Body.h` (`Warhead_PreventScatter` line 553,
`LeptonMindControlOffset` and `MindControlRingOffset` lines 443-444) and reads
them in `src/Ext/Rules/Body.cpp` (`[CombatDamage]` line 659, `[AudioVisual]`
lines 101-102). The two offsets reach each type through
`DEFINE_HOOK(0x711835, TechnoTypeClass_CTOR, 0x5)` in
`src/Ext/TechnoType/Body.cpp` (lines 1945-1956), which writes them into the
new type before its own INI is read; the per-type reads (`0x00714570`,
`0x00714350`) then override them. `Warhead.PreventScatter` is applied by
`AresPreventScatter_Override` in `src/Misc/Hooks.Ares.cpp` (line 417), which
replaces Ares' `TechnoClass_ReceiveDamage` scatter call at Ares `+0x4ADE0` and
`+0x4BA40`, and calls `Scatter` only when neither the warhead's nullable value
nor the global prevents it.

## Where VERA20K owns it

- `rules/combat_damage.rs` — `phobos_warhead_prevent_scatter`, the
  `[CombatDamage]` value, read through the Phobos switch, default `false`.
- `rules/ruleset/general.rs` — `phobos_lepton_mind_control_offset`,
  `phobos_mind_control_ring_offset`, `phobos_default_to_guard_area` and
  `phobos_anim_should_use_cell_drawer`.
- `rules/ares_warhead.rs` — `AresWarheadRules::seed_prevent_scatter`, the one
  operation that applies the global to a warhead's combat rules.
- `rules/art_data.rs` — `apply_phobos_anim_cell_drawer_default` seeds every
  AnimType whose ART `ShouldUseCellDrawer=` has no valid boolean verdict.
- `rules/ruleset/loading.rs` — `apply_phobos_global_defaults` runs once, after
  the Phobos switch is decided: it writes each global into the TechnoTypes,
  AnimTypes and warheads whose own section does not name the key, and only
  while Phobos plays. The reserved warhead created for an unknown
  `RadSiteWarhead=` also receives `Warhead.PreventScatter=`.
- `sim/capture_manager.rs` — the control line's start Z and the ring height
  read the two type fields.

## Save compatibility

A save written before this port keeps the rules INI it was written with, so
loading it now applies the keys a mod had already set; the save layout itself
does not change.
