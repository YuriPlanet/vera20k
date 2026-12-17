---
layout: default
title: "Transparenz getarnter Anhänge und Keyframes"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Transparenz getarnter Anhänge und Keyframes

Wird gelesen, wenn Phobos in der Partie aktiv ist. Bestehendes `Translucency=`- und `Translucent=`-Verhalten bleibt mit ausgeschaltetem Phobos unverändert.

In `artmd.ini`:

```ini
[Animation]                         ; AnimationType
Translucency=                       ; ursprüngliche Ganzzahl; Phobos wertet sie als animierte Stufe aus
Translucency.Cloaked=               ; 0, 25, 50 oder 75; nur für getarnte angehängte Objekte
Translucency.Interpolation=         ; none | linear (Standard none)
Translucency.Keyframe0.Percentage=  ; 0..1 des End-Werts der Animation
Translucency.Keyframe0.Absolute=    ; Framenummer; bei End > 0 vor Percentage
Translucency.Keyframe0.Value=       ; 0, 25, 50 oder 75
Translucency.Cloaked.Interpolation=
Translucency.Cloaked.Keyframe0.Percentage=
Translucency.Cloaked.Keyframe0.Absolute=
Translucency.Cloaked.Keyframe0.Value=
```

## Translucency.Cloaked

Phobos' Hook `AnimClass_DrawIt_Translucency` (`0x00423183`, nach dem ursprünglichen `Translucent=yes`-Zweig und vor dem ursprünglichen `Translucency=`-Zweig) ersetzt bei aktivem Phobos den expliziten Transparenzzweig. Er prüft zuerst, ob `Translucency.Cloaked` einen Wert hat und das Besitzerobjekt der Animation ein Techno im Tarntzustand 1 (wird getarnt) oder 2 (getarnt) ist. Nur dann ersetzt der getarnte Wert oder seine Keyframe-Kurve die normale `Translucency`-Auswertung. Zustand 3 (wird enttarnt), Nicht-Techno-Besitzer und Animationen ohne Besitzer nutzen `Translucency.Cloaked` nicht. An Gebäuden, Einheiten und Gelände angehängte Animationen folgen dieser Besitzerprüfung: eine Gebäudeslot-Animation liest den aktuellen Tarntzustand ihres besitzenden Gebäudes, während eine geländeangehängte oder Nicht-Techno-Animation kein Techno-Besitzerobjekt hat und die normale Kurve beibehält. Der aktuelle Tarntzustand des Besitzers ist Simulationszustand, weshalb Speichern und Laden ohne neues Speicherfeld dasselbe Verhalten erhalten.

Nur die genauen Ganzzahlen `0`, `25`, `50` und `75` werden auf diese Stufen abgebildet; jede andere Ganzzahl wird zur Stufe `None` (0), entsprechend Phobos `TranslucencyLevel`. Nicht-ganzzahliger Text gilt als nicht gesetzt.

Die Ausblendrampe der Engine (`TranslucencyLevel` der Animationsinstanz) wird danach weiter angewandt: Stufe 0 (oder kein gültiger Wert) bildet die Instanzrampe auf 25 % für 1..5, 50 % für 6..15 ab und überspringt das Zeichnen über 15. Eine Stufe 25/50/75 setzt das jeweilige Transparenzflag und überspringt das Zeichnen ebenfalls, wenn die Instanzrampe 15 oder mehr beträgt.

## Keyframes

`Translucency` und `Translucency.Cloaked` sind Phobos-`Animatable<TranslucencyLevel>`-Werte. Das `Percentage=` eines Keyframes ist ein Bruchteil des Animations-`End`; `Absolute=` ist eine Animationsframenummer und wird bei `End > 0` statt `Percentage=` verwendet. Keyframe-Quellen werden vor der Bildbindung gelesen; danach werden `Absolute=`-Keyframes erneut gegen das final gebundene `End` aufgelöst, auch wenn `End=` ausgelassen wurde und aus der SHP-Frameanzahl stammt. Ein fehlender oder negativer Prozentwert beendet die Keyframeliste. `Translucency.Keyframe.ResetValues=` wird zur Kompatibilität gelesen; ein frischer ART-Lesevorgang beginnt ohnehin ohne Keyframes. VERA begrenzt die Liste auf 256 Keyframes und überspringt fehlerhafte Prozentwerte, statt das Spiel zu beenden; Phobos beendet das Lesen der Liste bei ungültigen Keyframedaten.

Die Kurve wird am eigenen `Animation.Value`-Frame der Animation ausgewertet, sowohl für freie Animationen als auch für Gebäudeslots. Sie nutzt keinen separaten Turret-Zeichenframe, wenn eine Turret-Animation des Gebäudeslots 9 einen anderen Frame zeichnet.

`Translucency.Interpolation=linear` aktiviert die lineare Interpolation zwischen benachbarten Keyframes; jeder andere oder fehlende Wert nutzt die Keyframewerte ohne Interpolation. Das aktuelle Frame geteilt durch `End` wählt das Segment. Phobos sucht mit `lower_bound` und geht einen Keyframe zurück; ein Prozentwert am oder vor dem ersten Keyframe ergibt die Standardstufe 0, außer beim Einzelkeyframe-Fallback bei `0.0`, der dessen Wert direkt zurückgibt. Die lineare Interpolation arbeitet mit den Zahlenwerten 0/25/50/75, schneidet das Ergebnis zu einer Ganzzahl ab und klemmt es dann schwellenbasiert auf 0/25/50/75 (`>=75 -> 75`, `>=50 -> 50`, `>=25 -> 25`, sonst `0`), zum Beispiel `1.5 -> 0` und `56.525 -> 50`. Der Basisskalar wird nur ohne Keyframes verwendet.

Keyframewerte liegen beim ART-Typ und werden beim Laden der Spieldaten neu gelesen; Keyframekurven brauchen daher keine Speicherfelder. Diese Schlüssel aktivieren den Phobos-Schalter, wenn sie in ART vorkommen; das ursprüngliche `Translucency=` allein tut das nicht.