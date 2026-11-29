---
layout: default
title: "Optionale benutzerdefinierte Phobos-Sammelanimationen"
lang: de
---

# Optionale benutzerdefinierte Phobos-Sammelanimationen <a id="optional-phobos-custom-gather-animations"></a>

[English](../phobos-harvester-gather-animations.md) · [简体中文](../zh-CN/phobos-harvester-gather-animations.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um die drei `OreGathering.*`-Schlüssel von Phobos `UnitTypeExt` auf einem `VehicleTypes`-Eintrag zu lesen. Standard-Builds zeichnen das wörtliche `OREGATH.SHP` mit seinen 15 Frames pro Fläche, genau wie das Original.

In `rulesmd.ini`:

```ini
[HARV]                             ; VehicleType
OreGathering.Anims=                ; Animation list
OreGathering.FramesPerDir=15       ; integer list
OreGathering.Tiberiums=0           ; integer list, [Tiberiums] indices
```

`UnitTypeExt::LoadFromINI` liest die drei Vektoren in dieser Befehl am Ende des UnitType-Körpers. Jedes `ValueableVector::Read` ersetzt seine gesamte Liste, wenn der Schlüssel vorhanden ist, und behält sie bei, wenn der Schlüssel fehlt, sodass eine spätere Regel-, Modus- oder Kartenebene eine Liste entweder vollständig austauscht oder sie in Ruhe lässt. `Anims=` löst jedes durch Kommas getrennte Token anhand des registrierten `AnimType`-Arrays auf und löscht ein Token, das dieses Array nicht enthält; `Tiberiums=` und `FramesPerDir=` scannen jedes Token als `Parser<int>`-Wert und löschen diejenigen, die nicht konvertiert werden.

`UnitClass_DrawIt_OreGath @ 0x73D223` ersetzt den Zeichenpunkt des Gather-Overlays innerhalb von `UnitClass::DrawIt @ 0x0073CEC0`. Das Overlay erscheint unter den gleichen Toren wie das Standardmodell – ein `Harvester=`-Typ, der Ernteriegel ist angehoben, sein Bewegungsapparat bewegt sich jetzt nicht und es gibt keine zeitliche Verzerrung im Flug. Dann:

- die eigene Zelle des Harvesters antwortet `CellClass::GetContainedTiberiumIndex @ 0x00485010`; Eine Zelle, die über keine Ressource verfügt, übernimmt die Aktienziehung.
- `OreGathering.Tiberiums=` wird nach diesem Index durchsucht und eine leere Liste bedeutet Slot 0 für jede Ressource;
- Der Slot wählt das Animationsbild von `OreGathering.Anims=` und die Anzahl von `OreGathering.FramesPerDir=` aus. Der Standardwert ist `OREGATH.SHP` und 15, wenn die entsprechende Liste leer ist.
- Der Rahmen ist `frames * facingRow + (Foot+0x538 + CurrentFrame) % frames`, die gleiche Zeile und der vorzeichenbehaftete Rest des Originals werden bei `0x0073D1E2..0x0073D273` mit `frames` anstelle des Literals 15 berechnet.

Die Listen sind durch den Index parallel, und Phobos behält keine Längenbeziehung zwischen ihnen bei: ein `Tiberiums=`, der länger als `Anims=` ist, indiziert über den Animationsvektor hinaus, und ein `FramesPerDir=`, der kürzer als der Slot ist, nach dem er gefragt wird, indiziert über sich selbst hinaus. VERA behält das Standardbild und die Standard-15 Frames für jeden Slot bei, den seine Liste nicht enthält, und für eine Frame-Anzahl, die nicht positiv ist, bei der der native `%` fehlerhaft ist.

Der Sprite-Atlas lädt die registrierten AnimType-Identitäten aus den Regeln vor, nicht von Harvestern, die sich aktuell auf der Karte befinden. Der vorhandene Eigentümer des Animationsbilds löst die geladene Form jedes Typs auf, einschließlich `Image=`, Theaterdateinamen und beibehaltenen Ladeanforderungen. Der Hook wählt einen rohen SHP-Frame aus, sodass jeder physische Frame verfügbar bleibt, auch wenn das Bild 120 Frames überschreitet oder Schatten aufweist.

Die Sammelzeichnung verwendet `anim.pal` und den Sammelpunkt der Einheit ohne `XDrawOffset` / `YDrawOffset` des AnimType. Eine normale AnimClass-Zeichnung behält ihre eigene Platzierung und ihren eigenen Palettenkontext. Phobos kann `CustomPalette=` über die Palette von AnimTypeExt auswählen; Dieser separate Mechanismus zur benutzerdefinierten Animationspalette ist hier nicht implementiert, sodass eine erstellte benutzerdefinierte Palette ein Rest bleibt.

RESIDUALS (Trigger, Effekt, Frequenz): Ein fehlender Parallel-List-Slot oder eine nicht positive Frame-Anzahl behält den oben beschriebenen Stock-Fallback bei; Ein erstelltes `CustomPalette=` behält stattdessen `anim.pal`. In diese Fälle gelangen nur benutzerdefinierte Daten.

Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
