---
layout: default
title: "Spawner, Flugzeug-Schadensbilder und Animationserweiterungen"
lang: de
support:
  - extension: Phobos
    state: implemented
    optional: true
---

# Spawner, Flugzeug-Schadensbilder und Animationserweiterungen

Diese Gruppe umfasst Phobos-Spawner-Steuerung, Lenkflugkörper-Tempo, Schadensmodelle für Flugzeuge sowie Animationen, die Einheiten erzeugen, Partikelsysteme anhängen und Sichtbarkeit steuern.

## Spawner

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `Spawner.LimitRange` | `false` | Verfolgung endet außerhalb der Waffenreichweite |
| `Spawner.ExtraLimitRange` | `0` | Zusätzliche Verfolgungsdistanz |
| `Spawner.DelayFrames` | 9 Raketen, 20 andere | Mindestabstand in Frames zwischen Starts |
| `Spawner.AttackImmediately` | `false` | Kind greift sofort nach dem Start an |
| `Spawner.UseTurretFacing` | `false` | Kind erbt die Turmausrichtung |
| `Spawner.RecycleRange` | `-1` | Rückholabstand; negativ behält das Originalverhalten |
| `Spawner.RecycleAnim` | keine | Animationsliste, zufällig ein Eintrag am Rückholpunkt (Namen in ART registrieren) |
| `Spawner.RecycleCoord` | `0,0,0` | FLH-Offset des Rückholpunkts, als Roh-Leptons gelesen (256 = ein Feld) |
| `Spawner.RecycleOnTurret` | `false` | Rückholpunkt folgt dem Turm |
| `Spawns.Queue` | `Spawns` | Geordnete Typenliste für Start und Nachschub |
| `InitialSpawnsNumber` | `SpawnsNumber` | Anzahl der Kinder bei Errichtung |
| `Promote.IncludeSpawns` | `false` | Kinder erhalten die Erfahrungsstufe des Trägers |

Beim Setzen von `Spawner.RecycleCoord` sollte `Spawner.RecycleRange` mindestens 0,5 Felder betragen, damit der Träger seine Kinder zurückholen kann. `Spawner.RecycleRange` ist eine Fließkommazahl in Feldern; `Spawner.RecycleCoord` wird in rohen Leptons gelesen.

`Spawner.AttackImmediately` löscht vor dem Angriffsbefehl den `IsReturningFromAttackRun`-Zustand des gestarteten Kindes. `Spawner.RecycleCoord` gilt auch beim Rückruf eines hoch fliegenden Ares-Trägers: Das Kind behält das Trägerobjekt als Ziel, damit der Rückhol-FLH-Offset addiert wird.

## Flugzeuge

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `Image.ConditionYellow` | keins | Modell unterhalb der gelben Schwelle |
| `Image.ConditionRed` | keins | Modell unterhalb der roten Schwelle (Vorrang) |
| `Missile.Cruise` | `false` | Mit `Missile.Custom=yes` als Marschflugkörper |
| `Missile.TakeOffSeparation` | `24` | Frame-Abstand der Startrauchspur |
| `Missile.TakeOffAnim` | `V3TAKOFF` | Startanimation beim Steigen; `none`/leer löscht sie, ein unbekannter Name behält den Standard |

## Animationen

| Schlüssel | Standard | Wirkung |
| --- | --- | --- |
| `DestroyAnim` / `DestroyAnim.Random` | keins / yes | Zerstörungsanimationsliste und Auswahl |
| `CreateUnit` | keins | Einheit, die beim Animationsende entsteht |
| `CreateUnit.Owner` | `victim` | Besitzerquelle |
| `CreateUnit.RequireOwner` | `false` | Kein Erzeugen ohne gültigen Besitzer |
| `CreateUnit.RemapAnim` | `false` | Hausfarbe verwenden |
| `CreateUnit.Mission` / `.AIMission` | `Guard` | Mission für Spieler bzw. KI |
| `CreateUnit.Facing` | `0` | Ausrichtung (0-255) |
| `CreateUnit.RandomFacing` | `true` | Zufällige Ausrichtung |
| `CreateUnit.InheritFacings` | `false` | Ausrichtung des Opfers erben |
| `CreateUnit.InheritTurretFacings` | `false` | Turmausrichtung des Opfers erben |
| `CreateUnit.AlwaysSpawnOnGround` | `false` | Auch bei Luftanimation am Boden erzeugen |
| `CreateUnit.SpawnParachutedInAir` | `false` | In der Luft erzeugte Einheit fallschirmt ab |
| `CreateUnit.ConsiderPathfinding` | `false` | Bei blockiertem Feld ein nahes freies Feld suchen |
| `CreateUnit.SpawnAnim` | keins | Zufällige Animation am Erzeugungspunkt |
| `CreateUnit.SpawnHeight` | `-1` | Erzeugungshöhe überschreiben |
| `AttachedSystem` | keins | Partikelsystem der Animation; `Next=` ersetzt es bei Typwechsel |
| `VisibleTo` | `all` | Sichtbare Häuser |
| `VisibleTo.ConsiderInvokerAsOwner` | `false` | Sichtbarkeit des Auslösers verwenden |
| `RestrictVisibilityIfCloaked` | `false` | Angehängte Animationen bei Tarnung verbergen |
| `DetachOnCloak` | `true` | Angehängte Animationen bei Tarnung entfernen |

Solange Phobos aktiv ist, folgt `AttachedSystem` für jedes `BehavesLike`-Verhalten der zugehörigen Animation (der originale Smoke-Pfad nutzt dieselbe Koordinatenfolge); der Jumpjet-Zweig von `CreateUnit=` schreibt die Erzeugungszelle in `LastMapCoords` der Einheit.

Alle Schlüssel wirken nur, solange Phobos aktiv ist; ohne Phobos bleibt das Originalverhalten erhalten.
