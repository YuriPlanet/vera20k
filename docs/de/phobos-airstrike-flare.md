---
layout: default
title: "Optionale Phobos-Luftangriffsrakete"
lang: de
---

# Optionale Phobos-Luftangriffsrakete

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

> **Unterstützungsstatus: implementiert, optional.** „Optional“ bedeutet, dass die Funktion zur Laufzeit über den Phobos-Schalter abgeschaltet werden kann; es bedeutet nicht, dass sie nicht portiert wurde.

Diese Phobos-Erweiterung ist in jedem Build enthalten, auch im Release-Build, und spielt in einem Spiel, dessen Regeln, Modus oder Karte einen ihrer Schlüssel enthalten. Sie färbt die Ziellinie eines Luftangriffs, seinen Punkt und den Farbton des Ziels pro TechnoType ein. Die Linie erhält auch den Tiefenfix von Phobos.

Phobos spielt, wenn `[General] Phobos=yes` gesetzt ist, die Option im Optionsbildschirm auf Ein steht oder einer dieser Schlüssel vorhanden ist und keine der beiden Antworten ihn abschaltet; `[General] Phobos=no` oder Option Aus hält die Erweiterung aus. Das Protokoll nennt wie bei den anderen Phobos-Teilen die entscheidende Eingabe ([Phobos](phobos.md), [Networking](Networking.md)). `[AudioVisual] LaserTargetColor` ist der Schlüssel des Originals und schaltet Phobos nicht allein ein.

```ini
[AudioVisual]                 ; rulesmd.ini
AirstrikeLineColor=255,0,0    ; R,G,B, Standard 255,0,0
AirstrikeLineZAdjust=0        ; Ganzzahl, Standard 0
ColorAddUse8BitRGB=no         ; Boolean, Standard no
AircraftLevelLightMultiplier=1.0 ; Fließkommazahl, Standard 1.0; gewöhnliches Flugzeug-Stufenlicht
JumpjetLevelLightMultiplier=0.0 ; Fließkommazahl, Standard 0.0; gewöhnliches und Entfaltungs-Jumpjet-Licht

[SOMETECHNO]                  ; a TechnoType
LaserTargetColor=             ; [ColorAdd]-Index, Standard aus [AudioVisual] LaserTargetColor
AirstrikeLineColor=           ; R,G,B, Standard aus [AudioVisual]
```

Eine Farbe benötigt drei durch Kommas getrennte Kanäle von 0 bis 255; jeder andere Text behält den vorherigen Wert. Die TechnoType-Schlüssel sind Phobos `Nullable`s: Ein leerer Wert, `<default>` oder `none` belässt sie bei `[AudioVisual]`. `ColorAddUse8BitRGB=yes` liest die `[ColorAdd]`-Kanäle als 8-Bit-RGB; der Standard `no` behält die RGB565-Größenwerte von Retail.

## Techno-Farbwort

### Gebäude, Slot-Animationen und Einheiten-Entfaltung

Phobos `BuildingClass_Draw_TintColor` (`0x0043D386`, Fortsetzung bei `0x0043D4EB`) und `BuildingClass_Draw2_TintColor` (`0x0043DC1C`, Fortsetzung bei `0x0043DD8E`) rufen `TechnoExt::GetTintColor(pThis, true, true, false)` auf und ODERn danach `TechnoExt::GetCustomTintColor` ein. `GetTintColor` ODERt bei `ForceShielded` `TintColorForceShield`, sonst `TintColorIronCurtain`; danach folgt `TintColorAirstrike` des Angriffseigentümers. Ein Gebäude übernimmt das Berserk-Wort nicht. `AnimClass_Draw_TintColor` (`0x00423420`, Fortsetzung bei `0x004235D3`) prüft zuerst, ob `OwnerObject` eine Einheit ist, deren `DeployAnim` diese Animation ist. Dieser Einheiten-Zweig übernimmt `GetTintColor(unit, true, true, true)` einschließlich Berserk und ersetzt bei `UseNormalLight=no` die Intensität durch `GetDeployingAnimIntensity`. Andernfalls wendet er dasselbe Wort auf die Slot-Animation eines Gebäudes an, ebenfalls ohne Berserk-Teil. Ohne Phobos bleibt das Retail-Wort: `ForceShieldColor` bei aktivem Machtschild, ohne Teil für den Eisernen Vorhang.

