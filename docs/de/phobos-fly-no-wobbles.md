---
layout: default
title: "Optionale Phobos FlyNoWobbles"
lang: de
---

# Optionale Phobos FlyNoWobbles

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Portierung entscheidet, ob Technos auf `Locomotor=Fly` wackeln, statt der Retail-Regel, die nur `IsDropship` liest. Sie steckt in jedem Build und schaltet sich über die Schlüssel unten ein; `[General] Phobos=` und die Einstellung des Spielers bleiben die Hauptschalter, ein Spiel ohne die Schlüssel behält also den Retail-Leseweg.

```ini
[AudioVisual]
FlyNoWobbles=          ; boolean, unset keeps the retail rule

[SOMETECHNO]           ; TechnoType, aircraft only
FlyNoWobbles=          ; boolean, defaults to [AudioVisual] FlyNoWobbles
```

Im Original ist das Wackeln auf `TechnoType+C95` (`IsDropship`) bei `0x4CF8B1` (`mov cl, byte ptr [eax+0xC95]`, sechs Bytes) innerhalb von `FlyLocomotionClass::Draw_Point` begrenzt, sodass ein Mod das Wackeln nur stoppen könnte, indem er auch jedes andere `IsDropship`-Verhalten übernimmt; `0x4CF8B7` prüft das Byte, `0x4CF8B9` springt zum Ausgang bei `0x4CF914`. Der TechnoType-Schlüssel gewinnt, dann der globale Schlüssel, dann diese Retail-Regel: Beide nicht gesetzt zu lassen bedeutet immer noch „Wackeln, es sei denn, der Typ ist ein Landungsschiff“, und wenn beide gesetzt sind, erhält ein Landungsschiff das Wackeln zurück.

Quelle: `FlyLocomotionClass_Draw_Point_NoWobbles` bei `0x4CF8B1` (`src/Ext/Techno/Hooks.cpp`, Hakenlänge 6, Rücksprung `0x4CF8B7`), das Feld `AircraftTypeExt` in `src/Ext/AircraftType/Body.cpp` und das `RulesExt` aus `[AudioVisual]` in `src/Ext/Rules/Body.cpp`. Phobos besitzt den Schlüssel nur für Flugzeugtypen, daher wird ein wiederholter Schlüssel für einen Bodentyp auch hier ignoriert.

## Wo VERA20K es besitzt

- `rules/phobos_fly_wobble.rs` – die Auflösungsleiter, die der Hook ausführt.
- `rules/object_type.rs` – der Wert pro Typ, gelesen für `AircraftTypes`.
- `rules/ruleset.rs` – der `[AudioVisual]`-Wert.
- `rules/ruleset/country_side.rs` – `fly_no_wobbles_for`; solange der Phobos-Schalter aus ist, bleibt es beim Retail-Lesen von `IsDropship`.
- `render/locomotor_visual.rs` – `fly_draw_point_y`, dessen erstes Tor dieser Zweig ist.
- `app/presentation/instances/units.rs` – löst den Wert auf, bei dem der Flugzeugkörperpunkt das `Draw_Point` Delta hinzufügt.

## Kompatibilitätshinweise

- Die Wobble-Arithmetik bleibt die Retail-`Draw_Point`-Eins; nur das Gate darauf ist konfigurierbar.
- Die Schlüssel ändern nur die Darstellung und fügen deshalb keinen eigenen Eintrag zum Konfigurations-Hash hinzu. Ein Online-Match einigt sich trotzdem auf die ganze Regeldatei, sodass Spieler mit verschiedenen Werten nicht zusammen spielen. Wie jeder Phobos-Schlüssel schaltet schon einer allein Phobos für sein Spiel ein.
