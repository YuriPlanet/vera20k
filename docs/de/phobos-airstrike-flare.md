---
layout: default
title: "Optionale Phobos-Luftangriffsrakete"
lang: de
---

# Optionale Phobos-Luftangriffsrakete <a id="optional-phobos-airstrike-flare"></a>

[English](../phobos-airstrike-flare.md) · [简体中文](../zh-CN/phobos-airstrike-flare.md) · **Deutsch**

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*


Erstellen Sie mit `--features phobos`, um die Ziellinie, den Punkt und den Farbton des Ziels pro TechnoType einzufärben. Die Linie erhält auch den Tiefenfix von Phobos.

```ini
[AudioVisual]                 ; rulesmd.ini
AirstrikeLineColor=255,0,0    ; R,G,B, default 255,0,0
AirstrikeLineZAdjust=0        ; integer, default 0

[SOMETECHNO]                  ; a TechnoType
LaserTargetColor=             ; [ColorAdd] index, defaults to [AudioVisual] LaserTargetColor
AirstrikeLineColor=           ; R,G,B, defaults to [AudioVisual]
```

Eine Farbe benötigt drei durch Kommas getrennte Kanäle von 0 bis 255; jeder andere Text behält den vorherigen Wert. Die TechnoType-Schlüssel sind Phobos `Nullable`s: Ein leerer Wert, `<default>` oder `none` belässt sie bei `[AudioVisual]`.

## Native Websites <a id="native-sites"></a>

- `TechnoClass::DrawAirstrikeFlare @ 0x00705860` erhält seinen roten bis orangen Farbton von einem Hauptfarbton `RandomRanged(190,270)` bei `0x00705905`. Phobos `TechnoClass_DrawAirstrikeFlare_LineColor` (`0x007058F6`) geht nach dieser Auslosung bei `0x00705976` weiter. Es zieht stattdessen `RandomRanged(745,1000)` aus demselben Stream, skaliert die `AirstrikeLineColor` des Zeichnungs-Technotyps entsprechend für die Linien und behält die unskalierte Farbe für den Punkt bei. Außerdem erhält die gesamte Linie die kleinere ihrer beiden Endtiefen plus `AirstrikeLineZAdjust`, sodass eine Linie zu einem niedrigeren Ziel nicht mehr abgeschnitten wird.
- Der Einzelhandel zeichnet nur dann den Punkt, wenn das Zielende das höhere ist (`0x0070597E`). Phobos `TechnoClass_DrawAirstrikeFlare_DotColor` (`0x0070597A`) zeichnet es immer.
- Ein Gebäude, auf das ein Luftangriff abzielt, ODER fügt das `TintColorAirstrike` des Typs des Angriffseigentümers in sein Farbwort (`BuildingClass_Draw_TintColor`, `0x0043D386`) ein. Phobos wandelt das aufgelöste `LaserTargetColor` in `GeneralUtils::GetColorFromColorAdd` um, wodurch nur der RGB565-Fall des Fall-Through-Schalters von Retail erhalten bleibt: `31,0,0` ergibt `0xF800`, nicht `0xFC00` von Retail.

Quelle: `src/Ext/Techno/Hooks.Airstrike.cpp`, `src/Ext/TechnoType/Body.cpp`, `src/Ext/Rules/Body.cpp` und `src/Utilities/GeneralUtils.cpp`, von Starkku.

## Wo VERA20K es besitzt <a id="where-vera20k-owns-it"></a>

- `rules/object_type.rs` und `rules/ruleset.rs`: die Schlüssel.
- `sim/airstrike.rs`: `Simulation::airstrike_line_color` und `Simulation::airstrike_laser_target_color`, die vom Typ auf `[AudioVisual]` zurückfallen.
- `app/presentation/airstrike_lines.rs`: die Linie und der Punkt.
- `app/presentation/lighting.rs`: das Farbwort des Ziels, bis `ColorAddTable::phobos_word` (`rules/color_add.rs`).

## Reste <a id="residuals"></a>

- Die Gebäudetönungshaken von Phobos (`src/Ext/Techno/Hooks.Tint.cpp`, von `0x0043D386`) bauen die gesamte Farbwelt neu auf, einschließlich der Teile „Eiserner Vorhang“ und „Machtschild“. VERA20K hält das Wort des Einzelhandels für diese und überträgt nur den Luftangriffsteil.
- `[AudioVisual] ColorAddUse8BitRGB=` (Standardeinstellung nein), wodurch `GetColorFromColorAdd` 8-Bit-RGB liest, wird nicht gelesen.
