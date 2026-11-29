---
layout: default
title: "Tiberian Sun-Trümmergeräusche"
lang: de
---

# Tiberian Sun-Trümmergeräusche <a id="tiberian-sun-debris-sounds"></a>

[English](../ts-anim-sounds.md) · [简体中文](../zh-CN/ts-anim-sounds.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Tiberian Sun ließ einen hüpfenden Trümmerbrocken ein Geräusch machen, als er auf dem Boden aufschlug. Yuri's Revenge ließ die beiden Schlüssel fallen: `gamemd.exe` trägt keinen der beiden Namen, obwohl `RULESMD.INI` sie immer noch in seinen `[VoxelAnims]` Kommentaren beschreibt. VERA liest und spielt sie wie Firestorm 2.0. Kein Einzelhandels-INI legt sie fest, daher klingen Standardspiele wie zuvor.

```ini
; ARTMD.INI: an animation with Bouncer=yes
[DBRIS1LG]
BounceSound=SomeSound   ; default none: plays at the chunk each time it bounces
ExpireSound=SomeSound   ; default none: plays where it comes down on dry ground

; RULESMD.INI: a [VoxelAnims] type
[TIRE]
BounceSound=SomeSound
ExpireSound=SomeSound
```

Jeder Wert benennt einen `[SoundList]`-Eintrag von `SOUNDMD.INI`. Bei einer Animation belässt ein Name, den diese Liste nicht enthält, den Schlüssel so, wie ihn eine frühere INI festgelegt hat, wie dies bei `StopSound=` der Fall ist. Bei einem `[VoxelAnims]`-Typ gewinnt die letzte INI, die den Schlüssel festlegt, da VERA das `StartSound=` dieses Typs liest, sodass eine Map, die einen fehlenden Sound benennt, eine der genannten Regeln zum Schweigen bringt; Firestorm hält den Klang der Regeln aufrecht.

- **BounceSound=** wird jedes Mal abgespielt, wenn das Stück abprallt, direkt nach seinem `BounceAnim=` und bevor der Abpraller beschädigt, was es trifft, unabhängig davon, ob der Typ ein `BounceAnim=` nennt oder nicht. Ein Voxelstück, das Wasser berührt, bleibt dort stehen, ohne abzuprallen, und gibt daher keinen Ton ab.
- **ExpireSound=** wird einmal abgespielt, wenn das Stück nach seinem `ExpireAnim=` und dem daraus resultierenden Schaden auf trockenen Boden oder auf ein Brückendeck fällt, unabhängig davon, ob der Typ ein `ExpireAnim=` nennt oder nicht. Ein Stück, das im Wasser landet, wirbelt herum und plätschert stattdessen und gibt keinen Ton von sich.

Nur springende Teile spielen sie ab: Eine Animation ohne `Bouncer=yes` liest nie ihre eigene.

Firestorm 2.0-Beweis: `AnimTypeClass::Read_INI` `0x00419181..0x00419216` (AnimType +180/+184), der Sprungschritt `0x00414CE8..0x00414D0C` und die Landung in `AnimClass::AI` `0x004150D3..0x004150F6`; `VoxelAnimTypeClass::Read_INI` `0x0065F6AA..0x0065F734` (+170/+174) und `VoxelAnimClass::AI` `0x0065EC59..0x0065EC86` und `0x0065E482..0x0065E4AF`. Code: `sim::anim_class::bounce` und `sim::world::voxel_anim_effects`.

Rest: Firestorm überspringt einen Sound, dessen Index `[SoundList]` im Byte `0xFF` (Index 255, 511, …) endet: Es vergleicht nur das Low-Byte mit -1 (`CMP BYTE PTR [..], 0xFF`). VERA spielt jeden aufgelisteten Sound ab.
