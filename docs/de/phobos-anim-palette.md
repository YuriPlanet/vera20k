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

Der native Zellzeichner-Check (`UseCellLightConvert`, `0x004231FB`) läuft vor AltPalette (`0x004232E2`). Eine Animation, die den Zellzeichner nutzt, behält diese Palette und wählt oder meldet niemals ein AltPalette-Schema; ihr Atlas-Schlüssel bleibt im `AnimCell`-Kontext mit Hausfarbe 0. Eine Gebäudeslot-Animation hat keinen `AnimClass::Owner`: Ihr Konstruktor (`0x421EA0`, aufgerufen von `0x451890`) löscht `+0x180`, und weder die Slot-Erzeugung noch `BuildingClass::ChangeOwner` (`0x448260`) rufen `SetOwnerHouse` (`0x424CA0`) auf. Auch ein Invoker fehlt, daher verwendet AltPalette `AnimRemapDefaultColorScheme=`. Ein Besitzerwechsel des Gebäudes durch Einnahme oder Gedankenkontrolle färbt seine Slot-Animationen nicht um. Atlas-Vorregistrierung und Slot-Zeichnung nutzen dieselbe Palette-Key-Funktion, sodass vorbereiteter und gezeichneter Schlüssel stets übereinstimmen.

## TheaterPalette

`TheaterPalette=` setzt Phobos' `UseCellLightConvert`-Flag: die Animation zeichnet ihre Palette über den Klima-/Geländepaletten-Zeichner der Zelle statt über den globalen `ANIM.PAL`/Schema-Pfad. Geländekachel-Animationen haben standardmäßig `yes` (Phobos-Hook `TileAnimDrawer` bei `0x47DA74`); Nicht-Kachel-Animationen haben standardmäßig `no` (Konstruktor-Hook bei `0x4226F6`), auch Gebäudeslot-Animationen mit `ShouldUseCellDrawer=yes`. Ein explizites `TheaterPalette=yes` oder `no` überschreibt diesen Standard für den Animationstyp und wird beim Lauf der Animation aktualisiert (`0x424807`). Mit ausgeschaltetem Phobos gilt weiterhin die ursprüngliche `ShouldUseCellDrawer=`-Wahl (Standard `yes`). Der Konstruktor-Hook setzt das Flag einmal, wenn `0x421EA0` die Slot-Animation erzeugt; ein Besitzerwechsel des Gebäudes schreibt es nicht erneut.

Das Flag hat Vorrang vor `AltPalette`, explizitem Remap und `ShouldUseCellDrawer`, außer dem nativen `IsVeins=yes`-Zweig, der seine höhere Priorität behält (unter Phobos behält er `ShouldUseCellDrawer=`). VERAs bestehender `IsVeins`-Palettenzweig bleibt ein dokumentierter ruhender Rest; `TheaterPalette` überschreibt ihn nie. Dieselbe wirksame Zeichnerwahl steht sowohl bei der Atlas-Vorregistrierung der Schlüssel als auch beim Zeichnen freier und Gebäudeslot-Animationen zur Verfügung, einschließlich der Kombinationen `ShouldUseCellDrawer=no` mit `TheaterPalette=yes` sowie umgekehrt. Der ART-Schlüssel wird nur bei aktivem Phobos gelesen; ein ART-only-`TheaterPalette`-Schlüssel schaltet Phobos ein, während ein explizites `[General] Phobos=no` ihn ruhend hält.