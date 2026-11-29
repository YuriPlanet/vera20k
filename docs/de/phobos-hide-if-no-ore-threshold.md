---
layout: default
title: "Optionales Ausblenden der Phobos-Erz-Stage-Animation"
lang: de
---

# Optionales Ausblenden der Phobos-Erz-Stage-Animation <a id="optional-phobos-ore-stage-animation-hiding"></a>

[English](../phobos-hide-if-no-ore-threshold.md) · [简体中文](../zh-CN/phobos-hide-if-no-ore-threshold.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um die `HideIfNoOre.Threshold=` von Phobos `AnimTypeExt` auf einem `Animations`-Eintrag zu lesen. Standard-Builds behalten den ursprünglichen Test bei: Die Animation wird ausgeblendet, wenn ihre Zelle überhaupt keinen Ressourcenwert enthält.

In `artmd.ini`:

```ini
[TWNK1]                            ; AnimType
HideIfNoOre=true                   ; boolean, the stock gate
HideIfNoOre.Threshold=0            ; integer
```

`AnimTypeExt::LoadFromINI` liest den Schlüssel als `Valueable<int>` mit dem Konstruktor-Standardwert 0, sodass ein fehlender oder nicht analysierbarer Wert den Satz einer früheren Regelebene beibehält.

`AnimClass::AI @ 0x00423AC0` schreibt das versteckte Byte des Anims (`+0x19D`) bei jedem Besuch aus seinem gespeicherten `Location` (`+0x9C`) neu: Das Original setzt es, sobald `CellClass::Get_Tiberium_Value @ 0x00485020` Null ist, und Phobos' `AnimClass_AI_Early @ 0x423B95` ersetzt diese Gleichheit durch `value <= abs(HideIfNoOre.Threshold)`. Der absolute Wert wird bei der Verwendung und nicht beim Lesen ermittelt, daher verhalten sich `-60` und `60` gleich; das native `abs` von `INT_MIN` läuft über und VERA behält das gleiche Zweierkomplement-Ergebnis. Lediglich das Zeichnen wird unterdrückt – die KI-, Schadens- und Trailer-Arbeit der Animation wird genau wie unter dem Standardtor fortgesetzt.

Da `Get_Tiberium_Value` gleich `TiberiumClass::Value * (OverlayData + 1)` ist, handelt es sich bei dem Schwellenwert um einen Kreditwert und nicht um eine Dichte: Beim Einzelhandel mit `Riparius Value=25` verbirgt ein Schwellenwert von `60` die Animation über Dichte 0 und 1 (25 und 50) und sorgt dafür, dass sie ab Dichte 2 (75) aufwärts zieht. Das ist die Verwendung des Tags „Verstecken, bis das Erz weit genug entfernt ist“. Ein benutzerdefinierter Typ mit einem negativen `Value=` wird bei jeder Dichte ausgeblendet, da sein Zellenwert dann immer auf oder unter dem Schwellenwert liegt.

Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
