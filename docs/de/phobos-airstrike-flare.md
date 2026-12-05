---
layout: default
title: "Optionale Phobos-Luftangriffsrakete"
lang: de
---

# Optionale Phobos-Luftangriffsrakete

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Erweiterung ist in jedem Build enthalten, auch im Release-Build, und spielt in einem Spiel, dessen Regeln, Modus oder Karte einen ihrer Schlüssel enthalten. Sie färbt die Ziellinie eines Luftangriffs, seinen Punkt und den Farbton des Ziels pro TechnoType ein. Die Linie erhält auch den Tiefenfix von Phobos.

Phobos spielt, wenn `[General] Phobos=yes` gesetzt ist, die Option im Optionsbildschirm auf Ein steht oder einer dieser Schlüssel vorhanden ist und keine der beiden Antworten ihn abschaltet; `[General] Phobos=no` oder Option Aus hält die Erweiterung aus. Das Protokoll nennt wie bei den anderen Phobos-Teilen die entscheidende Eingabe ([Phobos](phobos.md), [Networking](Networking.md)). `[AudioVisual] LaserTargetColor` ist der Schlüssel des Originals und schaltet Phobos nicht allein ein.

```ini
[AudioVisual]                 ; rulesmd.ini
AirstrikeLineColor=255,0,0    ; R,G,B, Standard 255,0,0
AirstrikeLineZAdjust=0        ; Ganzzahl, Standard 0
ColorAddUse8BitRGB=no         ; Boolean, Standard no

[SOMETECHNO]                  ; a TechnoType
LaserTargetColor=             ; [ColorAdd]-Index, Standard aus [AudioVisual] LaserTargetColor
AirstrikeLineColor=           ; R,G,B, Standard aus [AudioVisual]
```

Eine Farbe benötigt drei durch Kommas getrennte Kanäle von 0 bis 255; jeder andere Text behält den vorherigen Wert. Die TechnoType-Schlüssel sind Phobos `Nullable`s: Ein leerer Wert, `<default>` oder `none` belässt sie bei `[AudioVisual]`. `ColorAddUse8BitRGB=yes` liest die `[ColorAdd]`-Kanäle als 8-Bit-RGB; der Standard `no` behält die RGB565-Größenwerte von Retail.

## Techno-Farbwort

### Gebäude und Slot-Animationen

Phobos `BuildingClass_Draw_TintColor` (`0x0043D386`, Fortsetzung bei `0x0043D4EB`) und `BuildingClass_Draw2_TintColor` (`0x0043DC1C`, Fortsetzung bei `0x0043DD8E`) rufen `TechnoExt::GetTintColor(pThis, true, true, false)` auf und ODERn danach `TechnoExt::GetCustomTintColor` ein. `GetTintColor` ODERt bei `ForceShielded` `TintColorForceShield`, sonst `TintColorIronCurtain`; danach folgt `TintColorAirstrike` des Angriffseigentümers. Ein Gebäude übernimmt das Berserk-Wort nicht. `AnimClass_Draw_TintColor` (`0x00423420`, Fortsetzung bei `0x004235D3`) wendet dasselbe Wort auf die Slot-Animation eines Gebäudes an, ebenfalls ohne Berserk-Teil. Ohne Phobos bleibt das Retail-Wort: `ForceShieldColor` bei aktivem Machtschild, ohne Teil für den Eisernen Vorhang.

### Infanterie und SHP-Technos

`InfantryClass_Draw_TintColor` (`0x518FC8`, Fortsetzung bei `0x519082`) und `TechnoClass_DrawObject_TintColor` (`0x706389`) rufen dasselbe `GetTintColor` auf. Infanterie und SHP-Einheiten übernehmen das Berserk-Wort (`GetTintColor(..., true)`); SHP-Flugzeuge nicht (`GetTintColor(..., false)`). Der SHP-Hook wendet außerdem `GetCustomTintValues` an; sein Custom-Wort wird nach dem Klassenwort ODERt. Ohne Phobos behält Infanterie das native `BerserkColor`-Wort; SHP-Einheiten und -Flugzeuge erhalten kein Klassenwort.

### Voxel-Technos

`UnitClass_DrawAsVoxel_Tint` (`0x73BF95`, Fortsetzung bei `0x73C141`) gibt Voxel-Einheiten dasselbe Wort mit Berserk. `TechnoClass_DrawVoxel_TintColor` (`0x706786`, Fortsetzung bei `0x7067E4`) gibt Voxel-Flugzeugen das Curtain- und Airstrike-Wort ohne Berserk; Einheiten kehren zum früheren Hook zurück. Ohne Phobos behalten Voxel-Einheiten das native `IronCurtainColor`- und `BerserkColor`-Wort; Voxel-Flugzeuge erhalten kein Klassenwort. Das Custom-Farbwort gilt in allen vier Fällen.

