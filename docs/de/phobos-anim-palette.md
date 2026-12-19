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

Der native Zellzeichner-Check (`UseCellLightConvert`, `0x004231FB`) läuft vor AltPalette (`0x004232E2`), und `IsVeins` (`0x423122`) läuft vor beiden. Eine Animation, die den Zellzeichner nutzt, behält diese Palette und wählt oder meldet niemals ein AltPalette-Schema; ihr Atlas-Schlüssel bleibt im `AnimCell`-Kontext mit Hausfarbe 0. Eine Gebäudeslot-Animation hat keinen `AnimClass::Owner`: Ihr Konstruktor (`0x421EA0`, aufgerufen von `0x451890`) löscht `+0x180`, und weder die Slot-Erzeugung noch `BuildingClass::ChangeOwner` (`0x448260`) rufen `SetOwnerHouse` (`0x424CA0`) auf. Auch ein Invoker fehlt, daher verwendet AltPalette `AnimRemapDefaultColorScheme=`. Ein Besitzerwechsel des Gebäudes durch Einnahme oder Gedankenkontrolle färbt seine Slot-Animationen nicht um. Atlas-Vorregistrierung und Slot-Zeichnung nutzen dieselbe Palette-Key-Funktion, sodass vorbereiteter und gezeichneter Schlüssel stets übereinstimmen.

## TheaterPalette

`TheaterPalette=` setzt Phobos' `UseCellLightConvert`-Flag (`AnimClass+0x196`): die Animation zeichnet ihre Palette über den Klima-/Geländepaletten-Zeichner der Zelle statt über den globalen `ANIM.PAL`/Schema-Pfad. Geländekachel-Animationen haben standardmäßig `yes` (Phobos-Hook `TileAnimDrawer` bei `0x47DA74`); Nicht-Kachel-Animationen haben standardmäßig `no` (Konstruktor-Hook bei `0x4226F6`). Ein explizites `TheaterPalette=yes` oder `no` überschreibt diesen Standard für den Animationstyp und wird beim Lauf der Animation aktualisiert (`0x424807`). Mit ausgeschaltetem Phobos gelten nur die Original-Flags: Kachel-Animationen nutzen den Zellzeichner, alle anderen behalten `ShouldUseCellDrawer=`.

Eine Gebäudeslot-Animation hängt nicht an einer Zelle, und `UseCellLightConvert` ist nicht ihre eigene Palettenwahl. Das ursprüngliche `BuildingClass::PlayAnim` (`0x451A76` in `0x451890`) schreibt den Gebäudepaletten-Convert in `AnimClass+0xD4`, wenn `ShouldUseCellDrawer=` gesetzt ist (Standard `yes`), und `AnimClass::DrawIt` wählt `+0xD4` bei `0x4232A3`, solange `UseCellLightConvert` klar ist, noch vor `AltPalette` (`0x4232E2`). Der Phobos-Konstruktor-Hook schreibt nur das Flag und löscht `+0xD4` nie. Ein fehlendes oder auf `no` gesetztes `TheaterPalette=` lässt einen Stock-Gebäudeslot daher auf seiner Gebäudeschema-Palette (`AnimScheme` mit der Hausfarbe des Gebäudes) statt auf `ANIM.PAL`; ein explizites `TheaterPalette=yes` schaltet ihn auf die LightConvert-Palette der Zelle (`AnimCell` mit Hausfarbe 0) und das Zelllicht (`0x423201`) um.

`IsVeins=yes` wird vor diesem Flag geprüft (`0x423122`, `AnimTypeClass+0x355`). Der Zweig liest `HouseClass::Player` (`0xA83D4C`) und dessen `ColorSchemeIndex` (`+0x16054`), wählt den `LightConvert` von `ColorScheme::Array[Index]` (`0xB054D4`, `+0x30C`) – das vollständige Schema des lokalen Spielers – und springt an `UseCellLightConvert`, `+0xD4` und `AltPalette` vorbei. Phobos ändert diesen Zweig nicht, daher können `TheaterPalette=`, `ShouldUseCellDrawer=` und `AltPalette=` ihn nicht überschreiben. Ohne `UseNormalLight=yes` ist die Intensität der Common-Skalar der gezeichneten Zelle (`0x423170`, `Cell+0x10C`); mit `UseNormalLight=yes` ist sie 1000. Sowohl Gebäudeslot- als auch freie (Nicht-Gebäudeslot-)Animationen mit `IsVeins=yes` zeichnen daher `AnimScheme` mit der Hausfarbe des lokalen Spielers, unabhängig vom Besitzer des Gebäudes oder der Animation. Eine Gebäudeslot-Animation ist bei der Atlas-Vorbereitung kein lebendes AnimClass-Objekt, daher wird ihr Schlüssel für jede Hausfarbe der Karte (und Schema 0 für einen Betrachter ohne Farbe) angelegt; die Abdeckung und Prüfung freier Animationen verwendet das aktuelle Schema von `HouseClass::Player` und fordert einen neuen Atlas an, wenn der lokale Spieler wechselt.

`Tiled=yes` wird nach allen Palettenzweigen geprüft (`0x423636`, `AnimTypeClass+0x35B`). Der Blit jeder Kachel lädt bei `0x4236F0` erneut den literalen `ANIM.PAL`-Convert (`[0x87F6C0]`) (der Phobos-Hook ersetzt ihn dort durch `CustomPalette=`), sodass `TheaterPalette=`, `IsVeins=` und `AltPalette=` die gebackene Palette einer Tiled-Animation nicht ändern: Ihr Atlas-Schlüssel ist `AnimPalette` mit Hausfarbe 0. Die Intensität des Palettenzweigs (`[esp+0x38]`) erreicht den Tiled-Blit jedoch weiterhin als `TintColor`; eine Tiled-Animation mit `TheaterPalette=yes` oder `IsVeins=yes` behält daher die Helligkeit dieses Zweigs (Common-Skalar, sofern nicht `UseNormalLight=yes`).

Atlas-Vorregistrierung, Atlas-Abdeckung sowie Gebäudeslot- und freie Animationszeichnung nutzen für jeden Zweig dieselben Paletten-Key- und Beleuchtungswahlen, einschließlich `IsVeins=yes` und seiner Tiled-Helligkeit. Der ART-Schlüssel wird nur bei aktivem Phobos gelesen; ein ART-only-`TheaterPalette`-Schlüssel schaltet Phobos ein, während ein explizites `[General] Phobos=no` ihn ruhend hält.