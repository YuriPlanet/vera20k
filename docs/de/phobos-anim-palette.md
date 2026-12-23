---
layout: default
title: "Animationspaletten und Beleuchtung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Animationspaletten und Beleuchtung

Diese Schlüssel werden gelesen, wenn Phobos in der Partie aktiv ist (`[General] Phobos=yes`, die Optionseinstellung oder ein Phobos-spezifischer Schlüssel in den Spieldaten). Mit ausgeschaltetem Phobos behalten Animationen Palette, Beleuchtung und Zeichenreihenfolge des Originals.

In `artmd.ini`:

```ini
[Animation]                         ; AnimationType
AltPalette.ApplyLighting=no         ; boolesch, Standard no
AltPalette.UseInvokerFallback=      ; boolesch; unset erbt aus [AudioVisual]
TheaterPalette=                     ; boolesch; Geländeanimationen Standard yes, andere no
```

In `rulesmd.ini`:

```ini
[AudioVisual]
AnimRemapDefaultColorScheme=        ; Name eines [Colors]-Eintrags; Standard erster Eintrag
AnimRemapUseInvokerFallback=no      ; boolesch, Standard no
```

## AltPalette-Farbschema

Eine Animation mit `AltPalette=yes` wird mit dem Farbschema des besitzenden Hauses statt mit dem ersten Schema gezeichnet und erscheint nicht mehr über dem Nebel des Krieges: Phobos hebt den einzeiligen N1-Convert (`0x0068C4C4`) auf 53 Zeilen an, sodass der Zug wie bei einem 53-Zeilen-Hausschema Zellbeleuchtung und Shroud abtastet. Mit ausgeschaltetem Phobos bleibt das ursprüngliche `AltPalette=`-Verhalten unverändert.

Das Schema wird in Phobos `AnimClass_DrawIt_AltPalette` (`0x004232E2`) so gewählt:

1. der `[Colors]`-Eintrag des besitzenden Hauses, wenn die Animation ein Haus besitzt;
2. sonst, bei aktiviertem Invoker-Fallback, das zwischengespeicherte `InvokerHouse`; `AltPalette.UseInvokerFallback=` überschreibt dabei global `[AudioVisual] AnimRemapUseInvokerFallback=no` pro Animationstyp;
3. sonst `[AudioVisual] AnimRemapDefaultColorScheme=`, das auf den ersten `[Colors]`-Eintrag zeigt. Namen werden ohne Groß-/Kleinschreibung und ohne führende/nachfolgende Leerzeichen verglichen; leere, unbekannte oder außerhalb des Bereichs liegende Namen fallen auf den ersten Eintrag zurück.

Hat die Animation ein explizites `AnimRemap=` oder ein angehängtes Gebäudeschema, behält sie dieses; die AltPalette-Auswahl füllt nur Animationen ohne eigene Zuordnung. Ein besitzendes Haus mit dem echten `NO_REMAP`-Schema (zum Beispiel Neutral oder Civilian) behält `NO_REMAP`; es wird nicht als besitzerlos behandelt. Nur eine Animation ohne Hausbesitzer verwendet nach einem etwaigen Invoker-Fallback `AnimRemapDefaultColorScheme=`. `AltPalette.ApplyLighting=yes` wählt die beleuchtete N53-Parität (`+1` in `ColorScheme::Array`); VERA bildet sie mit dem RGB-Profil des Gitterschemas ab, während der Standard das neutrale Profil behält. Beide nutzen den 53-zeiligen Convert und die Zellhelligkeit.

Die Geländepalette hat Vorrang vor `AltPalette`. Verwendet eine Gebäudeanimation
weder die Gebäudefarben noch die Geländepalette, greift bei `AltPalette=yes`
die Einstellung `AnimRemapDefaultColorScheme`. Die Animation hat keinen
eigenen Besitzer oder Auslöser. Die Ersatzfarbe bleibt daher auch bei einer
Einnahme oder Gedankenkontrolle erhalten.

## TheaterPalette

Bei aktivem Phobos wählt `TheaterPalette=yes` die Geländepalette und die
Beleuchtung des Feldes, auf dem die Animation erscheint. Für Animationen von
Geländefeldern gilt standardmäßig `yes`, für alle anderen `no`. Ein Eintrag
in den ART-Daten überschreibt diese Vorgabe und kann Phobos im Automatikmodus
aktivieren. Bei `Phobos=no` unter `[General]` bleibt er wirkungslos.

Gebäudeanimationen übernehmen mit der Voreinstellung `ShouldUseCellDrawer=yes`
das Farbschema des Gebäudes. Fehlt `TheaterPalette` oder steht es auf `no`,
bleibt dieses Schema erhalten. So behält etwa ein Kraftwerk in allen Bildern
seiner `ActiveAnim` die Farben des Besitzers. Eine über `Next` aufgerufene
Animation nutzt ihre eigenen Paletteneinstellungen.

### IsVeins und Tiled

Mit `IsVeins=yes` verwenden freie Animationen und Gebäudeanimationen das
Farbschema des lokalen Spielers. Diese Einstellung hat Vorrang vor
`TheaterPalette`, expliziten Farbersetzungen, den Gebäudefarben und
`AltPalette`. Die Helligkeit richtet sich nach dem Feld der Animation.
Mit `UseNormalLight=yes` beträgt die Intensität immer 1000.

Bei `Tiled=yes` verwendet jede Kachel `ANIM.PAL` oder die von Phobos
geladene `CustomPalette`. Die zuvor gewählte Helligkeit bleibt erhalten.