### Entfaltungslicht der Einheiten

`GetDeployingAnimIntensity` (`src/Ext/Techno/Hooks.Tint.cpp` 47-65) unterscheidet zuerst nach `pThis->Locomotor`:

- `JumpjetLocomotionClass` verwendet `GetJumpjetIntensity`. Die Stufe ist `ScenarioClass::NormalLighting.Level` und wird nacheinander durch die Profile von Lightning Storm, PsyDom und Nuke-Flash ersetzt. `GetLevelIntensity` rechnet `GetHeight() / Unsorted::LevelHeight` (`Unsorted::LevelHeight=104` Leptons) in Höhenstufen um; wenn `IsOnBridge` gilt, werden vier Stufen von der Höhe abgezogen und `4 * level` zur Zellintensität addiert. Der Zellterm ist `GetMapCoords()->Intensity_Normal`. `[AudioVisual] JumpjetLevelLightMultiplier=` ist ein `Valueable<double>` mit Standard `0.0`, das auch Prozentwerte annimmt; es skaliert nur `level * currentLevel`.
- Jeder andere Locomotor verwendet nur `GetCell()->Intensity_Normal`, ohne Höhenstufenterm.

`IsOnBridge` prüft Zellflags, nicht das `OnBridge`-Flag des Objekts: das eigene `BridgeHead` (`0x100`) oder `BridgeDir` (`0x800`) oder das `BridgeHead` des Nordnachbarn lässt die Brücke gelten; bei eigenem `BridgeHead` muss zusätzlich der Westnachbar `BridgeHead` haben. Danach folgen die nativen Flash-, Curtain-, Airstrike- und Custom-Intensitätsstufen.

### Gewöhnliches Flugzeug- und Jumpjet-Stufenlicht

Drei weitere Phobos-Hooks ersetzen denselben Stufenterm auch im gewöhnlichen Zeichnen, nicht nur in der Entfaltungsanimation einer Einheit:

- `AircraftClass_DrawIt_LevelIntensity` (`0x4148F4`, Fortsetzung bei `0x414925`) gilt für jedes Flugzeug. Die Stufe beginnt als `NormalLighting.Level` oder `Ion` bei aktivem Lightning Storm; ein aktives PsyDom ersetzt sie durch `Dominator`, andernfalls ersetzt ein einblendender Nuke-Flash sie durch `Nuke`. `GetLevelIntensity` nutzt `GetHeight() / 104 * level * [AudioVisual] AircraftLevelLightMultiplier` (Standard `1.0`) ohne Brückenbonus. Danach setzt das native Zeichnen fort und addiert weiterhin `ExtraAircraftLight`.
- `InfantryClass_DrawIt_LevelIntensity` (`0x51933B`, Fortsetzung bei `0x51944D`) gilt nur für Jumpjet-Infanterie. Es nutzt `GetLevelIntensity` mit `JumpjetLevelLightMultiplier`, `GetHeight() / 104`, der `IsOnBridge`-Subtraktion von vier Stufen und dem `4 * level`-Brückenbonus; native addiert danach `ExtraInfantryLight`. Der Zellterm ist `GetMapCoords()->Intensity_Normal`; VERA verwendet für den Palettenscheitel der Jumpjet-Infanterie daher die physische Location-Zelle, nicht die Navigationszelle.
- `UnitClass_DrawIt_LevelIntensity` (`0x73CFA7`, Fortsetzung bei `0x73D0C3`) gilt nur für Jumpjet-Einheiten und nimmt `GetJumpjetIntensity` mit Szenario-Stufe, Brückenterm und physischer Zellintensität; native addiert danach `ExtraUnitLight`.

Solange diese Hooks gelten, nehmen die Einheiten- und Infanteriezweige nicht mehr den alten Brücken-/Seiten-/Höhenzweig. Nicht-Jumpjet-Infanterie/-Einheiten und Spiele ohne Phobos behalten ihr bisheriges Stufenlicht. Die gewöhnliche Körperpalette addiert das Ergebnis auf `Intensity_Normal` ihrer Zelle; die native Shroud-Löschung läuft weiterhin nach jedem Tint-Hook und verwirft das ganze Farbwort.

