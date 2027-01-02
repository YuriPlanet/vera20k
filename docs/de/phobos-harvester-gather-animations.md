---
layout: default
title: "Optionale benutzerdefinierte Phobos-Sammelanimationen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale benutzerdefinierte Phobos-Sammelanimationen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktion läuft in jedem Build. Sie liest die drei
`OreGathering.*`-Schlüssel von Phobos `UnitTypeExt` auf einem
`VehicleTypes`-Eintrag, wenn Phobos im Spiel aktiv ist: durch `[General]
Phobos=yes` oder durch den Schlüssel selbst. Ein Original-Spiel oder
`[General] Phobos=no` zeichnet das wörtliche `OREGATH.SHP` mit seinen 15 Frames
pro Fläche, genau wie das Original.

In `rulesmd.ini`:

```ini
[HARV]                             ; VehicleType
OreGathering.Anims=                ; Animation list
OreGathering.FramesPerDir=15       ; integer list
OreGathering.Tiberiums=0           ; integer list, [Tiberiums] indices
```

`UnitTypeExt::LoadFromINI` liest die drei Vektoren in dieser Reihenfolge am Ende des UnitType-Rumpfs. Jedes `ValueableVector::Read` ersetzt seine gesamte Liste, wenn der Schlüssel vorhanden ist, und behält sie bei, wenn der Schlüssel fehlt, sodass eine spätere Regel-, Modus- oder Kartenebene eine Liste entweder vollständig austauscht oder sie in Ruhe lässt. `Anims=` löst jedes durch Kommas getrennte Token anhand des registrierten `AnimType`-Arrays auf und löscht ein Token, das dieses Array nicht enthält; `Tiberiums=` und `FramesPerDir=` scannen jedes Token als `Parser<int>`-Wert und löschen diejenigen, die nicht konvertiert werden.

`UnitClass_DrawIt_OreGath @ 0x73D223` ersetzt den Zeichenpunkt des Gather-Overlays innerhalb von `UnitClass::DrawIt @ 0x0073CEC0`. VERA20k zeigt das Overlay nur bei einem Sammler (`Harvester=yes`) mit gesetztem Ernteflag und ohne aktive Zeitverzerrung an. Sowohl `Is_Moving()` als auch `Is_Moving_Now()` müssen falsch sein. Der Sammler muss auf einer Ressource stehen, die er abbauen kann. Auf einer Hochbrücke oder auf leerem Boden bleibt das Overlay auch dann ausgeblendet, wenn das Ernteflag nach dem Anhalten noch gesetzt ist.

- `CellClass::GetContainedTiberiumIndex @ 0x00485010` liefert den Ressourcenindex der Zelle des Sammlers.
- `OreGathering.Tiberiums=` wird nach diesem Index durchsucht und eine leere Liste bedeutet Slot 0 für jede Ressource;
- Der Slot wählt das Animationsbild von `OreGathering.Anims=` und die Anzahl von `OreGathering.FramesPerDir=` aus. Der Standardwert ist `OREGATH.SHP` und 15, wenn die entsprechende Liste leer ist.
- Der Frame ist `frames * facingRow + (Foot+0x538 + CurrentFrame) % frames`, die gleiche Zeile und der vorzeichenbehaftete Rest des Originals werden bei `0x0073D1E2..0x0073D273` mit `frames` anstelle des Literals 15 berechnet.

Die Listen sind durch den Index parallel, und Phobos behält keine Längenbeziehung zwischen ihnen bei: ein `Tiberiums=`, der länger als `Anims=` ist, indiziert über den Animationsvektor hinaus, und ein `FramesPerDir=`, der kürzer als der Slot ist, nach dem er gefragt wird, indiziert über sich selbst hinaus. VERA behält das Standardbild und die Standard-15 Frames für jeden Slot bei, den seine Liste nicht enthält, und für eine Frame-Anzahl, die nicht positiv ist, bei der der native `%` fehlerhaft ist.

Der Sprite-Atlas lädt die registrierten AnimType-Identitäten aus den Regeln vor, nicht von Harvestern, die sich aktuell auf der Karte befinden. Der vorhandene Eigentümer des Animationsbilds löst die geladene Form jedes Typs auf, einschließlich `Image=`, Theaterdateinamen und beibehaltenen Ladeanforderungen. Der Hook wählt einen rohen SHP-Frame aus, sodass jeder physische Frame verfügbar bleibt, auch wenn das Bild 120 Frames überschreitet oder Schatten aufweist.

Die Sammelzeichnung verwendet `anim.pal` und den Sammelpunkt der Einheit ohne `XDrawOffset` / `YDrawOffset` des AnimType. Eine normale AnimClass-Zeichnung behält ihre eigene Platzierung und ihren eigenen Palettenkontext. Phobos kann `CustomPalette=` über die Palette von AnimTypeExt auswählen; dieser separate Mechanismus zur benutzerdefinierten Animationspalette ist hier nicht implementiert, sodass eine erstellte benutzerdefinierte Palette ein Rest bleibt.

## Kompatibilitätshinweise

Ein fehlender Parallel-List-Slot oder eine nicht positive Frame-Anzahl behält den oben beschriebenen Original-Fallback bei; ein erstelltes `CustomPalette=` behält stattdessen `anim.pal`. In diese Fälle gelangen nur benutzerdefinierte Daten.

Diese Funktion lädt keine Phobos-DLLs und stellt keine vollständige Mod-Kompatibilität her.
