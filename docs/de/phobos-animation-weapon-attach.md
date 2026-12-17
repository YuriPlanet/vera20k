---
layout: default
title: "Animationswaffen, Schaden und Anhängen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Animationswaffen, Schaden und Anhängen

*Maschinelle Erstübersetzung; Termini, Code und Pfade bleiben unverändert, im Zweifel gilt das englische Original.*

Diese Phobos-Funktionen laufen in jedem Build und lesen ihre Schlüssel, wenn
Phobos im Spiel aktiv ist (`[General] Phobos=yes`, die Optionseinstellung oder
ein Phobos-spezifischer Schlüssel in den Spieldaten). `Animation.Weapon=` und
`Damage.Delay=` werden auch gelesen, wenn Ares oder Kratos aktiv ist; mit
eingeschaltetem Phobos haben die unten beschriebenen Phobos-Semantiken Vorrang.
Ein Original-Spiel behält die ursprünglichen Animationsschadensregeln und die
Bodenebene.

In `artmd.ini`:

```ini
[Animation]                        ; AnimationType
Weapon=                            ; WeaponType; fehlt oder none nutzt Warhead=
Damage.Delay=0                     ; Ganzzahl, Animations-Frames
Damage.DealtByInvoker=             ; Boolean; fehlt -> [CombatDamage]
Damage.ApplyOncePerLoop=no         ; Boolean
Damage.ApplyFirepowerMult=         ; Boolean; fehlt -> [CombatDamage]
AttachedAnimPosition=default       ; default | center | ground
Layer.UseObjectLayer=              ; Boolean; fehlt nutzt die Ground-Ebene
```

In `rulesmd.ini`:

```ini
[CombatDamage]
AnimDamage.DealtByInvoker=no       ; Boolean
AnimDamage.ApplyFirepowerMult=no   ; Boolean
```

## Animationswaffe

Wenn eine Animation Schaden verursacht und `Weapon=` eine Waffe nennt, wird
der Schaden durch Detonation des Geschosses dieser Waffe an der Position der
Animation angewendet, statt nur ihren `Warhead=` zu verwenden. Es gilt der
Schadenswert der Animation, nicht `Damage=` der Waffe. Geschoss, Warhead,
Helligkeitsflag und Splash-Verhalten der Waffe wirken. Ein unbekannter
Waffenname verursacht keinen Schaden und fällt nicht auf `Warhead=` zurück;
ohne Angabe oder bei `Weapon=none` wird wie bisher der Warhead der Animation
verwendet.

## Animationsschaden

`Damage.Delay=` zählt in **Animations-Frames**, nicht in Spiel-Ticks. Eine
Animation mit `Rate=300` erreicht ihren nächsten Frame an der Tick-Grenze; die
Verzögerung folgt also der Animation. Die Verzögerung wirkt nur, wenn der
Animationsschaden mindestens `1.0` beträgt; `0` deaktiviert sie. Bei einer
Verzögerung von `N` fällt der erste Schaden auf Animations-Frame `N - 1`
(mindestens Frame 1), weitere Treffer folgen alle `N` Animations-Frames.
Schaden unter `1.0` behält das ursprüngliche Akkumulatorverhalten für
Bruchwerte.

`Damage.ApplyOncePerLoop=yes` verursacht nur einmal pro Animationsschleife
Schaden, nicht in jedem Frame oder in jedem `Damage.Delay`-Intervall. Der
Treffer nutzt den gerundeten Schadenswert des ersten Schadensframes der
Schleife.

`Damage.DealtByInvoker=` und `Damage.ApplyFirepowerMult=` sind nullable: Ein
expliziter Wert überschreibt für diese Animation
`[CombatDamage] AnimDamage.DealtByInvoker=` bzw.
`AnimDamage.ApplyFirepowerMult=`; fehlt der Schlüssel oder steht `<default>`,
gilt der globale Wert. Beide globalen Schlüssel sind standardmäßig `no`.