### Infanterie und SHP-Technos

`InfantryClass_Draw_TintColor` (`0x518FC8`, Fortsetzung bei `0x519082`) und `TechnoClass_DrawObject_TintColor` (`0x706389`) rufen dasselbe `GetTintColor` auf. Infanterie und SHP-Einheiten übernehmen das Berserk-Wort (`GetTintColor(..., true)`); SHP-Flugzeuge nicht (`GetTintColor(..., false)`). Der SHP-Hook wendet außerdem `GetCustomTintValues` an; sein Custom-Wort wird nach dem Klassenwort ODERt. Ohne Phobos behält Infanterie das native `BerserkColor`-Wort; SHP-Einheiten und -Flugzeuge erhalten kein Klassenwort.

Wenn eine SHP-Einheit oder ein SHP-Flugzeug seine Tarnung zeichnet, lässt `TechnoClass_DrawShapeTemp::DisableTint` (`0x7060D6`) den Intensitäts-Hook (`0x70632E`) die Curtain- und Airstrike-Stufen überspringen; der Farb-Hook (`0x706389`) löscht Klassen- und Custom-Wort. Die native Flash-Stufe läuft weiter. Dieser Kontext gehört nur zum SHP-Zeichnen: Voxel und Infanterie behalten ihre eigenen Hooks, und ein Wasserbild oder eine UnloadingClass-Ersetzung ist nicht der Tarnungskörper.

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
- `rules/ruleset/general.rs`: der Phobos-Leser für `ColorAddUse8BitRGB`, `AircraftLevelLightMultiplier` und `JumpjetLevelLightMultiplier` sowie die `[AudioVisual]`-Farbindizes.
- `sim/airstrike.rs`: `Simulation::airstrike_line_color` und `Simulation::airstrike_laser_target_color`, die vom Typ auf `[AudioVisual]` zurückfallen.
- `app/presentation/airstrike_lines.rs`: die Linie und der Punkt.
- `app/presentation/lighting.rs`: das vollständige Gebäude-Farbwort und jedes Nicht-Gebäude-Techno-Wort: Infanterie, SHP-Einheiten/-Flugzeuge, Voxel-Einheiten/-Flugzeuge, der Einheiten-Entfaltungszweig und das gelöschte SHP-Wort der Tarnung, mit Berserk-Teil nur dort, wo der Hook ihn zulässt. Das gewöhnliche Stufenlicht enthält die Hooks für Flugzeuge, Jumpjet-Infanterie und Jumpjet-Einheiten; das Entfaltungslicht enthält den Jumpjet-Stufenterm, `Intensity_Normal` der Zelle und den `IsOnBridge`-Brückenbonus.
- `app/presentation/instances/overlays.rs`: der gewöhnliche Anim-Pfad, der dem `DeployAnim` einer Einheit Wort und Entfaltungslicht gibt.
- `app/presentation/instances/shp.rs`: die Entscheidung über den SHP-Tarnungskörper, die physische Location-Lichtzelle der Jumpjet-Infanterie und der `DisableTint`-Pfad.
- `rules/color_add.rs`: `ColorAddTable::phobos_word`, einschließlich der 8-Bit-RGB-Umwandlung.

Die Wörter für Gebäude, Infanterie, SHP, Voxel, gewöhnliches Stufenlicht (Flugzeuge, Jumpjet-Infanterie und Jumpjet-Einheiten), Einheiten-Entfaltung (einschließlich Jumpjet-Stufen- und Brückenlicht) und getarnte SHP, ihre Auswahl zwischen Eisernem Vorhang und Machtschild sowie `ColorAddUse8BitRGB` sind umgesetzt; diese Seite führt dafür keinen Rest mehr. `ColorAddUse8BitRGB`, `AircraftLevelLightMultiplier` und `JumpjetLevelLightMultiplier` bleiben aus den separaten Mehrspieler-Regelteilen heraus, weil sie Darstellungseinstellungen aus der bereits zusammengefassten `[AudioVisual]`-Rules-INI sind.