`RulesExt::InitializeAfterAllLoaded` zwischenspeichert alle drei `TintColor*`-Wörter über `GeneralUtils::GetColorFromColorAdd`. Bei `[AudioVisual] ColorAddUse8BitRGB=yes` verwendet diese Funktion `Drawing::RGB_To_Int`; auf der RGB565-Oberfläche von Retail sind die `[ColorAdd]`-Kanäle 0–255 und das Wort ist `R>>3<<11 | G>>2<<5 | B>>3`. Der Standard `no` behält die RGB565-Größenwerte (`R<<11 | G<<5 | B`).

## Testkarte

Die eingecheckte Regressionskarte ist `tests/maps/airstrike.map`; Aufbau, Fehlerhistorie und Startbefehl stehen in `tests/maps/airstrike.md`. Schnellstart:

```powershell
python -m tools.run_test_map airstrike --interactive
```

`python -m tools.run_test_map list` listet sie neben den anderen Testkarten auf. Die Karte behält den kurzen Szenariennamen `airstrike`; `phobos-airstrike-flare` ist die URL dieser Seite, kein Testkarten-Handle.

## Native Websites

- `TechnoClass::DrawAirstrikeFlare @ 0x00705860` hat seinen roten bis orangen Farbton von einem Haupt-`RandomRanged(190,270)` bei `0x00705905`. Phobos `TechnoClass_DrawAirstrikeFlare_LineColor` (`0x007058F6`) geht nach dieser Auslosung bei `0x00705976` weiter. Stattdessen wird `RandomRanged(745,1000)` aus demselben Stream gezogen, das `AirstrikeLineColor` des Zeichnungs-Technotyps für die Linien skaliert und die unskalierte Farbe für den Punkt beibehalten. Außerdem erhält die gesamte Linie die kleinere ihrer beiden Endtiefen plus `AirstrikeLineZAdjust`, sodass eine Linie zu einem niedrigeren Ziel nicht mehr abgeschnitten wird.
- Der Retail zeichnet nur dann den Punkt, wenn das Zielende das höhere ist (`0x0070597E`). Phobos `TechnoClass_DrawAirstrikeFlare_DotColor` (`0x0070597A`) zeichnet es immer.
- Ein Gebäude, auf das ein Luftangriff abzielt, ODER fügt den Typ `TintColorAirstrike` des Angriffseigentümers in sein Farbwort (`BuildingClass_Draw_TintColor`, `0x0043D386`) ein. Phobos wandelt das aufgelöste `LaserTargetColor` in `GeneralUtils::GetColorFromColorAdd` um, wodurch nur der RGB565-Fall des Fall-Through-Schalters von Retail erhalten bleibt: `31,0,0` ergibt `0xF800`, nicht `0xFC00` von Retail. Bei `ColorAddUse8BitRGB=yes` verwendet `GeneralUtils::GetColorFromColorAdd` stattdessen die RGB565-Verschiebungen von `Drawing::RGB_To_Int`.

Quelle: `src/Ext/Techno/Hooks.Airstrike.cpp`, `src/Ext/Techno/Hooks.Tint.cpp`, `src/Ext/TechnoType/Body.cpp`, `src/Ext/Rules/Body.cpp` und `src/Utilities/GeneralUtils.cpp`, von Starkku.

## Wo VERA20K es besitzt

- `rules/object_type.rs` und `rules/ruleset.rs`: die Schlüssel.
- `rules/ruleset/general.rs`: der Phobos-Leser für `ColorAddUse8BitRGB` und die `[AudioVisual]`-Farbindizes.
- `sim/airstrike.rs`: `Simulation::airstrike_line_color` und `Simulation::airstrike_laser_target_color`, die vom Typ auf `[AudioVisual]` zurückfallen.
- `app/presentation/airstrike_lines.rs`: die Linie und der Punkt.
- `app/presentation/lighting.rs`: das vollständige Gebäude-Farbwort und jedes Nicht-Gebäude-Techno-Wort: Infanterie, SHP-Einheiten/-Flugzeuge und Voxel-Einheiten/-Flugzeuge, mit Berserk-Teil nur dort, wo der Hook ihn zulässt.
- `rules/color_add.rs`: `ColorAddTable::phobos_word`, einschließlich der 8-Bit-RGB-Umwandlung.

Die Wörter für Gebäude, Infanterie, SHP und Voxel, ihre Auswahl zwischen Eisernem Vorhang und Machtschild sowie `ColorAddUse8BitRGB` sind umgesetzt; diese Seite führt dafür keinen Rest mehr.