Wird der Schaden dem Verursacher zugerechnet, ist bei Animationen aus
`AnimList`/`SplashList` eines Warheads die schießende Einheit der Verursacher,
bei `DestroyAnim` die zerstörte Einheit und bei Trefferkrit-Animationen
(`Crit.AnimList`, `Crit.AnimOnAffectedTargets` und `Crit.ActiveChanceAnims`)
die angreifende Einheit; deren Haus wird als `InvokerHouse` zwischengespeichert
(auch wenn die Quell-ID leer ist). Das Haus des Verursachers wirkt an der
Zielberechtigung mit — etwa `AffectsAllies=no` und Ares-Hausprüfungen
vergleichen damit — und ebenso an der Schadenszuordnung, sodass ein Verursacher
mit anderem Haus als der Animationsbesitzer eine andere Zielmenge treffen kann.
Bei `Weapon=` folgt die synthetische Detonation Phobos' `BulletClass_Detonate`:
Solange der Verursacher lebt, gilt das aktuelle Haus seines Besitzers, auch wenn
er nach dem Zwischenspeichern von `InvokerHouse` das Haus wechselt; erst wenn
der Verursacher fehlt oder tot ist, fällt die Detonation auf das
zwischengespeicherte Verursacherhaus zurück (Kratos behält ein explizites
Quellhaus, wenn der lebende Besitzer fehlt, einschließlich eines expliziten
Nullwerts). Ist der Verursacher tot oder nicht mehr vorhanden (auch ein
gespeicherter Zeiger auf eine im geladenen Entitätenbestand fehlende Techno),
wird der Schaden weiterhin über sein ursprüngliches Haus abgerechnet und
Phobos-Warhead-Effekte werden angewendet — einschließlich Ares-EMP-,
AttachEffect- und PermaMC-Callbacks; der veraltete Verursacherzeiger wird
gelöscht, das zwischengespeicherte Haus bleibt erhalten.
Der Verursacher fällt zuerst auf ein lebendes Besitzerobjekt und dann auf das
Gebäude eines Gebäudebesitzers zurück. Ohne Verursacher nutzt der Schaden das
Haus des Animationsbesitzers; hat die Animation kein Haus, das Haus des
angehängten Objekts (oder seines Gebäudes).

`ApplyFirepowerMult` multipliziert den Animationsschaden mit dem aktuellen
Feuerkraft-Multiplikator des Verursachers. Es wirkt nur, wenn der Schaden einem
Verursacher zugerechnet wird und ein Multiplikator verfügbar ist. Der
Multiplikator wird im ersten Schadensframe zwischengespeichert; spätere Treffer
derselben Animation behalten diesen Wert.

## Position angehängter Animationen

`AttachedAnimPosition=` platziert eine angehängte Animation:

- `default` — logische Position des übergeordneten Objekts; bei einem Gebäude
  seine oberste linke `#0`-Zelle.
- `center` — visuelle Mitte des übergeordneten Objekts.
- `ground` — visuelle Mitte des übergeordneten Objekts, jedoch auf die
  Bodenhöhe seiner Zelle festgelegt. Die Animation bleibt am Objekt angehängt
  und folgt ihm horizontal.

Beim Trennen wird der Positionsmodus auf `default` zurückgesetzt. Ohne Phobos
bleibt der Modus immer `default`.

## Ebene angehängter Animationen

`Layer.UseObjectLayer=` wählt die Zeichenebene einer angehängten Animation:

- fehlt — die Ground-Ebene wie bei ursprünglichen angehängten Animationen.
- `yes` — die Ebene des angehängten Objekts (nach Typ und Zustand, z. B.
  Luft für eine fliegende Einheit); an Gelände angehängte Animationen bleiben
  auf der Ground-Ebene.
- `no` — der eigene `Layer=`-Wert der Animation.

Nicht angehängte Animationen behalten `Layer=` des Animationstyps. Ein
`Next=`- oder Schussanimations-Typwechsel einer nicht angehängten Animation
aktualisiert den Anzeigeeintrag nur, wenn die aufgelöste Ebene von der
registrierten abweicht; bei unveränderter Ebene bleiben Zeichenreihenfolge und
Einreichungsplatz innerhalb der Ebene erhalten. Mit eingeschaltetem Phobos wird
die Ebene einer angehängten Animation nur durch die Jumpjet- und
Fly-`DisplayClass::Submit`-Wrapper aktualisiert, und nur solange beim Besitzer
`HasParachute` (`Object+84`) gesetzt ist; ein Typwechsel durch `Next=` oder eine
Schussanimation umgeht dieses Gate nie. Gewöhnliche Anzeige-Einreichungen — auch
die Fallschirmlandung in `ObjectClass::AI` — aktualisieren angehängte
Animationsebenen nicht, entsprechend Phobos' `UpdateAttachedAnimLayers`.

## Speicherstände

Phobos speichert die Anhängeposition nicht pro Animation; seine Hooks lesen
`AttachedAnimPosition=` des aktuellen Animationstyps, und sein `AnimExt`
speichert nur den zwischengespeicherten Feuerkraft-Multiplikator. Beim Laden
leitet eine angehängte Animation ihre Position aus dem aktuellen Typ ab, wenn
Phobos aktiv ist; nicht angehängte Animationen und alle ohne Phobos geladenen
Animationen nutzen `default`. Der gespeicherte Multiplikator bleibt mit Phobos
erhalten und wird ohne Phobos auf `1.0` zurückgesetzt. Ältere Spielstände ohne
diese Felder laden mit den Standardwerten (`default` und `1.0`). Der
eingefrorene Spielstand `phobos-anim-weapon-attach.sav` fixiert dieses Layout
für die Speicherstand-Kompatibilität.

## Einschränkungen

Ein unbekannter `Weapon=`-Name ist ein No-op, statt Phobos' leeren
Waffentyps anzulegen; wie bei Phobos' leerem Typ verursacht er keinen Schaden
und fällt nicht auf `Warhead=` zurück.