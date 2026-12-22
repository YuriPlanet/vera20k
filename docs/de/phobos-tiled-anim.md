---
layout: default
title: "Tiled-Animationsabstand und -ausrichtung"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Tiled-Animationsabstand und -ausrichtung

Wird nur gelesen, wenn Phobos in der Partie aktiv ist. Mit ausgeschaltetem Phobos behalten `Tiled=yes`-Animationen die ursprüngliche Geometrie.

In `artmd.ini`:

```ini
[Animation]                       ; AnimationType
Tiled.Interval=0                  ; ganze Pixel; 0 oder negativ behält Originalhöhe
Tiled.AlignToCenter=no            ; boolesch, Standard no
CustomPalette=                    ; AnimType-Palettendateiname, z. B. axes~~~.pal
```

## Tiled.Interval

Eine ursprüngliche `Tiled=yes`-SHP-Animation zeichnet ihre Frames nach oben wiederholt; der vertikale Abstand ist die Höhe des nichttransparenten Pixelrechtecks von Frame 0 (`SHPStruct::GetFrameBounds`). Phobos `Tiled.Interval=` (`0x00423654`, nach dem Tiled-Zweig bei `0x00423644`) ersetzt diese Höhe bei Werten größer 0 durch die ganzzahlige Pixelanzahl; 0 und negative Werte behalten die ursprüngliche Höhe des Frame-0-Rechtecks. Der eigene Abstand wird von der Zeilenschleife und dem folgenden Versatz verwendet; horizontale Zeichenposition, SHP-Offset je Frame, Sichtbereichs-Culling und Zeichenreihenfolge der Kacheln bleiben unverändert.

Der Hook gilt nur für den nativen SHP-`Tiled`-Zweig. Andere Animationsformen (Voxel und nicht gekachelte Animationen) lesen diesen Schlüssel nicht.

## Tiled.AlignToCenter

`Tiled.AlignToCenter=yes` (`0x00423660`) ändert die Lage der wiederholten Spalte relativ zum Zeichenpunkt. Ursprünglich liegt die erste Kachel eine halbe Abstandshöhe über dem Zeichenpunkt (untere SHP-Mitte), und jede weitere Zeile fällt in Z um `h/2 + h`. Mit `yes` beginnt die erste Zeile direkt am Zeichenpunkt (die Leinwandmitte als Zentrum der Animationsentität), und jede weitere Zeile fällt in Z nur um `h`, wobei `h` der nach `Tiled.Interval=` gültige Abstand ist. Frame-Offsets und horizontale Lage bleiben wie angegeben; angehängte und freie Animationen nutzen denselben Tiled-Zeichenpfad.

Die Schlüssel sind unabhängig: `Tiled.Interval=` ändert den Abstand, `Tiled.AlignToCenter=` bestimmt, ob die erste Kachel am Zeichenpunkt zentriert ist. Beide verlangen `Tiled=yes` und den Phobos-Schalter.

## Tiled palette

Phobos `AnimTypeExt::LoadFromINI` liest `CustomPalette=` bedingungslos
(`Ext/AnimType/Body.cpp:81`), und der Hook `AnimClass_DrawIt_Tiled_Palette`
(`0x004236F0`) ersetzt den Paletten-Convert einer Tiled-Animation durch die
eigene Palette dieses Animationstyps. Der Hook prüft weder den Ares-Schalter
noch `IsVeins=`; daher nutzt eine `Tiled=yes`-Animation, auch mit
`IsVeins=yes`, ihre geladene `CustomPalette=`, wenn Phobos an und Ares aus ist.
Wenn `CustomPalette=` nicht gesetzt ist oder die Datei nicht lädt, fällt die
gekachelte Spalte auf `ANIM.PAL` zurück. Phobos konstruiert die Palette im
Modus `PaletteMode::Temperate` (`Ext/AnimType/Body.h:88`); ihr `CreateConvert`
erzeugt einen 53-zeiligen Convert (`Utilities/Constructs.cpp:104-108`), dieselbe
Zeilenzahl wie beim ursprünglichen `ANIM.PAL`, sodass das Tiled-PaletteLight
für Original- und eigene Palette 53 Zeilen behält. Die Wahl gilt nur für den
Tiled-Animationstyp und den Phobos-Schalter; Atlasregistrierung und
Tiled-Zeichnung nutzen denselben `AnimPalette`-Kontext und dieselbe eigene
Palettendatei, sodass die Zeichnung niemals einen Schlüssel anfordert, den die
Registrierung nicht vorbereitet hat. Der rohe `CustomPalette=`-Name wird
getrennt vom Ares-Pfad gespeichert: Der Schlüssel schaltet den Phobos-Schalter
nicht von selbst ein, nicht gekachelte Animationen behalten ihren
Ares/gewöhnlichen Palettenpfad, und der Atlas-Eintrag merkt sich, ob seine
Pixel durch eine eigene Palette gebacken wurden.