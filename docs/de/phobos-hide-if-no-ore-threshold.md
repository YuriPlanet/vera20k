---
layout: default
title: "Optionales Ausblenden der Phobos-Erz-Stage-Animation"
lang: de
---

# Optionales Ausblenden der Phobos-Erz-Stage-Animation

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion ist in jedem Build enthalten. Ein Spiel mit aktivem Phobos – die Phobos-Einstellung On, ein Phobos-Schlüssel in seinen Regeln oder seiner Karte oder `[General] Phobos=yes` – vergleicht den Ressourcenwert der Zelle der Animation mit Phobos `AnimTypeExt`s `HideIfNoOre.Threshold=`; ist Phobos aus, gilt der ursprüngliche Test und die Animation wird nur verborgen, wenn ihre Zelle überhaupt keinen Ressourcenwert enthält.

In `artmd.ini`:

```ini
[TWNK1]                            ; AnimType
HideIfNoOre=true                   ; boolean, the stock gate
HideIfNoOre.Threshold=0            ; integer
```

`AnimTypeExt::LoadFromINI` liest den Schlüssel als `Valueable<int>` mit dem Konstruktor-Standardwert 0, sodass ein fehlender oder nicht analysierbarer Wert 0 behält. Jeder Build liest ihn; der Schalter entscheidet nur, ob der Vergleich ihn verwendet. ART-Lesevorgänge schalten den Schalter nicht ein, daher fordert ein Mod, dessen einziger Phobos-Schlüssel dieser ist, Phobos mit `[General] Phobos=yes` an.

`AnimClass::AI @ 0x00423AC0` schreibt das versteckte Byte des Anims (`+0x19D`) bei jedem Besuch von seinem gespeicherten `Location` (`+0x9C`) neu: Das Original setzt es, sobald `CellClass::Get_Tiberium_Value @ 0x00485020` Null ist, und Phobos' `AnimClass_AI_Early @ 0x423B95` ersetzt diese Gleichheit durch `value <= abs(HideIfNoOre.Threshold)`. VERA führt diesen Vergleich nur bei aktivem Schalter aus; sonst entscheidet die ursprüngliche Gleichheit. Der absolute Wert wird bei der Verwendung und nicht beim Lesen ermittelt, daher verhalten sich `-60` und `60` gleich; das native `abs` von `INT_MIN` läuft über und VERA behält das gleiche Zweierkomplement-Ergebnis. Lediglich das Zeichnen wird unterdrückt – die KI-, Schadens- und Trailer-Arbeit der Animation wird genau wie unter dem Standardtor fortgesetzt.

Da `Get_Tiberium_Value` gleich `TiberiumClass::Value * (OverlayData + 1)` ist, handelt es sich bei dem Schwellenwert um einen Kreditwert und nicht um eine Dichte: Beim Retail `Riparius Value=25` verbirgt ein Schwellenwert von `60` die Animation über Dichte 0 und 1 (25 und 50) und sorgt dafür, dass sie ab Dichte 2 (75) aufwärts zieht. Das ist die Verwendung des Tags „Verstecken, bis das Erz weit genug entfernt ist“. Ein benutzerdefinierter Typ mit einem negativen `Value=` wird bei jeder Dichte ausgeblendet, da sein Zellenwert dann immer auf oder unter dem Schwellenwert liegt.

## Kompatibilitätshinweise

Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
