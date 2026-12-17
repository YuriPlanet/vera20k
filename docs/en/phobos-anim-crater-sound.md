---
layout: default
title: "Phobos crater ore destruction and detached animation report"
lang: en
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Phobos crater ore destruction and detached animation report

Every VERA20K build contains these Phobos features. Any of the keys below or
`[General] Phobos=yes` turns the game's Phobos switch on. With the switch off,
`Crater=` anims still clear the ore on their cell and `DetachedReport=` is
ignored.

```ini
[General]                          ; rulesmd.ini
AnimCraterDestroyTiberium=true     ; boolean; default yes

[Animation]                        ; artmd.ini, any AnimType
Crater.DestroyTiberium=            ; nullable boolean; default [General] AnimCraterDestroyTiberium
DetachedReport=                    ; VocClass sound name; default none
```

`AnimCraterDestroyTiberium` and `Crater.DestroyTiberium` gate the crater
ore-clearing block in `AnimClass::Middle`: Phobos hooks `0x004250E1` (6 bytes,
replacing `mov ecx,[esp+0x1C]; push 6`) and skips to `0x004250EC`, bypassing
`CellClass::Reduce_Tiberium @ 0x00480A80`. When the effective value is false
the cell keeps its ore and the rest of the middle-frame work (crater smudge
placement and big-crater roll) runs unchanged. `Crater.DestroyTiberium` is a
`Nullable<bool>` that overrides the global value only for that animation. With
Phobos on, a false global flag or any per-animation override enters the
simulation configuration digest; default values and games with Phobos off add
no digest bytes.

`DetachedReport` reads as Phobos `ValueableIdx<VocClass>`: the name is matched
against the sound catalog case-insensitively. A registered name sets the cue;
`none` and `<none>` clear it unless the catalog registers that literal name;
missing, empty and unknown non-blank names keep the previous value (still unset
on the first read). Phobos hooks `AnimClass::Start` at `0x00424CF1` (6
bytes, replacing `mov al,[esi+0x198]`). Before the silent/`NoEffects` check and
before the attached `StartSound`/`Report` event, a set `DetachedReport` plays
through `VocClass::PlayAt @ 0x007509E0` at the animation's coordinates with a
null sound handle. That makes it an independent one-shot `VocAt` event: it
does not use or update the animation's `StartSound` handle, plays even when
effects are muted, and does not stop or restart with the attached report. The
attached `StartSound`/`Report` continues to use the existing handle flow
afterwards. Because it only affects audio, `DetachedReport` is excluded from
the simulation config digest.