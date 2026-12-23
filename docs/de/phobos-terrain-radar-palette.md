---
layout: default
title: "Radarfarbe und Kunstpalette von Geländeobjekten"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Radarfarbe und Kunstpalette von Geländeobjekten

`MinimapColor=` ist ein Phobos-Rules-Schlüssel: Wer ihn schreibt, schaltet die Erweiterung für das Match ein; ist der Schalter aus, behalten Geländeobjekte die ursprüngliche Radarfarbe. `Palette=` ist ein ART-Schlüssel, der aus dem eigenen Abschnitt des Geländetyps gelesen wird; ein Abschnitt, der ihn deklariert, verwendet ihn, wie die übrigen Phobos-ART-Schlüssel. Die mitgelieferte ART deklariert ihn für keinen Geländetyp, daher bleibt es bei der Theaterpalette.

## Radarfarbe

```ini
[SOMETERRAINTYPE]         ; TerrainType, rules.ini
MinimapColor=12,34,56     ; R,G,B, optional
```

`CellClass_CellColor_TerrainRadarColor @ 0x0047C065` ersetzt mit `MinimapColor` die Farbe beider Hälften der ursprünglichen Radar-Zellenfarbe. VERA malt die ganze Zelle des Geländeobjekts damit. Phobos überspringt einen Typ mit `RadarInvisible=yes` vor dem Lesen der Farbe; VERAs Radar prüft `RadarInvisible` bei Geländeobjekten noch nicht (siehe Restpunkte), daher bleibt ein solcher Typ mit seiner `MinimapColor` bemalt. Der Schlüssel liegt am verarbeiteten Typ und an der Projektion jedes lebenden Objekts, sodass eine Zelle nach dem Entfernen des Geländeobjekts wieder die Geländefarbe zeigt.

Ein nicht lesbarer Wert lässt den vorherigen Wert stehen; ist Phobos für das Match aus (Starteinstellung oder `[General] Phobos=no`), wird der Schlüssel nicht gelesen; fehlt er, gilt die ursprüngliche Geländeobjektfarbe 200,200,160.

## Eigene Palette

```ini
; art.ini
[SOMETERRAINTYPE]         ; TerrainType, Abschnittsname ist das Image des Typs
Palette=MYTERRAIN         ; Basisname, ohne .pal und ohne dreistelliges Theater-Suffix
```

`TerrainClass_Draw_Palette @ 0x0071C2BC` tauscht die Zeichenpalette gegen die `PaletteFile` des Typs; Phobos füllt sie aus der ART mit `TerrainTypeExt::PaletteFile.Read(..., "Palette")`. Der Name ist die Basis, die Phobos an `ColorScheme::GeneratePalette` gibt, und das Spiel hängt das dreistellige Theater-Suffix und `.pal` an: `Palette=MYTERRAIN` liest im gemäßigten Theater also `MYTERRAINTEM.PAL`. VERA löst ihn genauso auf: `MYTERRAIN` + Theater-Endung + `.pal`.

Fehlt die Datei, bleibt die ursprüngliche Theater- oder Tiberiumpalette stehen, passend zur Entwicklerwarnung und zur leeren Palette bei Phobos.

## Restpunkte

- Phobos tönt die eigene Palette mit dem Farbschema des besitzenden Hauses (`pPalettes->Items[colorSchemeIndex]->LightConvert`, auf einer Mauerzelle das Haus des Mauerbesitzers, sonst der aktuelle Spieler). VERA dekodiert die Palette ohne diesen Light-Convert-Durchlauf, daher zeichnet eine Palette, die diese Tönung erwartet, ungemappte Farben. Für die vorhandene Theaterpalette gilt dasselbe.
- Die Palette wird einmal beim Bau des Overlay-Atlas geladen. Ein erneutes Lesen von Rules oder ART während des Matches baut sie erst mit dem Atlas neu; Phobos baut `Palette` beim INI-Lesen neu.
- Phobos prüft `RadarInvisible`, bevor es `MinimapColor` anwendet, daher erreicht ein Geländeobjekt mit `RadarInvisible=yes` die eigene Farbe nie. VERAs Radar klassifiziert eine Geländeobjekt-Zelle allein über ihre Belegung und prüft `RadarInvisible` bei Geländeobjekten nicht, daher wird ein solcher Typ mit seiner ursprünglichen oder eigenen Farbe gemalt. Diese Lücke bestand schon für die ursprüngliche Farbe.
- Phobos liest `MinimapColor` mit seinem `Nullable`-Leser, `<default>` setzt den Wert auf die ursprüngliche Farbe zurück; VERAs Leser akzeptiert dieselben Löschformen, behält aber nur das Ergebnis der zuletzt gelesenen Rules-Schicht, wie bei allen anderen Phobos-Nullable-Schlüsseln.
- Ein lebendes Geländeobjekt kopiert die Farbe seines Typs beim Erzeugen und speichert diese Kopie. Spielstände von vor dieser Erweiterung haben kein solches Feld; die Migration füllt „kein Schlüssel", daher behalten diese Objekte unter neuen Rules mit `MinimapColor` die ursprüngliche Farbe, bis sie neu platziert oder erzeugt werden. Phobos liest den Typ live und kennt diesen Unterschied nicht.

Beide Schlüssel wirken nur auf die Darstellung; die Felder bleiben für das Laden eines Spielstands an Rules und Geländeobjekt, gehen aber nicht in den Simulations-Konfigurationshash ein.