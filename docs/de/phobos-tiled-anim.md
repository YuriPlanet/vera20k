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
```

## Tiled.Interval

Eine ursprüngliche `Tiled=yes`-SHP-Animation zeichnet ihre Frames nach oben wiederholt; der vertikale Abstand ist die Höhe des nichttransparenten Pixelrechtecks von Frame 0 (`SHPStruct::GetFrameBounds`). Phobos `Tiled.Interval=` (`0x00423654`, nach dem Tiled-Zweig bei `0x00423644`) ersetzt diese Höhe bei Werten größer 0 durch die ganzzahlige Pixelanzahl; 0 und negative Werte behalten die ursprüngliche Höhe des Frame-0-Rechtecks. Der eigene Abstand wird von der Zeilenschleife und dem folgenden Versatz verwendet; horizontale Zeichenposition, SHP-Offset je Frame, Sichtbereichs-Culling und Zeichenreihenfolge der Kacheln bleiben unverändert.

Der Hook gilt nur für den nativen SHP-`Tiled`-Zweig. Andere Animationsformen (Voxel und nicht gekachelte Animationen) lesen diesen Schlüssel nicht.

## Tiled.AlignToCenter

`Tiled.AlignToCenter=yes` (`0x00423660`) ändert die Lage der wiederholten Spalte relativ zum Zeichenpunkt. Ursprünglich liegt die erste Kachel eine halbe Abstandshöhe über dem Zeichenpunkt (untere SHP-Mitte), und jede weitere Zeile fällt in Z um `h/2 + h`. Mit `yes` beginnt die erste Zeile direkt am Zeichenpunkt (die Leinwandmitte als Zentrum der Animationsentität), und jede weitere Zeile fällt in Z nur um `h`, wobei `h` der nach `Tiled.Interval=` gültige Abstand ist. Frame-Offsets und horizontale Lage bleiben wie angegeben; angehängte und freie Animationen nutzen denselben Tiled-Zeichenpfad.

Die Schlüssel sind unabhängig: `Tiled.Interval=` ändert den Abstand, `Tiled.AlignToCenter=` bestimmt, ob die erste Kachel am Zeichenpunkt zentriert ist. Beide verlangen `Tiled=yes` und den Phobos-Schalter.