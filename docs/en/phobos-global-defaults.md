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

Three keys that normally have to be written on every object get a global
default, so a mod can set the value once:

```ini
[CombatDamage]
Warhead.PreventScatter=false  ; boolean

[AudioVisual]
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

All three keys are Phobos keys: a mod that sets only one of them plays Phobos
([the Phobos switch](phobos.md#the-phobos-switch)). With Phobos off, or with
the launch setting **Off**, every type keeps its own value or the original
constructor value (70, 140 and `false`), while an Ares per-type
`PreventScatter=` and the original `MindControlRingOffset=` still apply.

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
- `rules/ruleset/general.rs` — `phobos_lepton_mind_control_offset` and
  `phobos_mind_control_ring_offset`, the two `[AudioVisual]` values, default 70
  and 140.
- `rules/ares_warhead.rs` — `AresWarheadRules::seed_prevent_scatter`, the one
  operation that applies the global to a warhead's combat rules.
- `rules/ruleset/loading.rs` — `apply_phobos_global_defaults` runs once, after
  the Phobos switch is decided: it writes each global into the TechnoTypes and
  warheads whose own section does not name the key, and only while Phobos
  plays.
- `sim/capture_manager.rs` — the control line's start Z and the ring height
  read the two type fields.

## Residuals

- Phobos' same documentation block also lists `[General] DefaultToGuardArea=`
  and `[AudioVisual] Anim.ShouldUseCellDrawer=`; this port covers only the
  three keys above.
- The rad-site warhead VERA registers for an unknown `RadSiteWarhead=` has no
  Ares extension, so the global does not reach it and it keeps the original
  scatter behaviour.
- A save written before this port keeps the rules INI it was written with, so
  loading it now applies the keys a mod had already set; the save layout itself
  does not change.
