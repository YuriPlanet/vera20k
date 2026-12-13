---
layout: default
title: "ZShapePointMove während des Gebäudeaufbaus"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# ZShapePointMove während des Gebäudeaufbaus

Ein Gebäude verwirft normalerweise `ZShapePointMove=`, solange es seinen
Bau-(Platzierungs-) oder Verkaufsaufbau zeigt. `ZShapePointMove.OnBuildup`
behält den Versatz für beide bei, sodass Grafik, die die Z-Shape-Korrektur
braucht, auch beim Wachsen und Verkaufen ihre Tiefenposition behält.

```ini
[BuildingType]                         ; artmd.ini
ZShapePointMove.OnBuildup=             ; Boolean, Standard false
```

Der Schlüssel wird in jedem Build aus dem ART-Abschnitt des Gebäudes gelesen.
Bei true gilt der gewöhnliche `ZShapePointMove=` des Typs während Bau und
Verkauf; bei false, fehlendem oder ungültigem Wert überspringen die
ursprünglichen Missionen ihn weiterhin. Ein ART-Schlüssel entscheidet nicht
über den Phobos-Schalter; eine Mod, die nur diesen Schlüssel setzt, fordert
Phobos zusätzlich mit `[General] Phobos=yes` (oder einem anderen
Phobos-Regelschlüssel) an. Der Schlüssel fügt keinen eigenen Versatz hinzu.

## Native Stellen

- `BuildingClass::DrawIt` liest die Mission bei `0x0043D6DB`. `0x0043D6E5`
  vergleicht Construction (`0x12`) und `0x0043D6EA` vergleicht Selling
  (`0x13`); beide springen zu Skip bei `0x0043D712`. Jede andere Mission
  erreicht Apply bei `0x0043D6EF`, das `BuildingType+0x1530` (das
  `ZShapePointMove`-X/Y-Paar) zum BUILDNGZ-Ursprung addiert.
- Phobos' `BuildingClass_Draw_ZShapePointMove` hakt fünf Bytes bei
  `0x0043D6E5` ein (`src/Ext/Building/Hooks.cpp:364-379`). Er fragt
  `ZShapePointMove_OnBuildup`: true setzt bei Apply `0x0043D6EF` fort, false
  bei Skip `0x0043D712`. `Body.cpp:375` liest
  `"ZShapePointMove.OnBuildup"`, `Body.h:64` setzt den Standard auf false.
- VERA liest den Schlüssel in `ArtEntry::z_shape_point_move_on_buildup`
  (`src/rules/art_data.rs`). `building_zshape_point_move`
  (`src/app/presentation/instances/shp.rs`) behält den ART-Versatz, wenn
  `RuleSet::phobos()` an ist, der Typ den Schlüssel trägt und das Gebäude in
  Construction oder Selling ist. Originales Spiel, oder Phobos ohne diesen
  Schlüssel, liefert für beide Missionen weiterhin null.

Der Schlüssel ändert nur das Zeichnen. Wie `ZShapePointMove` selbst steht er
nicht im `config_hash` und nicht im Mehrspieler-Regeltext.
