---
layout: default
title: "Optionale Phobos-Platzierungsvorschau"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Optionale Phobos-Platzierungsvorschau

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Dieses Phobos-Merkmal ist in jedem Build enthalten. Mit seinen Schlüsseln in
den Regeln des Spiels zeichnet es die Grafik eines Gebäudes auf dem
Platzierungsraster. Die Funktion folgt den Phobos `BuildingTypeExt`-Platzierungsfeldern und ihren beiden Hooks: `TacticalClass_DrawPlacement_PlacementPreview @ 0x6D528A` (`src/Ext/BuildingType/Hooks.cpp`) und `CellClass_Draw_It_SetPlacementGridTranslucency @ 0x47EFAE`.

Die Vorschau benötigt drei Schalter gleichzeitig: den globalen Regel `[AudioVisual] PlacementPreview=yes`, den Client `[Phobos] ShowPlacementPreview=yes` und den eigenen Gebäudetyp `PlacementPreview=yes` (Standard: ja), in einem Spiel, in dem Phobos läuft ([Phobos](phobos.md#the-phobos-switch)).

```ini
[Phobos]                          ; RA2MD.INI, imported into VERA.INI
ShowPlacementPreview=yes          ; source default yes

[AudioVisual]
PlacementPreview=no               ; source default no
PlacementPreview.Translucency=75  ; 0|25|50|75, default 75
PlacementGrid.Translucency=0      ; 0|25|50|75, default 0
PlacementGrid.TranslucencyWithPreview= ; default = PlacementGrid.Translucency

[SOMEBUILDING]
PlacementPreview=yes                    ; default yes
PlacementPreview.Shape=                 ; .shp name, `~~~` takes the theater suffix
PlacementPreview.ShapeFrame=            ; integer; default 0, or the buildup's last frame
PlacementPreview.Offset=0,-15,1         ; X,Y,Z leptons (X/Y are pixels)
PlacementPreview.Remap=yes              ; default yes
PlacementPreview.Palette=               ; palette file name (as written) used when Remap=no
PlacementPreview.Translucency=          ; 0|25|50|75; unset inherits the global
```

Die oben genannten b36-Namen ersetzen die älteren `BuildingPlacementGrid.TranslucentLevel`, `BuildingPlacementPreview.DefaultTranslucentLevel`, `PlacementPreview.Show` und `PlacementPreview.TranslucentLevel`. Es werden nur die b36-Schlüssel gelesen. `ShowBuildingPlacementPreview` wird ebenfalls durch `ShowPlacementPreview` ersetzt.

## Die Vorschau ohne Phobos

Ein Spieler kann die Vorschau für jedes Spiel einschalten, auch für das Original: in den Optionen unter **Experimentell → Gebäude-Platzierungsvorschau**, mit **Experimentelle Funktionen aktivieren (Hauptschalter)** (`[VERA] ExperimentalMaster=yes` und `[VERA] PlacementPreview=yes` in `VERA.INI`). Sie ist standardmäßig aus und ändert nur, was dieser Spieler sieht.

Sie zeichnet dasselbe Bild wie unten beschrieben, mit 50 % Deckkraft, sofern der Typ oder eine aktive Phobos-Vorschau nichts anderes festlegt, und färbt es rot, wo das Gebäude nicht platziert werden kann. Ein Typ mit `PlacementPreview=no` zeigt weiterhin keine. Wo auch Phobos seine Vorschau zeichnet, gibt es nur einen Geist, mit der Rotfärbung.

Mit dieser Option nehmen drei Arten von Gebäuden eine andere Grafik als unten beschrieben:

- Eine Mauer ohne eigene Grafik nimmt die Grafik ihres `ToOverlay=`-Overlays.
- Ein Gebäude, dessen `Buildup=` sein eigenes Gebäude-SHP nennt, etwa ein animiertes Tor, zeigt dessen Frame 0 und nicht die Mitte dieses SHP. Eine Erweiterung zeigt stattdessen den im nächsten Punkt genannten Frame.
- Eine Erweiterung (`PowersUpBuilding=`) ohne eigene Aufbauanimation nutzt die unter `Image=` angegebene Animation. Die Vorschau zeigt das Bild, bei dem die Schleife neu beginnt, normalerweise `LoopStart=`. Bei einmaligen und Pingpong-Animationen zeigt sie das erste Bild. Rückwärts laufende Animationen beginnen am anderen Ende. `PlacementPreview.ShapeFrame=` hat Vorrang. Eine Folgeanimation unter `Next=` wird nicht angezeigt.

Für Gebäude, die aus einem `Picture=` gezeichnet werden, gilt nichts davon.

## Testszenario

`tests/maps/phobos-placement-preview.map` ist eine interaktive Szene mit einem menschlichen MCV und einer `GAPOWR`-Ausnahme `PlacementPreview.Translucency=25`. MCV entfalten, dann einen `GAPOWR` platzieren: Der Geist hat 75 % Deckkraft (global 50 %), und das Raster hat bei aktivem Client-Schalter 75 % Deckkraft. Die Karte stammt aus der Tint-Szene und wird nicht von `tools.scale_map` erzeugt; siehe `tests/maps/phobos-placement-preview.md`.

## Bild und Palette

`PlacementPreview.Shape` benennt ein SHP; `~~~` im Namen wird durch die aktive Theatererweiterung ersetzt und `.shp` wird angehängt, wenn es fehlt, passend zu `TheaterSpecificSHP::Read`. Ohne eine nutzbare Form wird das `Buildup=` SHP des Gebäudes bei `Frames / 2 - 1` (dem letzten Aufbaurahmen vor seiner Schattenhälfte) verwendet; ohne Aufbau wird der Frame 0 der Karosserie-SHP verwendet. `PlacementPreview.ShapeFrame=` überschreibt diesen Frame.

`Remap=yes` (Standard) zeichnet mit der Theatereinheitspalette plus dem Farbverlauf des platzierenden Hauses, wie die Gebäudeschublade. `Remap=no` verwendet beim Laden `PlacementPreview.Palette=`, ansonsten die Einheitenpalette. Eine fehlende Form oder Palette fällt genau wie oben zurück.

Die Vorschau wird auf `Cell2Coord(cell, floor + Offset.Z)` zentriert, auf den Bildschirm projiziert und dann um `Offset.X/Y` Pixel verschoben. Die Zelle ist der Fundamentursprung: Die `0x88095C` Mitte des Hakens plus `0x880960` Versatz entspricht dem von `tools/spatial_oracle/placement_render.py` aufgezeichneten Markierungsursprung, der derselbe ist, den `BuildingPlacementPreview.rx/ry` VERA bereits berechnet hat. Seine Transluzenz ist der Wert pro Typ, sonst `[AudioVisual] PlacementPreview.Translucency`.

## Raster und Zeichnung

`PlacementGrid.Translucency` gilt, während ein Gebäude platziert wird. `PlacementGrid.TranslucencyWithPreview` ersetzt es, wenn sowohl `PlacementPreview` als auch `ShowPlacementPreview` aktiviert sind, auch wenn das aktuelle Gebäude `PlacementPreview=no` festlegt (der native Grid-Hook konsultiert den Typ nicht). Die Werte verwenden die native Zuordnung 0/25/50/75 (0 = undurchsichtig, 25 = 75 % Deckkraft, 50 = 50 %, 75 = 25 %).

Der Geist wird nach den PLACE-Zellen im Platzierungsdurchgang durch das vorhandene alpha-gemischte Oberflächenmaterial übermittelt. Von einer SHP wird nur das gezeichnete Einzelbild hochgeladen. Es bleibt pro Spiel erhalten, nach Typ, gesetztem Shape/ShapeFrame/Palette und Farbe des platzierenden Hauses.

## Wo VERA20K es besitzt

- `rules/phobos_placement_preview.rs` – der `Translucency` Wert (über die gemeinsame Animationstransluzenztabelle) und `[AudioVisual]` globale Werte.
- `rules/object_type.rs` – die Felder pro Gebäudetyp `PlacementPreview*`.
- `rules/ruleset.rs` – unveränderlicher Projektions- und Konfigurations-Hash.
- `app/persistence/phobos_settings.rs` – der `[Phobos]` Client wechselt.
- `app/presentation/placement_preview.rs` – SHP-/Palettenauflösung, Cache und Bildschirmpunkt. Die Einheitenpalette stammt vom Theaterbesitzer (`map::theater::load_theater_unit_and_iso_palettes`) und die Aufbaudateien von `render::sprite_atlas::buildup_shp_candidates`.
- `app/presentation/render/build_instances.rs` / `draw_passes.rs` – Raster-Alpha und der Vorschaudurchlauf.

## Reste

- Die Vorschau verwendet die Theatereinheitenpalette für `Remap=yes`; ein Gebäude, dessen native Schublade eine separate zusätzliche Gebäudepalette auswählt, wird nicht reproduziert.
- Die Bodenhöhe ergibt sich aus der vorzeichenbehafteten Ebene der Platzierungszelle. Brückendecks und ungewöhnliche höhenkorrigierte Zellen werden nicht separat abgefragt.
- `ShapeFrame` wird an den letzten Frame des geladenen SHP geklemmt; die native Klemme ermöglicht ein Überschreiten des letzten Frames.
- Der Geist einer Erweiterung wird an der Platzierungszelle gezeichnet, die installierte Erweiterung dagegen am Ursprung ihres Trägergebäudes, verschoben um dessen `PowerUpNLocXX=`/`PowerUpNLocYY=`; beide können daher einige Zellen auseinanderliegen.
- Der Geist zeichnet nur das Rumpf-/Aufbaubild; Startnummern, Aufbauanimationen, Schatten und eingebettete Schatten sind nicht Teil der Platzierungsvorschau.
- Der Client-Switch folgt standardmäßig der Quelle (`yes`); im UI-Dokument steht `no`. Die globalen Regeln sind weiterhin standardmäßig auf `no` eingestellt, daher müssen beide aktiviert sein.
- gamemd zeichnet die automatischen Wandfüllmarkierungen (`0x6D5730`/`0x6D59D0`/`0x6D5C50`) nach dem `0x6D528A`-Hook; VERA zeichnet die Vorschau nach jeder PLACE-Zelle, die sich nur beim Platzieren von Wänden unterscheidet.
- Noch gibt es keinen Test, der die Vorschaubild-, Frame- oder Palettenauswahl mit nativer Ausgabe vergleicht. Ein Test über die Retail-Dateien prüft, dass jedes Gebäude, das ein Spieler bauen kann, auf jedem Schauplatz eine Vorschau hat.
