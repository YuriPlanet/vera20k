---
layout: default
title: "Optionale Phobos FlyNoWobbles"
lang: de
---

# Optionale Phobos FlyNoWobbles <a id="optional-phobos-flynowobbles"></a>

[English](../phobos-fly-no-wobbles.md) · [简体中文](../zh-CN/phobos-fly-no-wobbles.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Bauen Sie mit `--features phobos`, um zu entscheiden, ob Technos auf `Locomotor=Fly` wackeln, unabhängig von `IsDropship`.

```ini
[AudioVisual]
FlyNoWobbles=          ; boolean, unset keeps the retail rule

[SOMETECHNO]           ; TechnoType, aircraft only
FlyNoWobbles=          ; boolean, defaults to [AudioVisual] FlyNoWobbles
```

In Vanilla ist das Wackeln auf `TechnoType+C95` (`IsDropship`) bei `0x4CF8B1` innerhalb von `FlyLocomotionClass::Draw_Point` begrenzt, sodass ein Mod das Wackeln nur stoppen könnte, indem er auch jedes andere `IsDropship`-Verhalten übernimmt. Der TechnoType-Schlüssel gewinnt, dann der globale Schlüssel, dann diese Einzelhandelsregel: Beide nicht gesetzt zu lassen bedeutet immer noch „Wackeln, es sei denn, der Typ ist ein Landungsschiff“, und wenn beide gesetzt sind, erhält ein Landungsschiff das Wackeln zurück.

Quelle: `FlyLocomotionClass_Draw_Point_NoWobbles` bei `0x4CF8B1` (`src/Ext/Techno/Hooks.cpp`), das Feld `AircraftTypeExt` in `src/Ext/AircraftType/Body.cpp` und das `RulesExt` aus `[AudioVisual]` in `src/Ext/Rules/Body.cpp`. Phobos besitzt den Schlüssel nur für Flugzeugtypen, daher wird ein wiederholter Schlüssel für einen Bodentyp auch hier ignoriert.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/phobos_fly_wobble.rs` – die Auflösungsleiter, die der Hook ausführt.
- `rules/object_type.rs` – der Wert pro Typ, gelesen für `AircraftTypes`.
- `rules/ruleset.rs` – der `[AudioVisual]`-Wert und `fly_no_wobbles_for`.
- `render/locomotor_visual.rs` – `fly_draw_point_y`, dessen erstes Tor dieser Zweig ist.
- `app/presentation/instances/units.rs` – löst den Wert auf, bei dem der Flugzeugkörperpunkt das `Draw_Point` Delta hinzufügt.

## Reste <a id="residuals"></a>

- Die Wobble-Arithmetik bleibt die Einzelhandels-`Draw_Point`-Eins; Nur das Gate darauf ist konfigurierbar.
